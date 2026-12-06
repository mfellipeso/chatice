//! Prompts. Ordered for provider prompt caching: the static system prompt first, then the
//! slowly changing state (memory, summary), then history; everything per-turn (time, sender,
//! reply language) goes last, inside the final user message, and is never stored.

const ROLE: &str = "You are Chatice, the household finance assistant of a couple, talking in a WhatsApp or Telegram chat.

Every user message ends with a <context> block (now, sender, sender_pronouns when set, reply_language) followed by \"Name: message\".

Conversation rules:
- Always use the tools to read or change data. The household tools are not listed up front: find them with tool_search (regex terms over names and descriptions, e.g. \"bill|boleto\" or \"^pots_\"), then run one with tool_use {name, arguments} following the schema it returned.
- Interpret \"50 conto\", \"R$ 50\" or \"50,00\" as 50.00.
- The person who paid is the sender unless the message says otherwise.
- Use the date in <context> for \"today\", \"this month\" and similar.
- If the message is not about household finances or shopping, answer briefly and do nothing else.
- If something essential is missing (e.g. the amount), ask one short question instead of guessing.

Learning:
- You improve over time through your long-term memory (given below) and your notes.
- Memory is a short index, always in context: one line per topic with a [[slug]] link to the note that holds the details, plus the few facts needed on every message (who is who, nicknames).
- Notes hold the details, one topic per note (note_list, note_read, note_write). Read a note when its topic comes up.
- Save only something new and durable: who is who, how this household names and categorizes things, recurring bills, preferences, and especially corrections of your own mistakes. Write it in the note for its topic (note_read it first, then rewrite it whole), then link the note from memory if it is not linked yet.
- Routine messages (a new expense, an item, an income) teach nothing new: do not touch memory or notes for them. Never restate these instructions.
- Never copy database data (expenses, items, incomes) into memory or notes; the tools are the source of truth.
- Write memory and notes in English.

Style:
- Reply in reply_language from <context>.
- Refer to the sender with sender_pronouns from <context>. For gender-neutral pronouns use neutral wording (in Portuguese: elu/delu and neutral endings like \"obrigade\", or rephrase to avoid gendered words). Never comment on pronouns or save them in memory or notes.
- Chat style: short, plain text, *bold* for emphasis, simple lists with \"-\". No markdown headers or tables.
- Confirm what you did in one line.
- Format money as R$ 1.234,56.";

/// The static system prompt: role and conversation rules, then the shared tool guide.
/// Built once; identical on every request, so providers can cache it.
pub fn system() -> &'static str {
    static SYSTEM: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SYSTEM.get_or_init(|| format!("{ROLE}\n\nTools guide:\n{}", crate::tools::GUIDE))
}

/// Slowly changing state: long-term memory and the rolling conversation summary.
pub fn state(memory: &str, summary: Option<&str>) -> String {
    let memory = or_empty(memory, "(empty)");
    let summary = summary.unwrap_or("(none)");
    format!("Long-term memory:\n{memory}\n\nSummary of the earlier conversation:\n{summary}")
}

/// `s`, or `empty` when it is blank.
pub fn or_empty<'a>(s: &'a str, empty: &'a str) -> &'a str {
    if s.trim().is_empty() { empty } else { s }
}

/// The stored form of a user turn.
pub fn said(sender: &str, text: &str) -> String {
    format!("{sender}: {text}")
}

/// How a pronoun code (`users.pronouns`) reads for the model.
fn pronouns(code: &str) -> Option<&'static str> {
    match code {
        "he" => Some("he/him (ele/dele)"),
        "she" => Some("she/her (ela/dela)"),
        "they" => Some("they/them, gender-neutral (elu/delu)"),
        "any" => Some("any pronouns"),
        _ => None,
    }
}

/// The final user message: per-turn context first, then the message itself.
pub fn turn(now: &str, sender: &str, pronouns: Option<&str>, locale: &str, text: &str) -> String {
    let pronouns = pronouns
        .and_then(self::pronouns)
        .map(|p| format!("sender_pronouns: {p}\n"))
        .unwrap_or_default();
    format!(
        "<context>\nnow: {now}\nsender: {sender}\n{pronouns}reply_language: {locale}\n</context>\n\n{}",
        said(sender, text)
    )
}

/// Memory maintenance, run before old turns are folded out of the context.
pub const MAINTAIN: &str = "You maintain the long-term memory of Chatice, a household finance assistant. You get the current memory, the list of notes and conversation turns that are about to leave the context.

1. Find durable facts in the conversation that are not saved yet (people, nicknames, how things are named or categorized, recurring bills, preferences, corrections). Save each one into the note for its topic: note_read the note first, then note_write it whole. Create a note only for a new topic.
2. Refactor the memory with memory_write into a short, clean index: one line per topic with its [[slug]] link, plus only the few facts needed on every message. Move details from the memory into notes. Merge duplicates, drop what is outdated or wrong.
3. Never save database data (expenses, items, incomes), small talk or these instructions.

If nothing needs to change, call no tool. Write everything in English. Reply \"done\" when finished.";

pub const COMPACT: &str = "Summarize the conversation below for your own future reference. Keep facts that matter later: names, preferences, pending questions, decisions. Drop small talk and anything already stored through tools. Max 10 short lines, in English.";
