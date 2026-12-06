//! A month's balance: money in (monthly incomes marked received + deposits) minus expenses.

use super::fixed::{current_month, month as valid_month};
use rusqlite::Connection;
use serde_json::{Value, json};

/// Whether a monthly income was marked received in month ?1.
const RECEIVED: &str = "EXISTS (SELECT 1 FROM transactions t
    WHERE t.recurrence_id = recurrences.id AND t.recurrence_month = ?1)";

/// For `month` (default this month): incomes count once marked received for that month.
pub fn balance(c: &Connection, month: Option<String>) -> Result<Value, String> {
    let month = match month {
        Some(m) => valid_month(&m)?.to_string(),
        None => current_month(c)?,
    };
    let sql = format!(
        "SELECT ?1,
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'income' AND {RECEIVED}),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'income' AND NOT {RECEIVED}),
            (SELECT COALESCE(SUM(amount_cents), 0) FROM transactions
                WHERE kind = 'income' AND recurrence_id IS NULL AND substr(date, 1, 7) = ?1)"
    );
    let (month, received, to_receive, deposits): (String, i64, i64, i64) = c
        .query_row(&sql, [&month], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| e.to_string())?;
    // What actually left: day-to-day spending plus every bill, fixed bill and card bill
    // already paid (the home's "paid out"), without what went into the piggy bank.
    let ov = super::overview::overview(c, Some(month.clone()))?;
    let cents = |v: &Value| (v.as_f64().unwrap_or(0.0) * 100.0).round() as i64;
    let spent = cents(&ov["paid_out"]) - cents(&ov["out"]["savings"]);
    let brl = |cents: i64| cents as f64 / 100.0;
    Ok(json!({
        "month": month,
        "income_received": brl(received),
        "to_receive": brl(to_receive),
        "deposits": brl(deposits),
        "money_in": brl(received + deposits),
        "spent": brl(spent),
        "balance": brl(received + deposits - spent),
    }))
}
