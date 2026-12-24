# The OpenRemote plugin protocol

How OpenRemote talks to a plugin's code. Two runtimes run in the daemon
and share one tool contract:

- **Process plugins** (`"runtime": "process"`): a program in the plugin's
  folder that OpenRemote starts and talks to over its stdin and stdout. It
  can give agents tools, answer its own views and take part in chats'
  turns. It runs as the user, not sandboxed.
- **WASM plugins** (`"runtime": "wasm"`): agent tools compiled to
  WebAssembly, run inside the daemon, sandboxed.

A harness is not part of this protocol. A plugin adds a harness through
the `harness` block of `openremote.json`, and its driver speaks the JSON
lines contract in [../harness-plugins.md](../harness-plugins.md): one
driver process per chat, started by the daemon. One plugin may carry
both: a `harness` block for its driver and an `entry` for its tools.
JavaScript plugins run in the console instead; [js-api.md](js-api.md) is
theirs.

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
  needs it: an agent's tool call, one of its views asking it something, or
  a turn hook it declared. Nothing starts at install or at boot.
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

  A proxy, a certificate setting or any other variable a plugin needs is
  not passed: make it a setting.
- Its settings, secrets included, reach it in `initialize` and in
  `settings/changed`, never on the command line or in the environment.
  OpenRemote never logs them.
- OpenRemote stops the program when the plugin is turned off, updated or
  removed, and when the daemon exits. The next need starts it again.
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

Answer with the protocol version you speak. Anything else is ignored for
now:

```json
{"jsonrpc": "2.0", "id": 1, "result": {"protocol": 1}}
```

An answer naming another version, or none, stops the program with an
error the user sees.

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
- Text over 32,000 characters in all is saved whole in the chat's folder; the
  agent gets the beginning and the file's path. `structuredContent` that long
  is saved and left out.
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

A process plugin that declares `contributes.hooks`
([authoring.md](authoring.md#hooks)) is sent these for the chats it rides:
every chat on the machine for a Global or Machine plugin, the project's
chats for a project's. Both are JSON-RPC requests. Hooks run on the
machine that runs the chat.

#### `chat/turn_start` (OpenRemote to plugin)

A message that opens a turn is about to go to the App.

```json
{"jsonrpc": "2.0", "id": 9, "method": "chat/turn_start", "params": {
  "chat": {"id": "2320d324-78ce-4ee1-b13e-18e7ca310f14", "workspace": "/home/me/code/site",
           "harness": "claude", "model": null},
  "turn": 3,
  "text": "what the user wrote",
  "origin": null
}}
```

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

- Sent once for the message that opens a turn. Not for empty text, a
  message that starts with `/`, a message steered into a running turn, or
  a command OpenRemote runs itself.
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
  "assistant": "what the agent replied"
}}
```

- `outcome` is `completed`, `interrupted` or `failed`.
- `origin` is null for the user's own words. When another agent sent the
  turn's message it is that agent's object, as in `chat/turn_start`.
- `user` and `assistant` are the turn's messages from the stored
  transcript, several joined by a blank line, each side cut at 100,000
  characters. OpenRemote's hidden notes, bot briefs and plugins' context
  are not in them.
- Not sent for a turn that starts with `/`, or one with no messages.
- Answer `{}`; the result is ignored. Nothing waits for it, but answer
  within 60 seconds.

Neither is sent at the Direct integration level, for chats driven in an
App's own terminal, or for replies to an agent's questions.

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
| `models/transcribe` | `speech_to_text` | `{"audio", "mime"?, "language"?, "prompt"?}` | `{"text", "model"}` |
| `models/speak` | `text_to_speech` | `{"text", "voice"?}` | `{"audio", "mime", "model"}` |
| `models/chosen` | the kind's | `{"kind"}`: `speech_to_text` or `text_to_speech` | `{"model"}`: the one a call would use now |

- `harness` is required for `chats/start`; `workspace` is an absolute
  folder on this machine.
- A plugin installed for one project reaches only that project's chats:
  `chats/list` lists only them, the others answer `-32003`, and
  `chats/start` starts in the project's folder when no workspace is named
  and refuses a folder outside it.
- A chat a plugin starts runs on this machine with the harness's default
  permissions: a plugin can't grant a chat more than one the user starts
  gets.

- `models/*` use the voice model the user chose in Models. `audio` is
  base64, up to 10 MB before encoding, because a line holds at most 16 MiB.
  `mime` is `audio/webm` when left out. A call can take 300 seconds. The
  model's name comes back, never the server's address or key.

### Errors

Standard JSON-RPC codes, plus OpenRemote's own:

| Code | Meaning |
|---|---|
| `-32601` | No such method. |
| `-32602` | Bad params. |
| `-32000` | The call failed (its message says why). From OpenRemote: the plugin stopped, or OpenRemote is stopping. |
| `-32003` | From OpenRemote: the plugin lacks the power for that call, or the chat is outside its project. |
| `-32004` | From OpenRemote: the user has chosen no voice model of that kind. |

A call to the plugin that runs past its time limit fails as a timeout,
which the agent reads as an error result.

## WASM plugins

A WASM plugin is a WebAssembly module whose exports OpenRemote calls for
each agent tool call. It runs inside the daemon on an interpreter,
sandboxed: it sees its own memory and the host functions its powers
grant, nothing else. There is no WASI: no files, no environment, no clock,
no sockets. Each call runs on a fresh instance, so nothing carries over
between calls or chats.

### The module

Exports:

- `memory`: its linear memory.
- `or_alloc(len: i32) -> i32`: reserve `len` bytes, return where.
- `or_call(ptr: i32, len: i32) -> i64`: run one call. The input is `len`
  bytes of JSON at `ptr`. Return `(out_ptr << 32) | out_len`: where the
  answer's JSON lies in memory.

The review refuses a module that doesn't compile or doesn't export all
three.

The input:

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

### Host functions

Imported from the module `openremote`. A module may import only what its
powers grant: the review refuses one that imports more (WASI included),
and at run time the network functions are linked only when the install
record holds `network`.

| Import | Signature | Power | Does |
|---|---|---|---|
| `log` | `(ptr: i32, len: i32)` | none | A line on OpenRemote's stderr (up to 4096 bytes). |
| `http` | `(ptr: i32, len: i32) -> i32` | `network` | One HTTP request; returns the answer's length. |
| `take` | `(ptr: i32, len: i32) -> i32` | `network` | Copy the last answer into memory at `ptr`; returns bytes copied. |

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

### Limits

- About two billion instructions of fuel per call: a few seconds of work.
  A call that runs out is stopped, and the agent is told it ran past its
  time limit.
- 64 MiB of memory per instance (one instance, at most 4 tables and
  100,000 table elements); growing past it fails.
- Input and output up to 16 MiB each; a module up to 32 MiB.
- The call's deadline is the tool's `timeout_secs`, else 120 seconds. It
  bounds the wait for a turn, every lookup and every request.
- Four calls run at once; more wait their turn, within their deadline.

## Versions

This is protocol 1. Fields and methods may be added within version 1;
plugins ignore what they don't know, and OpenRemote does the same. A
change that would break a plugin gets a new version number, which
`initialize` names.
