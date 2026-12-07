# AGENTS.md

## Rules

- **English only.** Every line in this repository is English: code, comments, docs, commit messages, test names, prompts. Sole exception: non-English translation catalogs in `locales/` (e.g. `locales/pt-BR.json`).
- **TDD is mandatory.** Write a failing test first, watch it fail, then write the code that makes it pass. No production code without a test that covers it.
- **mise manages the project.** No Docker. Toolchain, env and tasks live in `mise.toml`:
  - `mise run test` - all tests
  - `mise run lint` - fmt check + clippy
  - `mise run dev` - run the app (web UI on `/`, admin on `/admin`, HTTP API on `/api`, MCP on `/mcp`, WhatsApp bot)
  - `mise run chat` - talk to the agent in the terminal, without WhatsApp
  - `mise run evals` - agent evals against the real model (costs API calls)
  - `mise run migrate [status|up|down|create <name>]` - goose-style migrations in `migrations/NN-name/{up,down}.sql`
- Secrets live in `.env` (git-ignored), loaded by mise.

## Architecture

Layered; each layer depends only on the layers above it in this list.

| Layer | Path | Responsibility |
|---|---|---|
| Config | `src/config.rs` | Typed configuration from env vars. |
| Logging | `src/logging/` | Flat JSON lines (Datadog reserved attributes) to daily-rotated files (7 days kept, older ones deleted), non-blocking. |
| Auth | `src/auth/` | Password hashing (argon2), random tokens, SHA-256. |
| i18n | `src/i18n/` | `en` / `pt-BR` catalogs from `locales/`, language negotiation, money formatting. |
| Domain | `src/domain/` | Input types shared by every adapter (`ListQuery`, `NewExpense`, ...). No I/O. |
| Store | `src/store/` | SQLite persistence: migrations, whitelist-driven CRUD, the list query engine, reports, users, sessions, OAuth clients/codes/tokens. |
| Application | `src/tools/` | The single operation registry: `specs()` (name, description, JSON schema) and `call(name, args)`. |
| Adapters | `src/api/`, `src/mcp/`, `src/agent/`, `src/web/` | Thin translations of HTTP, MCP, LLM tool calls and web pages into `tools::call`. No business logic. |
| Chat | `src/chat/` | The chat API every channel uses: decides whether a message is answered and gets the reply from the agent. |
| Channels | `src/whatsapp/`, `src/telegram/` | Message transport only: receive messages, identify the sender, call `chat::respond`, send replies. |
| Wiring | `src/main.rs` | Builds the pieces and starts them. |

Rules:

- A new capability goes into `store` + `tools`, never into an adapter. The HTTP API, the MCP server and the agent therefore always share the same inputs and outputs.
- List operations share one query model: `search`, `fields`, `page`, `per_page`, `sort` (`-` prefix = descending) plus resource filters. Responses are `{data, page, per_page, total}`.
- Field, sort and filter names are validated against per-resource whitelists (`src/store/resources.rs`); never interpolate user input into SQL.
- Money is stored as integer cents and exposed as BRL decimals.
- Tests live next to the code (`mod tests;` -> `tests.rs` in the module directory).

## Web and auth

- `src/web/` is a Backend-for-Frontend (RFC 10017 / BCP 212): server-rendered askama pages, a `__Host-` session cookie (HttpOnly, Secure, SameSite=Strict), server-side sessions stored as SHA-256, no tokens in the browser. State-changing requests pass the same-origin check.
- `/admin` is not a user: a single password from `ADMIN_PASSWORD` (unset disables it). Only the admin registers users; there is no self sign-up.
- `/api` and `/mcp` require an OAuth bearer token (`web/oauth.rs`): metadata (RFC 8414, RFC 9728), dynamic client registration (RFC 7591), authorization code + PKCE S256, public clients, rotating refresh tokens. Requests run as the user who approved the consent screen; `PUBLIC_URL` is the issuer.
- Every user-facing string goes through `locales/*.json`; both catalogs must have the same keys.

## Agent

