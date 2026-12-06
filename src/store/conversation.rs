//! Per-chat conversation memory for the agent: recent turns plus a rolling summary.

use rusqlite::{Connection, OptionalExtension};

pub fn append(c: &Connection, chat: &str, role: &str, content: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO conversation (chat, role, content) VALUES (?1, ?2, ?3)",
        (chat, role, content),
    )?;
    Ok(())
}

pub fn history(c: &Connection, chat: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt =
        c.prepare("SELECT role, content FROM conversation WHERE chat = ?1 ORDER BY id")?;
    stmt.query_map([chat], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

pub fn summary(c: &Connection, chat: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT summary FROM conversation_summary WHERE chat = ?1",
        [chat],
        |r| r.get(0),
    )
    .optional()
}

/// Replaces everything but the newest `keep` turns with `summary`.
pub fn compact(c: &Connection, chat: &str, keep: usize, summary: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM conversation WHERE chat = ?1 AND id NOT IN
         (SELECT id FROM conversation WHERE chat = ?1 ORDER BY id DESC LIMIT ?2)",
        (chat, keep as i64),
    )?;
    c.execute(
        "INSERT INTO conversation_summary (chat, summary) VALUES (?1, ?2)
         ON CONFLICT (chat) DO UPDATE SET summary = excluded.summary",
        (chat, summary),
    )?;
    Ok(())
}

/// Local date and time, e.g. "2026-12-06 11:34 (Sunday)".
pub fn now(c: &Connection) -> rusqlite::Result<String> {
    c.query_row(
        "SELECT strftime('%Y-%m-%d %H:%M', 'now', 'localtime') || ' (' ||
         CASE strftime('%w', 'now', 'localtime')
           WHEN '0' THEN 'Sunday' WHEN '1' THEN 'Monday' WHEN '2' THEN 'Tuesday'
           WHEN '3' THEN 'Wednesday' WHEN '4' THEN 'Thursday' WHEN '5' THEN 'Friday'
           ELSE 'Saturday' END || ')'",
        [],
        |r| r.get(0),
    )
}

pub fn today(c: &Connection) -> rusqlite::Result<String> {
    c.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        crate::store::migrations::test_conn()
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

    #[test]
    fn now_has_date_time_and_weekday() {
        let c = conn();
        let n = now(&c).unwrap();
        assert!(n.starts_with(&today(&c).unwrap()), "{n}");
        assert!(n.ends_with("day)"), "{n}");
    }

    #[test]
    fn today_is_iso_date() {
        let d = today(&conn()).unwrap();
        assert_eq!(d.len(), 10);
        assert_eq!(&d[4..5], "-");
    }
}
