//! WhatsApp channel: receives chat messages, hands them to the agent, sends replies.

pub mod link;

use crate::agent::Agent;
use crate::config::Config;
use crate::i18n;
use crate::store::users::User;
use link::{Link, LinkState};
use std::sync::Arc;
use tracing::{error, info, warn};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;

/// The parts of an incoming message routing depends on.
#[derive(Clone, Copy)]
pub struct Message<'a> {
    pub chat: &'a str,
    pub is_group: bool,
    pub from_me: bool,
    pub text: Option<&'a str>,
}

#[derive(Debug, PartialEq)]
pub enum Action<'a> {
    Ignore,
    /// Fixed reply, no LLM call.
    Unregistered,
    Handle(&'a str, User),
}

/// Decides what to do with a message. Groups must be in ALLOWED_CHATS; DMs are always open.
pub fn route<'a>(m: &Message<'a>, allowed: &[String], user: Option<User>) -> Action<'a> {
    let text = m.text.map(str::trim).filter(|t| !t.is_empty());
    let Some(text) = text else {
        return Action::Ignore;
    };
    if m.from_me || (m.is_group && !allowed.iter().any(|c| c == m.chat)) {
        return Action::Ignore;
    }
    match user {
        Some(user) => Action::Handle(text, user),
        None => Action::Unregistered,
    }
}

/// Connects (pairing on first run) and serves messages until the connection ends.
pub async fn run(cfg: &Config, agent: Arc<Agent>, link: Link) -> Result<(), String> {
    let store = SqliteStore::open(&cfg.wa_db_path)
        .await
        .map_err(|e| format!("cannot open whatsapp store: {e}"))?;
    let allowed = Arc::new(cfg.allowed_chats.clone());
    let locale = Arc::new(cfg.default_locale.clone());
    let mut builder = Bot::builder()
        .with_backend(store)
        .on_qr_code({
            let link = link.clone();
            move |code, _| {
                link.set(LinkState::Qr(code));
                async { info!("whatsapp qr code ready on /admin/whatsapp") }
            }
        })
        .on_pair_code({
            let link = link.clone();
            move |code, _| {
                link.set(LinkState::PairCode(code));
                async { warn!("whatsapp pair code ready on /admin/whatsapp") }
            }
        })
        .on_connected({
            let link = link.clone();
            move |_| {
                link.set(LinkState::Connected);
                async { info!("whatsapp connected") }
            }
        })
        .on_logged_out({
            let link = link.clone();
            move |_| {
                link.set(LinkState::LoggedOut);
                async { warn!("whatsapp logged out") }
            }
        })
        .on_message(move |ctx| {
            let agent = agent.clone();
            let allowed = allowed.clone();
            let locale = locale.clone();
            async move { on_message(ctx, &agent, &allowed, &locale).await }
        });
    if let Some(phone) = &cfg.wa_phone {
        builder = builder.with_pair_code(PairCodeOptions {
            phone_number: phone.clone(),
            ..Default::default()
        });
    }
    let bot = builder
        .build()
        .await
        .map_err(|e| format!("cannot start whatsapp: {e}"))?;
    info!("whatsapp connecting");
    let reason = bot.run().await;
    warn!(reason = ?reason, "whatsapp stopped");
    Ok(())
}

async fn on_message(ctx: MessageContext, agent: &Agent, allowed: &[String], default_locale: &str) {
    let source = &ctx.info.source;
    let chat = source.chat.to_string();
    // Prefer the phone-number identity; LID-addressed senders may carry it in sender_alt.
    let phone = [Some(&source.sender), source.sender_alt.as_ref()]
        .into_iter()
        .flatten()
        .find(|j| j.is_pn())
        .map(|j| j.user.to_string());
    let user = match &phone {
        Some(p) => agent.user_by_phone(p),
        None => None,
    };
    let message = Message {
        chat: &chat,
        is_group: source.is_group,
        from_me: source.is_from_me,
        text: ctx.message.text_content(),
    };
    let reply = match route(&message, allowed, user) {
        Action::Ignore => {
            if message.is_group && !allowed.contains(&chat) && !message.from_me {
                info!(%chat, "ignored message from a group not in ALLOWED_CHATS");
            }
            return;
        }
        Action::Unregistered => {
            info!(%chat, phone = phone.as_deref().unwrap_or("unknown"), "unregistered sender");
            i18n::t(default_locale, "whatsapp.unregistered")
        }
        Action::Handle(text, user) => match agent
            .handle(
                &chat,
                &user.display_name,
                user.pronouns.as_deref(),
                &user.locale,
                text,
            )
            .await
        {
            Ok(turn) => turn.reply,
            Err(_) => return, // already logged by the agent
        },
    };
    if let Err(e) = ctx.reply(reply).await {
        error!(%chat, error = %e, "whatsapp send failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::users::User;

    fn allowed() -> Vec<String> {
        vec!["group@g.us".into()]
    }

    fn ana() -> Option<User> {
        Some(User {
            id: 1,
            username: "ana".into(),
            display_name: "Ana".into(),
            phone: Some("5511987654321".into()),
            locale: "pt-BR".into(),
            pronouns: None,
        })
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
            route(&msg("group@g.us", true), &allowed(), ana()),
            Action::Handle("coffee", ana().unwrap())
        );
        assert_eq!(
            route(
                &msg("5511987654321@s.whatsapp.net", false),
                &allowed(),
                ana()
            ),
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
        assert_eq!(route(&msg, &allowed(), None), Action::Unregistered);
        let dm = Message {
            chat: "x@s.whatsapp.net",
            is_group: false,
            ..msg
        };
        assert_eq!(route(&dm, &allowed(), None), Action::Unregistered);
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
                ana()
            ),
            Action::Ignore
        );
        assert_eq!(
            route(&Message { text: None, ..base }, &allowed(), ana()),
            Action::Ignore
        );
        assert_eq!(
            route(
                &Message {
                    text: Some("  "),
                    ..base
                },
                &allowed(),
                None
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
                None
            ),
            Action::Ignore
        );
    }
}
