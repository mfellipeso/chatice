//! A month's balance: money in (monthly incomes marked received + deposits) minus expenses.

use super::crud::cents;
use serde_json::{Value, json};

/// For `month` (default this month): incomes count once marked received for that month.
pub fn balance(c: &rusqlite::Connection, month: Option<String>) -> Result<Value, String> {
    let ov = super::overview::overview(c, month)?;
    let get = |v: &Value| cents(v.as_f64().unwrap_or(0.0));
    let money_in = get(&ov["income"]["received"]);
    let deposits = get(&ov["income"]["deposits"]);
    let received = money_in - deposits;
    // What actually left: day-to-day spending plus every bill, fixed bill and card bill
    // already paid (the home's "paid out"), without what went into the piggy bank.
    let spent = get(&ov["paid_out"]) - get(&ov["out"]["savings"]);
    let brl = |cents: i64| cents as f64 / 100.0;
    Ok(json!({
        "month": ov["month"],
        "income_received": brl(received),
        "to_receive": brl(get(&ov["income"]["expected"]) - received),
        "deposits": brl(deposits),
        "money_in": brl(money_in),
        "spent": brl(spent),
        "balance": brl(money_in - spent),
    }))
}
