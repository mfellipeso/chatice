//! Telegram channel: long-polls the Bot API, hands messages to the chat API, sends replies.
//! A sender is identified by sharing their own phone once (a contact button), which links their
//! Telegram account to the household user owning that phone.

use crate::agent::Agent;
use crate::chat::{self, Reply};
use crate::i18n;
use crate::store::{self, contacts};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tracing::{error, info, warn};

#[cfg(test)]
mod tests;

/// Long-poll wait; the HTTP timeout is a bit longer, so a dead connection cannot hang the bot.
const POLL_SECONDS: u64 = 50;

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    message: Option<Message>,
}

#[derive(Deserialize)]
pub struct Message {
    chat: Chat,
    from: Option<Sender>,
    text: Option<String>,
    caption: Option<String>,
    /// The same photo in several sizes, smallest first.
    #[serde(default)]
    photo: Vec<PhotoSize>,
    contact: Option<Contact>,
}

#[derive(Deserialize)]
struct PhotoSize {
    file_id: String,
}

/// The file id of the largest size of the message's photo.
fn photo_id(m: &Message) -> Option<&str> {
    m.photo.last().map(|p| p.file_id.as_str())
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Sender {
    id: i64,
    #[serde(default)]
    is_bot: bool,
}

#[derive(Deserialize)]
struct Contact {
    phone_number: String,
    user_id: Option<i64>,
}

/// Agent replies use chat style (*bold*); Telegram gets it as HTML, everything else escaped.
pub fn html(text: &str) -> String {
    static BOLD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\*(\S[^*\n]*?)\*").unwrap());
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    BOLD.replace_all(&escaped, "<b>$1</b>").into_owned()
}

/// Runs a lookup; a store error is logged and reads as nothing found.
fn db<T>(
    agent: &Agent,
    f: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<Option<T>>,
) -> Option<T> {
    store::with(&agent.db, f)
        .ok()?
        .inspect_err(|e| error!(error = %e, "telegram lookup failed"))
        .ok()
        .flatten()
}

/// The sendMessage body answering `m`; None when nothing should be sent.
pub async fn answer(
    agent: &Agent,
    m: &Message,
    image: Option<&[u8]>,
    allowed: &[String],
    default_locale: &str,
) -> Option<Value> {
    let from = m.from.as_ref()?;
    let chat_id = m.chat.id;
    let telegram_id = from.id.to_string();
    if let Some(contact) = &m.contact {
        // Only the sender's own card, and only in private chats.
        if contact.user_id != Some(from.id) || m.chat.kind != "private" {
            return None;
        }
        let linked = db(agent, |c| {
            contacts::share_telegram(c, &contact.phone_number, &telegram_id)
        });
        info!(
            telegram_user = from.id,
            linked = linked.is_some(),
            "telegram phone shared"
        );
        let text = match linked {
            Some(u) => i18n::t(&u.locale, "telegram.linked").replace("{name}", &u.display_name),
            None => i18n::t(default_locale, "telegram.shared"),
        };
        return Some(
            json!({"chat_id": chat_id, "text": text, "reply_markup": {"remove_keyboard": true}}),
        );
    }
    if photo_id(m).is_some() && image.is_none() {
        return None; // the download failed and was logged
    }
    let chat = chat_id.to_string();
    let message = chat::Message {
        chat: &chat,
        is_group: m.chat.kind != "private",
        from_me: from.is_bot,
        text: m.text.as_deref().or(m.caption.as_deref()),
        image,
    };
    let address = Some(telegram_id.as_str());
    let text = match chat::respond(agent, &message, allowed, contacts::TELEGRAM, address).await? {
        Reply::Text(text) => {
            return Some(json!({"chat_id": chat_id, "text": html(&text), "parse_mode": "HTML"}));
        }
        // The contact button works in private chats only.
        Reply::Unregistered if message.is_group => "telegram.unregistered_group",
        Reply::Unregistered => "telegram.share_phone",
    };
    let mut body = json!({"chat_id": chat_id, "text": i18n::t(default_locale, text)});
    if !message.is_group {
        let button = json!({"text": i18n::t(default_locale, "telegram.share_button"), "request_contact": true});
        body["reply_markup"] =
            json!({"keyboard": [[button]], "resize_keyboard": true, "one_time_keyboard": true});
    }
    Some(body)
}

/// Bot API client. The token is part of every URL, so errors are logged without it.
struct Bot {
    http: reqwest::Client,
    token: String,
}

impl Bot {
    async fn call(&self, method: &str, body: &Value) -> Result<Value, String> {
        let url = format!("https://api.telegram.org/bot{}/{method}", self.token);
        let hide = |e: reqwest::Error| e.without_url().to_string();
        let mut res: Value = self
            .http
            .post(url)
            .json(body)
            .send()
            .await
            .map_err(hide)?
            .json()
            .await
            .map_err(hide)?;
        if res["ok"] == true {
            Ok(res["result"].take())
        } else {
            Err(res["description"]
                .as_str()
                .unwrap_or("telegram error")
                .to_string())
        }
    }

    /// Downloads a file sent to the bot (photos are at most a few hundred KB).
    async fn download(&self, file_id: &str) -> Result<Vec<u8>, String> {
        let file = self.call("getFile", &json!({"file_id": file_id})).await?;
        let path = file["file_path"].as_str().ok_or("no file_path")?;
        let url = format!("https://api.telegram.org/file/bot{}/{path}", self.token);
        let hide = |e: reqwest::Error| e.without_url().to_string();
        let res = self.http.get(url).send().await.map_err(hide)?;
        if !res.status().is_success() {
            return Err(format!("telegram file download returned {}", res.status()));
        }
        Ok(res.bytes().await.map_err(hide)?.to_vec())
    }
}

/// Long-polls updates forever; a failed poll is retried after a pause. Each message runs in its
/// own task, so the next poll confirms it to Telegram right away (no replay after a restart).
pub async fn run(
    token: String,
    agent: Arc<Agent>,
    allowed: Vec<String>,
    default_locale: String,
    mut outbox: chat::Inbox,
) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(POLL_SECONDS + 10))
        .build()
        .expect("reqwest client");
    let bot = Arc::new(Bot { http, token });
    // Codes the web asks to send.
    tokio::spawn({
        let bot = bot.clone();
        async move {
            while let Some(m) = outbox.recv().await {
                match bot
                    .call("sendMessage", &json!({"chat_id": m.to, "text": m.text}))
                    .await
                {
                    Ok(_) => info!("telegram text sent"),
                    Err(e) => warn!(error = %e, "telegram text not sent"),
                }
            }
        }
    });
    let (allowed, default_locale) = (Arc::new(allowed), Arc::new(default_locale));
    let mut offset = 0;
    info!("telegram polling");
    loop {
        let poll =
            json!({"offset": offset, "timeout": POLL_SECONDS, "allowed_updates": ["message"]});
        let updates = match bot.call("getUpdates", &poll).await {
            Ok(v) => serde_json::from_value::<Vec<Update>>(v).map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        let updates = match updates {
            Ok(u) => u,
            Err(e) => {
                warn!(error = %e, "telegram poll failed");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        for update in updates {
            offset = update.update_id + 1;
            let Some(m) = update.message else { continue };
            let (bot, agent, allowed, locale) = (
                bot.clone(),
                agent.clone(),
                allowed.clone(),
                default_locale.clone(),
            );
            tokio::spawn(async move {
                let image = match photo_id(&m) {
                    Some(id) => bot
                        .download(id)
                        .await
                        .inspect_err(|e| warn!(error = %e, "telegram photo download failed"))
                        .ok(),
                    None => None,
                };
                let Some(body) = answer(&agent, &m, image.as_deref(), &allowed, &locale).await
                else {
                    return;
                };
                // ponytail: no 4096-char split or 429 retry; replies are short and traffic is one household.
                if let Err(e) = bot.call("sendMessage", &body).await {
                    error!(chat = m.chat.id, error = %e, "telegram send failed");
                }
            });
        }
    }
}
