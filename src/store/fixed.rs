//! Fixed bills are paid, and monthly incomes received, month by month: marking one records
//! its ledger entry for that month.

use super::crud::Resource;
use super::crud::{brl, list, rows};
use crate::domain::{FixedPayment, ListQuery};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// "YYYY-MM", or an error naming the bad value.
pub fn month(m: &str) -> Result<&str, String> {
    if m.len() == 7 && chrono::NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d").is_ok() {
        Ok(m)
    } else {
        Err(format!("invalid month: {m} (use YYYY-MM)"))
    }
}

/// The given month, validated, or this month.
pub(super) fn month_or_current(m: Option<String>) -> Result<String, String> {
    match m {
        Some(m) => Ok(month(&m)?.to_string()),
        None => Ok(super::conversation::today()[..7].to_string()),
    }
}

/// A recurrence list page (fixed bills, monthly incomes) with `paid` (received),
/// `paid_amount` (what that payment was) and `month` on each row; default month: this one.
pub fn list_marked(c: &Connection, r: &Resource, mut q: ListQuery) -> Result<Value, String> {
    let m = month_or_current(q.month.take())?;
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
        row["paid_amount"] = json!(paid.map(brl));
        row["month"] = json!(&m);
    }
    Ok(page)
}

/// Marks (or unmarks) one month of a fixed bill paid or of a monthly income received.
pub fn pay(c: &Connection, p: FixedPayment) -> Result<Value, String> {
    // Paid this month: dated today. Another month: on its due day, capped at 28 so it never
    // spills into the next month.
    mark(
        c,
        p,
        "INSERT OR IGNORE INTO transactions
            (kind, recurrence_id, recurrence_month, amount_cents, description, method, category, person, date, paid_at)
         SELECT kind, id, ?2, amount_cents, description, method, category, person,
            CASE WHEN ?2 = strftime('%Y-%m', 'now', 'localtime') THEN date('now', 'localtime')
                ELSE ?2 || '-' || printf('%02d', MIN(COALESCE(day, 1), 28)) END,
            date('now', 'localtime')
         FROM recurrences WHERE id = ?1",
        "DELETE FROM transactions WHERE recurrence_id = ?1 AND recurrence_month = ?2",
    )
}

/// Runs `insert` (paid) or `delete` (unpaid) with (id, month).
pub(super) fn mark(
    c: &Connection,
    p: FixedPayment,
    insert: &str,
    delete: &str,
) -> Result<Value, String> {
    let m = month(&p.month)?;
    c.execute(if p.paid { insert } else { delete }, params![p.id, m])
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
