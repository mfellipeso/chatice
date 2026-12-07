//! Each user's phone per chat channel (WhatsApp, Telegram), confirmed with a 6-digit code sent
//! through that channel. Only verified contacts identify a sender.
//!
//! Phones and Telegram ids are stored sealed (`auth::seal`) where they must be read back and as
//! keyed hashes (`auth::mac`) where they are looked up; codes only as keyed hashes.

use super::users::{self, User};
use crate::auth::{mac, seal};
use rusqlite::{Connection, OptionalExtension};

pub const WHATSAPP: &str = "whatsapp";
pub const TELEGRAM: &str = "telegram";
pub const CHANNELS: [&str; 2] = [WHATSAPP, TELEGRAM];

/// Digits only, with Brazil's country code added when the number is just DDD + phone (10 or
/// 11 digits), as Brazilians usually type it; Telegram and WhatsApp always include it. Brazilian
/// mobiles (8 digits starting 6-9) get their 9th digit.
fn normalize_phone(raw: &str) -> String {
    let mut digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if !raw.trim_start().starts_with('+') && matches!(digits.len(), 10 | 11) {
        digits.insert_str(0, "55");
    }
    if digits.len() == 12
        && digits.starts_with("55")
        && matches!(&digits[4..5], "6" | "7" | "8" | "9")
    {
        digits.insert(4, '9');
    }
    digits
}

/// Matching key: Brazilian mobiles are stored without the 9th digit, because WhatsApp
/// JIDs of older numbers omit it (55 + DDD + 8 digits).
fn phone_key(digits: &str) -> String {
    let is_br_mobile = digits.len() == 13 && digits.starts_with("55") && &digits[4..5] == "9";
    if is_br_mobile {
        format!("{}{}", &digits[..4], &digits[5..])
    } else {
        digits.to_string()
    }
}

