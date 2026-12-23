# The OpenRemote plugin protocol

How OpenRemote talks to a plugin's code. Two runtimes run in the daemon
and share one tool contract:

- **Process plugins** (`"runtime": "process"`): a program in the plugin's
  folder that OpenRemote starts and talks to over its stdin and stdout. It
  can give agents tools, answer its own views and take part in chats'
  turns. It runs as the user, not sandboxed.
- **WASM plugins** (`"runtime": "wasm"`): agent tools and hooks compiled to
  WebAssembly, run inside the daemon, sandboxed.

A harness is not part of this protocol. A plugin adds a harness through
the `harness` block of `openremote.json`, and its driver speaks the JSON
lines contract in [../harness-plugins.md](../harness-plugins.md): one
driver process per chat, started by the daemon. One plugin may carry
both: a `harness` block for its driver and an `entry` for its tools.
JavaScript plugins run in the console instead; [js-api.md](js-api.md) is
theirs. The hooks below reach them too, with the same params and answers.

Some parts of this page need a word in the plugin's `requires`
([authoring.md](authoring.md#requires)). An RMA whose copy of a part is not
finished does not know its word, and refuses a plugin that names it.

A plugin's manifest (`openremote.json`, described in
[authoring.md](authoring.md)) declares what it contributes. OpenRemote
reads it when the plugin is staged, shows it to the user for approval,
and keeps what the user approved in the plugin's install record. From
then on the record is what counts: the agent tools a chat lists come from
it, so listing them never starts a program, and the powers every call is
checked against are the record's. Editing `openremote.json` after install
grants nothing; a change waits for a new install and review.

This is protocol version **1**.

## Process plugins

### Framing

- JSON-RPC 2.0 messages, one per line: UTF-8 JSON, ended by `\n`. No
  `Content-Length` headers.
- stdout carries protocol messages and nothing else. A line that isn't JSON
  is dropped with a note on OpenRemote's stderr.
- stderr is the plugin's log: each line appears on OpenRemote's stderr as
  `plugin <id>: <line>`, cut at 2000 characters.
- A line may be up to 16 MiB (a tool result can carry pictures).
- Both sides send requests (with an `id`), answers (with the same `id`
  and `result` or `error`) and notifications (no `id`, no answer).
- **When stdin closes, OpenRemote is gone: exit.** This is what keeps a
  plugin from outliving the daemon if the daemon is killed.

### The program

The program is the manifest's `entry`: a file inside the plugin's own
folder (a per-system override may name another file there for Windows,
macOS or Linux). It is checked when the plugin is staged and again before
every start, after every link is followed, so it can't point outside the
folder. A program found on PATH, such as `node` or `python`, is refused:
ship a compiled program, or a launcher inside the folder, for each system
you support.

### Lifecycle

- One program per plugin per machine, started the first time something
  needs it: an agent's tool call, one of its views asking it something, a
  hook it declared, or one of its actions. Nothing starts at install. At
  boot only two things start a program: `"start": "boot"` in its
  `contributes`, about 5 seconds after the daemon (and again when the user
  turns it on or saves its settings, and after an update), and an event that is
  still waiting for its answer ([Delivery](#delivery)).
- It is started only while the plugin is on, its install record holds
  `run_programs` (a process plugin always declares it), and every setting
  marked `required` is set. Otherwise the call fails and says which
  settings to set, under Settings > Plugins.
- It runs in the plugin's folder. Its environment is **not** the daemon's:
  it is cleared, then given only these variables, when the daemon has
  them (names matched without regard to case):
  - `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `TMPDIR`, `LANG`,
    `LC_ALL`, `LC_CTYPE`, `TZ`, `XDG_RUNTIME_DIR`;
  - on Windows, `USERPROFILE`, `USERNAME`, `HOMEDRIVE`, `HOMEPATH`,
    `SystemRoot`, `SYSTEMDRIVE`, `windir`, `ComSpec`, `PATHEXT`, `TEMP`,
    `TMP`, `APPDATA`, `LOCALAPPDATA`, `ProgramData`, `ProgramFiles`,
    `ProgramFiles(x86)`, `ProgramW6432`, `CommonProgramFiles`,
    `CommonProgramFiles(x86)`, `NUMBER_OF_PROCESSORS`,
    `PROCESSOR_ARCHITECTURE`, `OS`;

  and OpenRemote's own:
  - `OPENREMOTE_PLUGIN_ID`: its id, `name@marketplace` (with
    `~<project>` for a project install);
  - `OPENREMOTE_PLUGIN_ROOT`: the folder it runs from;
  - `OPENREMOTE_PLUGIN_DATA`: a folder of its own for what it keeps,
    private to the user.

  A plugin that declares `contributes.start` also gets `CODEX_HOME`,
  `CLAUDE_CONFIG_DIR`, `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and
  `NO_PROXY`. A proxy's address can hold a password, so the review says so.

  For any other plugin a proxy, and for every plugin a certificate setting
  or any other variable, is not passed: make it a setting.
- Its settings, secrets included, reach it in `initialize` and in
  `settings/changed`, never on the command line or in the environment.
  OpenRemote never logs them.
- OpenRemote stops the program when the plugin is turned off, updated or
  removed, and when the daemon exits ([`plugin/shutdown`](#pluginshutdown-openremote-to-plugin)).
  The next need starts it again.
- A program that stops by itself is started again at the next need, after
  a pause: 1 s, then 2 s, 4 s and so on up to a minute while it keeps
  stopping within a minute of starting. Calls during the pause fail with a
  message that says when it starts again.
- A plugin installed for one project in its repo runs from a private
  snapshot of the files the user reviewed, not from the repo. If the
  repo's copy changes, a running program is stopped and the plugin stays
  off for that project until it is reviewed again.

### `initialize` (OpenRemote to plugin)

The first call. Answer within 20 seconds.

```json
{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
  "protocol": 1,
  "openremote": "0.4.0",
  "plugin": {
    "id": "toy-harness@local",
    "name": "toy-harness",
    "version": "0.2.0",
    "root": "/home/me/.openremote/plugins/local/toy-harness",
    "data": "/home/me/.openremote/plugin-data/toy-harness@local",
    "shared_data": "/home/me/.openremote/plugin-shared/toy-harness@local",
    "scope": "machine"
  },
  "powers": ["agent_tools", "run_programs"],
  "settings": {"greeting": "Hello", "token": "..."},
  "platform": "linux"
}}
```

- `scope` is `global`, `machine`, `project_local` or `project`.
- `powers` are the ones in the install record: what the user approved.
- `settings` holds every declared setting that has a value (set by the
  user, else its default). Secrets are included.
- `platform` is `windows`, `macos` or `linux`.
- `data` is this install's own folder. `shared_data` is one folder for every
  install of the plugin on this computer, whatever its scope: a plugin
  installed for three projects can keep one server there. Several programs
  may use it at once, so lock what must not be shared. It goes only with the
  last install.

Answer with the protocol version you speak, and in `accepts` what else you
handle:

```json
{"jsonrpc": "2.0", "id": 1, "result": {"protocol": 1, "accepts": ["redelivery", "shutdown"]}}
```

| Word | Means |
|---|---|
| `redelivery` | A `chat/turn_end` may be sent again after it was already written to you: you tell a repeat by its `event.id`. |
| `shutdown` | You answer `plugin/shutdown`. |

`accepts` may be left out, and a word OpenRemote does not know is ignored.
An answer naming another version, or none, stops the program with an
error the user sees.

### `plugin/shutdown` (OpenRemote to plugin)

Sent, to a plugin that accepts `shutdown`, before its program is stopped:

```json
{"jsonrpc": "2.0", "id": 21, "method": "plugin/shutdown", "params": {
  "reason": "removed", "grace_ms": 60000, "delete_data": false
}}
```

| `reason` | When | `grace_ms` |
|---|---|---|
| `exit` | The daemon is exiting. All plugins share this time. | 5,000 |
| `disabled` | The user turned the plugin off. | 15,000 |
| `updated` | Another version, or a restart, replaces this program. | 15,000 |
| `removed` | The user removed the plugin. | 60,000 |

- Answer `{}` once you are done. OpenRemote then closes stdin, and kills the
  program if it is still there when `grace_ms` is over. `grace_ms` is the
  whole time, exit included.
- `delete_data` is true only with `removed`, when the user chose to delete
  what the plugin kept. OpenRemote deletes `data` itself, and `shared_data`
  when no other install of the plugin is left. Stop whatever still has files
  open there, and delete what you keep elsewhere.
- For `disabled` and `removed`, a plugin that declares `contributes.start` and
  is not running is started to be told, since what it started may be. One that
  was off already when it is removed was told then, and is started only when
  `delete_data` is true.
- `disabled` is also the reason when a project's copy of the plugin changed and
  waits for a new review.
- A plugin that does not accept `shutdown` has its stdin closed, then one
  second, then it is killed.
- It is a courtesy, not a promise: a crash or a power cut sends nothing. Keep
  what matters on disk as you go.

### `status` (plugin to OpenRemote, notification)

What the plugin's settings page and its row under Plugins show about it:

```json
{"jsonrpc": "2.0", "method": "status", "params": {
  "state": "working", "title": "Installing", "detail": "Python packages", "progress": 0.4,
  "link": {"url": "https://example.com/device", "label": "Sign in", "code": "ABCD"},
  "actions": ["cancel"]
}}
```

- `state` (`needs_setup`, `working`, `ready`, `error` or `off`) and `title`
  are required. The rest may be left out.
- `title` is cut at 80 characters and `detail` at 300. `progress` is 0 to 1.
  `link.url` must be https; `link.code` is a code to type there.
- `actions` are ids from `contributes.actions` that belong to this moment.
  They show beside the status, whatever their `show_when` says.
- Each one replaces the last. Send at most 4 a second: OpenRemote keeps the
  newest and may skip those between. It is forgotten when the program stops.
- Asking for the status never starts the program.

### `action/run` (OpenRemote to plugin)

The user pressed one of the plugin's `contributes.actions`, and confirmed it
if it has a `confirm`:

```json
{"jsonrpc": "2.0", "id": 22, "method": "action/run", "params": {"id": "install"}}
```

Answer within 60 seconds with `{}` or `{"message": "a line for the user"}`. An
error's message is shown as the reason it failed. Longer work answers at once
and goes on telling through `status`. The program is started if it is not
running, and only a declared id is ever sent.

### `settings/changed` (OpenRemote to plugin, notification)

The user saved new values. Same shape as `initialize`'s `settings`:

```json
{"jsonrpc": "2.0", "method": "settings/changed", "params": {"settings": {"greeting": "Hi"}}}
```

### `log` (plugin to OpenRemote, notification)

```json
{"jsonrpc": "2.0", "method": "log", "params": {"level": "info", "message": "ready"}}
```

The line lands on OpenRemote's stderr as `plugin <id> [<level>]:
<message>`, cut at 2000 characters. Never log secrets. Any other
notification a plugin sends is noted on stderr and otherwise ignored.

### Agent tools: `tools/call` (OpenRemote to plugin)

A chat's agent called one of the tools the plugin's install record
declares. The agent sees each tool on the chat's `openremote` MCP server
as `<plugin name>__<tool name>` (two underscores); the plugin is called
with its own tool name.

```json
{"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {
  "name": "word_count",
  "arguments": {"text": "one two three"},
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": "claude-opus-5-5"}
}}
```

`chat.workspace` is null for a chat in no project. `chat.harness` and
`chat.model` (null when the chat uses its harness's default) say what the
asking chat runs, so a tool that starts a chat can start it alike. Answer with an MCP tool
result:

```json
{"jsonrpc": "2.0", "id": 7, "result": {
  "content": [
    {"type": "text", "text": "3 words, 1 line, 13 characters"},
    {"type": "image", "data": "<base64>", "mimeType": "image/png"}
  ],
  "isError": false
}}
```

- `content` items are MCP's: `text` (`text`) and `image` (`data` in
  base64, `mimeType`). Other MCP content types pass through as they are.
- A plain string `result` is taken as one text item.
- A tool that failed in a way the agent should read answers a result with
  `"isError": true`. A JSON-RPC `error` reaches the agent as an error
  result too, prefixed with the plugin's name.
- The call waits for the tool's `timeout_secs` from the manifest (1 to
  600), else 120 seconds; then the agent is told it timed out.
- Only plugins whose record holds `agent_tools` (any plugin with tools
  does) offer tools, and a chat gets only the plugins it rides: every
  Global and Machine plugin, and the plugins installed for the chat's own
  project.
- Every call is approved like any other MCP tool call: the chat's
  permission mode decides whether the user is asked. A tool's
  `read_only` flag reaches the agent as MCP's `readOnlyHint`. It skips that
  approval only in Pi and Grok. In Grok, which cannot ask, a tool without it
  runs only in the auto and bypass permission modes: in the others RMA denies
  the call itself, with a reason the agent reads, and sends no
  `chat/tool_start`.

### Turn hooks

A plugin that declares `contributes.hooks`
([authoring.md](authoring.md#hooks)) is sent these for the chats it rides:
every chat on the machine for a Global or Machine plugin, the project's
chats for a project's. To a process plugin they are JSON-RPC requests; a
WASM plugin gets them through [`or_hook`](#hooks-or_hook) and a JavaScript
plugin through [`openremote.hooks`](js-api.md#hooks). Hooks run on the
machine that runs the chat.

#### `chat/turn_start` (OpenRemote to plugin)

A message that opens a turn is about to go to the App.

```json
{"jsonrpc": "2.0", "id": 9, "method": "chat/turn_start", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": null},
  "turn": 3,
  "text": "what the user wrote",
  "origin": null,
  "kind": "message",
  "can_add_context": true
}}
```

- `kind` is `message` unless the plugin also declares one of the
  [turn kinds](#turn-kinds).
- `can_add_context` is false when this App has no way to take context with
  this input. An answer's `context` is then dropped, so skip the work of
  finding some.
- `origin` is null for the user's own message. For one another agent sent
  it is `{"kind": "agent", "chat", "title"}`, with `report` or `note` set
  to true when it is a worker's report or note.
- `text` is cut at 100,000 characters.

Answer with the context to add, or `{}` to add nothing:

```json
{"jsonrpc": "2.0", "id": 9, "result": {"context": "Last week the user chose Postgres."}}
```

OpenRemote appends it to the message the App receives, inside
`<rma-plugin-context plugin="name">` ... `</rma-plugin-context>`. It is not
stored or shown in the transcript, but it stays in the App's own
conversation.

- Sent once for the message that opens a turn. Not for empty text or a
  command OpenRemote runs itself. A slash command, a message steered into a
  running turn and an answer to a question go only to a plugin that asked
  for that kind.
- All plugins together have 8 seconds, starting the program and
  `initialize` included. A late or failed reply is dropped and the message
  goes without it. A program that is still starting carries on, so it is
  there for the next turn.
- Each plugin gets at most 4,000 characters and all of them together 8,000,
  or 4,000 for Apps that take the prompt on the command line. The rest is
  cut off.
- Messages of one chat reach the App in the order they were sent. An
  interrupt or stop while the hooks run sends nothing to the App.

#### `chat/turn_end` (OpenRemote to plugin)

A turn closed.

```json
{"jsonrpc": "2.0", "id": 10, "method": "chat/turn_end", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": null},
  "turn": 3,
  "outcome": "completed",
  "origin": null,
  "user": "what the user wrote",
  "assistant": "what the agent replied",
  "event": {"id": "0b0f3c1e-5b0e-4f5e-9a53-0f6f5f0f7d11", "at": 1766500000000, "attempt": 1}
}}
```

- `event.id` names this one turn end, the same each time it is sent. `at` is
  when the turn closed, in milliseconds since 1970, which can be long before
  it arrives. `attempt` counts from 1. See [Delivery](#delivery).
- `turn` is not unique: a chat that is rewound uses its numbers again.
- `outcome` is `completed`, `interrupted` or `failed`.
- `origin` is null for the user's own words. When another agent sent the
  turn's message it is that agent's object, as in `chat/turn_start`.
- `user` and `assistant` are the turn's messages from the stored
  transcript, several joined by a blank line, each side cut at 100,000
  characters. OpenRemote's hidden notes, bot briefs and plugins' context
  are not in them. `user` is empty for a turn the App began by itself, such
  as when a background command finished.
- Not sent for a turn a slash command opened, unless the plugin declares
  `turn_command`, or for one with no messages.
- Answer `{}` within 60 seconds, once you have stored what you need: that
  answer is what tells OpenRemote not to send it again.

Neither is sent at the Direct integration level. Chats in an App's own
terminal have [rules of their own](#chats-in-an-apps-own-terminal).

#### Turn kinds

Three more names for `contributes.hooks` (feature word `turn_kinds`). They are
not methods: each adds a kind of input to `chat/turn_start`, `chat/turn_end`
or both, whichever the plugin declares beside it.

| Hook | `kind` | What it adds |
|---|---|---|
| `turn_command` | `command` | A slash command that carries words for the agent: a skill, a custom command, a built-in such as `/review`. A command that only drives the App (`/clear`, `/compact`, `/model`) is never told. |
| `turn_steer` | `steer` | A message sent into a turn that is running. |
| `turn_answer` | `answer` | An answer to a question the agent asked, or a yes or no to its plan. A skipped question and a tool's approval are never told. |

`chat/turn_start` then says which, with one more field for two of them:

```json
{"kind": "command", "text": "/review the diff", "can_add_context": true,
 "command": {"name": "review", "args": "the diff"}}

{"kind": "answer", "text": "Which db?\nPostgres", "can_add_context": true,
 "question": {"tool": "AskUserQuestion", "items": [{"question": "Which db?", "answers": ["Postgres"]}]}}
```

- An answer the App marks as secret has `"answers": []` and `"secret": true` on
  its item, and is not in `text`.
- Context for a command goes beside it, never into its words: a command's
  arguments can end up in a shell line.
- A steered message waits 2 seconds at most, and an answer does not wait at
  all. Context that comes later goes with the turn's next tool result, or is
  dropped when there is none.
- A message steered in just as a turn ends opens the next turn instead. It
  may then be told twice, as `steer` and as `message`.

`chat/turn_end` gains `kind` (`message` or `command`: what opened the turn) and
`parts`, for a plugin that declares any of the three:

```json
{"kind": "message", "parts": [
  {"kind": "message", "text": "set up the database", "origin": null},
  {"kind": "answer", "question": "Which db?", "text": "Postgres", "origin": null},
  {"kind": "steer", "text": "use port 5433", "origin": null}
]}
```

- `parts` is what went to the agent, in order: messages, and the kinds the
  plugin declared. Together they are cut at 100,000 characters.
- `user` and `assistant` stay as they are, so answers are in `parts` alone.
- A secret answer has `"text": ""` and `"secret": true`.

### Chat hooks

#### `chat/deleted` (OpenRemote to plugin)

The user deleted a chat the plugin had heard of (hook `chat_deleted`, feature
word `chat_deleted`).

```json
{"jsonrpc": "2.0", "id": 14, "method": "chat/deleted", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": null},
  "deleted_at": 1766500000000,
  "event": {"id": "5a2a4c0b-6f0a-4b0c-8a59-9f3b1e2d7c44", "at": 1766500000000, "attempt": 1}
}}
```

- Answer `{}` within 60 seconds once it is done or safely noted for later. Any
  error, or no answer, has it sent again.
- No `chat/turn_end` of that chat comes after it: those still waiting are
  dropped.
- Sent by the computer that ran the chat, on whichever device it was deleted,
  and at the Direct integration level too. `workspace` may be gone by now.
- Only a real deletion sends it. Archiving a chat, moving it to another project
  or App, signing out and removing a device do not. A private chat can only be
  archived, so it never sends one.

#### `chat/rewound` (OpenRemote to plugin)

The user took a chat back to before one of its turns (hook `chat_rewound`, also
covered by the feature word `chat_deleted`).

```json
{"jsonrpc": "2.0", "id": 15, "method": "chat/rewound", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": null},
  "from_turn": 3,
  "event": {"id": "c3f0b1f4-1c57-4f4c-9b0e-64f2b0a4c9d2", "at": 1766500000000, "attempt": 1}
}}
```

- `from_turn` is the first turn undone: it and every later one are gone from
  the chat. The next turn takes its number, so drop what you kept for turns
  from `from_turn` on whose `event.at` is before this one's.
- Answered and repeated like `chat/deleted`. The `chat/turn_end` of an undone
  turn that was still waiting is dropped.

### Delivery

`chat/turn_end`, `chat/deleted` and `chat/rewound` are written to disk before
they are sent, so they outlive a crash of the plugin or the daemon and a plugin
that is turned off for a while. The other hooks are asked once: nobody waits
for a late answer.

| | Sent again | Given up after |
|---|---|---|
| `chat/deleted`, `chat/rewound` | Until answered with a result, at pauses that grow to an hour. Declaring the hook says a repeat does no harm. | 90 days |
| `chat/turn_end` | If it never reached the program. Once it did, only for a plugin that accepts `redelivery`. | 8 tries or 14 days |

- One chat's events come in order, each after the one before it was answered or
  given up. Different chats' may come side by side.
- A repeat has the same `event.id` and the next `attempt`. There is no
  exactly-once: a program that stops between its work and its answer is asked
  again.
- A turn cut off by a crash of the daemon is sent as `interrupted` after the
  restart, with the words that were kept.
- `-32601` and `-32602` end a `chat/turn_end`: it would fail the same way again.
- A WASM or JavaScript plugin has no `initialize` to accept `redelivery` in, so
  its `turn_end` is never repeated once its code began on it.
- At most 1,000 events wait for one plugin; the oldest go first. Removing the
  plugin drops them all.

### Chats in an App's own terminal

A plugin with `"terminal_chats": true` at the top of `openremote.json` can hear
chats the user has in an App's own terminal. It hears none until the user turns
that on for this plugin, and an update never turns it on.

- `chat` then holds `"terminal": true`, and `chat.id` is `native-` and more, not
  a UUID: take ids as plain text.
- `chat/turn_start`, `chat/turn_end` and the plugin's tools are what reaches a
  terminal, as far as the App allows. Grok cannot take context with a prompt
  there, so `can_add_context` is false.
- A turn is told once, and only turns from after the user turned it on.
- A terminal chat never sends `chat/deleted` or `chat/rewound`: its file is the
  App's own.
- Nothing is sent at the Direct integration level.

### Tool hooks

Three more names for `contributes.hooks`, all JSON-RPC requests with the same
`chat` object. The App waits for each answer, so they are short: all plugins
together have 6 seconds for a tool call. A late or failed reply is dropped and
the call goes on as it was. Not sent at the Direct integration level or for
chats in an App's own terminal.

#### `chat/session_start` (OpenRemote to plugin)

```json
{"jsonrpc": "2.0", "id": 11, "method": "chat/session_start", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "codex", "model": null},
  "source": "startup"
}}
```

- Sent only when the chat's agent has plugins' tools: in Claude Code, Codex
  (not on a ChatGPT plan), OpenCode, Pi 0.99.0 and later, and Grok when the
  chat runs from [RMA's agent file](authoring.md#hooks).
- Sent once per conversation, before the message that is the first to go to
  it. A message the user stopped does not count: the next one asks again. Nor
  is a plugin asked about a message it sends itself. `source` is `startup`,
  `resume` (the chat had begun before the plugin or this daemon), `clear` or
  `compact`.
- Answer `{"context": "..."}` or `{}`. The context goes with that message under
  the limits of `chat/turn_start`. It is asked for again after a compaction, in
  all five Apps. A conversation compacted in the middle of a turn gets it with
  the next tool result when a plugin on the chat declares `tool_end`, and else
  with the next message. A subagent never gets it.

#### `chat/tool_start` (OpenRemote to plugin)

```json
{"jsonrpc": "2.0", "id": 12, "method": "chat/tool_start", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "codex", "model": null},
  "turn": 3,
  "call": "call_1",
  "tool": {"name": "exec_command", "kind": "shell", "input": {"command": "npm test"}}
}}
```

- `tool.name` is the App's own. `tool.kind` is `shell`, `read`, `search`,
  `fetch`, `edit`, `mcp` or `other` in every App. An MCP call is named
  `mcp__<server>__<tool>`, with every `-` as `_` in Codex and Pi, so compare
  names with `-` and `_` taken as the same. In Grok `tool.input` is that tool's
  own input. In OpenCode the name is `<server>_<tool>`, called from the agent's
  `execute` script, which is itself a call of kind `other`.
- `tool.input` is what the App sent, with `command`, `path`, `url` and
  `pattern` under those names whatever the App calls them. Each is there only
  when the App's call has one: `apply_patch` names its files inside its text.
- `tool.agent` (`{"id", "type"}`) is there for a subagent's call, in every App
  that says so.
- Answer `{"deny": "why"}` to stop the call, or `{}`. The first plugin to deny
  wins. There is no answer that approves a call.

#### `chat/tool_end` (OpenRemote to plugin)

The params of `chat/tool_start`, with `output` (text, empty when the App gave
none), `is_error` and `can_replace`. Answer any of:

- `{"output": "..."}`: what the agent reads in the output's place. Ignored
  when `can_replace` is false. The transcript keeps the tool's own output, up
  to 256 KB of it. In Codex an empty text becomes `(no output)`.
- `{"context": "..."}`: text the agent reads after the result, whatever
  `can_replace` says. All plugins together have 4,000 characters for one
  result. The transcript does not show it. After a failed call in OpenCode it
  is the end of the error's text.

`can_replace` is false for:

- a result with a picture in it, whose text alone is in `output`;
- a failed call in Claude Code and OpenCode;
- a list of files in Claude Code (Glob, and Grep unless it is asked for lines
  or counts), which is one name per line in `output`;
- an output longer than 8 MB in Claude Code, of which `output` is only the head;
- a call the agent's own script made in Codex (`call` starts with `exec-`):
  Codex would make the script fail. Most current Codex models use tools only
  through such scripts, so there a plugin cannot shorten output;
- a result whose text RMA does not find, which is JSON in `output`.

Grok takes pictures off some MCP results without saying so. Such a result looks
like plain text here, and replacing it drops its pictures. In Pi and OpenCode, a
call made by the agent's own script sends `chat/tool_start` alone: the script
reads the whole result.

Plugins are asked one after the other, each given the output the one before it
left.

#### A plugin's tools in each App

Text that tells the agent to call a plugin's tool should name it as that App
does: `mcp__openremote__<plugin>__<tool>` in Claude Code, the same with `-` as
`_` in Codex and Pi, `openremote__<plugin>-<tool>` through `use_tool` in Grok
(which takes no second `__`), and `tools.openremote["<plugin>__<tool>"]` inside
`execute` in OpenCode.

### `call/cancelled` (OpenRemote to plugin, notification)

```json
{"jsonrpc": "2.0", "method": "call/cancelled", "params": {"id": 7}}
```

Nobody waits any more for the `tools/call` with this `id`: the user stopped the
agent, or its time is up. Stop the work if you can. An answer that still comes
is ignored.

### Views: `ui/request` (OpenRemote to plugin)

A view's page asked the plugin's program something, through the daemon's
`POST /plugins/{id}/request`:

```json
{"jsonrpc": "2.0", "id": 12, "method": "ui/request", "params": {"name": "hosts", "params": {}}}
```

Answer with whatever JSON the view expects. The call waits 60 seconds:
work that takes longer answers at once and lets the page ask how it is
going (the Worktrunk plugin's jobs do this). The page is a `sidebar` view
or a composer button's page, run in the console's sandboxed frame; it
asks with `openremote.program.request(name, params)` ([js-api.md](js-api.md)).

### Calls to OpenRemote (plugin to OpenRemote)

A plugin can ask OpenRemote for a few things, each only with a power in
its install record. The power is checked before anything else; a call
without it fails with `-32003`. These are the same calls, behind the same
check, that a JavaScript plugin's frame reaches through the console.

| Method | Power | Params | Result |
|---|---|---|---|
| `chats/list` | `read_chats` | | `{"chats": [{"id", "title", "harness", "model", "status", "workspace", "updated_at"}]}` |
| `chats/read` | `read_chats` | `{"chat"}` | `{"text"}`: the chat's messages, oldest first |
| `chats/start` | `agent_tools` | `{"harness", "workspace"?, "model"?, "effort"?, "prompt"?}` | `{"chat"}` |
| `chats/prompt` | `agent_tools` | `{"chat", "text"}` | `{"queued": true}`: sent now, or after the running turn |
| `chats/stop` | `agent_tools` | `{"chat"}` | `{"stopped": true}` |

- `harness` is required for `chats/start`; `workspace` is an absolute
  folder on this machine.
- A plugin installed for one project reaches only that project's chats:
  `chats/list` lists only them, the others answer `-32003`, and
  `chats/start` starts in the project's folder when no workspace is named
  and refuses a folder outside it.
- A chat a plugin starts runs on this machine with the harness's default
  permissions: a plugin can't grant a chat more than one the user starts
  gets.

### Errors

Standard JSON-RPC codes, plus OpenRemote's own:

| Code | Meaning |
|---|---|
| `-32601` | No such method. |
| `-32602` | Bad params. |
| `-32000` | The call failed (its message says why). From OpenRemote: the plugin stopped, or OpenRemote is stopping. |
| `-32003` | From OpenRemote: the plugin lacks the power for that call, or the chat is outside its project. |

A call to the plugin that runs past its time limit fails as a timeout,
which the agent reads as an error result.

## WASM plugins

A WASM plugin is a WebAssembly module whose exports OpenRemote calls for
each agent tool call and each hook. It runs inside the daemon on an interpreter,
sandboxed: it sees its own memory and the host functions its powers
grant, nothing else. There is no WASI: no files, no environment, no clock,
no sockets. Each call runs on a fresh instance, so nothing carries over
between calls or chats but what it puts in its [storage](#storage).

### The module

Exports:

- `memory`: its linear memory.
- `or_alloc(len: i32) -> i32`: reserve `len` bytes, return where.
- `or_call(ptr: i32, len: i32) -> i64`: run one tool call. The input is
  `len` bytes of JSON at `ptr`. Return `(out_ptr << 32) | out_len`: where
  the answer's JSON lies in memory.
- `or_hook(ptr: i32, len: i32) -> i64`: answer one hook, packed the same way.

The review refuses a module that doesn't compile, or doesn't export the
first two and what it declares: `or_call` for tools, `or_hook` for hooks. A
module with neither still exports `or_call`.

The input of `or_call`:

```json
{
  "tool": "slugify",
  "arguments": {"text": "Hello, World"},
  "settings": {"separator": "-"},
  "chat": {
    "id": "2320d324-...",
    "workspace": "/home/me/code/site",
    "harness": "claude",
    "model": "claude-opus-5-5"
  }
}
```

`settings` holds the plugin's declared settings (set, else default),
secrets included. The answer is an MCP tool result, as for process
plugins (`{"content": [...], "isError": false}`); a plain JSON string is
taken as one text item.

### Hooks: `or_hook`

With hooks in its `contributes` (feature word `wasm_hooks`), the module is
called for each:

```json
{"hook": "turn_start", "params": {"chat": {"id": "..."}, "turn": 3, "text": "..."}, "settings": {}}
```

- `hook` is the name from `contributes.hooks`. A steer, a command or an answer
  comes as `turn_start` with its `kind`.
- `params` are those of the hook's method above (`chat/turn_start` for
  `turn_start`, `chat/deleted` for `chat_deleted`), and the answer is that
  method's bare result: `{"context": "..."}`, `{"deny": "..."}`,
  `{"output": "..."}` or `{}`.
- A trap, a call that runs out of fuel or time, or an answer that isn't JSON is
  no answer, as an error is from a process plugin.
- The time limits are the hook's own. `turn_start`, `session_start`,
  `tool_start` and `tool_end` have four places to run in that tools do not
  share, so a slow tool cannot hold them up.

### Host functions

Imported from the module `openremote`. A module may import only what its
powers grant: the review refuses one that imports more (WASI included),
and at run time the network functions are linked only when the install
record holds `network`.

| Import | Signature | Power | Does |
|---|---|---|---|
| `log` | `(ptr: i32, len: i32)` | none | A line on OpenRemote's stderr (up to 4096 bytes). |
| `http` | `(ptr: i32, len: i32) -> i32` | `network` | One HTTP request; returns the answer's length. |
| `storage` | `(ptr: i32, len: i32) -> i32` | none | One storage operation; returns the answer's length. Feature word `wasm_hooks`. |
| `take` | `(ptr: i32, len: i32) -> i32` | none | Copy the last answer, of `http` or `storage`, into memory at `ptr`; returns bytes copied. Before `wasm_hooks` it needed `network`. |

`http`'s request, JSON at `ptr`:

```json
{"method": "GET", "url": "https://api.example.com/v1/items", "headers": {"accept": "application/json"},
 "body": "optional text", "content_type": "application/json"}
