//! Household users: identity shared by the web, MCP and the chat channels (see `contacts`).

use rusqlite::{Connection, OptionalExtension};

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: i64,
    pub username: String,
    /// How the bot addresses the user; also the `person` on their expenses.
    pub display_name: String,
    pub locale: String,
    /// One of PRONOUNS; None when the user did not say.
    pub pronouns: Option<String>,
}

/// Pronoun codes, labelled in the locales as `pronouns.<code>` and for the agent in its prompt.
pub const PRONOUNS: [&str; 4] = ["he", "she", "they", "any"];

pub struct NewUser<'a> {
    pub username: &'a str,
    pub display_name: &'a str,
    pub locale: &'a str,
}

/// Digits only.
pub fn normalize_phone(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

/// Matching key: Brazilian mobiles are stored without the 9th digit, because WhatsApp
/// JIDs of older numbers omit it (55 + DDD + 8 digits).
pub fn phone_key(digits: &str) -> String {
    let is_br_mobile = digits.len() == 13 && digits.starts_with("55") && &digits[4..5] == "9";
    if is_br_mobile {
        format!("{}{}", &digits[..4], &digits[5..])
    } else {
        digits.to_string()
    }
}

const COLUMNS: &str = "users.id, username, display_name, locale, pronouns";

fn row(r: &rusqlite::Row) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        username: r.get(1)?,
        display_name: r.get(2)?,
        locale: r.get(3)?,
        pronouns: r.get(4)?,
    })
}

/// The trimmed display name; an error when blank.
fn valid_name(name: &str) -> Result<&str, String> {
    Some(name.trim())
        .filter(|n| !n.is_empty())
        .ok_or("the name is required".into())
}

fn fetch(c: &Connection, id: i64) -> Result<User, String> {
    get(c, id)
        .map_err(|e| e.to_string())?
        .ok_or(format!("user {id} not found"))
}

pub fn create(c: &Connection, u: NewUser) -> Result<User, String> {
    let name = valid_name(u.display_name)?;
    c.execute(
        "INSERT INTO users (username, display_name, locale) VALUES (?1, ?2, ?3)",
        (u.username, name, u.locale),
    )
    .map_err(|e| e.to_string())?;
    fetch(c, c.last_insert_rowid())
}

/// The user matching `cond`: a WHERE clause, optionally after a JOIN.
pub(super) fn one(
    c: &Connection,
    cond: &str,
    p: impl rusqlite::Params,
) -> rusqlite::Result<Option<User>> {
    c.query_row(&format!("SELECT {COLUMNS} FROM users {cond}"), p, row)
        .optional()
}

pub fn get(c: &Connection, id: i64) -> rusqlite::Result<Option<User>> {
    one(c, "WHERE id = ?1", [id])
}

pub fn list(c: &Connection) -> rusqlite::Result<Vec<User>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {COLUMNS} FROM users ORDER BY display_name"
    ))?;
    stmt.query_map([], row)?.collect()
}

/// The user and their password hash, for users that have a password.
pub fn credentials(c: &Connection, username: &str) -> rusqlite::Result<Option<(User, String)>> {
    c.query_row(
        &format!("SELECT {COLUMNS}, password_hash FROM users WHERE username = ?1 AND password_hash IS NOT NULL"),
        [username],
        |r| Ok((row(r)?, r.get(5)?)),
    )
    .optional()
}

pub fn set_password(c: &Connection, id: i64, hash: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE users SET password_hash = ?1 WHERE id = ?2",
        (hash, id),
    )?;
    Ok(())
}

/// Sets one of PRONOUNS; blank clears it.
pub fn set_pronouns(c: &Connection, id: i64, code: &str) -> Result<(), String> {
    let code = Some(code.trim()).filter(|p| !p.is_empty());
    if code.is_some_and(|p| !PRONOUNS.contains(&p)) {
        return Err(format!("unknown pronouns: {}", code.unwrap_or_default()));
    }
    c.execute("UPDATE users SET pronouns = ?1 WHERE id = ?2", (code, id))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update_profile(
    c: &Connection,
    id: i64,
    display_name: &str,
    locale: &str,
) -> Result<User, String> {
    if !crate::i18n::LOCALES.contains(&locale) {
        return Err(format!("unsupported locale: {locale}"));
    }
    let name = valid_name(display_name)?;
    c.execute(
        "UPDATE users SET display_name = ?1, locale = ?2 WHERE id = ?3",
        (name, locale, id),
    )
    .map_err(|e| e.to_string())?;
    fetch(c, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::store::migrations::test_conn as conn;

    fn ana() -> NewUser<'static> {
        NewUser {
            username: "ana",
            display_name: "Ana",
            locale: "pt-BR",
        }
    }

    #[test]
    fn phone_normalization() {
        assert_eq!(normalize_phone("+55 (11) 98765-4321"), "5511987654321");
        assert_eq!(phone_key("5511987654321"), "551187654321");
        assert_eq!(phone_key("551187654321"), "551187654321");
        // Landlines and foreign numbers are left alone.
        assert_eq!(phone_key("551133334444"), "551133334444");
        assert_eq!(phone_key("15551234567"), "15551234567");
    }

    #[test]
    fn usernames_are_unique_and_names_required() {
        let c = conn();
        create(&c, ana()).unwrap();
        assert!(create(&c, ana()).is_err());
        assert!(
            create(
                &c,
                NewUser {
                    username: "bob",
                    display_name: " ",
                    ..ana()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn credentials_list_and_profile_updates() {
        let c = conn();
        let a = create(&c, ana()).unwrap();
        assert_eq!(credentials(&c, "ana").unwrap(), None);
        set_password(&c, a.id, "HASH").unwrap();
        assert_eq!(
            credentials(&c, "ana").unwrap(),
            Some((a.clone(), "HASH".to_string()))
        );
        assert_eq!(credentials(&c, "nobody").unwrap(), None);

        let updated = update_profile(&c, a.id, "Aninha", "en").unwrap();
        assert_eq!(updated.display_name, "Aninha");
        assert_eq!(updated.locale, "en");
        assert_eq!(get(&c, a.id).unwrap(), Some(updated.clone()));
        assert_eq!(list(&c).unwrap(), vec![updated]);
        assert!(update_profile(&c, a.id, "Ana", "fr").is_err());
    }

    #[test]
    fn pronouns_are_a_fixed_choice_and_can_be_cleared() {
        let c = conn();
        let a = create(&c, ana()).unwrap();
        assert_eq!(a.pronouns, None);
        set_pronouns(&c, a.id, "they").unwrap();
        assert_eq!(
            get(&c, a.id).unwrap().unwrap().pronouns.as_deref(),
            Some("they")
        );
        assert!(set_pronouns(&c, a.id, "xyz").is_err());
        set_pronouns(&c, a.id, "").unwrap();
        assert_eq!(get(&c, a.id).unwrap().unwrap().pronouns, None);
    }
}