- `src/agent/`: `llm.rs` (Ollama `/api/chat` client), `prompt.rs` (system prompt: role, rules, style, learning), `memory.rs` (long-term memory file), `mod.rs` (the loop).
- Per-chat history lives in SQLite (`store/conversation.rs`). After each turn only the user text and the final reply are kept; tool traffic is dropped. Past `max_history` turns, older turns are folded into a rolling summary.
- Context order is fixed for provider prompt caching: static system prompt (no variables) -> state (memory + summary) -> history -> final user message carrying the per-turn `<context>` block (time, sender, reply language). Never put variable data earlier; the context block is never stored in history.
- Each user's preferred language lives in `users.locale` (default `pt-BR`) and reaches the model as `reply_language`; their pronouns (`users.pronouns`, optional) reach it as `sender_pronouns`.
- The agent gets its own tools (memory, notes) up front; the application tools sit behind `tool_search` (regex terms, scored: exact name 10, name match 5, description matches up to 3; hits carry their schema) and `tool_use` {name, arguments}, which keeps the prompt small. MCP clients still get every tool listed.
- `tools::GUIDE` is the shared usage guide: the MCP server instructions and part of the agent's system prompt, so MCP clients and the WhatsApp agent work from the same context.
- Long-term knowledge lives in notes (`store/notes.rs`, one markdown note per topic, tools `note_list` / `note_read` / `note_write`). The memory (max 2000 chars, always in the prompt) is a short index linking notes as `[[slug]]`; links to missing notes are rejected.
- Memory and notes have a scope: `user:<id>` (private to one person) or `group:<chat>` (shared by a group chat). The tools take `scope: "user" | "group"` and the model decides; the default is the chat's own scope, and `group` does not exist in private chats. A group chat's prompt carries the group's memory, plus the sender's private memory in the per-turn context (`sender_memory`), with the rule never to reveal private memory in the group. Compaction maintains the chat's own scope only.
- Before old turns are compacted away, a maintenance round (`prompt::MAINTAIN`, memory and note tools only) saves durable facts into notes and refactors the memory into a clean index.
- Unregistered senders get a fixed reply from code, never the LLM.
- Each user has one phone per channel (`store/contacts.rs`); only phones confirmed with a 6-digit code identify a sender. Saving a phone sends nothing: the Verify button next to it saves that phone and sends the code through its channel (`chat::Outbox`). Telegram can only reach accounts that shared their phone with the bot (contact button, remembered in `telegram_shares`), so the user shares first, then verifies. Codes are typed on `/profile`.
- Photos (Telegram) reach the model as images on the final user message (`Agent::handle_photo`, the model must have vision); history keeps "[photo]" instead. A photo of a nota fiscal / NFC-e checks bought items off the shopping list with their prices, adds the ones not on it, leaves the rest pending and records one expense with the total (eval `evals_receipt_photo`, fixture `src/agent/fixtures/nfce.jpg`).
- Behaviour changes need an eval case in `src/agent/evals.rs` (expected tool calls, forbidden tools).

## Encryption

- `DB_KEY` (required, in `.env`) encrypts the whole database file with SQLCipher (AES-256, HMAC-SHA512 per page). Losing it loses the data; back it up apart from the database.
- On top of that, sensitive fields are encrypted in `auth` with keys derived from `DB_KEY`: `seal` (AES-256-GCM, random nonce) for values read back (phones, Telegram ids, conversation texts and summaries, memory, notes) and `mac` (HMAC-SHA256) as a blind index for lookups (phone keys, chat ids, scopes) and for short codes. Passwords are argon2id; random tokens are SHA-256.
- Read sealed columns with `store::unsealed`. Hand-written patches go through `target/debug/chatice sql < patch.sql` (DB_KEY and DB_PATH in the environment), which also offers `seal(x)` and `mac(x)` in SQL; `sqlite3` cannot open the file.

## Logging

- Never log message texts, replies, phones or chat ids: log sizes, user ids and `auth::mac(chat)[..12]`.
- Log every action with `tracing`: `info!` for success, `warn!` for recoverable failures, `error!` for failed turns. Use a constant message and put variable data in fields (`info!(tool = name, ms, "tool call")`).
- `tools::call` already logs every operation for the API, MCP and agent; do not log again in adapters.
- Tests assert on logs with `logging::capture::start()`.
