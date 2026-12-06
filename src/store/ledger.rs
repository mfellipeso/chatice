//! Ledger entries that can change what they are: one-off expense, bill (boleto) or money in.

use super::crud::{get, update};
use super::resources::TRANSACTIONS;
use crate::domain::Update;
use rusqlite::{Connection, params};
use serde_json::Value;

/// `transactions_update`, where `set.type` (one_off, bill, income) switches the entry's type.
/// Card, fixed and piggy-bank entries keep theirs: they come from what they are linked to.
pub fn update_transaction(c: &Connection, mut u: Update) -> Result<Value, String> {
    if let Some(ty) = u.set.remove("type") {
        let ty = ty.as_str().unwrap_or_default().to_string();
        if !matches!(ty.as_str(), "one_off" | "bill" | "income") {
            return Err(format!("type must be one_off, bill or income, not {ty}"));
        }
        let n = c
            .execute(
                // Leaving "bill" moves the due date into the date, so coming back restores it.
                "UPDATE transactions SET
                    kind = CASE ?2 WHEN 'income' THEN 'income' ELSE 'expense' END,
                    date = CASE WHEN ?2 = 'bill' THEN date ELSE COALESCE(due_date, date) END,
                    due_date = CASE ?2 WHEN 'bill' THEN COALESCE(due_date, date) END,
                    paid_at = CASE ?2 WHEN 'bill' THEN paid_at END
                 WHERE id = ?1 AND card_id IS NULL AND recurrence_id IS NULL AND pot_id IS NULL",
                params![u.id, ty],
            )
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(format!("transaction {} cannot change its type", u.id));
        }
    }
    if u.set.is_empty() {
        return get(c, &TRANSACTIONS, u.id);
    }
    update(c, &TRANSACTIONS, u)
}
