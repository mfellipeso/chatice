//! Agent harness: context assembly, the tool-calling loop, cleanup and auto-compaction.

#[cfg(test)]
mod evals;
pub mod llm;
mod prompt;

#[cfg(test)]
pub(crate) mod tests;

use crate::store::{Db, conversation, notes, users::User};
use crate::tools;
use llm::{Llm, Message};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

pub struct Agent {
    pub db: Db,
    pub llm: Llm,
    /// Max tool-calling rounds per message.
    pub max_steps: usize,
    /// Stored turns per chat that trigger compaction.
    pub max_history: usize,
    /// Turns kept verbatim after compaction.
    pub keep: usize,
    /// One message at a time keeps per-chat history consistent.
    // ponytail: global lock, per-chat locks if two chats ever need to run in parallel.
    busy: Mutex<()>,
}

/// What the agent did for one message: the reply and every tool call, in order.
#[derive(Debug, Default)]
pub struct Turn {
    pub reply: String,
    pub calls: Vec<(String, Value)>,
}

/// Whose memory and notes a tool call touches.
#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Scope {
    /// Private to the sender.
    User,
    /// Shared by everyone in this group chat.
    Group,
}

/// The scopes a turn may touch: the sender's (none while maintaining a group) and the group's.
#[derive(Clone, Copy)]
struct Scopes<'a> {
    user: Option<i64>,
    group: Option<&'a str>,
}

impl Scopes<'_> {
    /// The scope a tool call means: the chat's own one (the group's in a group) by default.
    fn pick(&self, requested: Option<Scope>) -> Result<String, String> {
        match (requested, self.group, self.user) {
            (Some(Scope::Group) | None, Some(chat), _) => Ok(notes::group(chat)),
            (Some(Scope::Group), None, _) => {
                Err("scope \"group\" only exists in a group chat: use \"user\"".into())
            }
            (_, _, Some(id)) => Ok(notes::user(id)),
            _ => Err("only the group's memory can change here: use scope \"group\"".into()),
        }
    }

    /// The chat's own scope: the group's, or the sender's in a private chat.
    fn own(&self) -> String {
        self.pick(None)
            .expect("a turn always has a user or a group")
    }
}

/// "user" or "group", for logs: scopes carry chat ids.
fn kind(scope: &str) -> &str {
    scope.split(':').next().unwrap_or_default()
}

/// Sent when the model keeps calling tools without ever answering.
const FALLBACK: &str = "Sorry, I could not finish that. Could you rephrase?";

impl Agent {
    pub fn new(db: Db, llm: Llm) -> Self {
        Self {
            db,
            llm,
            max_steps: 6,
            max_history: 40,
            keep: 10,
            busy: Mutex::new(()),
        }
    }

    /// Handles one message from `user` in `chat` (a group chat when `group`), replying in
    /// their language. Logs carry no message text, only sizes.
    pub async fn handle(
        &self,
        chat: &str,
        group: bool,
        user: &User,
        text: &str,
    ) -> Result<Turn, String> {
        self.run(chat, group, user, text, None).await
    }

    /// Like `handle`, with a photo (e.g. a store receipt) the model sees. The photo is never
    /// stored: the history keeps "[photo]" in its place.
    pub async fn handle_photo(
        &self,
        chat: &str,
        group: bool,
        user: &User,
        caption: &str,
        image: &[u8],
    ) -> Result<Turn, String> {
        self.run(chat, group, user, caption, Some(image)).await
    }

    async fn run(
        &self,
        chat: &str,
        group: bool,
        user: &User,
        text: &str,
        image: Option<&[u8]>,
    ) -> Result<Turn, String> {
        let chat_tag = &crate::auth::mac(chat)[..12];
        info!(
            chat = chat_tag,
            group,
            user = user.id,
            chars = text.chars().count(),
            photo = image.is_some(),
            "message received"
        );
        let result = self.turn(chat, group, user, text, image).await;
        match &result {
            Ok(t) => info!(
                chat = chat_tag,
                chars = t.reply.chars().count(),
                tool_calls = t.calls.len(),
                "reply sent"
            ),
            Err(e) => error!(chat = chat_tag, error = %e, "turn failed"),
        }
        result
    }

