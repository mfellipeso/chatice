<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
    <img src=".github/logo-light.svg" width="220" alt="chatice: a lucky cat in sunglasses holding a coin">
  </picture>
</p>

<h1 align="center"><b>chat</b>ice</h1>

<p align="center">Household finances for a couple over Telegram, with a web app, an HTTP API and an MCP server.</p>

## Run

Needs [mise](https://mise.jdx.dev) (it installs Go and Node).

```sh
mise install
mise run build          # web app + bin/chatice
mise run dev            # web on /, admin on /admin, API on /api, MCP on /mcp, Telegram bot
mise run web            # web app with hot reload on :5173 (API proxied to :3000)
mise run chat <user>    # talk to the agent in the terminal
mise run test           # all tests
```

`mise run dev` serves the last build of the web app; run `mise run build` once first.

## Configuration

Set in `.env` (git-ignored, loaded by mise).

| Variable | Default | |
|---|---|---|
| `DB_KEY` | — | Required. Derives the keys of the encrypted fields. Losing it loses them; back it up apart from the database. |
| `DB_PATH` | `chatice.db` | SQLite file. |
| `BIND` | `127.0.0.1:3000` | HTTP listen address. |
| `PUBLIC_URL` | `http://localhost:3000` | URL people use: OAuth issuer, MCP resource, `__Host-` cookie when https. |
| `ADMIN_PASSWORD` | — | Enables `/admin`, where users are registered. |
| `TELEGRAM_BOT_TOKEN` | — | From @BotFather; blank disables Telegram. |
| `ALLOWED_CHATS` | — | Comma-separated group chat ids the bot answers in (the log prints unknown ones). |
| `OLLAMA_BASE_URL` | `https://ollama.com` | Ollama or Ollama Cloud. |
| `OLLAMA_API_KEY` | — | |
| `OLLAMA_MODEL` | `deepseek-v4.1-flash:1017` | Needs tool calling (and vision for receipt photos). |
| `DEFAULT_LOCALE` | `pt-BR` | Language for people the bot does not know. |
| `LOG_DIR` | `logs` | Daily JSON log files. |
| `APP_ENV` | `dev` | Goes into every log line. |

Telegram in a group: turn privacy mode off (`/setprivacy`) and add the group id to `ALLOWED_CHATS`.
Each person confirms their phone on `/profile` (share the contact with the bot, then type the code).

See [AGENTS.md](AGENTS.md) for the architecture and rules.
