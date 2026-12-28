# @morewebs/rma

The terminal door into [RMA](https://github.com/morewebs/RMA) — desktop console, full CLI, and local stdio MCP server for the agent harnesses on this computer (Claude Code, Codex, grok, pi, opencode, agy, ACP).

```sh
npm install -g @morewebs/rma
rma          # launch the desktop GUI (falls back to rma-cli if headless/unavailable)
rma-cli      # full command-line interface for RMA
rma-mcp      # local stdio MCP server for Claude Desktop, Cursor, Codex, etc.
```

## Commands

### `rma` (Desktop GUI launcher)
Downloads and SHA-256-verifies the prebuilt desktop app on first run, then launches it and prints a reminder that `rma-cli` is the CLI. Whenever the GUI cannot launch (headless session, unsupported GUI platform, or spawn failure), `rma` automatically falls back to `rma-cli`.

```sh
rma --update     # move to the newest release, then start it
rma --version    # which release is cached or available
rma --where      # the path it would start
rma --help
```

### `rma-cli` (Command-Line Interface)
Full scriptable and human-friendly CLI for the local RMA daemon and Cloud-linked devices:

```sh
rma-cli status
rma-cli chat list
rma-cli chat new --app claude --workspace . --prompt "Fix failing tests" --wait 60
rma-cli chat read <id-or-prefix>
rma-cli approval list
rma-cli approval answer <decision_id> --choice allow
rma-cli --device <name> capabilities
rma-cli bot list
rma-cli daemon start | status | stop
rma-cli completions powershell
```

### `rma-mcp` (Local stdio MCP Server)
Connect any local MCP-compatible app (Claude Desktop, Cursor, Antigravity, Codex, etc.) directly to your local RMA daemon over stdio — no Cloud MCP or E2EE opt-out required:

```json
{
  "mcpServers": {
    "rma": {
      "command": "rma-mcp",
      "args": []
    }
  }
}
```

The first time an app uses it, RMA asks you what the app may do. Until you answer, the app can do nothing. Answer in RMA, or in a terminal with `rma-cli mcp-app allow <name>`. See [Connected apps](https://github.com/morewebs/RMA/blob/main/docs/mcp-apps.md).

Optional safety and toolset flags:
- `--read-only`: allow inspection only across all tools and `rma_cli_exec`.
- `--scopes machines:read,chats:read,chats:prompt,...`: the most an app can ask you for.
- `--allow-domains chats,approvals,devices` / `--deny-domains api,plugins`.
- `--toolsets core,bots,github` or `--toolsets all`.
- `--no-autostart`: connect only to an already-running RMA daemon.

Apache-2.0. Harness names and marks belong to their owners; RMA is not affiliated with them.