    async fn turn(
        &self,
        chat: &str,
        group: bool,
        user: &User,
        text: &str,
        image: Option<&[u8]>,
    ) -> Result<Turn, String> {
        let text = match (image, text.trim()) {
            (None, _) => text.to_string(),
            (Some(_), "") => "[photo]".to_string(),
            (Some(_), caption) => format!("{caption} [photo]"),
        };
        let text = text.as_str();
        let _busy = self.busy.lock().await;
        let now = conversation::now();
        let scopes = Scopes {
            user: Some(user.id),
            group: group.then_some(chat),
        };
        let (summary, history, memory, private) = self.with_db(|c| {
            Ok((
                conversation::summary(c, chat)?,
                conversation::history(c, chat)?,
                notes::memory(c, &scopes.own())?,
                group
                    .then(|| notes::memory(c, &notes::user(user.id)))
                    .transpose()?,
            ))
        })?;
        let sender = user.display_name.as_str();
        let said = prompt::said(sender, text);

        // Cache-friendly order: static, then slow-changing, then history, then per-turn.
        let mut messages = vec![
            Message::new("system", prompt::system()),
            Message::new("system", prompt::state(&memory, summary.as_deref())),
        ];
        messages.extend(
            history
                .iter()
                .map(|(role, content)| Message::new(role, content.as_str())),
        );
        let mut last = Message::new(
            "user",
            prompt::turn(
                &now,
                sender,
                user.pronouns.as_deref(),
                &user.locale,
                private.as_deref(),
                text,
            ),
        );
        if let Some(image) = image {
            use base64::Engine;
            last.images = vec![base64::engine::general_purpose::STANDARD.encode(image)];
        }
        messages.push(last);

        let mut turn = self.tool_loop(&mut messages, tool_defs(), scopes).await?;
        if turn.reply.is_empty() {
            turn.reply = self.chat(&messages, &[]).await?.content;
        }
        if turn.reply.trim().is_empty() {
            turn.reply = FALLBACK.into();
        }

        // Cleanup: only the user text and the final answer are remembered; tool traffic is dropped.
        self.with_db(|c| {
            conversation::append(c, chat, "user", &said)?;
            conversation::append(c, chat, "assistant", &turn.reply)
        })?;
        if history.len() + 2 > self.max_history {
            let mut stored = history;
            stored.push(("user".into(), said));
            stored.push(("assistant".into(), turn.reply.clone()));
            // In a group, what is folded away belongs to the group, not to the last sender.
            let owner = Scopes {
                user: (!group).then_some(user.id),
                ..scopes
            };
            self.compact(chat, owner, summary.as_deref(), &stored)
                .await?;
        }
        Ok(turn)
    }

    /// Calls the model until it answers with text or `max_steps` tool rounds pass.
    async fn tool_loop(
        &self,
        messages: &mut Vec<Message>,
        defs: &[Value],
        scopes: Scopes<'_>,
    ) -> Result<Turn, String> {
        let mut turn = Turn::default();
        for _ in 0..self.max_steps {
            let reply = self.chat(messages, defs).await?;
            if reply.tool_calls.is_empty() {
                turn.reply = reply.content;
                break;
            }
            let calls = reply.tool_calls.clone();
            messages.push(reply);
            for call in calls {
                let name = call.function.name;
                let args = call.function.arguments;
                // tool_use is recorded as the registry tool it ran.
                turn.calls.push(match (name.as_str(), &args["name"]) {
                    ("tool_use", Value::String(inner)) => {
                        (inner.clone(), args["arguments"].clone())
                    }
                    _ => (name.clone(), args.clone()),
                });
                let out = self.run_tool(&name, args, scopes);
                let mut msg = Message::new("tool", out.to_string());
                msg.tool_name = Some(name);
                messages.push(msg);
            }
        }
        Ok(turn)
    }

