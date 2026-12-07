//! The chat API every channel (WhatsApp, Telegram) goes through: decides whether a message is
//! answered and produces the reply. Channels only carry messages and identify senders.

use crate::agent::Agent;
use crate::store::{self, contacts, users::User};
use rusqlite::Connection;
use tracing::{error, info};

/// The parts of an incoming message routing depends on.
#[derive(Clone, Copy)]
pub struct Message<'a> {
    pub chat: &'a str,
    pub is_group: bool,
    pub from_me: bool,
    pub text: Option<&'a str>,
    /// A photo sent with the message (its caption is the text).
    pub image: Option<&'a [u8]>,
}

#[derive(Debug, PartialEq)]
enum Action<'a> {
    Ignore,
    /// Fixed reply, no LLM call.
    Unregistered,
    Handle(&'a str, User),
}

/// Decides what to do with a message. Groups must be in ALLOWED_CHATS; DMs are always open.
/// The sender is only looked up for messages that are not ignored.
fn route<'a>(
    m: &Message<'a>,
    allowed: &[String],
    user: impl FnOnce() -> Option<User>,
) -> Action<'a> {
    let text = match (m.text.map(str::trim).filter(|t| !t.is_empty()), m.image) {
        (Some(text), _) => text,
        (None, Some(_)) => "",
        (None, None) => return Action::Ignore,
    };
    if m.from_me {
        return Action::Ignore;
    }
    if m.is_group && !allowed.iter().any(|c| c == m.chat) {
        // The group id is logged so it can be added to ALLOWED_CHATS.
        info!(
            chat = m.chat,
            "ignored message from a group not in ALLOWED_CHATS"
        );
        return Action::Ignore;
    }
    match user() {
        Some(user) => Action::Handle(text, user),
        None => Action::Unregistered,
    }
}

/// A confirmation code for the user's phone on `channel`, as the text that carries it (naming
/// the account it confirms). None while a code went out a minute ago or once confirmed.
pub fn issue_code(c: &Connection, user: &User, channel: &str) -> rusqlite::Result<Option<String>> {
    let Some(code) = contacts::issue_code(c, user.id, channel)? else {
        return Ok(None);
    };
    info!(user = %user.username, channel, "phone code issued");
    let text = crate::i18n::t(&user.locale, "code.message")
        .replace("{user}", &user.username)
        .replace("{code}", &code);
    Ok(Some(text))
}

/// A text a channel's bot sends outside a conversation (confirmation codes): `to` is a phone on
/// WhatsApp, a chat id on Telegram.
pub struct Outgoing {
    pub to: String,
    pub text: String,
}

pub type Outbox = tokio::sync::mpsc::UnboundedSender<Outgoing>;
pub type Inbox = tokio::sync::mpsc::UnboundedReceiver<Outgoing>;

/// What a channel sends back.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Text(String),
    /// The sender is not a household user; each channel sends its own fixed reply, never the LLM.
    Unregistered,
}

