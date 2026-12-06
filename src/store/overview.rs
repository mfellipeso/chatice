//! One month at a glance for the home page: money in, where it goes, what is due when.

use super::crud::list;
use super::fixed::{current_month, month as valid_month};
use super::resources::{BILL, CARDS, POTS, SPEND};
use crate::domain::ListQuery;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// The bill of each charge falling in bill number ?2 (year * 12 + month of the closing).
const CARD_BILL: &str = "(SELECT COALESCE(SUM(CASE WHEN k BETWEEN 0 AND ch.installments - 1
    THEN ch.amount_cents / ch.installments + (k = 0) * (ch.amount_cents % ch.installments) ELSE 0 END), 0)
    FROM (SELECT ch.*, ?2 - (CAST(strftime('%Y', ch.date) AS INTEGER) * 12 + CAST(strftime('%m', ch.date) AS INTEGER)
        + (CAST(strftime('%d', ch.date) AS INTEGER) >= COALESCE(cards.closing_day, 32))) AS k
        FROM transactions ch WHERE ch.card_id = cards.id) ch)";

fn index(m: &str) -> i64 {
    m[..4].parse::<i64>().unwrap_or(0) * 12 + m[5..].parse::<i64>().unwrap_or(1)
}

fn name(i: i64) -> String {
    format!("{:04}-{:02}", (i - 1) / 12, (i - 1) % 12 + 1)
}

/// Cents in and out of month `m`: (money in, cards, bills, fixed, spending, saved).
// ponytail: incomes and fixed bills have no history, so past months reuse today's values.
fn totals(c: &Connection, m: &str) -> Result<[i64; 6], String> {
    let sql = format!(
        "SELECT
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'income')
              + (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions
                 WHERE kind = 'income' AND recurrence_id IS NULL AND substr(date, 1, 7) = ?1),
            (SELECT COALESCE(SUM({CARD_BILL}), 0) FROM cards),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE {BILL} AND substr(due_date, 1, 7) = ?1),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'expense'),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE {SPEND} AND substr(date, 1, 7) = ?1),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE kind = 'saving' AND substr(date, 1, 7) = ?1)"
    );
    c.query_row(&sql, params![m, index(m)], |r| {
        Ok([
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ])
    })
    .map_err(|e| e.to_string())
}

