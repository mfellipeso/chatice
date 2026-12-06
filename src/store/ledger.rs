//! Ledger entries that can change what they are: one-off expense, bill (boleto) or money in.

use super::crud::{get, insert, update};
use super::resources::TRANSACTIONS;
use crate::domain::Update;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// The types an entry can switch between; the others come from what it is linked to.
pub const RETYPABLE: [&str; 3] = ["one_off", "bill", "income"];

/// `transactions_create`; a `ty` other than one_off is applied as a retype.
pub fn create_transaction(
    c: &Connection,
    ty: Option<String>,
    values: &Value,
) -> Result<Value, String> {
    let Some(ty) = ty.filter(|t| t != "one_off") else {
        return insert(c, &TRANSACTIONS, values);
    };
    check(&ty)?;
    let id = insert(c, &TRANSACTIONS, values)?["id"]
        .as_i64()
        .unwrap_or_default();
    let set = [("type".to_string(), json!(ty))].into_iter().collect();
    update_transaction(c, Update { id, set })
}

fn check(ty: &str) -> Result<(), String> {
    if RETYPABLE.contains(&ty) {
        Ok(())
    } else {
        Err(format!("type must be one_off, bill or income, not {ty}"))
    }
}

/// `transactions_update`, where `set.type` (one_off, bill, income) switches the entry's type.
/// Card, fixed and piggy-bank entries keep theirs: they come from what they are linked to.
pub fn update_transaction(c: &Connection, mut u: Update) -> Result<Value, String> {
    if let Some(ty) = u.set.remove("type") {
        let ty = ty.as_str().unwrap_or_default().to_string();
        check(&ty)?;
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
