//! Per-chat conversation memory for the agent: recent turns plus a rolling summary. Chat ids
//! are stored as keyed hashes (`auth::mac`) and texts sealed (`auth::seal`).

use crate::auth::{mac, seal};
use rusqlite::{Connection, OptionalExtension};

pub fn append(c: &Connection, chat: &str, role: &str, content: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO conversation (chat, role, content) VALUES (?1, ?2, ?3)",
        (mac(chat), role, seal(content)),
    )?;
    Ok(())
}

pub fn history(c: &Connection, chat: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt =
        c.prepare("SELECT role, content FROM conversation WHERE chat = ?1 ORDER BY id")?;
    stmt.query_map([mac(chat)], |r| Ok((r.get(0)?, super::unsealed(r, 1)?)))?
        .collect()
}

pub fn summary(c: &Connection, chat: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT summary FROM conversation_summary WHERE chat = ?1",
        [mac(chat)],
        |r| super::unsealed(r, 0),
    )
    .optional()
}

/// Replaces everything but the newest `keep` turns with `summary`.
pub fn compact(c: &Connection, chat: &str, keep: usize, summary: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM conversation WHERE chat = ?1 AND id NOT IN
         (SELECT id FROM conversation WHERE chat = ?1 ORDER BY id DESC LIMIT ?2)",
        (mac(chat), keep as i64),
    )?;
    c.execute(
        "INSERT INTO conversation_summary (chat, summary) VALUES (?1, ?2)
         ON CONFLICT (chat) DO UPDATE SET summary = excluded.summary",
        (mac(chat), seal(summary)),
    )?;
    Ok(())
}

/// Deletes the history and summary of chats given as keyed hashes (`auth::mac`).
pub fn forget(c: &Connection, keyed: &[String]) -> rusqlite::Result<()> {
    for chat in keyed {
        c.execute("DELETE FROM conversation WHERE chat = ?1", [chat])?;
        c.execute("DELETE FROM conversation_summary WHERE chat = ?1", [chat])?;
    }
    Ok(())
}

/// Local date and time, e.g. "2026-12-06 11:34 (Sunday)".
pub fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M (%A)")
        .to_string()
}

/// Local date, YYYY-MM-DD.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::store::migrations::test_conn as conn;

    #[test]
    fn chats_and_texts_are_stored_sealed() {
        let c = conn();
        let chat = "5511987654321@s.whatsapp.net";
        append(&c, chat, "user", "Ana: paid 50 at the market").unwrap();
        compact(&c, chat, 5, "Ana pays the market").unwrap();
        let raw: String = c
            .query_row(
                "SELECT c.chat || c.content || s.chat || s.summary
                 FROM conversation c, conversation_summary s",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!raw.contains("98765") && !raw.contains("market"), "{raw}");
        assert_eq!(
            history(&c, chat).unwrap()[0].1,
            "Ana: paid 50 at the market"
        );
        assert_eq!(
            summary(&c, chat).unwrap().as_deref(),
            Some("Ana pays the market")
        );
    }

    #[test]
    fn history_is_ordered_and_isolated_per_chat() {
        let c = conn();
        append(&c, "a", "user", "1").unwrap();
        append(&c, "b", "user", "other").unwrap();
        append(&c, "a", "assistant", "2").unwrap();
        let h = history(&c, "a").unwrap();
        assert_eq!(
            h,
            vec![
                ("user".into(), "1".into()),
                ("assistant".into(), "2".into())
            ]
        );
    }

    #[test]
    fn compact_keeps_newest_turns_and_stores_summary() {
        let c = conn();
        for i in 0..5 {
            append(&c, "a", "user", &i.to_string()).unwrap();
        }
        append(&c, "b", "user", "untouched").unwrap();
        compact(&c, "a", 2, "old stuff").unwrap();
        let h: Vec<String> = history(&c, "a").unwrap().into_iter().map(|x| x.1).collect();
        assert_eq!(h, vec!["3", "4"]);
        assert_eq!(summary(&c, "a").unwrap().as_deref(), Some("old stuff"));
        assert_eq!(summary(&c, "b").unwrap(), None);
        assert_eq!(history(&c, "b").unwrap().len(), 1);
        compact(&c, "a", 2, "newer").unwrap();
        assert_eq!(summary(&c, "a").unwrap().as_deref(), Some("newer"));
    }
}
