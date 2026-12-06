//! WhatsApp channel: receives chat messages, hands them to the agent, sends replies.

pub mod link;

use crate::agent::Agent;
use crate::chat::{self, Reply};
use crate::config::Config;
use crate::i18n;
use crate::store::{self, contacts};
use link::{Link, LinkState};
use std::sync::Arc;
use tracing::{error, info, warn};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;

/// A text the bot sends outside a conversation (confirmation codes).
pub struct Outgoing {
    pub phone: String,
    pub text: String,
}

pub type Outbox = tokio::sync::mpsc::UnboundedSender<Outgoing>;

/// The live client, while connected.
pub type Connected = Arc<std::sync::RwLock<Option<Arc<Client>>>>;

/// Sends queued texts; one queued while disconnected is dropped (the user can ask for a new code).
pub async fn deliver(
    mut outbox: tokio::sync::mpsc::UnboundedReceiver<Outgoing>,
    connected: Connected,
) {
    while let Some(m) = outbox.recv().await {
        let client = connected.read().ok().and_then(|c| c.clone());
        let sent = match client {
            Some(c) => send_to(&c, &m.phone, m.text).await,
            None => Err("not connected".into()),
        };
        match sent {
            Ok(()) => info!("whatsapp text sent"),
            Err(e) => warn!(error = %e, "whatsapp text not sent"),
        }
    }
}

async fn send_to(client: &Client, phone: &str, text: String) -> Result<(), String> {
    // The registered JID: Brazilian mobiles may lack the 9th digit typed by the user.
    let found = client
        .contacts()
        .is_on_whatsapp(&[Jid::pn(phone)])
        .await
        .map_err(|e| e.to_string())?;
    let jid = found
        .into_iter()
        .find(|r| r.is_registered)
        .map(|r| r.jid)
        .ok_or("not on whatsapp")?;
    client
        .send_message(jid, wa::Message::text(text))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Connects (pairing on first run) and serves messages until the connection ends.
pub async fn run(
    cfg: &Config,
    agent: Arc<Agent>,
    link: Link,
    connected: Connected,
) -> Result<(), String> {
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
            let connected = connected.clone();
            move |client| {
                if let Ok(mut c) = connected.write() {
                    *c = Some(client);
                }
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
    if let Ok(mut c) = connected.write() {
        *c = None;
    }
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
    let message = chat::Message {
        chat: &chat,
        is_group: source.is_group,
        from_me: source.is_from_me,
        text: ctx.message.text_content(),
    };
    let user = || {
        let phone = phone.as_deref()?;
        store::with(&agent.db, |c| contacts::user(c, contacts::WHATSAPP, phone))
            .ok()?
            .inspect_err(|e| error!(error = %e, "user lookup failed"))
            .ok()
            .flatten()
    };
    let reply = match chat::respond(agent, &message, allowed, user).await {
        None => return,
        Some(Reply::Text(text)) => text,
        Some(Reply::Unregistered) => {
            info!(%chat, phone = phone.as_deref().unwrap_or("unknown"), "unregistered sender");
            i18n::t(default_locale, "chat.unregistered")
        }
    };
    if let Err(e) = ctx.reply(reply).await {
        error!(%chat, error = %e, "whatsapp send failed");
    }
}
