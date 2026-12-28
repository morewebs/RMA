# Connected apps

An app outside RMA, such as Cursor or Claude Code in a terminal, uses RMA
through `rma-mcp`. The user decides which apps may, and what each may do. RMA
sets no limit of its own.

## What the user sees

1. The app calls a tool for the first time. The call is refused, with a
   sentence that says where to allow the app.
2. RMA shows a card, "Cursor wants to use RMA". **Review** opens a dialog with
   one switch for each permission the app's setup asks for. All start on.
3. The answer counts from the app's next call. Nothing has to be restarted.

Settings > Connected apps lists every app. **Change** opens the same dialog.
**Remove** takes the app off the list, so it has to ask again.

| Where an app can be allowed | |
|---|---|
| RMA on that computer | yes |
| The account's other signed-in devices | yes, while the computer is online |
| A terminal on that computer | `rma-cli mcp-app allow <name>`, which asks for a typed yes |
| A phone paired by QR code | no |
| The app itself | no, not through `rma_cli_exec` and not through its raw `api` command |

## Permissions

| Id | What it lets an app do |
|---|---|
| `machines:read` | See your computers, Apps and projects |
| `chats:read` | Read your chats |
| `chats:create` | Start chats |
| `chats:prompt` | Send messages to chats |
| `chats:control` | Stop, change and delete chats |
| `chats:permissions` | Choose how much chats may do without asking |
| `approvals:answer` | Answer permission requests and questions for you |
| `cli:read`, `cli:write`, `cli:control` | See, change and manage everything else in RMA |

`--scopes` on the `rma-mcp` command line is the most an app can ask for. What
it may do is that and the user's answer together. Without the flag it asks for
everything. A setup that lists `chats:create` or `chats:control` also asks for
`chats:permissions`, because those two used to include it.

Without `chats:permissions`, an app cannot name a permission mode anywhere: a
new chat gets the App's default. It can still send messages to a chat that the
user set to Bypass permissions.

## What this does not protect against

The name is the one the app gives itself, and any program that runs as the
user can read RMA's own token and leave `rma-mcp` out. This is the user's say
over the apps they connect. It does not contain a hostile program.

## Versions

`rma-mcp` asks the daemon before every call. An older daemon that has no list
of apps gets every call refused, with a request to update RMA. An `rma-mcp`
from before this feature does not ask, so update both.

## Where it lives

- Daemon: `features/mcp_apps/`, stored in `features/mcp-apps/apps.json`.
- `rma-mcp`: `openremote-cli/src/mcp/policy.rs` (what is allowed) and
  `reach.rs` (which commands need more than their own permission).
- Console: `src/features/connected-apps/`.
