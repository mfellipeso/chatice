# AGENTS.md

## Rules

- **English only.** Code, comments, docs, commit messages, test names and prompts. Sole exception: the non-English locale catalogs (`pt-BR.json`).
- **TDD is mandatory.** Write a failing test first, watch it fail, then make it pass. No production code without a test.
- **Idiomatic Go.** Standard library first (`net/http` mux, `log/slog`, `database/sql`); small packages, no interfaces with one implementation.
- **mise manages the project.** No Docker. Toolchain, env and tasks live in `mise.toml`:
  - `mise run test` - Go tests and the web app's `node --test`
  - `mise run lint` - `go vet`, gofmt check, oxlint
  - `mise run dev` - serve everything (needs `mise run build` once for the web app)
  - `mise run web` - Vite dev server with hot reload, `/api` proxied to the Go server
  - `mise run build` - web app into `src/internal/web/dist` (embedded) and `bin/chatice`
  - `mise run chat <username>` - talk to the agent in the terminal, without Telegram
  - `mise run evals` - agent evals against the AI set in `/admin` of the database at `DB_PATH` (costs API calls)
  - `mise run migrate -- [status|up|down]` - goose migrations in `src/internal/database/migrations`
- `.env` (git-ignored, loaded by mise; see `.env.example`) holds `DB_KEY` and plain settings. Never commit it. The AI's API key and the bot token are set in `/admin` and stored sealed in the database.
- Smoke runs use their own `DB_PATH`, so they never poll the real bot.

## Architecture

`src/cmd/chatice` wires everything (`serve`, `chat`, `migrate`, `sql`). Under `src/internal`, each layer depends only on the ones above it:

| Layer | Package | Responsibility |
|---|---|---|
| Base | `config`, `logging`, `crypto`, `i18n` | Env config; JSON logs; passwords, tokens, field encryption; texts the bots send on their own. |
| Domain | `domain` | Types every layer speaks (tool inputs and outputs, users, months). No I/O. |
| Repository | `database`, `repository` | SQLite and migrations; tables, queries and row mapping. No business rules. |
| Service | `service` | Rules and orchestration: accounts, household, memory, OAuth and `Tools`, the single operation registry. |
| Agent | `agent` | Prompt, tool loop, per-chat history and compaction; `Model` and the `Providers` catalog (Ollama first). |
| Chat | `chat` | The API every channel goes through: who the sender is, whether to answer, the reply; confirmation codes. |
| Channels | `telegram` | Transport only: receive, identify the sender, call `chat`, send. A new channel (WhatsApp) implements the same `chat` contracts. |
| HTTP | `handler`, `web` | Decode, call a service, encode. JSON API, OAuth, MCP and the embedded web app. |

- A new capability goes into `repository` + `service.Tools`, never into an adapter, so the API, MCP and the agent share the same inputs and outputs. `Tools.Call` logs every operation; adapters do not log again.
- Lists share one query model: `search`, `fields`, `page`, `per_page`, `sort` (`-` prefix = descending) plus resource filters; responses are `{data, page, per_page, total}`.
- Field, sort and filter names are checked against per-resource whitelists (`repository/resources.go`); input never reaches SQL as text.
- Money is stored as integer cents and exposed as BRL decimals.
- Tests live next to the code (`*_test.go`).

## HTTP and auth

- Backend-for-Frontend (RFC 10017): the browser holds an HttpOnly, SameSite=Strict session cookie (`__Host-` when `PUBLIC_URL` is https) and no tokens; sessions are stored server-side as SHA-256. `http.CrossOriginProtection` guards state-changing requests.
- Admins are household users with `users.admin`. The first visit to an app without one goes to `/admin/setup`, which makes it (once, atomically). Only admins register users; no self sign-up.
- `/admin` also sets the AI and the bot token (`settings` table, sealed). A new AI is checked with a short question (`agent.Check`) and a token with `getMe` before they are kept; the agent and the bot switch without a restart.
- `/mcp` (go-sdk) takes an OAuth bearer token: metadata (RFC 8414, RFC 9728), dynamic client registration (RFC 7591), authorization code + PKCE S256, rotating refresh tokens. Requests run as the user who approved the consent page; `PUBLIC_URL` is the issuer.

