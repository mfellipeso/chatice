//! Agent harness: context assembly, the tool-calling loop, cleanup and auto-compaction.

#[cfg(test)]
mod evals;
pub mod llm;
mod memory;
mod notes;
mod prompt;

#[cfg(test)]
mod tests;

use crate::store::{Db, conversation};
use crate::tools;
use llm::{Llm, Message};
use memory::{MemoryRead, MemoryWrite};
use notes::{NoteList, NoteRead, NoteWrite};
use serde_json::{Value, json};
use std::path::PathBuf;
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
    /// Long-term memory file: a short index of [[notes]].
    pub memory_path: PathBuf,
    /// One markdown file per note.
    pub notes_dir: PathBuf,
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

/// Sent when the model keeps calling tools without ever answering.
const FALLBACK: &str = "Sorry, I could not finish that. Could you rephrase?";

impl Agent {
    pub fn new(db: Db, llm: Llm, memory_path: PathBuf) -> Self {
        Self {
            db,
            llm,
            max_steps: 6,
            max_history: 40,
            keep: 10,
            notes_dir: memory_path.with_file_name("notes"),
            memory_path,
            busy: Mutex::new(()),
        }
    }

    /// Handles one message from `sender` (with their pronoun code, if set), replying in `locale`.
    pub async fn handle(
        &self,
        chat: &str,
        sender: &str,
        pronouns: Option<&str>,
        locale: &str,
        text: &str,
    ) -> Result<Turn, String> {
        info!(chat, sender, locale, text, "message received");
        let result = self.turn(chat, sender, pronouns, locale, text).await;
        match &result {
            Ok(t) => info!(chat, reply = %t.reply, tool_calls = t.calls.len(), "reply sent"),
            Err(e) => error!(chat, error = %e, "turn failed"),
        }
        result
    }

    async fn turn(
        &self,
        chat: &str,
        sender: &str,
        pronouns: Option<&str>,
        locale: &str,
        text: &str,
    ) -> Result<Turn, String> {
        let _busy = self.busy.lock().await;
        let (now, summary, history) = self.with_db(|c| {
            Ok((
                conversation::now(c)?,
                conversation::summary(c, chat)?,
                conversation::history(c, chat)?,
            ))
        })?;
        let memory = memory::read(&self.memory_path);
        let user = prompt::said(sender, text);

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
        messages.push(Message::new(
            "user",
            prompt::turn(&now, sender, pronouns, locale, text),
        ));

        let mut turn = self.tool_loop(&mut messages, &tool_defs()).await?;
        if turn.reply.is_empty() {
            turn.reply = self.chat(&messages, &[]).await?.content;
        }
        if turn.reply.trim().is_empty() {
            turn.reply = FALLBACK.into();
        }

        // Cleanup: only the user text and the final answer are remembered; tool traffic is dropped.
        let stored = self.with_db(|c| {
            conversation::append(c, chat, "user", &user)?;
            conversation::append(c, chat, "assistant", &turn.reply)?;
            conversation::history(c, chat)
        })?;
        if stored.len() > self.max_history {
            self.compact(chat, summary.as_deref(), &stored).await?;
        }
        Ok(turn)
    }

    /// Calls the model until it answers with text or `max_steps` tool rounds pass.
    async fn tool_loop(&self, messages: &mut Vec<Message>, defs: &[Value]) -> Result<Turn, String> {
        let mut turn = Turn::default();
        for _ in 0..self.max_steps {
            let reply = self.chat(messages, defs).await?;
            if reply.tool_calls.is_empty() {
                turn.reply = reply.content;
                break;
            }
            messages.push(reply.clone());
            for call in reply.tool_calls {
                let name = call.function.name;
                let args = call.function.arguments;
                let out = self.run_tool(&name, args.clone());
                turn.calls.push((name.clone(), args));
                let mut msg = Message::new("tool", out.to_string());
                msg.tool_name = Some(name);
                messages.push(msg);
            }
        }
        Ok(turn)
    }

    /// Before turns leave the context: saves what must last into notes and refactors the
    /// memory into a short, clean index. Failures are logged; the conversation goes on.
    async fn maintain(&self, transcript: &str) {
        let index: Vec<String> = notes::list(&self.notes_dir)
            .unwrap_or_default()
            .into_iter()
            .map(|(slug, title)| format!("- [[{slug}]] {title}"))
            .collect();
        let memory = memory::read(&self.memory_path);
        let input = format!(
            "Current memory:\n{}\n\nNotes:\n{}\n\nConversation leaving the context:\n{transcript}",
            if memory.trim().is_empty() {
                "(empty)"
            } else {
                &memory
            },
            if index.is_empty() {
                "(none)".to_string()
            } else {
                index.join("\n")
            },
        );
        let mut messages = vec![
            Message::new("system", prompt::MAINTAIN),
            Message::new("user", input),
        ];
        let defs: Vec<Value> = tool_defs()
            .into_iter()
            .filter(|d| is_agent_tool(&d["function"]["name"]))
            .collect();
        match self.tool_loop(&mut messages, &defs).await {
            Ok(t) => info!(tool_calls = t.calls.len(), "memory maintained"),
            Err(e) => warn!(error = %e, "memory maintenance failed"),
        }
    }