/// Wrong codes allowed before the code is void and a new one must be sent.
const MAX_ATTEMPTS: i64 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Contact {
    pub phone: String,
    pub verified: bool,
    /// A code went out and can still be typed.
    pub pending: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Contacts {
    pub whatsapp: Option<Contact>,
    pub telegram: Option<Contact>,
}

impl Contacts {
    pub fn verified(&self, channel: &str) -> bool {
        self.get(channel).is_some_and(|k| k.verified)
    }

    pub fn get(&self, channel: &str) -> Option<&Contact> {
        match channel {
            WHATSAPP => self.whatsapp.as_ref(),
            _ => self.telegram.as_ref(),
        }
    }
}

pub fn of(c: &Connection, user_id: i64) -> rusqlite::Result<Contacts> {
    let mut stmt = c.prepare("SELECT channel, phone, verified, code_hash IS NOT NULL AND code_expires_at > datetime('now')
         FROM contacts WHERE user_id = ?1")?;
    let mut all = Contacts::default();
    for row in stmt.query_map([user_id], |r| {
        let contact = Contact {
            phone: super::unsealed(r, 1)?,
            verified: r.get(2)?,
            pending: r.get(3)?,
        };
        Ok((r.get::<_, String>(0)?, contact))
    })? {
        let (channel, contact) = row?;
        match channel.as_str() {
            WHATSAPP => all.whatsapp = Some(contact),
            TELEGRAM => all.telegram = Some(contact),
            _ => {}
        }
    }
    Ok(all)
}

/// Sets the phone for `channel` (blank removes it). A new phone starts unverified.
/// Returns whether the phone changed.
pub fn set(c: &Connection, user_id: i64, channel: &str, raw: &str) -> Result<bool, String> {
    if !CHANNELS.contains(&channel) {
        return Err(format!("unknown channel: {channel}"));
    }
    let raw = raw.trim();
    let phone = normalize_phone(raw);
    if !raw.is_empty() && phone.is_empty() {
        return Err(format!("invalid phone: {raw}"));
    }
    let current: Option<String> = c
        .query_row(
            "SELECT phone_key FROM contacts WHERE user_id = ?1 AND channel = ?2",
            (user_id, channel),
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let key = (!phone.is_empty()).then(|| mac(&phone_key(&phone)));
    if current == key {
        return Ok(false);
    }
    let done = match key {
        None => c.execute(
            "DELETE FROM contacts WHERE user_id = ?1 AND channel = ?2",
            (user_id, channel),
        ),
        Some(key) => c.execute(
            "INSERT INTO contacts (user_id, channel, phone, phone_key) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id, channel) DO UPDATE SET phone = excluded.phone,
             phone_key = excluded.phone_key, chat_id = NULL, verified = 0, code_hash = NULL,
             code_expires_at = NULL, code_attempts = 0",
            (user_id, channel, seal(&phone), key),
        ),
    };
    done.map_err(|e| e.to_string())?;
    Ok(true)
}

/// A fresh 6-digit code for the user's unconfirmed contact on `channel`, valid for 15 minutes.
/// None when confirmed already or a code went out less than a minute ago.
pub fn issue_code(c: &Connection, user_id: i64, channel: &str) -> rusqlite::Result<Option<String>> {
    let code = crate::auth::random_code();
    let issued = c.execute(
        "UPDATE contacts SET code_hash = ?1, code_expires_at = datetime('now', '+15 minutes'),
         code_attempts = 0 WHERE user_id = ?2 AND channel = ?3 AND verified = 0
         AND (code_expires_at IS NULL OR code_expires_at < datetime('now', '+14 minutes'))",
        (mac(&code), user_id, channel),
    )?;
    Ok((issued == 1).then_some(code))
}

/// Verifies the contact when `code` matches the pending one. False when it does not, or when
/// someone else confirmed the phone first. A Telegram account moves to the confirmed contact.
pub fn confirm(c: &Connection, user_id: i64, channel: &str, code: &str) -> rusqlite::Result<bool> {
    let pending = "user_id = ?1 AND channel = ?2 AND code_hash IS NOT NULL
        AND code_expires_at > datetime('now') AND code_attempts < ?3";
    let hash = mac(code.trim());
    let matches: bool = c.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM contacts WHERE {pending} AND code_hash = ?4)"),
        (user_id, channel, MAX_ATTEMPTS, &hash),
        |r| r.get(0),
    )?;
    if !matches {
        c.execute(
            &format!("UPDATE contacts SET code_attempts = code_attempts + 1 WHERE {pending}"),
            (user_id, channel, MAX_ATTEMPTS),
        )?;
        return Ok(false);
    }
    c.execute(
        "UPDATE contacts SET verified = 0 WHERE channel = ?2 AND user_id != ?1
         AND chat_id = (SELECT chat_id FROM contacts WHERE user_id = ?1 AND channel = ?2)",
        (user_id, channel),
    )?;
    let verified = c.execute(
        "UPDATE contacts SET verified = 1, code_hash = NULL WHERE user_id = ?1 AND channel = ?2",
        (user_id, channel),
    );
    match verified {
        Ok(_) => {}
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            return Ok(false);
        }
        Err(e) => return Err(e),
    }
    // Other claims of this phone can never be confirmed now.
    c.execute(
        "DELETE FROM contacts WHERE channel = ?2 AND user_id != ?1 AND verified = 0
         AND phone_key = (SELECT phone_key FROM contacts WHERE user_id = ?1 AND channel = ?2)",
        (user_id, channel),
    )?;
    Ok(true)
}

/// The user behind a verified contact: `address` is a phone on WhatsApp, a user id on Telegram.
pub fn user(c: &Connection, channel: &str, address: &str) -> rusqlite::Result<Option<User>> {
    let (column, key) = match channel {
        WHATSAPP => ("phone_key", mac(&phone_key(&normalize_phone(address)))),
        _ => ("chat_id", mac(address)),
    };
    users::one(
        c,
        &format!(
            "JOIN contacts k ON k.user_id = users.id
             WHERE k.channel = ?1 AND k.verified = 1 AND k.{column} = ?2"
        ),
        (channel, key),
    )
}

