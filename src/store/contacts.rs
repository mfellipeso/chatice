//! Each user's phone per chat channel (WhatsApp, Telegram), confirmed with a 6-digit code sent
//! through that channel. Only verified contacts identify a sender.

use super::users::{self, User, normalize_phone, phone_key};
use rusqlite::{Connection, OptionalExtension};

pub const WHATSAPP: &str = "whatsapp";
pub const TELEGRAM: &str = "telegram";
pub const CHANNELS: [&str; 2] = [WHATSAPP, TELEGRAM];

/// Wrong codes allowed before the code is void and a new one must be sent.
const MAX_ATTEMPTS: i64 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Contact {
    pub phone: String,
    pub verified: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Contacts {
    pub whatsapp: Option<Contact>,
    pub telegram: Option<Contact>,
}

pub fn of(c: &Connection, user_id: i64) -> rusqlite::Result<Contacts> {
    let mut stmt = c.prepare("SELECT channel, phone, verified FROM contacts WHERE user_id = ?1")?;
    let mut all = Contacts::default();
    for row in stmt.query_map([user_id], |r| {
        let contact = Contact {
            phone: r.get(1)?,
            verified: r.get(2)?,
        };
        Ok((r.get::<_, String>(0)?, contact))
    })? {
        let (channel, contact) = row?;
        match channel.as_str() {
            WHATSAPP => all.whatsapp = Some(contact),
            _ => all.telegram = Some(contact),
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
            "SELECT phone FROM contacts WHERE user_id = ?1 AND channel = ?2",
            (user_id, channel),
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if current.as_deref().unwrap_or("") == phone {
        return Ok(false);
    }
    let done = if phone.is_empty() {
        c.execute(
            "DELETE FROM contacts WHERE user_id = ?1 AND channel = ?2",
            (user_id, channel),
        )
    } else {
        c.execute(
            "INSERT INTO contacts (user_id, channel, phone, phone_key) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id, channel) DO UPDATE SET phone = excluded.phone,
             phone_key = excluded.phone_key, chat_id = NULL, verified = 0, code_hash = NULL",
            (user_id, channel, &phone, phone_key(&phone)),
        )
    };
    done.map_err(|e| e.to_string())?;
    Ok(true)
}

/// A fresh 6-digit code for the user's contact on `channel`, valid for 15 minutes.
pub fn issue_code(c: &Connection, user_id: i64, channel: &str) -> rusqlite::Result<String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).expect("OS random number generator unavailable");
    let code = format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000);
    c.execute(
        "UPDATE contacts SET code_hash = ?1, code_expires_at = datetime('now', '+15 minutes'),
         code_attempts = 0 WHERE user_id = ?2 AND channel = ?3",
        (crate::auth::sha256_hex(&code), user_id, channel),
    )?;
    Ok(code)
}

/// Verifies the contact when `code` matches the pending one.
pub fn confirm(c: &Connection, user_id: i64, channel: &str, code: &str) -> rusqlite::Result<bool> {
    let pending = "user_id = ?1 AND channel = ?2 AND code_hash IS NOT NULL
        AND code_expires_at > datetime('now') AND code_attempts < ?3";
    let hash = crate::auth::sha256_hex(code.trim());
    let ok = c.execute(
        &format!(
            "UPDATE contacts SET verified = 1, code_hash = NULL WHERE {pending} AND code_hash = ?4"
        ),
        (user_id, channel, MAX_ATTEMPTS, &hash),
    )? == 1;
    if !ok {
        c.execute(
            &format!("UPDATE contacts SET code_attempts = code_attempts + 1 WHERE {pending}"),
            (user_id, channel, MAX_ATTEMPTS),
        )?;
    }
    Ok(ok)
}

/// The user behind a verified contact: `address` is a phone on WhatsApp, a user id on Telegram.
pub fn user(c: &Connection, channel: &str, address: &str) -> rusqlite::Result<Option<User>> {
    let key = match channel {
        WHATSAPP => phone_key(&normalize_phone(address)),
        _ => address.to_string(),
    };
    users::one(
        c,
        "JOIN contacts k ON k.user_id = users.id WHERE k.channel = ?1 AND k.verified = 1
         AND ?2 = CASE k.channel WHEN 'telegram' THEN k.chat_id ELSE k.phone_key END",
        (channel, key),
    )
}

/// Ties a Telegram account to the Telegram contact with `phone`. A different account than
/// before must confirm again. The user and whether the contact is verified.
pub fn attach_telegram(
    c: &Connection,
    phone: &str,
    telegram_id: &str,
) -> rusqlite::Result<Option<(User, bool)>> {
    let key = phone_key(&normalize_phone(phone));
    let found: Option<(i64, Option<String>, bool)> = c
        .query_row(
            "SELECT user_id, chat_id, verified FROM contacts WHERE channel = 'telegram' AND phone_key = ?1",
            [&key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((user_id, chat, verified)) = found else {
        return Ok(None);
    };
    let verified = verified && chat.as_deref() == Some(telegram_id);
    if !verified {
        c.execute(
            "UPDATE contacts SET chat_id = ?1, verified = 0 WHERE user_id = ?2 AND channel = 'telegram'",
            (telegram_id, user_id),
        )?;
    }
    Ok(users::get(c, user_id)?.map(|u| (u, verified)))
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
    fn a_phone_belongs_to_one_user_per_channel() {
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
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        assert!(
            set(&c, bob.id, WHATSAPP, "551187654321").is_err(),
            "9th digit is the same phone"
        );
        set(&c, bob.id, TELEGRAM, "5511987654321").unwrap();
    }

    #[test]
    fn only_confirmed_contacts_identify_a_sender() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        assert_eq!(user(&c, WHATSAPP, "551187654321").unwrap(), None);
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap();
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
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..MAX_ATTEMPTS {
            assert!(!confirm(&c, ana.id, WHATSAPP, wrong).unwrap());
        }
        assert!(!confirm(&c, ana.id, WHATSAPP, &code).unwrap());
        let fresh = issue_code(&c, ana.id, WHATSAPP).unwrap();
        assert!(confirm(&c, ana.id, WHATSAPP, &fresh).unwrap());
    }

    #[test]
    fn expired_codes_are_refused() {
        let (c, ana) = setup();
        set(&c, ana.id, WHATSAPP, "5511987654321").unwrap();
        let code = issue_code(&c, ana.id, WHATSAPP).unwrap();
        c.execute(
            "UPDATE contacts SET code_expires_at = datetime('now', '-1 minute')",
            [],
        )
        .unwrap();
        assert!(!confirm(&c, ana.id, WHATSAPP, &code).unwrap());
    }

    #[test]
    fn telegram_accounts_attach_by_phone_then_confirm() {
        let (c, ana) = setup();
        assert_eq!(attach_telegram(&c, "+5511987654321", "42").unwrap(), None);
        set(&c, ana.id, TELEGRAM, "5511987654321").unwrap();
        assert_eq!(
            attach_telegram(&c, "+551187654321", "42").unwrap(),
            Some((ana.clone(), false))
        );
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap();
        confirm(&c, ana.id, TELEGRAM, &code).unwrap();
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), Some(ana.clone()));
        assert_eq!(
            attach_telegram(&c, "5511987654321", "42").unwrap(),
            Some((ana.clone(), true))
        );
        // Another Telegram account with that phone starts over.
        assert_eq!(
            attach_telegram(&c, "5511987654321", "43").unwrap(),
            Some((ana, false))
        );
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), None);
    }
}
