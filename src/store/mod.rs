//! Store layer: SQLite persistence. Knows tables and SQL, nothing about transports.

mod balance;
pub mod contacts;
pub mod conversation;
mod crud;
mod fixed;
mod ledger;
pub mod migrations;
pub mod oauth;
mod overview;
mod pots;
mod report;
mod resources;
pub mod sessions;
mod shopping;
pub mod users;

pub use balance::balance;
pub use crud::{Resource, delete, insert, list, update};
pub use fixed::{list_marked, month as valid_month, pay as pay_fixed};
pub use ledger::{RETYPABLE, create_transaction, update_transaction};
pub use overview::{month_shift, overview};
pub use pots::{move_pot, pay_card};
pub use report::report;
pub use resources::{
    BILLS, CARD_CHARGES, CARDS, DEPOSITS, EXPENSES, FIXED_BILLS, INCOME_SOURCES, POTS,
    SHOPPING_ITEMS, SHOPPING_LISTS, TRANSACTIONS, WISHES,
};
pub use shopping::add_item;

use rusqlite::Connection;
use std::sync::{Arc, Mutex};

// ponytail: one global connection lock, fine for a two-person household; pool if it ever matters.
pub type Db = Arc<Mutex<Connection>>;

pub fn open(path: &str) -> Result<Db, String> {
    let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| e.to_string())?;
    migrations::up(&mut conn).map_err(|e| format!("migration failed: {e}"))?;
    Ok(Arc::new(Mutex::new(conn)))
}

/// Runs `f` in a transaction: committed when it succeeds, rolled back when it fails.
pub fn atomic<T>(
    c: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<T, String> {
    let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
    let value = f(&tx)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(value)
}

/// Runs `f` on the locked connection.
pub fn with<T>(db: &Db, f: impl FnOnce(&Connection) -> T) -> Result<T, String> {
    let c = db
        .lock()
        .map_err(|_| "database lock poisoned".to_string())?;
    Ok(f(&c))
}
