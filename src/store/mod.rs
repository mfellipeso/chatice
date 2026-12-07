//! Store layer: SQLite persistence. Knows tables and SQL, nothing about transports.

mod balance;
pub mod contacts;
pub mod conversation;
mod crud;
mod fixed;
mod ledger;
pub mod migrations;
pub mod notes;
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

/// Opens a connection; a non-empty `key` encrypts the whole file (SQLCipher: AES-256 pages,
/// HMAC-SHA512 per page, PBKDF2-HMAC-SHA512 key derivation).
pub fn connect(path: &str, key: &str) -> Result<Connection, String> {
    let c = Connection::open(path).map_err(|e| e.to_string())?;
    if !key.is_empty() {
        c.pragma_update(None, "key", key)
            .map_err(|e| e.to_string())?;
    }
    // SQLCipher checks the key on the first read.
    c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(|e| format!("cannot read the database (wrong or missing DB_KEY?): {e}"))?;
    c.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| e.to_string())?;
    Ok(c)
}

pub fn open(path: &str, key: &str) -> Result<Db, String> {
    let mut conn = connect(path, key)?;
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

/// `seal(x)` and `mac(x)` in SQL, for hand-written patches (`chatice sql`).
pub fn sql_functions(c: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    let flags = FunctionFlags::SQLITE_UTF8;
    c.create_scalar_function("seal", 1, flags, |ctx| {
        Ok(ctx.get::<Option<String>>(0)?.map(|s| crate::auth::seal(&s)))
    })?;
    c.create_scalar_function(
        "mac",
        1,
        flags | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(ctx.get::<Option<String>>(0)?.map(|s| crate::auth::mac(&s))),
    )
}

/// Reads column `i`, stored sealed (`auth::seal`).
pub(crate) fn unsealed(r: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    crate::auth::unseal(&r.get::<_, String>(i)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
    })
}

/// Runs `f` on the locked connection.
pub fn with<T>(db: &Db, f: impl FnOnce(&Connection) -> T) -> Result<T, String> {
    let c = db
        .lock()
        .map_err(|_| "database lock poisoned".to_string())?;
    Ok(f(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyed_database_is_unreadable_without_its_key() {
        let path = std::env::temp_dir().join(format!("chatice-enc-{}.db", std::process::id()));
        let p = path.to_str().unwrap();
        let _ = std::fs::remove_file(&path);
        let db = open(p, "k1").unwrap();
        with(&db, |c| {
            conversation::append(c, "chat", "user", "secret-marker").unwrap()
        })
        .unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(13).any(|w| w == b"secret-marker"));
        assert!(open(p, "wrong").is_err());
        assert!(open(p, "").is_err());
        let db = open(p, "k1").unwrap();
        let history = with(&db, |c| conversation::history(c, "chat").unwrap()).unwrap();
        assert_eq!(history[0].1, "secret-marker");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn sql_can_seal_and_mac() {
        let c = Connection::open_in_memory().unwrap();
        sql_functions(&c).unwrap();
        let (sealed, mac, none): (String, String, Option<String>) = c
            .query_row("SELECT seal('5511'), mac('5511'), seal(NULL)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(crate::auth::unseal(&sealed).unwrap(), "5511");
        assert_eq!(mac, crate::auth::mac("5511"));
        assert_eq!(none, None);
    }

    /// Plain vs encrypted timings: `cargo test --release bench_encryption -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark"]
    fn bench_encryption() {
        use std::time::Instant;
        for key in ["", "bench-key"] {
            let path = std::env::temp_dir().join(format!(
                "chatice-bench-{}-{}.db",
                std::process::id(),
                key.len()
            ));
            let p = path.to_str().unwrap();
            let _ = std::fs::remove_file(&path);
            let t = Instant::now();
            let db = open(p, key).unwrap();
            let open_ms = t.elapsed().as_secs_f64() * 1e3;
            let c = db.lock().unwrap();
            let t = Instant::now();
            for i in 0..5000 {
                conversation::append(&c, "chat", "user", &format!("message {i} with some text"))
                    .unwrap();
            }
            let insert_us = t.elapsed().as_secs_f64() * 1e6 / 5000.0;
            let t = Instant::now();
            let tx = c.unchecked_transaction().unwrap();
            for i in 0..50000 {
                conversation::append(&tx, "bulk", "user", &format!("message {i} with some text"))
                    .unwrap();
            }
            tx.commit().unwrap();
            let bulk_us = t.elapsed().as_secs_f64() * 1e6 / 50000.0;
            let t = Instant::now();
            for _ in 0..200 {
                conversation::history(&c, "chat").unwrap();
            }
            let read_ms = t.elapsed().as_secs_f64() * 1e3 / 200.0;
            let t = Instant::now();
            for _ in 0..20 {
                c.query_row(
                    "SELECT count(*), sum(length(content)) FROM conversation",
                    [],
                    |_| Ok(()),
                )
                .unwrap();
            }
            let scan_ms = t.elapsed().as_secs_f64() * 1e3 / 20.0;
            drop(c);
            let size = std::fs::metadata(&path).unwrap().len() / 1024;
            println!(
                "{:9} open {open_ms:7.1} ms | insert+commit {insert_us:6.1} us | bulk insert {bulk_us:5.2} us | history {read_ms:6.3} ms | full scan 55k rows {scan_ms:6.2} ms | {size} KiB",
                if key.is_empty() { "plain" } else { "encrypted" }
            );
            std::fs::remove_file(&path).unwrap();
        }
        let text = "Ana: paguei 50 conto no mercado hoje, coloca em alimentação";
        let t = Instant::now();
        let sealed: Vec<String> = (0..100_000).map(|_| crate::auth::seal(text)).collect();
        let seal_us = t.elapsed().as_secs_f64() * 1e6 / 1e5;
        let t = Instant::now();
        for s in &sealed {
            crate::auth::unseal(s).unwrap();
        }
        let unseal_us = t.elapsed().as_secs_f64() * 1e6 / 1e5;
        let t = Instant::now();
        for _ in 0..100_000 {
            crate::auth::mac("5511987654321");
        }
        let mac_us = t.elapsed().as_secs_f64() * 1e6 / 1e5;
        println!(
            "fields    seal {seal_us:.2} us | unseal {unseal_us:.2} us | mac {mac_us:.2} us | {} -> {} bytes",
            text.len(),
            sealed[0].len()
        );
    }
}
