//! The agent's long-term memory and notes, per scope: `user:<id>` is private to one person,
//! `group:<chat>` is shared by everyone in a group chat. The memory is a short index, always in
//! the prompt, that links the scope's notes as [[slug]]. Scopes are stored as keyed hashes
//! (`auth::mac`, they carry chat ids) and texts sealed (`auth::seal`).

use crate::auth::{mac, seal};
use rusqlite::{Connection, OptionalExtension};

/// Keeps the memory small enough to always fit in the prompt.
pub const MEMORY_MAX: usize = 2000;
pub const NOTE_MAX: usize = 8000;

/// A person's private scope.
pub fn user(id: i64) -> String {
    format!("user:{id}")
}

/// A group chat's shared scope.
pub fn group(chat: &str) -> String {
    format!("group:{chat}")
}

fn check_slug(slug: &str) -> Result<(), String> {
    let valid = !slug.is_empty()
        && slug.len() <= 64
        && !slug.starts_with('-')
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "invalid note slug {slug:?}: use lowercase letters, digits and dashes"
        ))
    }
}

/// The scope's memory; empty when none was written.
pub fn memory(c: &Connection, scope: &str) -> rusqlite::Result<String> {
    c.query_row(
        "SELECT content FROM memories WHERE scope = ?1",
        [mac(scope)],
        |r| super::unsealed(r, 0),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

/// Replaces the scope's memory. Every [[slug]] it links must be a note of the same scope.
pub fn set_memory(c: &Connection, scope: &str, content: &str) -> Result<(), String> {
    if content.chars().count() > MEMORY_MAX {
        return Err(format!(
            "memory too long (max {MEMORY_MAX} chars): condense it, keep only what still matters"
        ));
    }
    let missing: Vec<&str> = content
        .split("[[")
        .skip(1)
        .filter_map(|s| s.split_once("]]").map(|(slug, _)| slug))
        .filter(|slug| read(c, scope, slug).is_err())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "memory links to missing notes {missing:?}: create them with note_write first"
        ));
    }
    c.execute(
        "INSERT INTO memories (scope, content) VALUES (?1, ?2)
         ON CONFLICT (scope) DO UPDATE SET content = excluded.content",
        (mac(scope), seal(content)),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn read(c: &Connection, scope: &str, slug: &str) -> Result<String, String> {
    check_slug(slug)?;
    c.query_row(
        "SELECT content FROM notes WHERE scope = ?1 AND slug = ?2",
        (mac(scope), slug),
        |r| super::unsealed(r, 0),
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("no note named {slug:?}; use note_list to see the notes"))
}

/// Replaces a note; empty content deletes it.
pub fn write(c: &Connection, scope: &str, slug: &str, content: &str) -> Result<(), String> {
    check_slug(slug)?;
    let done = if content.trim().is_empty() {
        c.execute(
            "DELETE FROM notes WHERE scope = ?1 AND slug = ?2",
            (mac(scope), slug),
        )
    } else if content.chars().count() > NOTE_MAX {
        return Err(format!(
            "note too long (max {NOTE_MAX} chars): split it into smaller topics"
        ));
    } else {
        c.execute(
            "INSERT INTO notes (scope, slug, content) VALUES (?1, ?2, ?3)
             ON CONFLICT (scope, slug) DO UPDATE SET content = excluded.content",
            (mac(scope), slug, seal(content)),
        )
    };
    done.map(drop).map_err(|e| e.to_string())
}

/// Deletes the scope's memory and notes.
pub fn forget(c: &Connection, scope: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM memories WHERE scope = ?1", [mac(scope)])?;
    c.execute("DELETE FROM notes WHERE scope = ?1", [mac(scope)])?;
    Ok(())
}

/// The scope's notes as (slug, first line), sorted by slug.
pub fn list(c: &Connection, scope: &str) -> Result<Vec<(String, String)>, String> {
    let mut stmt = c
        .prepare("SELECT slug, content FROM notes WHERE scope = ?1 ORDER BY slug")
        .map_err(|e| e.to_string())?;
    stmt.query_map([mac(scope)], |r| {
        let content = super::unsealed(r, 1)?;
        Ok((r.get(0)?, content.lines().next().unwrap_or("").to_string()))
    })
    .and_then(Iterator::collect)
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::migrations::test_conn;

    #[test]
    fn notes_are_written_read_listed_and_deleted_per_scope() {
        let c = test_conn();
        assert!(list(&c, "user:1").unwrap().is_empty());
        write(
            &c,
            "user:1",
            "market",
            "# Market names\nAssai is the big market",
        )
        .unwrap();
        write(&c, "user:1", "bills", "# Recurring bills\nInternet: Bob").unwrap();
        write(&c, "group:g", "bills", "# Shared bills").unwrap();
        assert_eq!(
            read(&c, "user:1", "market").unwrap(),
            "# Market names\nAssai is the big market"
        );
        assert_eq!(
            list(&c, "user:1").unwrap(),
            vec![
                ("bills".to_string(), "# Recurring bills".to_string()),
                ("market".to_string(), "# Market names".to_string())
            ]
        );
        assert_eq!(read(&c, "group:g", "bills").unwrap(), "# Shared bills");
        assert!(
            read(&c, "user:2", "bills")
                .unwrap_err()
                .contains("note_list")
        );
        write(&c, "user:1", "market", "").unwrap();
        assert_eq!(list(&c, "user:1").unwrap().len(), 1);
    }

    #[test]
    fn memory_is_per_scope_and_only_links_its_own_notes() {
        let c = test_conn();
        assert_eq!(memory(&c, "user:1").unwrap(), "");
        write(&c, "group:g", "bills", "# Bills").unwrap();
        let err = set_memory(&c, "user:1", "- see [[bills]] and [[../x]]").unwrap_err();
        assert!(err.contains("bills") && err.contains("note_write"), "{err}");
        set_memory(&c, "group:g", "- [[bills]]").unwrap();
        set_memory(&c, "user:1", "first").unwrap();
        set_memory(&c, "user:1", "second").unwrap();
        assert_eq!(memory(&c, "user:1").unwrap(), "second");
        assert_eq!(memory(&c, "group:g").unwrap(), "- [[bills]]");
        let long = "x".repeat(MEMORY_MAX + 1);
        assert!(
            set_memory(&c, "user:1", &long)
                .unwrap_err()
                .contains("too long")
        );
        assert_eq!(memory(&c, "user:1").unwrap(), "second");
    }

    #[test]
    fn bad_slugs_and_oversized_notes_are_rejected() {
        let c = test_conn();
        for bad in ["../x", "a/b", "", "Big", "-x", "a b", &"x".repeat(65)] {
            assert!(write(&c, "user:1", bad, "x").is_err(), "{bad}");
            assert!(read(&c, "user:1", bad).is_err(), "{bad}");
        }
        let big = "x".repeat(NOTE_MAX + 1);
        assert!(
            write(&c, "user:1", "big", &big)
                .unwrap_err()
                .contains("split")
        );
    }

    #[test]
    fn scopes_and_texts_are_stored_sealed() {
        let c = test_conn();
        write(
            &c,
            "group:5511987654321-1600@g.us",
            "health",
            "# Ana's doctor",
        )
        .unwrap();
        set_memory(&c, "group:5511987654321-1600@g.us", "- [[health]] doctor").unwrap();
        let raw: String = c
            .query_row(
                "SELECT n.scope || n.content || m.scope || m.content FROM notes n, memories m",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!raw.contains("98765") && !raw.contains("doctor"), "{raw}");
    }
}