```

The answer (reserve `len` bytes with your allocator, then `take` them):

```json
{"status": 200, "headers": {"content-type": "application/json"}, "body": "..."}
```

A body that isn't UTF-8 comes as `body_base64` instead. A request that
can't be made answers `{"error": "..."}`.

- Requests go through the daemon's own HTTP client to http and https
  addresses **on the public internet only**. The host is looked up once,
  and the request is refused if any address it gives is not public:
  `localhost` and `*.localhost`, loopback, private (10/8, 172.16/12,
  192.168/16), link-local (such as a cloud's metadata service at
  169.254.169.254), carrier-grade NAT (100.64/10), unspecified,
  broadcast, multicast, documentation, benchmarking (198.18/15), the
  192.0.0/24 and 0/8 blocks, 240/4, and on IPv6 loopback, unique local
  (fc00::/7), link-local, site-local, and mapped, compatible, NAT64 and
  6to4 forms of a non-public IPv4 address.
- The connection goes to the very address that was checked (a second
  lookup can't move it), TLS still checks the host's name, and redirects
  are never followed: a redirect comes back as its own answer.
- The module can't set `Host`, `Content-Length`, `Transfer-Encoding`,
  `Connection`, `Upgrade`, `TE`, `Trailer`, `Keep-Alive` or the proxy
  headers.
- 16 requests per call, each within 30 seconds and within the call's
  deadline, an answer up to the client's body limit.

#### Named addresses

A plugin with `hosts` in its manifest (feature word `network_hosts`,
[authoring.md](authoring.md#hosts)) is held to them, and may name this
computer:

- a request goes only to an address in the list or under it, or to one the
  user typed into a text setting;
- a listed `localhost`, `127.0.0.1` or `[::1]` is reached at the port it names,
  without a lookup. Every other listed name must still be a public address;
- the daemon's own port, and link-local addresses unless the user typed that
  very address, are always refused;
- a path with a `.` or `..` part, plain or as `%2e`, is refused.

The last two hold with or without a list.

#### Storage

`storage` takes `{"op", "key", "value"}` as JSON at `ptr`. Its answer is read
with `take`:

| `op` | Takes | Answers |
|---|---|---|
| `get` | `key` | `{"value": ...}`, null when there is none |
| `set` | `key`, `value` (any JSON) | `{}` |
| `delete` | `key` | `{}` |
| `keys` | | `{"keys": [...]}` |

What cannot be done answers `{"error": "..."}`. A plugin keeps up to 256 keys,
64 KiB for each value and 1 MiB in all, on this computer only. Calls that run
side by side see each other's writes, and the last one wins. It is not for
secrets: those are settings. It goes with the plugin when the user chooses to
delete its data.

### Limits

- About two billion instructions of fuel per call: a few seconds of work.
  A call that runs out is stopped, and the agent is told it ran past its
  time limit.
- 64 MiB of memory per instance (one instance, at most 4 tables and
  100,000 table elements); growing past it fails.
- Input and output up to 16 MiB each; a module up to 32 MiB.
- The call's deadline is the tool's `timeout_secs`, else 120 seconds, and a
  hook's is its own. It bounds the wait for a turn, every lookup and every
  request.
- Four calls run at once; more wait their turn, within their deadline.
  `turn_end`, `chat_deleted` and `chat_rewound` count among them.

## Versions

This is protocol 1. Fields and methods may be added within version 1;
plugins ignore what they don't know, and OpenRemote does the same. A
change that would break a plugin gets a new version number, which
`initialize` names.