    /// Folds the oldest turns into the rolling summary, keeping the newest `keep` verbatim.
    async fn compact(
        &self,
        chat: &str,
        previous: Option<&str>,
        stored: &[(String, String)],
    ) -> Result<(), String> {
        let old = &stored[..stored.len().saturating_sub(self.keep)];
        let transcript: Vec<String> = old.iter().map(|(r, c)| format!("{r}: {c}")).collect();
        let input = format!(
            "Previous summary:\n{}\n\nConversation:\n{}",
            previous.unwrap_or("(none)"),
            transcript.join("\n")
        );
        let messages = [
            Message::new("system", prompt::COMPACT),
            Message::new("user", input),
        ];
        self.maintain(&transcript.join("\n")).await;
        let summary = self.chat(&messages, &[]).await?.content;
        self.with_db(|c| conversation::compact(c, chat, self.keep, &summary))?;
        info!(chat, compacted = old.len(), "history compacted");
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

    fn run_tool(&self, name: &str, args: Value) -> Value {
        let result = match name {
            "memory_read" => Ok(json!({"content": memory::read(&self.memory_path)})),
            "memory_write" => serde_json::from_value::<MemoryWrite>(args)
                .map_err(|e| format!("invalid arguments: {e}"))
                .and_then(|a| {
                    let missing = notes::missing_links(&self.notes_dir, &a.content);
                    if !missing.is_empty() {
                        return Err(format!(
                            "memory links to missing notes {missing:?}: create them with note_write first"
                        ));
                    }
                    memory::write(&self.memory_path, &a.content)?;
                    info!(chars = a.content.chars().count(), "memory written");
                    Ok(())
                })
                .map(|_| json!({"ok": true})),
            "note_list" => notes::list(&self.notes_dir).map(|n| {
                json!(n.into_iter().map(|(slug, title)| json!({"slug": slug, "title": title})).collect::<Vec<_>>())
            }),
            "note_read" => serde_json::from_value::<NoteRead>(args)
                .map_err(|e| format!("invalid arguments: {e}"))
                .and_then(|a| notes::read(&self.notes_dir, &a.slug).map(|c| json!({"slug": a.slug, "content": c}))),
            "note_write" => serde_json::from_value::<NoteWrite>(args)
                .map_err(|e| format!("invalid arguments: {e}"))
                .and_then(|a| {
                    notes::write(&self.notes_dir, &a.slug, &a.content)?;
                    info!(slug = %a.slug, chars = a.content.chars().count(), "note written");
                    Ok(json!({"ok": true}))
                }),
            _ => tools::call(&self.db, name, args),
        };
        result.unwrap_or_else(|e| json!({"error": e}))
    }

    /// Household user owning this phone number, if any.
    pub fn user_by_phone(&self, phone: &str) -> Option<crate::store::users::User> {
        self.with_db(|c| crate::store::users::find_by_phone(c, phone))
            .inspect_err(|e| error!(error = %e, "user lookup failed"))
            .ok()
            .flatten()
    }

    fn with_db<T>(
        &self,
        f: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let c = self
            .db
            .lock()
            .map_err(|_| "database lock poisoned".to_string())?;
        f(&c).map_err(|e| e.to_string())
    }
}

fn is_agent_tool(name: &Value) -> bool {
    name.as_str()
        .is_some_and(|n| n.starts_with("memory_") || n.starts_with("note_"))
}

/// Registry tools plus the agent-only memory and note tools, in Ollama's function format.
fn tool_defs() -> Vec<Value> {
    let schema = |s: schemars::Schema| serde_json::to_value(s).unwrap_or_default();
    let memory = [
        (
            "memory_read",
            "Read your long-term memory file.",
            schema(schemars::schema_for!(MemoryRead)),
        ),
        (
            "memory_write",
            "Rewrite your long-term memory: a short index linking notes as [[slug]] (full replacement, markdown, English).",
            schema(schemars::schema_for!(MemoryWrite)),
        ),
        (
            "note_list",
            "List your notes (slug and title).",
            schema(schemars::schema_for!(NoteList)),
        ),
        (
            "note_read",
            "Read one note.",
            schema(schemars::schema_for!(NoteRead)),
        ),
        (
            "note_write",
            "Create or replace a note (full content, markdown, English). Empty content deletes it.",
            schema(schemars::schema_for!(NoteWrite)),
        ),
    ];
    tools::specs()
        .into_iter()
        .map(|s| (s.name, s.description, s.schema))
        .chain(memory)
        .map(|(name, description, parameters)| {
            json!({"type": "function", "function": {"name": name, "description": description, "parameters": parameters}})
        })
        .collect()
}