    /// Before turns leave the context: saves what must last into notes and refactors the
    /// memory into a short, clean index. Failures are logged; the conversation goes on.
    async fn maintain(&self, transcript: &str, scopes: Scopes<'_>) {
        let scope = scopes.own();
        let (index, memory) = self
            .with_db(|c| {
                let index: Vec<String> = notes::list(c, &scope)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(slug, title)| format!("- [[{slug}]] {title}"))
                    .collect();
                Ok((index, notes::memory(c, &scope)?))
            })
            .unwrap_or_default();
        let input = format!(
            "Current memory:\n{}\n\nNotes:\n{}\n\nConversation leaving the context:\n{transcript}",
            prompt::or_empty(&memory, "(empty)"),
            prompt::or_empty(&index.join("\n"), "(none)"),
        );
        let mut messages = vec![
            Message::new("system", prompt::MAINTAIN),
            Message::new("user", input),
        ];
        // Memory and note tools only: build_tool_defs lists them first.
        match self
            .tool_loop(&mut messages, &tool_defs()[..5], scopes)
            .await
        {
            Ok(t) => info!(tool_calls = t.calls.len(), "memory maintained"),
            Err(e) => warn!(error = %e, "memory maintenance failed"),
        }
    }

    /// Folds the oldest turns into the rolling summary, keeping the newest `keep` verbatim.
    async fn compact(
        &self,
        chat: &str,
        scopes: Scopes<'_>,
        previous: Option<&str>,
        stored: &[(String, String)],
    ) -> Result<(), String> {
        let old = &stored[..stored.len().saturating_sub(self.keep)];
        let transcript = old
            .iter()
            .map(|(r, c)| format!("{r}: {c}"))
            .collect::<Vec<_>>()
            .join("\n");
        let input = format!(
            "Previous summary:\n{}\n\nConversation:\n{transcript}",
            previous.unwrap_or("(none)"),
        );
        let messages = [
            Message::new("system", prompt::COMPACT),
            Message::new("user", input),
        ];
        self.maintain(&transcript, scopes).await;
        let summary = self.chat(&messages, &[]).await?.content;
        self.with_db(|c| conversation::compact(c, chat, self.keep, &summary))?;
        info!(
            chat = &crate::auth::mac(chat)[..12],
            compacted = old.len(),
            "history compacted"
        );
        Ok(())
    }

    /// One timed LLM round.
    async fn chat(&self, messages: &[Message], tools: &[Value]) -> Result<Message, String> {
        let start = Instant::now();
        let result = self.llm.chat(messages, tools).await;
        let ms = start.elapsed().as_millis() as u64;
        let model = self.llm.model.as_str();
        match &result {
            Ok(m) => info!(
                model,
                ms,
                messages = messages.len(),
                tool_calls = m.tool_calls.len(),
                "llm round"
            ),
            Err(e) => warn!(model, ms, error = %e, "llm round failed"),
        }
        result
    }

    fn run_tool(&self, name: &str, args: Value, scopes: Scopes<'_>) -> Value {
        let db = |f: &dyn Fn(&rusqlite::Connection) -> Result<Value, String>| {
            crate::store::with(&self.db, |c| f(c)).and_then(|r| r)
        };
        let result = match name {
            "memory_read" => tools::args::<MemoryRead>(args).and_then(|a| {
                let scope = scopes.pick(a.scope)?;
                db(&|c| Ok(json!({"content": notes::memory(c, &scope).map_err(|e| e.to_string())?})))
            }),
            "memory_write" => tools::args::<MemoryWrite>(args).and_then(|a| {
                let scope = scopes.pick(a.scope)?;
                db(&|c| notes::set_memory(c, &scope, &a.content).map(|_| json!({"ok": true})))?;
                info!(scope = kind(&scope), chars = a.content.chars().count(), "memory written");
                Ok(json!({"ok": true}))
            }),
            "note_list" => tools::args::<NoteList>(args).and_then(|a| {
                let scope = scopes.pick(a.scope)?;
                db(&|c| {
                    let n = notes::list(c, &scope)?;
                    Ok(json!(n.into_iter().map(|(slug, title)| json!({"slug": slug, "title": title})).collect::<Vec<_>>()))
                })
            }),
            "note_read" => tools::args::<NoteRead>(args).and_then(|a| {
                let scope = scopes.pick(a.scope)?;
                db(&|c| notes::read(c, &scope, &a.slug).map(|content| json!({"slug": a.slug, "content": content})))
            }),
            "note_write" => tools::args::<NoteWrite>(args).and_then(|a| {
                let scope = scopes.pick(a.scope)?;
                db(&|c| notes::write(c, &scope, &a.slug, &a.content).map(|_| json!({"ok": true})))?;
                info!(scope = kind(&scope), slug = %a.slug, chars = a.content.chars().count(), "note written");
                Ok(json!({"ok": true}))
            }),
            "tool_search" => tools::args::<ToolSearch>(args)
                .map(|a| json!(search_tools(&a.query, a.limit.unwrap_or(5).clamp(1, 20)))),
            "tool_use" => tools::args::<ToolUse>(args)
                .and_then(|a| tools::call(&self.db, &a.name, a.arguments)),
            // A registry tool called by name (known from the guide) runs directly.
            _ => tools::call(&self.db, name, args),
        };
        result.unwrap_or_else(|e| json!({"error": e}))
    }

    fn with_db<T>(
        &self,
        f: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        crate::store::with(&self.db, f)?.map_err(|e| e.to_string())
    }
}

#[derive(Deserialize, JsonSchema)]
struct MemoryRead {
    /// "group": the memory shared with everyone in this group chat; "user": the sender's private one. Default: group in a group chat, user in a private chat.
    scope: Option<Scope>,
}

