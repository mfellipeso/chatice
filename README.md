<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
    <img src=".github/logo-light.svg" width="220" alt="chatice: a lucky cat in sunglasses holding a coin">
  </picture>
</p>

<h1 align="center"><b>chat</b>ice</h1>

<p align="center">Household finances over WhatsApp and Telegram, with a web UI, an HTTP API and an MCP server.</p>

## Run

```sh
mise run dev     # web UI on /, admin on /admin, API on /api, MCP on /mcp, WhatsApp and Telegram bots
mise run chat    # talk to the agent in the terminal
mise run test    # all tests
```

Telegram: create a bot with @BotFather and set `TELEGRAM_BOT_TOKEN` in `.env`. To use it in a group, turn
privacy mode off (`/setprivacy`) and add the group id to `ALLOWED_CHATS` (the log prints it).

Secrets live in `.env` (git-ignored). See [AGENTS.md](AGENTS.md) for the architecture and rules.