/// Routes `m` from `address` (a phone on WhatsApp, an account id on Telegram) and asks the
/// agent; None when nothing should be sent.
pub async fn respond(
    agent: &Agent,
    m: &Message<'_>,
    allowed: &[String],
    channel: &str,
    address: Option<&str>,
) -> Option<Reply> {
    let user = || {
        store::with(&agent.db, |c| {
            contacts::user(c, channel, address?).transpose()
        })
        .ok()?
        .and_then(|r| {
            r.inspect_err(|e| error!(error = %e, "sender lookup failed"))
                .ok()
        })
    };
    match route(m, allowed, user) {
        Action::Ignore => None,
        Action::Unregistered => {
            info!(channel, "unregistered sender");
            Some(Reply::Unregistered)
        }
        Action::Handle(text, u) => match m.image {
            Some(image) => {
                agent
                    .handle_photo(m.chat, m.is_group, &u, text, image)
                    .await
            }
            None => agent.handle(m.chat, m.is_group, &u, text).await,
        }
        .ok() // already logged by the agent
        .map(|turn| Reply::Text(turn.reply)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn allowed() -> Vec<String> {
        vec!["group@g.us".into()]
    }

    fn ana() -> Option<User> {
        Some(User {
            id: 1,
            username: "ana".into(),
            display_name: "Ana".into(),
            locale: "pt-BR".into(),
            pronouns: None,
        })
    }

    #[tokio::test]
    async fn respond_asks_the_agent_or_flags_unknown_senders() {
        let (url, _) =
            crate::agent::tests::fake(|_| json!({"role": "assistant", "content": "done"})).await;
        let agent = crate::agent::tests::agent(url);
        store::with(&agent.db, |c| {
            let ana = crate::store::users::create(
                c,
                crate::store::users::NewUser {
                    username: "ana",
                    display_name: "Ana",
                    locale: "en",
                },
            )
            .unwrap();
            contacts::set(c, ana.id, contacts::WHATSAPP, "5511987654321").unwrap();
            let text = issue_code(c, &ana, contacts::WHATSAPP).unwrap().unwrap();
            assert!(text.contains("@ana"), "{text}");
            let code: String = text.chars().filter(char::is_ascii_digit).collect();
            assert!(contacts::confirm(c, ana.id, contacts::WHATSAPP, &code).unwrap());
        })
        .unwrap();
        let dm = Message {
            chat: "dm",
            is_group: false,
            from_me: false,
            text: Some("coffee 5"),
            image: None,
        };
        let wa = contacts::WHATSAPP;
        assert_eq!(
            respond(&agent, &dm, &[], wa, Some("551187654321")).await,
            Some(Reply::Text("done".into()))
        );
        for unknown in [Some("5511900000000"), None] {
            assert_eq!(
                respond(&agent, &dm, &[], wa, unknown).await,
                Some(Reply::Unregistered)
            );
        }
        let mine = Message {
            from_me: true,
            ..dm
        };
        assert_eq!(
            respond(&agent, &mine, &[], wa, Some("551187654321")).await,
            None
        );
    }

    #[test]
    fn registered_users_are_handled_in_allowed_groups_and_dms() {
        let msg = |chat, group| Message {
            chat,
            is_group: group,
            from_me: false,
            text: Some("  coffee "),
            image: None,
        };
        assert_eq!(
            route(&msg("group@g.us", true), &allowed(), ana),
            Action::Handle("coffee", ana().unwrap())
        );
        assert_eq!(
            route(&msg("5511987654321@s.whatsapp.net", false), &allowed(), ana),
            Action::Handle("coffee", ana().unwrap())
        );
    }

    #[test]
    fn a_photo_without_text_is_handled() {
        let photo = Message {
            chat: "dm",
            is_group: false,
            from_me: false,
            text: None,
            image: Some(b"jpeg"),
        };
        assert_eq!(route(&photo, &[], ana), Action::Handle("", ana().unwrap()));
    }

    #[test]
    fn unknown_senders_get_the_fixed_reply() {
        let msg = Message {
            chat: "group@g.us",
            is_group: true,
            from_me: false,
            text: Some("hi"),
            image: None,
        };
        assert_eq!(route(&msg, &allowed(), || None), Action::Unregistered);
        let dm = Message {
            chat: "x@s.whatsapp.net",
            is_group: false,
            ..msg
        };
        assert_eq!(route(&dm, &allowed(), || None), Action::Unregistered);
    }

    #[test]
    fn ignores_own_empty_and_foreign_group_messages() {
        let base = Message {
            chat: "group@g.us",
            is_group: true,
            from_me: false,
            text: Some("hi"),
            image: None,
        };
        assert_eq!(
            route(
                &Message {
                    from_me: true,
                    ..base
                },
                &allowed(),
                ana
            ),
            Action::Ignore
        );
        assert_eq!(
            route(&Message { text: None, ..base }, &allowed(), ana),
            Action::Ignore
        );
        assert_eq!(
            route(
                &Message {
                    text: Some("  "),
                    ..base
                },
                &allowed(),
                || None
            ),
            Action::Ignore
        );
        assert_eq!(
            route(
                &Message {
                    chat: "other@g.us",
                    ..base
                },
                &allowed(),
                || None
            ),
            Action::Ignore
        );
    }
}
