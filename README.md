<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
    <img src=".github/logo-light.svg" width="220" alt="chatice: a lucky cat in sunglasses holding a coin">
  </picture>
</p>

<h1 align="center"><b>chat</b>ice</h1>

<p align="center">Household finances over WhatsApp, with a web UI, an HTTP API and an MCP server.</p>

## Run

```sh
mise run dev     # web UI on /, admin on /admin, API on /api, MCP on /mcp, WhatsApp bot
mise run chat    # talk to the agent in the terminal
mise run test    # all tests
```

Secrets live in `.env` (git-ignored). See [AGENTS.md](AGENTS.md) for the architecture and rules.