/// Keyed hashes of the user's private chats with the bots: their Telegram account and their
/// WhatsApp phone's JIDs (with and without the 9th digit).
pub fn private_chats(c: &Connection, user_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt = c.prepare("SELECT channel, phone, chat_id FROM contacts WHERE user_id = ?1")?;
    let rows = stmt.query_map([user_id], |r| {
        let chat_id: Option<String> = r.get(2)?;
        Ok((r.get::<_, String>(0)?, super::unsealed(r, 1)?, chat_id))
    })?;
    let mut chats = vec![];
    for row in rows {
        let (channel, phone, chat_id) = row?;
        if channel == WHATSAPP {
            for jid in [phone.clone(), phone_key(&phone)] {
                chats.push(mac(&format!("{jid}@s.whatsapp.net")));
            }
        } else {
            chats.extend(chat_id);
        }
    }
    Ok(chats)
}

/// Remembers that a Telegram account shared `phone` with the bot (one phone per account).
/// The user already linked to that account, if any.
pub fn share_telegram(
    c: &Connection,
    phone: &str,
    chat_id: &str,
) -> rusqlite::Result<Option<User>> {
    let (key, id) = (mac(&phone_key(&normalize_phone(phone))), mac(chat_id));
    c.execute(
        "DELETE FROM telegram_shares WHERE phone_key = ?1 OR chat_id = ?2",
        (&key, &id),
    )?;
    c.execute(
        "INSERT INTO telegram_shares (phone_key, chat_id, chat) VALUES (?1, ?2, ?3)",
        (&key, &id, seal(chat_id)),
    )?;
    user(c, TELEGRAM, chat_id)
}

