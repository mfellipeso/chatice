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

/// Deletes the user and everything private to them: phones and the Telegram account they
/// shared, sessions and OAuth grants (cascade), private memory and notes, and the history of
/// their private chats. Household records (expenses, lists, ...) stay. False when not found.
pub fn delete(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    let chats = super::contacts::private_chats(c, id)?;
    super::conversation::forget(c, &chats)?;
    super::notes::forget(c, &super::notes::user(id))?;
    c.execute(
        "DELETE FROM telegram_shares WHERE phone_key IN
         (SELECT phone_key FROM contacts WHERE user_id = ?1 AND channel = 'telegram')
         OR chat_id IN (SELECT chat_id FROM contacts WHERE user_id = ?1)",
        [id],
    )?;
    Ok(c.execute("DELETE FROM users WHERE id = ?1", [id])? == 1)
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
    fn deleting_a_user_forgets_everything_private_to_them() {
        use crate::store::{contacts, conversation, notes};
        let c = conn();
        let a = create(&c, ana()).unwrap();
        let b = create(
            &c,
            NewUser {
                username: "bob",
                display_name: "Bob",
                ..ana()
            },
        )
        .unwrap();
        contacts::set(&c, a.id, contacts::WHATSAPP, "5511987654321").unwrap();
        contacts::set(&c, a.id, contacts::TELEGRAM, "5511987654321").unwrap();
        contacts::share_telegram(&c, "5511987654321", "777001").unwrap();
        contacts::telegram_chat(&c, a.id).unwrap();
        notes::write(&c, &notes::user(a.id), "doctor", "# Doctor").unwrap();
        notes::set_memory(&c, &notes::user(a.id), "- [[doctor]]").unwrap();
        notes::set_memory(&c, &notes::user(b.id), "- Bob").unwrap();
        let private = [
            "5511987654321@s.whatsapp.net",
            "551187654321@s.whatsapp.net",
            "777001",
        ];
        for chat in private.iter().chain(&["group@g.us"]) {
            conversation::append(&c, chat, "user", "Ana: hi").unwrap();
        }

        assert!(delete(&c, a.id).unwrap());
        assert_eq!(get(&c, a.id).unwrap(), None);
        assert_eq!(
            contacts::of(&c, a.id).unwrap(),
            contacts::Contacts::default()
        );
        let shares: i64 = c
            .query_row("SELECT count(*) FROM telegram_shares", [], |r| r.get(0))
            .unwrap();
        assert_eq!(shares, 0);
        assert_eq!(notes::memory(&c, &notes::user(a.id)).unwrap(), "");
        assert!(notes::list(&c, &notes::user(a.id)).unwrap().is_empty());
        assert_eq!(notes::memory(&c, &notes::user(b.id)).unwrap(), "- Bob");
        for chat in private {
            assert!(
                conversation::history(&c, chat).unwrap().is_empty(),
                "{chat}"
            );
        }
        assert_eq!(conversation::history(&c, "group@g.us").unwrap().len(), 1);
        assert!(!delete(&c, a.id).unwrap(), "already gone");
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
