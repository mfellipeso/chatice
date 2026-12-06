//! The chat API every channel (WhatsApp, Telegram) goes through: decides whether a message is
//! answered and produces the reply. Channels only carry messages and identify senders.

use crate::agent::Agent;
use crate::store::users::User;
use tracing::info;

/// The parts of an incoming message routing depends on.
#[derive(Clone, Copy)]
pub struct Message<'a> {
    pub chat: &'a str,
    pub is_group: bool,
    pub from_me: bool,
    pub text: Option<&'a str>,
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
    let text = m.text.map(str::trim).filter(|t| !t.is_empty());
    let Some(text) = text else {
        return Action::Ignore;
    };
    if m.from_me {
        return Action::Ignore;
    }
    if m.is_group && !allowed.iter().any(|c| c == m.chat) {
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

/// The text carrying a phone confirmation code; it names the account it confirms.
pub fn code_message(locale: &str, username: &str, code: &str) -> String {
    crate::i18n::t(locale, "code.message")
        .replace("{user}", username)
        .replace("{code}", code)
}

/// What a channel sends back.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Text(String),
    /// The sender is not a household user; each channel sends its own fixed reply, never the LLM.
    Unregistered,
}

/// Routes `m` and asks the agent; None when nothing should be sent.
pub async fn respond(
    agent: &Agent,
    m: &Message<'_>,
    allowed: &[String],
    user: impl FnOnce() -> Option<User>,
) -> Option<Reply> {
    match route(m, allowed, user) {
        Action::Ignore => None,
        Action::Unregistered => Some(Reply::Unregistered),
        Action::Handle(text, u) => agent
            .handle(
                m.chat,
                &u.display_name,
                u.pronouns.as_deref(),
                &u.locale,
                text,
            )
            .await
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
        let dm = Message {
            chat: "dm",
            is_group: false,
            from_me: false,
            text: Some("coffee 5"),
        };
        assert_eq!(
            respond(&agent, &dm, &[], ana).await,
            Some(Reply::Text("done".into()))
        );
        assert_eq!(
            respond(&agent, &dm, &[], || None).await,
            Some(Reply::Unregistered)
        );
        let mine = Message {
            from_me: true,
            ..dm
        };
        assert_eq!(respond(&agent, &mine, &[], ana).await, None);
    }

    #[test]
    fn registered_users_are_handled_in_allowed_groups_and_dms() {
        let msg = |chat, group| Message {
            chat,
            is_group: group,
            from_me: false,
            text: Some("  coffee "),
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
    fn unknown_senders_get_the_fixed_reply() {
        let msg = Message {
            chat: "group@g.us",
            is_group: true,
            from_me: false,
            text: Some("hi"),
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
