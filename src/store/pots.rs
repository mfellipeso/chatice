//! Piggy banks and card bill payments: money moved, not money spent.

use super::crud::{brl, cents, get};
use super::fixed::month;
use super::resources::POTS;
use crate::domain::{FixedPayment, PotMove};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// Records money put in (positive) or taken out (negative) of a pot; returns the pot.
pub fn move_pot(c: &Connection, m: PotMove) -> Result<Value, String> {
    let amount = cents(m.amount);
    if amount == 0 {
        return Err("amount must not be zero".into());
    }
    let mut pot = get(c, &POTS, m.pot_id)?;
    let balance = cents(pot["balance"].as_f64().unwrap_or(0.0));
    if balance + amount < 0 {
        return Err(format!(
            "only {:.2} saved in {}",
            brl(balance),
            pot["name"].as_str().unwrap_or_default()
        ));
    }
    c.execute(
        "INSERT INTO transactions (kind, pot_id, amount_cents, description, date, paid_at)
         VALUES ('saving', ?1, ?2, ?3, COALESCE(?4, date('now', 'localtime')), COALESCE(?4, date('now', 'localtime')))",
        params![
            m.pot_id,
            amount,
            m.description.unwrap_or_else(|| pot["name"].as_str().unwrap_or_default().to_string()),
            m.date
        ],
    )
    .map_err(|e| e.to_string())?;
    pot["balance"] = json!(brl(balance + amount));
    Ok(pot)
}

pub fn pay_card(c: &Connection, p: FixedPayment) -> Result<Value, String> {
    let m = month(&p.month)?;
    let sql = if p.paid {
        "INSERT OR IGNORE INTO card_bills (card_id, month) VALUES (?, ?)"
    } else {
        "DELETE FROM card_bills WHERE card_id = ? AND month = ?"
    };
    c.execute(sql, params![p.id, m])
        .map_err(|e| e.to_string())?;
    Ok(json!({"id": p.id, "month": m, "paid": p.paid}))
}
