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

Copy `.env.example` to `.env` (git-ignored, loaded by mise) and set `DB_KEY`; the file explains each variable.

On the first visit the app asks for the admin account. The admin then, in `/admin`:

- registers the household members;
- picks the AI (Ollama for now), its model and API key, checked with a short question before it is kept;
- pastes the Telegram bot token from @BotFather, checked with Telegram before the bot starts.

The API key and the bot token are stored encrypted in the database and never shown again.

Telegram in a group: turn privacy mode off (`/setprivacy`) and add the group id to `ALLOWED_CHATS`.
Each person confirms their phone on `/profile` (share the contact with the bot, then type the code).

See [AGENTS.md](AGENTS.md) for the architecture and rules.