/// The Telegram account that shared the user's Telegram phone, now tied to their contact so the
/// code can be sent there. None until that phone was shared with the bot.
pub fn telegram_chat(c: &Connection, user_id: i64) -> rusqlite::Result<Option<String>> {
    let share: Option<(String, String)> = c
        .query_row(
            "SELECT s.chat_id, s.chat FROM contacts k
             JOIN telegram_shares s ON s.phone_key = k.phone_key
             WHERE k.user_id = ?1 AND k.channel = 'telegram'",
            [user_id],
            |r| Ok((r.get(0)?, super::unsealed(r, 1)?)),
        )
        .optional()?;
    let (id, chat) = share.unzip();
    c.execute(
        "UPDATE contacts SET chat_id = ?2 WHERE user_id = ?1 AND channel = 'telegram'",
        (user_id, &id),
    )?;
    Ok(chat)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::migrations::test_conn;
    use crate::store::users::NewUser;

    fn setup() -> (Connection, User) {
        let c = test_conn();
        let ana = users::create(
            &c,
            NewUser {
                username: "ana",
                display_name: "Ana",
                locale: "pt-BR",
            },
        )
        .unwrap();
        (c, ana)
    }

    #[test]
    fn phones_telegram_ids_and_codes_are_stored_sealed() {
        let (c, ana) = setup();
        set(&c, ana.id, TELEGRAM, "5511987654321").unwrap();
        share_telegram(&c, "+55 11 98765-4321", "777001").unwrap();
        assert_eq!(
            telegram_chat(&c, ana.id).unwrap().as_deref(),
            Some("777001")
        );
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap().unwrap();
        let raw = |sql: &str| -> String { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        for stored in [
            raw("SELECT phone || phone_key || chat_id || code_hash FROM contacts"),
            raw("SELECT phone_key || chat_id || chat FROM telegram_shares"),
        ] {
            for secret in ["87654321", "777001", code.as_str()] {
                assert!(!stored.contains(secret), "{secret} in {stored}");
            }
        }
        assert_eq!(
            of(&c, ana.id).unwrap().telegram.unwrap().phone,
            "5511987654321"
        );
        assert!(confirm(&c, ana.id, TELEGRAM, &code).unwrap());
        assert_eq!(user(&c, TELEGRAM, "777001").unwrap().unwrap().id, ana.id);
    }

    #[test]
    fn phone_normalization() {
        assert_eq!(normalize_phone("+55 (11) 98765-4321"), "5511987654321");
        // Brazilian numbers typed without the country code (DDD + number) get it.
        assert_eq!(normalize_phone("(88) 98765-4321"), "5588987654321");
        assert_eq!(normalize_phone("88 3456-7890"), "558834567890");
        assert_eq!(normalize_phone("+1 555 123 4567"), "15551234567");
        // Brazilian mobiles typed without the 9th digit get it.
        assert_eq!(normalize_phone("+55 88 8765-4321"), "5588987654321");
        assert_eq!(normalize_phone("(88) 8765-4321"), "5588987654321");
        assert_eq!(phone_key("5511987654321"), "551187654321");
        assert_eq!(phone_key("551187654321"), "551187654321");
        // Landlines and foreign numbers are left alone.
        assert_eq!(phone_key("551133334444"), "551133334444");
        assert_eq!(phone_key("15551234567"), "15551234567");
    }

    #[test]
    fn each_channel_keeps_its_own_phone() {
        let (c, ana) = setup();
        assert!(set(&c, ana.id, WHATSAPP, "+55 11 98765-4321").unwrap());
        assert!(set(&c, ana.id, TELEGRAM, "5511911112222").unwrap());
        assert!(
            !set(&c, ana.id, TELEGRAM, "55 11 91111-2222").unwrap(),
            "same phone"
        );
        let pending = |phone: &str| {
            Some(Contact {
                phone: phone.into(),
                verified: false,
                pending: false,
            })
        };
        assert_eq!(
            of(&c, ana.id).unwrap(),
            Contacts {
                whatsapp: pending("5511987654321"),
                telegram: pending("5511911112222")
            }
        );
        assert!(set(&c, ana.id, TELEGRAM, " ").unwrap());
        assert_eq!(of(&c, ana.id).unwrap().telegram, None);
        assert!(set(&c, ana.id, WHATSAPP, "abc").is_err());
        assert!(set(&c, ana.id, "sms", "5511987654321").is_err());
    }

    #[test]
    fn anyone_may_claim_a_phone_but_only_its_owner_confirms_it() {
        let (c, ana) = setup();
        let bob = users::create(
            &c,
            NewUser {
                username: "bob",
                display_name: "Bob",
                locale: "en",
            },
        )
        .unwrap();
        // Bob claims Ana's phone first; Ana is not locked out.
        set(&c, bob.id, WHATSAPP, "551187654321").unwrap();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        let bobs = issue_code(&c, bob.id, WHATSAPP).unwrap().unwrap();
        let anas = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        assert!(confirm(&c, ana.id, WHATSAPP, &anas).unwrap());
        assert_eq!(
            of(&c, bob.id).unwrap().whatsapp,
            None,
            "the confirmed owner drops other claims"
        );
        assert!(!confirm(&c, bob.id, WHATSAPP, &bobs).unwrap());
        // A claim after confirmation can never be confirmed.
        set(&c, bob.id, WHATSAPP, "5511987654321").unwrap();
        let late = issue_code(&c, bob.id, WHATSAPP).unwrap().unwrap();
        assert!(!confirm(&c, bob.id, WHATSAPP, &late).unwrap());
        assert_eq!(user(&c, WHATSAPP, "5511987654321").unwrap(), Some(ana));
    }

    #[test]
    fn codes_wait_a_minute_and_stop_once_confirmed() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        assert_eq!(issue_code(&c, ana.id, WHATSAPP).unwrap(), None, "cooldown");
        c.execute(
            "UPDATE contacts SET code_expires_at = datetime('now', '+13 minutes')",
            [],
        )
        .unwrap();
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap_or(code);
        assert!(confirm(&c, ana.id, WHATSAPP, &code).unwrap());
        c.execute("UPDATE contacts SET code_expires_at = NULL", [])
            .unwrap();
        assert_eq!(
            issue_code(&c, ana.id, WHATSAPP).unwrap(),
            None,
            "already confirmed"
        );
        // The same phone typed differently is not a change.
        assert!(!set(&c, ana.id, WHATSAPP, "551187654321").unwrap());
    }

    #[test]
    fn only_confirmed_contacts_identify_a_sender() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        assert_eq!(user(&c, WHATSAPP, "551187654321").unwrap(), None);
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|d| d.is_ascii_digit()));
        let wrong = if code == "000000" { "111111" } else { "000000" };
        assert!(!confirm(&c, ana.id, WHATSAPP, wrong).unwrap());
        assert!(confirm(&c, ana.id, WHATSAPP, &format!(" {code} ")).unwrap());
        assert!(
            !confirm(&c, ana.id, WHATSAPP, &code).unwrap(),
            "codes work once"
        );
        assert_eq!(
            user(&c, WHATSAPP, "551187654321").unwrap(),
            Some(ana.clone())
        );
        assert_eq!(user(&c, TELEGRAM, "551187654321").unwrap(), None);
        // A new phone must be confirmed again.
        set(&c, ana.id, WHATSAPP, "5511900000000").unwrap();
        assert_eq!(user(&c, WHATSAPP, "5511900000000").unwrap(), None);
    }

    #[test]
    fn codes_die_after_too_many_wrong_tries() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..MAX_ATTEMPTS {
            assert!(!confirm(&c, ana.id, WHATSAPP, wrong).unwrap());
        }
        assert!(!confirm(&c, ana.id, WHATSAPP, &code).unwrap());
        c.execute(
            "UPDATE contacts SET code_expires_at = datetime('now', '+1 minute')",
            [],
        )
        .unwrap();
        let fresh = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        assert!(confirm(&c, ana.id, WHATSAPP, &fresh).unwrap());
    }

    #[test]
    fn expired_codes_are_refused() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap().unwrap();
        c.execute(
            "UPDATE contacts SET code_expires_at = datetime('now', '-1 minute')",
            [],
        )
        .unwrap();
        assert!(!confirm(&c, ana.id, WHATSAPP, &code).unwrap());
    }

    #[test]
    fn telegram_phones_shared_with_the_bot_before_or_after_saving_get_a_code() {
        let (c, ana) = setup();
        // Shared before the phone was saved: remembered, nobody linked yet.
        assert_eq!(share_telegram(&c, "+551187654321", "42").unwrap(), None);
        assert_eq!(
            telegram_chat(&c, ana.id).unwrap(),
            None,
            "no Telegram phone saved yet"
        );
        set(&c, ana.id, TELEGRAM, "5511987654321").unwrap();
        assert_eq!(telegram_chat(&c, ana.id).unwrap().as_deref(), Some("42"));
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap().unwrap();
        assert!(confirm(&c, ana.id, TELEGRAM, &code).unwrap());
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), Some(ana.clone()));
        assert_eq!(
            share_telegram(&c, "5511987654321", "42").unwrap(),
            Some(ana)
        );
    }

    #[test]
    fn a_telegram_account_belongs_to_one_user() {
        let (c, ana) = setup();
        let bob = users::create(
            &c,
            NewUser {
                username: "bob",
                display_name: "Bob",
                locale: "en",
            },
        )
        .unwrap();
        set(&c, ana.id, TELEGRAM, "5511987654321").unwrap();
        share_telegram(&c, "5511987654321", "42").unwrap();
        telegram_chat(&c, ana.id).unwrap();
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap().unwrap();
        confirm(&c, ana.id, TELEGRAM, &code).unwrap();
        // Account 42 changes its phone to the one Bob saved, and Bob confirms it.
        set(&c, bob.id, TELEGRAM, "5511911112222").unwrap();
        share_telegram(&c, "5511911112222", "42").unwrap();
        assert_eq!(telegram_chat(&c, bob.id).unwrap().as_deref(), Some("42"));
        let code = issue_code(&c, bob.id, TELEGRAM).unwrap().unwrap();
        assert!(confirm(&c, bob.id, TELEGRAM, &code).unwrap());
        assert_eq!(
            user(&c, TELEGRAM, "42").unwrap(),
            Some(bob),
            "moved off Ana"
        );
    }
}
