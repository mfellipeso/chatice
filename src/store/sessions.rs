//! Server-side sessions (BFF pattern): the browser only holds an opaque token; the
//! database stores its SHA-256, so a leaked database does not leak live sessions.

use super::users::{self, User};
use crate::auth;
use rusqlite::{Connection, OptionalExtension};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Subject {
    Admin,
    User(i64),
}

/// Creates a session and returns the token to put in the cookie; expired sessions are purged.
pub fn create(c: &Connection, subject: Subject, ttl_hours: i64) -> rusqlite::Result<String> {
    let token = auth::random_token();
    let user_id = match subject {
        Subject::Admin => None,
        Subject::User(id) => Some(id),
    };
    c.execute(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?1, ?2, datetime('now', ?3))",
        (auth::sha256_hex(&token), user_id, format!("{ttl_hours:+} hours")),
    )?;
    c.execute(
        "DELETE FROM sessions WHERE expires_at <= datetime('now')",
        [],
    )?;
    Ok(token)
}

/// The live session's subject.
pub fn lookup(c: &Connection, token: &str) -> rusqlite::Result<Option<Subject>> {
    c.query_row(
        "SELECT user_id FROM sessions WHERE token_hash = ?1 AND expires_at > datetime('now')",
        [auth::sha256_hex(token)],
        |r| {
            Ok(r.get::<_, Option<i64>>(0)?
                .map_or(Subject::Admin, Subject::User))
        },
    )
    .optional()
}

/// The user of a live user session.
pub fn user(c: &Connection, token: &str) -> rusqlite::Result<Option<User>> {
    users::one(
        c,
        "JOIN sessions s ON s.user_id = users.id
         WHERE s.token_hash = ?1 AND s.expires_at > datetime('now')",
        [auth::sha256_hex(token)],
    )
}

pub fn delete(c: &Connection, token: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM sessions WHERE token_hash = ?1",
        [auth::sha256_hex(token)],
    )?;
    Ok(())
}

/// Ends every session of the user except the one holding `keep` (after a password change).
pub fn delete_others(c: &Connection, user_id: i64, keep: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND token_hash <> ?2",
        (user_id, auth::sha256_hex(keep)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::users::{self, NewUser};

    fn conn() -> Connection {
        crate::store::migrations::test_conn()
    }

    #[test]
    fn create_lookup_delete() {
        let c = conn();
        let admin = create(&c, Subject::Admin, 1).unwrap();
        assert_eq!(lookup(&c, &admin).unwrap(), Some(Subject::Admin));
        let u = users::create(
            &c,
            NewUser {
                username: "ana",
                display_name: "Ana",
                phone: None,
                locale: "pt-BR",
            },
        )
        .unwrap();
        let user = create(&c, Subject::User(u.id), 1).unwrap();
        assert_eq!(lookup(&c, &user).unwrap(), Some(Subject::User(u.id)));
        delete(&c, &user).unwrap();
        assert_eq!(lookup(&c, &user).unwrap(), None);
        assert_eq!(lookup(&c, "unknown").unwrap(), None);
    }

    #[test]
    fn tokens_are_not_stored_in_clear() {
        let c = conn();
        let token = create(&c, Subject::Admin, 1).unwrap();
        let stored: String = c
            .query_row("SELECT token_hash FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored, token);
        assert_eq!(stored, auth::sha256_hex(&token));
    }

    #[test]
    fn expired_sessions_are_rejected_and_removed() {
        let c = conn();
        let token = create(&c, Subject::Admin, -1).unwrap();
        assert_eq!(lookup(&c, &token).unwrap(), None);
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }
}
