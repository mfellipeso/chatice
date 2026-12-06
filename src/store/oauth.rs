//! OAuth 2.1 authorization server storage: dynamically registered public clients,
//! single-use authorization codes and bearer tokens. Codes and tokens are stored as SHA-256.

use super::users::{self, User};
use crate::auth::{random_token, sha256_hex};
use rusqlite::{Connection, OptionalExtension};

pub const CODE_TTL_MINUTES: i64 = 10;
pub const ACCESS_TTL_MINUTES: i64 = 60;
pub const REFRESH_TTL_MINUTES: i64 = 60 * 24 * 30;

pub struct Client {
    pub id: String,
    pub name: String,
    pub redirect_uris: Vec<String>,
}

pub struct Grant {
    pub client_id: String,
    pub user_id: i64,
    pub redirect_uri: String,
    pub challenge: String,
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

fn ttl(minutes: i64) -> String {
    format!("{minutes:+} minutes")
}

pub fn register_client(
    c: &Connection,
    name: &str,
    redirect_uris: &[String],
) -> rusqlite::Result<String> {
    let id = random_token();
    let uris = serde_json::to_string(redirect_uris).unwrap_or_default();
    c.execute(
        "INSERT INTO oauth_clients (client_id, name, redirect_uris) VALUES (?1, ?2, ?3)",
        (&id, name, uris),
    )?;
    Ok(id)
}

pub fn client(c: &Connection, id: &str) -> rusqlite::Result<Option<Client>> {
    c.query_row(
        "SELECT client_id, name, redirect_uris FROM oauth_clients WHERE client_id = ?1",
        [id],
        |r| {
            let uris: String = r.get(2)?;
            Ok(Client {
                id: r.get(0)?,
                name: r.get(1)?,
                redirect_uris: serde_json::from_str(&uris).unwrap_or_default(),
            })
        },
    )
    .optional()
}

pub fn create_code(
    c: &Connection,
    client_id: &str,
    user_id: i64,
    redirect_uri: &str,
    challenge: &str,
    ttl_minutes: i64,
) -> rusqlite::Result<String> {
    let code = random_token();
    c.execute(
        "INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, challenge, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, datetime('now', ?6))",
        (sha256_hex(&code), client_id, user_id, redirect_uri, challenge, ttl(ttl_minutes)),
    )?;
    Ok(code)
}

/// Consumes a code: it is deleted whether or not it is still valid.
pub fn take_code(c: &Connection, code: &str) -> rusqlite::Result<Option<Grant>> {
    let hash = sha256_hex(code);
    let row = c
        .query_row(
            "SELECT client_id, user_id, redirect_uri, challenge, expires_at > datetime('now')
             FROM oauth_codes WHERE code_hash = ?1",
            [&hash],
            |r| {
                let live: bool = r.get(4)?;
                Ok(live.then_some(Grant {
                    client_id: r.get(0)?,
                    user_id: r.get(1)?,
                    redirect_uri: r.get(2)?,
                    challenge: r.get(3)?,
                }))
            },
        )
        .optional()?;
    c.execute(
        "DELETE FROM oauth_codes WHERE code_hash = ?1 OR expires_at <= datetime('now')",
        [&hash],
    )?;
    Ok(row.flatten())
}

pub fn issue_tokens(c: &Connection, client_id: &str, user_id: i64) -> rusqlite::Result<Tokens> {
    let t = Tokens {
        access: random_token(),
        refresh: random_token(),
    };
    for (token, kind, minutes) in [
        (&t.access, "access", ACCESS_TTL_MINUTES),
        (&t.refresh, "refresh", REFRESH_TTL_MINUTES),
    ] {
        c.execute(
            "INSERT INTO oauth_tokens (token_hash, kind, client_id, user_id, expires_at)
             VALUES (?1, ?2, ?3, ?4, datetime('now', ?5))",
            (sha256_hex(token), kind, client_id, user_id, ttl(minutes)),
        )?;
    }
    Ok(t)
}

/// The user an access token acts for.
pub fn access_user(c: &Connection, token: &str) -> rusqlite::Result<Option<User>> {
    users::one(
        c,
        "JOIN oauth_tokens t ON t.user_id = users.id
         WHERE t.token_hash = ?1 AND t.kind = 'access' AND t.expires_at > datetime('now')",
        [sha256_hex(token)],
    )
}

/// Exchanges a refresh token for new tokens; the old refresh token is revoked.
pub fn refresh(
    c: &Connection,
    refresh_token: &str,
    client_id: &str,
) -> rusqlite::Result<Option<Tokens>> {
    let live: Option<(String, i64)> = c
        .query_row(
            "SELECT client_id, user_id FROM oauth_tokens
             WHERE token_hash = ?1 AND kind = 'refresh' AND expires_at > datetime('now')",
            [sha256_hex(refresh_token)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match live {
        Some((client, user)) if client == client_id => {
            c.execute(
                "DELETE FROM oauth_tokens WHERE token_hash = ?1",
                [sha256_hex(refresh_token)],
            )?;
            c.execute(
                "DELETE FROM oauth_tokens WHERE expires_at <= datetime('now')",
                [],
            )?;
            issue_tokens(c, client_id, user).map(Some)
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::users::{self, NewUser};

    fn setup() -> (Connection, i64) {
        let c = crate::store::migrations::test_conn();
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
        (c, u.id)
    }

    #[test]
    fn clients_are_registered_with_their_redirect_uris() {
        let (c, _) = setup();
        let id = register_client(&c, "GPT", &["https://a.example/cb".into()]).unwrap();
        let client = client(&c, &id).unwrap().unwrap();
        assert_eq!(client.name, "GPT");
        assert_eq!(client.redirect_uris, vec!["https://a.example/cb"]);
        assert!(super::client(&c, "nope").unwrap().is_none());
    }

    #[test]
    fn codes_are_single_use_and_expire() {
        let (c, user) = setup();
        let id = register_client(&c, "GPT", &["https://a.example/cb".into()]).unwrap();
        let code = create_code(&c, &id, user, "https://a.example/cb", "challenge", 10).unwrap();
        let grant = take_code(&c, &code).unwrap().unwrap();
        assert_eq!(
            (
                grant.client_id.as_str(),
                grant.user_id,
                grant.redirect_uri.as_str(),
                grant.challenge.as_str()
            ),
            (id.as_str(), user, "https://a.example/cb", "challenge")
        );
        assert!(take_code(&c, &code).unwrap().is_none(), "replay");
        let old = create_code(&c, &id, user, "https://a.example/cb", "c", -1).unwrap();
        assert!(take_code(&c, &old).unwrap().is_none(), "expired");
    }

    #[test]
    fn access_tokens_resolve_to_the_user_and_refresh_rotates() {
        let (c, user) = setup();
        let id = register_client(&c, "GPT", &["https://a.example/cb".into()]).unwrap();
        let t = issue_tokens(&c, &id, user).unwrap();
        assert_eq!(
            access_user(&c, &t.access).unwrap().map(|u| u.id),
            Some(user)
        );
        assert_eq!(
            access_user(&c, &t.refresh).unwrap(),
            None,
            "refresh is not an access token"
        );
        assert!(refresh(&c, &t.refresh, "other-client").unwrap().is_none());
        let t2 = refresh(&c, &t.refresh, &id).unwrap().unwrap();
        assert_eq!(
            access_user(&c, &t2.access).unwrap().map(|u| u.id),
            Some(user)
        );
        assert!(
            refresh(&c, &t.refresh, &id).unwrap().is_none(),
            "old refresh token is revoked"
        );
        let stored: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM oauth_tokens WHERE token_hash = ?1",
                [&t2.access],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 0, "tokens are not stored in clear");
    }
}
