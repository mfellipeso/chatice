//! One month at a glance for the home page: money in, where it goes, what is due when.

use super::crud::{list, rows};
use super::fixed::{current_month, month_or_current};
use super::resources::{BILL, CARD_BILL, CARD_USED, POTS, SPEND};
use crate::domain::ListQuery;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn index(m: &str) -> i64 {
    m[..4].parse::<i64>().unwrap_or(0) * 12 + m[5..].parse::<i64>().unwrap_or(1)
}

fn name(i: i64) -> String {
    format!("{:04}-{:02}", (i - 1) / 12, (i - 1) % 12 + 1)
}

/// Cents in and out of month `m`: (monthly incomes, deposits, cards, bills, fixed, spending,
/// saved).
// ponytail: incomes and fixed bills have no history, so past months reuse today's values.
fn totals(c: &Connection, m: &str) -> Result<[i64; 7], String> {
    let sql = format!(
        "SELECT
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'income'),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions
                 WHERE kind = 'income' AND recurrence_id IS NULL AND substr(date, 1, 7) = ?1),
            (SELECT COALESCE(SUM({CARD_BILL}), 0) FROM cards),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE {BILL} AND substr(due_date, 1, 7) = ?1),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'expense'),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE {SPEND} AND substr(date, 1, 7) = ?1),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE kind = 'saving' AND substr(date, 1, 7) = ?1)"
    );
    c.query_row(&sql, params![m, index(m)], |r| {
        let mut t = [0; 7];
        for (i, v) in t.iter_mut().enumerate() {
            *v = r.get(i)?;
        }
        Ok(t)
    })
    .map_err(|e| e.to_string())
}

pub fn overview(c: &Connection, month: Option<String>) -> Result<Value, String> {
    let now = current_month(c)?;
    let m = month_or_current(c, month)?;
    let today: i64 = c
        .query_row(
            "SELECT CAST(strftime('%d', 'now', 'localtime') AS INTEGER)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    // A day of month m that has already passed (every day of a past month).
    let gone = |day: i64| m < now || (m == now && day < today);
    let status = |paid: bool, day: i64| {
        if paid {
            "paid"
        } else if gone(day) {
            "late"
        } else {
            "open"
        }
    };
    let brl = |cents: i64| cents as f64 / 100.0;

    // The last six months, ending with m.
    let mut history = Vec::new();
    let mut t = [0; 7];
    for i in (index(&m) - 5)..=index(&m) {
        let h = name(i);
        t = totals(c, &h)?;
        let out: i64 = t[2..].iter().sum();
        history.push(json!({"month": h, "money_in": brl(t[0] + t[1]), "money_out": brl(out)}));
    }
    let [incomes, deposits, cards, bills, fixed, spend, saved] = t;
    let money_in = incomes + deposits;
    let out = cards + bills + fixed + spend + saved;

    // (day, kind, name, amount cents, status, id of the income / fixed bill / bill / card)
    let mut agenda: Vec<(i64, &str, String, i64, &str, i64)> = Vec::new();
    for (income, day, name, amount, id, done) in rows(
        c,
        "SELECT kind = 'income', COALESCE(day, 1), description, amount_cents, id,
            EXISTS (SELECT 1 FROM transactions t WHERE t.recurrence_id = recurrences.id AND t.recurrence_month = ?1)
         FROM recurrences WHERE kind IN ('income', 'expense') ORDER BY kind DESC, id",
        [&m],
        |r| Ok((r.get::<_, bool>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )? {
        agenda.push(match (income, done) {
            (true, true) => (day, "income", name, amount, "received", id),
            (true, false) => (day, "income", name, amount, "to_receive", id),
            (false, _) => (day, "fixed", name, amount, status(done, day), id),
        });
    }
    for (day, name, amount, paid, id) in rows(
        c,
        &format!(
            "SELECT CAST(substr(due_date, 9, 2) AS INTEGER), description, amount_cents, paid_at IS NOT NULL, id
             FROM transactions WHERE {BILL} AND substr(due_date, 1, 7) = ?1"
        ),
        [&m],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )? {
        agenda.push((day, "bill", name, amount, status(paid, day), id));
    }

    let card_rows = rows(
        c,
        &format!(
            "SELECT id, name, last4, closing_day, due_day, limit_cents, {CARD_BILL},
                EXISTS (SELECT 1 FROM card_bills b WHERE b.card_id = cards.id AND b.month = ?1),
                {CARD_USED}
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
                r.get::<_, i64>(8)?,
            ))
        },
    )?;
    let mut card_list = Vec::new();
    for (id, name, last4, closing, due, limit, bill, paid, used) in card_rows {
        if bill > 0 {
            let day = due.or(closing).unwrap_or(1);
            agenda.push((day, "card", name.clone(), bill, status(paid, day), id));
        }
        card_list.push(json!({
            "id": id, "name": name, "last4": last4, "closing_day": closing, "due_day": due,
            "limit": limit.map(brl), "bill": brl(bill), "used": brl(used),
        }));
    }
    agenda.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));

    let paid_out = spend
        + saved
        + agenda
            .iter()
            .filter(|a| a.4 == "paid")
            .map(|a| a.3)
            .sum::<i64>();

    Ok(json!({
        "month": m,
        "today": if m == now { Some(today) } else { None },
        "income": {
            "expected": brl(incomes),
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
