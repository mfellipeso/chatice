//! Fixed bills are paid, and monthly incomes received, month by month: marking one records
//! its ledger entry for that month.

use super::crud::Resource;
use super::crud::{list, rows};
use super::resources::{FIXED_BILLS, INCOME_SOURCES};
use crate::domain::{FixedPayment, ListQuery};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// "YYYY-MM", or an error naming the bad value.
pub fn month(m: &str) -> Result<&str, String> {
    let b = m.as_bytes();
    let ok = b.len() == 7
        && b[4] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || c.is_ascii_digit())
        && (1..=12).contains(&m[5..].parse::<u8>().unwrap_or(0))
        && m[..4] >= *"1900";
    if ok {
        Ok(m)
    } else {
        Err(format!("invalid month: {m} (use YYYY-MM)"))
    }
}

pub fn current_month(c: &Connection) -> Result<String, String> {
    c.query_row("SELECT strftime('%Y-%m', 'now', 'localtime')", [], |r| {
        r.get(0)
    })
    .map_err(|e| e.to_string())
}

/// The given month, validated, or this month.
pub(super) fn month_or_current(c: &Connection, m: Option<String>) -> Result<String, String> {
    match m {
        Some(m) => Ok(month(&m)?.to_string()),
        None => current_month(c),
    }
}

/// The fixed bills with `paid` (and `paid_amount`, what that payment was) for the given month
/// (default: this month).
pub fn list_fixed(c: &Connection, q: ListQuery) -> Result<Value, String> {
    list_marked(c, &FIXED_BILLS, q)
}

/// The monthly incomes with `paid` (received) for the given month (default: this month).
pub fn list_incomes(c: &Connection, q: ListQuery) -> Result<Value, String> {
    list_marked(c, &INCOME_SOURCES, q)
}

/// A recurrence list page with `paid`, `paid_amount` and `month` on each row.
fn list_marked(c: &Connection, r: &Resource, mut q: ListQuery) -> Result<Value, String> {
    let m = month_or_current(c, q.month.take())?;
    let mut page = list(c, r, q)?;
    let paid: HashMap<i64, i64> = rows(
        c,
        "SELECT recurrence_id, amount_cents FROM transactions
         WHERE recurrence_id IS NOT NULL AND recurrence_month = ?1",
        [&m],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?
    .into_iter()
    .collect();
    for row in page["data"].as_array_mut().into_iter().flatten() {
        let paid = row["id"].as_i64().and_then(|id| paid.get(&id).copied());
        row["paid"] = json!(paid.is_some());
        row["paid_amount"] = json!(paid.map(|c| c as f64 / 100.0));
        row["month"] = json!(&m);
    }
    Ok(page)
}

/// Marks (or unmarks) one month of a fixed bill paid or of a monthly income received.
pub fn pay(c: &Connection, p: FixedPayment) -> Result<Value, String> {
    let m = month(&p.month)?;
    // Paid this month: dated today. Another month: on its due day, capped at 28 so it never
    // spills into the next month.
    let sql = if p.paid {
        "INSERT OR IGNORE INTO transactions
            (kind, recurrence_id, recurrence_month, amount_cents, description, method, category, person, date, paid_at)
         SELECT kind, id, ?2, amount_cents, description, method, category, person,
            CASE WHEN ?2 = strftime('%Y-%m', 'now', 'localtime') THEN date('now', 'localtime')
                ELSE ?2 || '-' || printf('%02d', MIN(COALESCE(day, 1), 28)) END,
            date('now', 'localtime')
         FROM recurrences WHERE id = ?1"
    } else {
        "DELETE FROM transactions WHERE recurrence_id = ?1 AND recurrence_month = ?2"
    };
    c.execute(sql, params![p.id, m])
        .map_err(|e| e.to_string())?;
    Ok(json!({"id": p.id, "month": m, "paid": p.paid}))
}

#[test]
fn month_must_be_year_dash_month() {
    assert!(month("2026-12").is_ok());
    assert!(month("2026-13").is_err());
    assert!(month("2026-1").is_err());
    assert!(month("26-12-01").is_err());
}
