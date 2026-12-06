//! Each user's phone per chat channel (WhatsApp, Telegram), confirmed with a 6-digit code sent
//! through that channel. Only verified contacts identify a sender.

use super::users::{self, User};
use rusqlite::{Connection, OptionalExtension};

pub const WHATSAPP: &str = "whatsapp";
pub const TELEGRAM: &str = "telegram";
pub const CHANNELS: [&str; 2] = [WHATSAPP, TELEGRAM];

/// Digits only.
fn normalize_phone(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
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
    let key = (!phone.is_empty()).then(|| phone_key(&phone));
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
            (user_id, channel, &phone, key),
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
        (crate::auth::sha256_hex(&code), user_id, channel),
    )?;
    Ok((issued == 1).then_some(code))
}

/// Verifies the contact when `code` matches the pending one. False when it does not, or when
/// someone else confirmed the phone first.
pub fn confirm(c: &Connection, user_id: i64, channel: &str, code: &str) -> rusqlite::Result<bool> {
    let pending = "user_id = ?1 AND channel = ?2 AND code_hash IS NOT NULL
        AND code_expires_at > datetime('now') AND code_attempts < ?3";
    let hash = crate::auth::sha256_hex(code.trim());
    let verified = c.execute(
        &format!(
            "UPDATE contacts SET verified = 1, code_hash = NULL WHERE {pending} AND code_hash = ?4"
        ),
        (user_id, channel, MAX_ATTEMPTS, &hash),
    );
    let ok = match verified {
        Ok(n) => n == 1,
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            false
        }
        Err(e) => return Err(e),
    };
    if ok {
        // Other claims of this phone can never be confirmed now.
        c.execute(
            "DELETE FROM contacts WHERE channel = ?2 AND user_id != ?1 AND verified = 0
             AND phone_key = (SELECT phone_key FROM contacts WHERE user_id = ?1 AND channel = ?2)",
            (user_id, channel),
        )?;
    } else {
        c.execute(
            &format!("UPDATE contacts SET code_attempts = code_attempts + 1 WHERE {pending}"),
            (user_id, channel, MAX_ATTEMPTS),
        )?;
    }
    Ok(ok)
}

/// The user behind a verified contact: `address` is a phone on WhatsApp, a user id on Telegram.
pub fn user(c: &Connection, channel: &str, address: &str) -> rusqlite::Result<Option<User>> {
    let (column, key) = match channel {
        WHATSAPP => ("phone_key", phone_key(&normalize_phone(address))),
        _ => ("chat_id", address.to_string()),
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

/// Ties a Telegram account to the Telegram contacts with `phone`: the confirmed one, else every
/// pending claim (each claimant confirms with their own code). The account leaves any other
/// phone, and a different account than before must confirm again. Users, with whether linked.
pub fn attach_telegram(
    c: &Connection,
    phone: &str,
    telegram_id: &str,
) -> rusqlite::Result<Vec<(User, bool)>> {
    let key = phone_key(&normalize_phone(phone));
    c.execute(
        "UPDATE contacts SET chat_id = NULL, verified = 0
         WHERE channel = 'telegram' AND chat_id = ?1 AND phone_key != ?2",
        (telegram_id, &key),
    )?;
    let mut stmt = c.prepare(
        "SELECT user_id, verified AND chat_id IS ?2 FROM contacts
         WHERE channel = 'telegram' AND phone_key = ?1 ORDER BY verified DESC, user_id",
    )?;
    let rows: Vec<(i64, bool)> = stmt
        .query_map((&key, telegram_id), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Vec::new();
    for (user_id, linked) in rows {
        if !linked {
            c.execute(
                "UPDATE contacts SET chat_id = ?1, verified = 0 WHERE user_id = ?2 AND channel = 'telegram'",
                (telegram_id, user_id),
            )?;
        }
        if let Some(u) = users::get(c, user_id)? {
            found.push((u, linked));
        }
        if linked {
            break; // the confirmed owner; other claims stay unanswered
        }
    }
    Ok(found)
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
    fn phone_normalization() {
        assert_eq!(normalize_phone("+55 (11) 98765-4321"), "5511987654321");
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
    fn telegram_accounts_attach_by_phone_then_confirm() {
        let (c, ana) = setup();
        assert_eq!(attach_telegram(&c, "+5511987654321", "42").unwrap(), vec![]);
        set(&c, ana.id, TELEGRAM, "5511987654321").unwrap();
        assert_eq!(
            attach_telegram(&c, "+551187654321", "42").unwrap(),
            vec![(ana.clone(), false)]
        );
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap().unwrap();
        confirm(&c, ana.id, TELEGRAM, &code).unwrap();
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), Some(ana.clone()));
        assert_eq!(
            attach_telegram(&c, "5511987654321", "42").unwrap(),
            vec![(ana.clone(), true)]
        );
        // Another Telegram account with that phone starts over.
        assert_eq!(
            attach_telegram(&c, "5511987654321", "43").unwrap(),
            vec![(ana.clone(), false)]
        );
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), None);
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
        attach_telegram(&c, "5511987654321", "42").unwrap();
        let code = issue_code(&c, ana.id, TELEGRAM).unwrap().unwrap();
        confirm(&c, ana.id, TELEGRAM, &code).unwrap();
        // Account 42 changes its phone to the one stored for Bob.
        set(&c, bob.id, TELEGRAM, "5511911112222").unwrap();
        assert_eq!(
            attach_telegram(&c, "5511911112222", "42").unwrap(),
            vec![(bob.clone(), false)]
        );
        assert_eq!(user(&c, TELEGRAM, "42").unwrap(), None, "unlinked from Ana");
        // Two claims of one phone: each claimant gets a code, its owner decides.
        let carl = users::create(
            &c,
            NewUser {
                username: "carl",
                display_name: "Carl",
                locale: "en",
            },
        )
        .unwrap();
        set(&c, carl.id, TELEGRAM, "5511911112222").unwrap();
        assert_eq!(attach_telegram(&c, "5511911112222", "42").unwrap().len(), 2);
    }
}