fn rows<T>(
    c: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let mut stmt = c.prepare(sql).map_err(|e| e.to_string())?;
    stmt.query_map(p, f)
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

pub fn overview(c: &Connection, month: Option<String>) -> Result<Value, String> {
    let now = current_month(c)?;
    let m = match month {
        Some(m) => valid_month(&m)?.to_string(),
        None => now.clone(),
    };
    let today: i64 = c
        .query_row(
            "SELECT CAST(strftime('%d', 'now', 'localtime') AS INTEGER)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    // A day of month m that has already passed (every day of a past month).
    let gone = |day: i64| m < now || (m == now && day < today);
    let brl = |cents: i64| cents as f64 / 100.0;

    let [money_in, cards, bills, fixed, spend, saved] = totals(c, &m)?;
    let out = cards + bills + fixed + spend + saved;
    let deposits: i64 = c
        .query_row(
            "SELECT COALESCE(SUM(amount_cents), 0) FROM transactions
             WHERE kind = 'income' AND recurrence_id IS NULL AND substr(date, 1, 7) = ?1",
            [&m],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    // (day, kind, name, amount cents, status)
    // (day, kind, name, amount cents, status, id of the bill / fixed bill / card)
    let mut agenda: Vec<(i64, &str, String, i64, &str, i64)> = Vec::new();
    for (day, name, amount, id, got) in rows(
        c,
        "SELECT COALESCE(day, 1), description, amount_cents, id,
            EXISTS (SELECT 1 FROM transactions t WHERE t.recurrence_id = recurrences.id AND t.recurrence_month = ?1)
         FROM recurrences WHERE kind = 'income'",
        [&m],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, bool>(4)?,
            ))
        },
    )? {
        agenda.push((
            day,
            "income",
            name,
            amount,
            if got { "received" } else { "to_receive" },
            id,
        ));
    }
    for (day, name, amount, paid, id) in rows(
        c,
        "SELECT COALESCE(day, 1), description, amount_cents,
            EXISTS (SELECT 1 FROM transactions t WHERE t.recurrence_id = recurrences.id AND t.recurrence_month = ?1)
, id
         FROM recurrences WHERE kind = 'expense'",
        [&m],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, i64>(4)?,
            ))
        },
    )? {
        let st = if paid {
            "paid"
        } else if gone(day) {
            "late"
        } else {
            "open"
        };
        agenda.push((day, "fixed", name, amount, st, id));
    }
    for (day, name, amount, paid, id) in rows(
        c,
        &format!(
            "SELECT CAST(substr(due_date, 9, 2) AS INTEGER), description, amount_cents, paid_at IS NOT NULL, id
             FROM transactions WHERE {BILL} AND substr(due_date, 1, 7) = ?1"
        ),
        [&m],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, i64>(4)?,
            ))
        },
    )? {
        let st = if paid {
            "paid"
        } else if gone(day) {
            "late"
        } else {
            "open"
        };
        agenda.push((day, "bill", name, amount, st, id));
    }

    let used = list(
        c,
        &CARDS,
        ListQuery {
            fields: Some("id,used".into()),
            per_page: Some(100),
            ..Default::default()
        },
    )?;
    let used = |id: i64| {
        used["data"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["id"] == id))
            .map_or(0.0, |r| r["used"].as_f64().unwrap_or(0.0))
    };
    let card_rows = rows(
        c,
        &format!(
            "SELECT id, name, last4, closing_day, due_day, limit_cents, {CARD_BILL},
                EXISTS (SELECT 1 FROM card_bills b WHERE b.card_id = cards.id AND b.month = ?1)
             FROM cards ORDER BY name"
        ),
        params![m, index(&m)],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, bool>(7)?,
            ))
        },
    )?;
    let mut card_list = Vec::new();
    for (id, name, last4, closing, due, limit, bill, paid) in card_rows {
        if bill > 0 {
            let day = due.or(closing).unwrap_or(1);
            let st = if paid {
                "paid"
            } else if gone(day) {
                "late"
            } else {
                "open"
            };
            agenda.push((day, "card", name.clone(), bill, st, id));
        }
        card_list.push(json!({
            "id": id, "name": name, "last4": last4, "closing_day": closing, "due_day": due,
            "limit": limit.map(brl), "bill": brl(bill), "used": used(id),
        }));
    }
    agenda.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));

    let paid_out = spend
        + saved
        + agenda
            .iter()
            .filter(|a| a.4 == "paid" && matches!(a.1, "bill" | "fixed" | "card"))
            .map(|a| a.3)
            .sum::<i64>();

    let mut history = Vec::new();
    for i in (index(&m) - 5)..=index(&m) {
        let h = name(i);
        let [hin, a, b, f, s, p] = totals(c, &h)?;
        history
            .push(json!({"month": h, "money_in": brl(hin), "money_out": brl(a + b + f + s + p)}));
    }

    Ok(json!({
        "month": m,
        "today": if m == now { Some(today) } else { None },
        "income": {
            "expected": brl(money_in - deposits),
            "deposits": brl(deposits),
            "money_in": brl(money_in),
            "received": brl(agenda.iter().filter(|a| a.4 == "received").map(|a| a.3).sum::<i64>() + deposits),
        },
        "out": {"cards": brl(cards), "bills": brl(bills), "fixed": brl(fixed), "spend": brl(spend), "savings": brl(saved), "total": brl(out)},
        "paid_out": brl(paid_out),
        "spare": brl(money_in - out),
        "agenda": agenda.iter().map(|(day, kind, name, amount, status, id)| json!({
            "day": day, "kind": kind, "name": name, "amount": brl(*amount), "status": status, "id": id,
        })).collect::<Vec<_>>(),
        "cards": card_list,
        "pots": list(c, &POTS, ListQuery { per_page: Some(100), ..Default::default() })?["data"],
        "history": history,
    }))
}

#[test]
fn month_index_round_trips() {
    assert_eq!(name(index("2020-01") - 1), "2019-12");
    assert_eq!(name(index("2020-12")), "2020-12");
}