## Web app

- `web/`: Vite, React, TanStack Router (code-based routes in `router.tsx`) and TanStack Query (`api.ts`). Built into `src/internal/web/dist` and embedded with `go:embed`.
- Components: shadcn/ui on the ui-sdk base (style `ui-sdk-nova`, `@ui-sdk/react`) in `web/src/components/ui`, kept as the shadcn CLI writes them (`npx shadcn@latest add <name>`); restyle through the theme, not by editing them. Before touching a component, read `web/node_modules/@ui-sdk/react/docs/llms.txt` (then the component's page in `docs/components/`): compose with `render`, not `asChild`. Popups render in place, not in a portal, so they inherit the text styles around them. `theme.css` maps shadcn's variables (`--primary`, `--accent`, `--radius`…) to the `app.css` palette, which switches with `light-dark()` and the `color-scheme` meta (no `.dark` class). Icons: `lucide-react`. Feedback after an action (saved, created, failed) is a toast (`components/ui/toast`, through the `toast` toaster in `api.ts`).
- `app.css` sits in a cascade layer below Tailwind's utilities. Its class names must not be Tailwind utility names (`block`, `fixed`, `hidden`…): both would apply.
- Native platform where no component covers it (view transitions). Dates use the shadcn Calendar in a Popover; the month filter is a Popover with a month grid (`MonthPicker` in `ui.tsx`).
- Every user-facing string goes through `web/src/locales/*.json` (the bots use `src/internal/i18n/locales`); catalogs must have the same keys.

## Agent

- The context order is fixed for provider prompt caching: static system prompt (no variables) -> memory and summary -> history -> the final user message with the per-turn context (time, sender, reply language). Never put variable data earlier; the context block is never stored.
- After each turn only the user text and the final reply are kept. Past the history limit, a maintenance round saves durable facts into notes, then older turns fold into a rolling summary.
- The agent's own tools (memory, notes) are up front; the application tools sit behind `tool_search` and `tool_use`. `service.Guide` is shared by the agent prompt and the MCP instructions.
- Memory (short, always in the prompt) is an index of notes linked as `[[slug]]`; links to missing notes are rejected. Scopes: `user` (private) or `group` (shared by a group chat); private memory is never revealed in a group.
- Unregistered senders get a fixed reply from code, never the LLM.
- A person has one phone per channel; only phones confirmed with a 6-digit code identify a sender. Telegram can only reach accounts that shared their contact with the bot.
- Receipt photos (NFC-e) check items off the shopping list and record one expense (fixture `agent/testdata/nfce.jpg`).
- Behaviour changes need an eval case in `agent/evals_test.go`.

## Encryption

- No whole-file encryption. Sensitive fields use keys derived from `DB_KEY`: `crypto.Seal` (AES-256-GCM) for values read back (phones, Telegram ids, conversation texts, memory, notes) and `crypto.MAC` (HMAC-SHA256) as a blind index for lookups and for short codes. Passwords are argon2id; random tokens are stored as SHA-256.
- Hand-written patches: `bin/chatice sql < patch.sql` (`DB_KEY`, `DB_PATH` set), which adds `seal(x)` and `mac(x)` to SQL.

## Logging

- `log/slog` with a constant message and variable data in attributes: `slog.InfoContext(ctx, "tool call", "tool", name, "ms", ms)`. Info for success, warn for recoverable failures, error for failed turns.
- Never log message texts, replies, phones or chat ids: log sizes, user ids and keyed chat hashes.
- Tests assert on logs by pointing `slog.SetDefault` at a buffer.
