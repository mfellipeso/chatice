//! Shopping lists: items land in the newest open list, or start a new one.

use super::crud::insert;
use super::resources::SHOPPING_ITEMS;
use crate::domain::NewShoppingItem;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

pub fn add_item(c: &Connection, a: NewShoppingItem) -> Result<Value, String> {
    let list_id = match a.list_id {
        Some(id) => id,
        None => open_list(c)?,
    };
    insert(
        c,
        &SHOPPING_ITEMS,
        &[
            ("list_id", json!(list_id)),
            ("item", json!(a.item)),
            ("qty", json!(a.qty)),
            ("price", json!(a.price)),
        ],
    )
}

fn open_list(c: &Connection) -> Result<i64, String> {
    let open = c
        .query_row(
            "SELECT id FROM shopping_lists WHERE done = 0 ORDER BY date DESC, id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(id) = open {
        return Ok(id);
    }
    c.execute("INSERT INTO shopping_lists DEFAULT VALUES", [])
        .map_err(|e| e.to_string())?;
    Ok(c.last_insert_rowid())
}