#[derive(Deserialize, JsonSchema)]
struct MemoryWrite {
    /// The complete new memory (markdown). Replaces the previous content.
    content: String,
    /// "group": shared with everyone in this group chat; "user": private to the sender. Default: group in a group chat, user in a private chat.
    scope: Option<Scope>,
}

#[derive(Deserialize, JsonSchema)]
struct NoteList {
    /// "group" or "user", as in memory_write.
    scope: Option<Scope>,
}

#[derive(Deserialize, JsonSchema)]
struct NoteRead {
    /// Note name: lowercase letters, digits and dashes (e.g. "recurring-bills").
    slug: String,
    /// "group" or "user", as in memory_write.
    scope: Option<Scope>,
}

#[derive(Deserialize, JsonSchema)]
struct NoteWrite {
    /// Note name: lowercase letters, digits and dashes (e.g. "recurring-bills").
    slug: String,
    /// The complete note (markdown, first line a "# Title"). Replaces the note; empty deletes it.
    content: String,
    /// "group": shared with everyone in this group chat; "user": private to the sender. Default: group in a group chat, user in a private chat.
    scope: Option<Scope>,
}

/// tool_search input.
#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ToolSearch {
    /// Regex terms separated by spaces, matched against tool names and descriptions.
    query: String,
    /// How many matches to return (default 5, max 20).
    limit: Option<usize>,
}

/// tool_use input.
#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ToolUse {
    /// Exact tool name, as tool_search returned it.
    name: String,
    /// The tool's arguments, following the schema tool_search returned.
    #[serde(default)]
    arguments: Value,
}

/// Registry tools ranked for a search: every whitespace-separated term is a case-insensitive
/// regex (matched literally when it does not compile). Per term: the exact name scores 10, a
/// name match 5, each description match 1 (at most 3). Hits carry their input schema, ready
/// for tool_use.
pub(crate) fn search_tools(query: &str, limit: usize) -> Vec<Value> {
    let terms: Vec<regex::Regex> = query
        .split_whitespace()
        .filter_map(|t| {
            regex::RegexBuilder::new(t)
                .case_insensitive(true)
                .build()
                .or_else(|_| {
                    regex::RegexBuilder::new(&regex::escape(t))
                        .case_insensitive(true)
                        .build()
                })
                .ok()
        })
        .collect();
    let mut hits: Vec<(i64, &tools::ToolSpec)> = tools::specs()
        .iter()
        .map(|s| {
            let score = terms
                .iter()
                .map(|t| {
                    let name = if t.as_str().eq_ignore_ascii_case(s.name) {
                        10
                    } else if t.is_match(s.name) {
                        5
                    } else {
                        0
                    };
                    name + t.find_iter(s.description).count().min(3) as i64
                })
                .sum();
            (score, s)
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(b.1.name)));
    hits.into_iter()
        .take(limit)
        .map(|(score, s)| {
            json!({"name": s.name, "description": s.description, "score": score, "parameters": s.schema})
        })
        .collect()
}

/// The agent-only memory and note tools plus tool_search / tool_use, in Ollama's function
/// format. Registry tools are not sent on every round: the model finds them with tool_search.
fn tool_defs() -> &'static [Value] {
    static DEFS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    DEFS.get_or_init(build_tool_defs)
}

fn build_tool_defs() -> Vec<Value> {
    use tools::schema;
    // Order matters: maintain() takes the first five (memory and notes).
    [
        ("memory_read", "Read a long-term memory (the group's or the sender's).", schema::<MemoryRead>()),
        (
            "memory_write",
            "Rewrite a long-term memory, the group's or the sender's: a short index linking that scope's notes as [[slug]] (full replacement, markdown, English).",
            schema::<MemoryWrite>(),
        ),
        ("note_list", "List the notes of a scope (slug and title).", schema::<NoteList>()),
        ("note_read", "Read one note.", schema::<NoteRead>()),
        (
            "note_write",
            "Create or replace a note in a scope (full content, markdown, English). Empty content deletes it.",
            schema::<NoteWrite>(),
        ),
        (
            "tool_search",
            "Find the household tools for a task: query is one or more regex terms over tool names and descriptions (e.g. \"bill|boleto\", \"^pots_\"). Returns the best matches with their input schema.",
            schema::<ToolSearch>(),
        ),
        (
            "tool_use",
            "Run a household tool found with tool_search: name plus its arguments object.",
            schema::<ToolUse>(),
        ),
    ]
    .into_iter()
    .map(|(name, description, parameters)| {
        json!({"type": "function", "function": {"name": name, "description": description, "parameters": parameters}})
    })
    .collect()
}
