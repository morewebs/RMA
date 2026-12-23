# Writing an OpenRemote plugin

A plugin is a folder. It is Claude Code's plugin layout (skills, agents,
commands, hooks, MCP servers, with `.claude-plugin/plugin.json`) plus
OpenRemote's own part in `openremote.json` beside it, so one folder can be
a plugin to both. This guide covers the OpenRemote part: what a plugin
runs, what it adds to OpenRemote, and what it may do.

Examples in this repository:

- [`examples/plugins/dictation`](../../examples/plugins/dictation): a
  JavaScript plugin, a microphone button in every composer that writes
  what you say through an OpenAI-compatible transcription service.
- [`examples/plugins/text-tools`](../../examples/plugins/text-tools): a
  WASM plugin with three agent tools, written in Rust, one of them
  reaching public web pages. `build.sh` needs Rust's
  `wasm32-unknown-unknown` target.
- [`examples/plugins/toy-harness`](../../examples/plugins/toy-harness): a
  process plugin. One Rust program (`program/`, built by `build.sh` into
  `bin/toy`, `bin/toy.exe` on Windows) answers two agent tools,
  `word_count` and `greet`, and is also the driver of a toy harness,
  "Toy CLI", that echoes and asks before it shouts.
- [`examples/plugins/ssh`](../../examples/plugins/ssh): a process
  plugin with four agent tools on the user's own SSH hosts, through the
  system's ssh: keys by path or ssh-agent only, host keys always checked.
  [ssh.md](ssh.md) says what it will not do and why.
- [`examples/harness-plugin`](../../examples/harness-plugin): a copyable
  template for a harness plugin's driver.

The official catalog is the repository's own
`.claude-plugin/marketplace.json`. OpenRemote's official plugins also
live in [OpenRemote-plugins](https://github.com/morewebs/OpenRemote-plugins),
each in a folder of its own beside that repository's catalog: its
`worktrunk` is a process plugin with ten agent tools, a sidebar view and a
composer button whose pages ask its program, and its own install and
update of the tool it drives (its `DESIGN.md` says why each part is the
way it is).

To feature a plugin in Discover's NEW! section, add the `new` keyword to
its entry in the official OpenRemote-plugins catalog. Remove the keyword
to take it out of NEW! without removing it from Discover. If no official
entries are featured, the section is omitted.

To use your own plugin logo, add `"icon": "./my-plugin/icon.png"` to the
entry's `metadata.openremote` object. The path is relative to the marketplace
root, not the plugin's source folder or `pluginRoot`. Use a PNG up to 128 KiB
and 1024 × 1024 pixels. OpenRemote reads it from the cached checkout, never
from an external URL. Missing or unusable images use the normal fallback.
To change or remove artwork, update the file or field in the marketplace and
refresh the catalog. Catalogs added as a bare JSON URL cannot supply logos.

The protocol a plugin's code speaks is in [protocol.md](protocol.md); the
JavaScript API is in [js-api.md](js-api.md); a harness driver's contract
is in [../harness-plugins.md](../harness-plugins.md).

## The folder

```
my-plugin/
  openremote.json          OpenRemote's part (this guide)
  .claude-plugin/
    plugin.json            Claude Code's part, when it has one
  skills/ agents/ commands/ hooks/ .mcp.json    Claude Code parts, if any
  ...                      the plugin's own files: its program, module, pages
```

A plugin without `openremote.json` is a Claude Code plugin; OpenRemote
installs and runs those too (its runtime is shown as "Claude plugin").

## openremote.json

```json
{
  "api": 1,
  "name": "toy-harness",
  "version": "0.2.0",
  "description": "A toy agent and two agent tools.",
  "runtime": "process",
  "entry": {
    "command": "bin/toy",
    "args": ["--tools"],
    "windows": {"command": "bin/toy.exe", "args": ["--tools"]}
  },
  "powers": [],
  "contributes": {
    "tools": [ ... ],
    "settings": [ ... ]
  }
}
```

| Field | Required | |
|---|---|---|
| `api` | yes | `1`. |
| `name` | yes, here or in `.claude-plugin/plugin.json` | Lowercase letters, digits and dashes, up to 64. Not a built-in harness's id. |
| `version` | no | Shown at install; updates compare it. |
| `min_version` | no | The oldest RMA it works in, such as `0.6.22` (below). |
| `requires` | no | Feature words the host must have (below). |
| `description` | no | One line, shown at install. |
| `runtime` | yes | `process`, `wasm`, `js` or `content` (below). |
| `entry` | when it contributes something that runs | What it runs (below). |
| `powers` | no | What it may do (below). |
| `harness` | no | A harness the plugin adds: see [../harness-plugins.md](../harness-plugins.md). |
| `hosts` | no | The addresses a `wasm` or `js` plugin's requests are held to (below). |
| `terminal_chats` | no | `true` to ask to hear chats in an App's own terminal (below). |
| `contributes` | no | What it adds to OpenRemote (below). |

Everything is checked when the plugin is staged for install. A mistake is
refused with a message that names it, and a `contributes` kind this
OpenRemote doesn't know is refused rather than ignored, so the user always
sees everything a plugin adds before approving it.

### min_version

```json
"min_version": "0.6.22"
```

The oldest RMA version the plugin works in, as a plain `X.Y.Z`: the app's
version, not the daemon's. An older RMA refuses the plugin and names the
version, and does not list it in Discover (see "newer_plugins" below for
the catalog's part). A nightly counts as the release it leads to:
`0.6.22-nightly.…` is taken as 0.6.22, so name what an early nightly may lack in
`requires` as well. RMA up to 0.6.21 ignores the field.

### requires

A plugin that depends on something an older RMA lacks names it:

```json
"requires": ["turn_hooks"]
```

| Word | What the host has |
|---|---|
| `turn_hooks` | Turn hooks (`contributes.hooks`): `turn_start` and `turn_end`. |
| `tool_hooks` | Tool hooks as well: `session_start`, `tool_start` and `tool_end`. |
| `harness_icon` | A harness plugin's own mark (`harness.icon`). |
| `chat_deleted` | The hooks `chat_deleted` and `chat_rewound`, kept until the plugin answers. |
| `turn_kinds` | The hooks `turn_command`, `turn_steer` and `turn_answer`. |
| `plugin_setup` | `contributes.start` and `contributes.actions`, a setting's `show_when`, the plugin's `status`, `shared_data` and `plugin/shutdown`. |
| `wasm_hooks` | Hooks and storage in a `wasm` plugin. |
| `js_hooks` | Hooks and storage in a `js` plugin. |
| `network_hosts` | `hosts`. |

Name every word whose part you use. One matters more than the rest: an RMA
without `network_hosts` ignores `hosts` and says nothing, so a plugin with
`hosts` always requires it. `terminal_chats` has no word, because an RMA
without it only stays silent about those chats.

A host that does not know a word refuses the plugin at review, saying it needs
a newer RMA and naming the word. So does a value that is not a list of words.
Leave the field out when there is nothing to require. An icon is cosmetic, so
a plugin does not require `harness_icon` just to have one. An RMA from before
`requires` existed ignores the field.

### Runtimes

- **`process`**: a program in the plugin's folder that OpenRemote starts
  and talks to over stdio ([protocol.md](protocol.md)). It can give agents
  tools, answer its own views and take part in chats' turns. It **runs as you, not sandboxed**, and
  the install screen says so. It gets a cleared environment (only the
  variables protocol.md lists), so it can't count on whatever the daemon
  was started with. A harness driver (the `harness` block) is different:
  it keeps the full environment, as every harness child does
  ([../harness-plugins.md](../harness-plugins.md), "Install and trust").
- **`wasm`**: agent tools and hooks compiled to WebAssembly, run inside the
  daemon, sandboxed. It sees its own memory and only the host functions its
  powers grant (with `network`, HTTP requests to the public internet and to
  the `hosts` it names). Pick it for work that computes or calls web APIs.
- **`js`**: a plugin that lives in the console, in a sandboxed frame:
  composer buttons and views of its own ([js-api.md](js-api.md)). Its hooks
  answer only while RMA is open on the computer that runs the chat, so do not
  build a guard on them.
- **`content`**: a Claude Code plugin with no OpenRemote code of its own
  (skills, agents, commands, hooks, MCP servers).

### entry

An entry is needed only when the plugin contributes something that runs:
a process plugin's tools, views, composer buttons, hooks, actions or start, a
wasm plugin's tools or hooks, a js plugin's hooks. A harness plugin's driver is named by its `harness` block, not by
`entry`.

- A **process** plugin's entry is its program:
  - a path inside the plugin's folder, run as it is
    (`"entry": "bin/my-plugin"`), or
  - a command with arguments:
    ```json
    "entry": {
      "command": "bin/my-plugin",
      "args": ["--root", "${OPENREMOTE_PLUGIN_ROOT}"],
      "windows": {"command": "bin/my-plugin.exe", "args": []}
    }
    ```
    The command is a file inside the plugin's folder (written plainly or
    after `${OPENREMOTE_PLUGIN_ROOT}/`), checked after every link is
    followed, at install and before every start. `${OPENREMOTE_PLUGIN_ROOT}`
    in an argument stands for the folder. The optional `windows`, `macos`
    and `linux` entries replace the command on that system, and the one
    for the system you install on must be there at install.

    **A program on PATH is refused.** `node`, `python3` or `/bin/sh` is
    not the plugin's own file, and the cleared environment would not
    promise the same PATH anyway. Ship a compiled program (as the
    toy-harness example does), or a launcher inside the folder, for each
    system you support.
- A **wasm** plugin's entry is its module: `"entry": "tool.wasm"`. The
  install screen refuses a module that doesn't compile, doesn't export
  what OpenRemote calls, or imports more than its powers allow.
- A **js** plugin's entry is its page: a `.js` or `.html` file in its
  folder.

### powers

What a plugin may do, approved by the user at install, in these words:

| Power | The user sees |
|---|---|
| `run_programs` | Run programs on this computer |
| `read_chats` | Read chats and project files |
| `agent_tools` | Give agents tools, and start, steer and stop chats |
| `network` | Reach the internet |
| `microphone` | Use the microphone |

Some powers come with what a plugin is, and are shown like the rest
without being listed: a process plugin runs programs, a harness block runs
programs, a plugin with agent tools has `agent_tools`, a plugin with any
hook has `read_chats`, a plugin that names `hosts` has `network`, and a
Claude Code plugin's hooks and MCP servers run programs.

**Powers come only from the install review.** What the user approved is
written into the plugin's install record, and every check reads the
record: editing `openremote.json` in the installed folder grants nothing,
nothing a request or a sync carries can add a power, and an update that
asks for a new power shows it at its own review. A plugin made by a
marketplace command that later asks for more is not swapped in; it waits
for an install from Plugins.

What the powers gate in OpenRemote's own surfaces:

- a WASM module may import `http` only with `network`, and it reaches public
  addresses and the ones in `hosts` only;
- a process plugin's calls to OpenRemote, and a JavaScript plugin's chat
  calls: `chats/list` and `chats/read` need `read_chats`; `chats/start`,
  `chats/prompt` and `chats/stop` need `agent_tools`;
- a JavaScript plugin's `openremote.fetch` needs `network`, its
  microphone needs `microphone`;
- a harness driver gets OpenRemote's own MCP tools only with
  `agent_tools` (and the chat-reading ones also with `read_chats`).

A process plugin runs as you whatever it declares: declare honestly, the
user decides on what you say.

### hosts

The addresses a `wasm` or `js` plugin's requests may go to:

```json
"requires": ["network_hosts"],
"hosts": ["https://api.example.com/v1", "http://localhost:8888"]
```

- With a list, a request goes only to an address in it, or under it (the same
  scheme, host and port, and a path at or below the one named), or to one the
  user typed into one of the plugin's text settings. An empty list leaves only
  those. Without a list, requests reach the public internet.
- Up to 16 plain `http` or `https` addresses, with the host in full and in
  lowercase: no wildcard, name and password, query, or `..`.
- `localhost`, `127.0.0.1` and `[::1]` are this computer, and must name their
  port. Any other private address is refused: only the user can give a plugin
  one, in a text setting.
- The review shows the list. An update that adds an address or drops the list
  waits for a review.
- A WASM plugin holds its secrets in plain form, so `sendTo` cannot guard them
  there. A short list does.

A process plugin is a program that reaches what it likes, so it can't name
`hosts`.

### terminal_chats

```json
"terminal_chats": true
```

Asks that the plugin's hooks and tools also reach chats the user has in an App's
own terminal. It stays off until the user turns it on for this plugin, and an
update that adds it waits for a review. A plugin with neither hooks nor tools
can't ask. [protocol.md](protocol.md#chats-in-an-apps-own-terminal) says what
such a chat tells.

### contributes

`contributes` takes `tools`, `composer_inputs`, `views`, `settings`, `hooks`,
`start` and `actions`.
A harness is not a contribution: `contributes.harnesses` is refused, and
the plugin's `harness` block is the one place a harness is declared (the
review still lists it under what the plugin adds).

#### tools

Tools a chat's agent can call. Process and wasm plugins.

```json
"tools": [{
  "name": "word_count",
  "description": "Count the words, lines and characters in a piece of text.",
  "input_schema": {
    "type": "object",
    "properties": {"text": {"type": "string"}},
    "required": ["text"]
  },
  "read_only": true,
  "timeout_secs": 30
}]
```

- `name`: lowercase letters, digits and underscores, a letter first. The
  agent calls it `<plugin name>__<tool name>`, and its full MCP name
  (`mcp__openremote__<plugin>__<tool>`) must fit 64 characters.
- `description`: how the agent knows when to call it. Write it for the
  agent.
- `input_schema`: a JSON Schema object (MCP's `inputSchema` spelling
  reads too).
- `read_only`: the tool only reads. The agent sees it as MCP's
  read-only hint. In Grok and Pi such a tool runs without a question, so mark
  only a tool that changes nothing. Elsewhere the chat asks as it always does.
- `timeout_secs`: 1 to 600; 120 when left out.

At install review, a plugin may declare at most **16 agent tools**, each
`description` at most **1,024 characters**, and each `input_schema` at most
**4,096 bytes**. When a chat's combined plugin tool schemas exceed 8 KiB,
OpenRemote compacts up to 64 tool definitions behind `plugin_tool_info` (see
[../prompt-budget.md](../prompt-budget.md)).

Tools are listed from the install record, so listing them starts nothing;
a process plugin starts at its first call. Every chat on the machine gets
a Global or Machine plugin's tools; a chat in a project gets that
project's too. Two installed plugins with the same name can't both offer
tools to the same chats: the second install is refused.

#### hooks

Moments of a chat the plugin is told of. Process plugins, and with the words
`wasm_hooks` and `js_hooks` in `requires`, WASM and JavaScript plugins. A
content plugin that declares one is refused.

```json
"contributes": {"hooks": ["turn_start", "turn_end"]}
```

| Hook | What it lets the plugin do | The review says |
|---|---|---|
| `turn_start` | Read a message before the App gets it, and add up to 4,000 characters of context to it. The chat's transcript does not show what was added. | Reads each message before the App gets it, and can add text to it that the chat does not show |
| `turn_end` | Get what was written and what the agent replied once the turn closes. | Gets what was written and what the agent replied after each turn |
| `session_start` | Add up to 4,000 characters of context as a conversation begins, is cleared or is compacted. | Can add text the chat does not show when a conversation begins or is compacted |
| `tool_start` | See a tool call before it runs, and stop it with a reason the agent reads. | Sees each tool the agent is about to use, and can stop it |
| `tool_end` | Read a tool's output, and give the agent other words in its place or beside it. The chat still shows the user the tool's own output. | Reads what each tool gave the agent, and can replace it or add to it with text the chat does not show |
| `chat_deleted` | Forget what it kept of a chat the user deleted. | Is told when a chat is deleted |
| `chat_rewound` | Forget the turns the user took back. | Is told when a chat is taken back to an earlier turn |
| `turn_command` | Hear slash commands that carry words for the agent. | Also hears the slash commands you send |
| `turn_steer` | Hear messages sent while the agent works. | Also hears messages you send while the agent works |
| `turn_answer` | Hear answers to the agent's questions, except the secret ones. | Also hears your answers to the agent's questions |

- `turn_command`, `turn_steer` and `turn_answer` add a kind of input to
  `turn_start` and `turn_end`, so one of those two must be named beside them.
- `chat_deleted`, `chat_rewound` and `turn_end` are kept on disk until the
  plugin has them. The first two are sent again until they are answered, so
  handling one twice must do no harm. See
  [Delivery](protocol.md#delivery).
- These are words written in the chat by the user, and also messages other
  agents send it (`origin` says which).
- Declaring a hook implies the `read_chats` power. The review lists each
  hook, and an update that adds one marks it as new. A command plugin's
  rebuild that adds one is not swapped in.
- An entry is required. A plugin may contribute hooks and nothing else.
- A Global or Machine plugin hears every chat on the machine; a project's
  plugin hears that project's chats.
- Do not count on context arriving: all plugins together have 8 seconds
  at `turn_start`, and a late reply is dropped.

The tool hooks (`session_start`, `tool_start` and `tool_end`) work in Claude Code, Codex, OpenCode, Pi
(0.99.0 and later) and Grok. Antigravity does not give its hooks a tool's
output and Codex on a ChatGPT plan takes none, so a plugin hears of no tool
calls there. Grok runs the hooks from an agent file RMA writes for the chat.
When the user has a default agent of their own in Grok (`[agent]` in its config
or `GROK_AGENT`), RMA adds the hooks to a copy of it. It leaves the agent alone
when it cannot tell which file Grok would use (a project has an agent of that
name too, an organization's `managed_config.toml` or `requirements.toml` names
one, or the `[agent]` table is not plain `name = "..."` lines) or when the
agent's settings hold more than a name, a description, a prompt mode and a
model. Tool hooks and plugins' tools are then off in that user's Grok chats.

A Grok chat cannot ask the user: a call that needs a question ends the turn. So
a plugin's tool that is not `read_only` runs there only in the auto and bypass
permission modes. In the others RMA stops the call, even when a rule of the
user's own in Grok allows it, and tells the agent to go on with its other tools.

No hook can approve a call: one a plugin says nothing about asks the user
whatever it would have asked. A chat that is already open gets the hooks with
its next message.

None of these are Claude Code hooks, which go in the plugin's `hooks/` folder
and reach Claude chats only. [protocol.md](protocol.md#turn-hooks) has the
requests and their limits.

An OpenRemote that does not know `contributes.hooks`, or one of the names in
it, refuses the plugin at review.

#### start

```json
"start": "boot"
```

Has the plugin's program start with RMA, about 5 seconds after it, and again
when the user turns it on or saves its settings and after an update, instead of
at its first use. A first install starts nothing. Process plugins
only; `boot` is the one word. The plugin must be on and have its required
settings. The review says it starts with RMA. Use it for a program that looks
after something, such as a local server, or that has work left over.

#### actions

Buttons on the plugin's settings page that its program answers
([`action/run`](protocol.md#actionrun-openremote-to-plugin)). Process plugins
only, up to 8.

```json
"actions": [
  {"id": "install", "label": "Install", "show_when": {"key": "server", "in": ["local"]}},
  {"id": "delete_memory", "label": "Delete memory", "help": "Removes everything it saved.",
   "confirm": "Delete all saved memory? This can't be undone.", "danger": true}
]
```

- `id`: lowercase letters, digits and underscores, a letter first.
- `label`: up to 40 characters.
- `help`: a line beside the button. `confirm`: what the user is asked before it
  runs. Up to 300 characters each.
- `danger`: it destroys something, and the button says so by its color.
- `show_when`: as for a setting (below).

The program says how it is going with its
[`status`](protocol.md#status-plugin-to-openremote-notification), which can also
bring up an action that belongs to the moment, such as Cancel.

#### composer_inputs

Buttons in the composer's bottom row, run by a page in the console: a
JavaScript plugin's, or a process plugin's (which then reaches its program
through `openremote.program.request`).

```json
"composer_inputs": [{"id": "dictate", "label": "Dictate", "icon": "microphone"}]
```

- `id`: lowercase letters, digits and dashes.
- `label`: up to 40 characters.
- `icon`: one of the app's icon names, in letters, digits and optional dashes (`microphone`,
  `Microphone`, `magic-wand`); see [js-api.md](js-api.md) for the set.
- `entry`: the page, a path inside the plugin. A js plugin may leave it
  out: its own entry answers its buttons. A process plugin names one for
  each button (its own entry is its program).

#### views

Pages of the plugin's own, run in a sandboxed frame from its files.

```json
"views": [{"id": "notes", "title": "Notes", "place": "sidebar", "icon": "notebook", "entry": "view.html"}]
```

- `place`: `sidebar`, `machines` or `settings`.
- `entry`: the page, a path inside the plugin.

The console shows **`sidebar` views** of JavaScript and process plugins: a
tile under Plugins in the sidebar that opens the view in a pane. A process
plugin's page runs in the same sandboxed frame as a JavaScript plugin's
and asks its program with `openremote.program.request(name, params)`
(`POST /plugins/{id}/request`, arriving as `ui/request`); its chats and
network go through its program, not the frame. Views placed in `machines`
or `settings` are accepted and shown at review but have no console surface
yet.

#### settings

Values the user sets for the plugin, under Settings > Plugins.

```json
"settings": [
  {"key": "greeting", "type": "string", "label": "Greeting", "help": "Said before every reply.", "default": "Hello"},
  {"key": "token", "type": "secret", "label": "Token", "required": true},
  {"key": "verbose", "type": "boolean", "label": "Verbose logs", "default": false},
  {"key": "timeout", "type": "number", "label": "Timeout (seconds)", "default": 30, "min": 1, "max": 600},
  {"key": "region", "type": "enum", "label": "Region", "options": ["eu", "us"], "default": "eu"}
]
```

- `key`: lowercase letters, digits and underscores.
- `type`: `string`, `secret`, `boolean`, `number` or `enum`.
- `label`, `help` and optional `placeholder`: what the user reads (`placeholder` shows when a text or number field has no default).
- `default`: must fit the type; a secret has none. A text or number
  field shows the default as its placeholder and holds only what the user
  typed; its **Use default** button saves the default as the user's own
  value.
- `options`: an enum's choices, as strings or `{"value", "label"}`.
- `min`, `max`: a number's bounds.
- `required`: a process or WASM plugin doesn't run until it is set; a
  tool call says which setting is missing. It is not enforced for a
  JavaScript plugin, which checks its own settings (a `required` secret
  with a `sendTo` is the one exception: see below).
- `sendTo` (or `send_to`): a secret only, naming a `string` setting that
  holds an address. A JavaScript plugin's request that names the secret
  goes only to the address the user saved there, or under it. The
  default never counts: with no saved address the header is left out, or
  the request is refused when the secret is `required`
  ([js-api.md](js-api.md)).
- `show_when` (word `plugin_setup`): `{"key": "server", "in": ["existing",
  "cloud"]}` shows the setting only while the setting `key` has one of these
  values, its default counting until the user picks. `key` names an `enum` or
  `boolean` setting of the plugin that has no `show_when` itself. A hidden
  setting is never missing, even when `required`; it keeps its value, and the
  plugin still gets it.

The values are kept on each machine, in a file only the user can read.
Secrets never come back out through the API (only whether they are set)
and never leave the machine they were typed on: a Global plugin's
settings are set on each device. A process plugin gets the values in
`initialize` and `settings/changed`; a WASM plugin gets them in every
call's input; a JavaScript plugin reads the values, and each secret only
as set or unset.

## Install scopes

The user picks who a plugin is for when installing:

- **Every device** (`global`): this device installs it and tells the
  account. Another device of the account **installs nothing** when it
  hears: the plugin is listed under Plugins with a **Review** button, and
  that device's user goes through the same review and approval as any
  install, from a copy fetched from a device that has it and checked
  against the exact approved bytes. When one device removes it, the
  others **turn it off** and list it as removed on another device; each
  device's own user then removes it there (or turns it back on).
- **This machine** (`machine`): this machine only.
- **One project, outside its repo** (`project_local`): the files stay in
  OpenRemote's own folder; only chats in that project get it.
- **One project, in its repo** (`project`): the files go into the
  project's folder at `.openremote/plugins/<name>/`, with a note in
  `.openremote/plugins.json` of where it came from, so whoever clones the
  repo has them. Files are not approval: each machine reviews the plugin
  (Plugins lists a repo's new or changed plugins with a **Review**
  button) before it runs. What runs is a private snapshot of the files
  that machine reviewed, kept in OpenRemote's own folder, never the repo's
  live files; once the repo's copy changes, the plugin stops for that
  project until it is reviewed again.

A project's plugin reaches only its project's chats: its tools ride only
those chats, its chat calls refuse any other, and its composer buttons
and views show only there.

Removing a plugin always drops its settings, its secrets and the events still
waiting for it. When it has kept anything in its own folder, the user is asked
whether to delete that too; it stays unless they say so, and a removal that
comes from another device always leaves it. The folder all installs of a plugin
share goes only with the last of them.

A plugin made by a marketplace's command installs for this machine only,
and a plugin with a harness can't be for one project.

## Trying a plugin

Install it from its folder: Plugins, install from a file or link,
Folder. The review shows what OpenRemote read. A process plugin's stderr
and its `log` lines appear on the daemon's stderr, prefixed with its id.

## Publishing in a marketplace

A marketplace is Claude Code's own catalog
(`.claude-plugin/marketplace.json`). OpenRemote reads what an entry says
about it for OpenRemote from the entry's `metadata.openremote`, so
Discover can show it before anyone installs:

```json
{
  "name": "dictation",
  "source": "./examples/plugins/dictation",
  "description": "Speak into the composer.",
  "metadata": {"openremote": {"runtime": "js", "powers": ["microphone", "network"]}}
}
```

The install still reads and checks the plugin itself, and the review
shows what the plugin says, not what the catalog says.

Mirror the plugin's `requires` as `metadata.openremote.requires`. A host that
lacks one of the words lists the entry as not installable, with that reason,
and does not offer an update to it: the installed copy keeps working.

Mirror `min_version` the same way, and put the entry under `newer_plugins`
instead of `plugins`:

```json
{
  "name": "acme",
  "plugins": [ ... ],
  "newer_plugins": [
    {
      "name": "memory",
      "source": "./memory",
      "metadata": {"openremote": {"runtime": "process", "min_version": "0.6.22"}}
    }
  ]
}
```

RMA up to 0.6.21 reads `plugins` only, so it never shows those. A later RMA
reads both, and leaves out each entry whose `min_version` it does not reach,
unless the plugin is installed: then it says which RMA the update needs and
the installed copy keeps working. A name in both lists is the newer entry where
it fits and the older one elsewhere.

### Updates

A plugin installed from OpenRemote's own marketplace, for one machine or for
every device, updates itself. The daemon refreshes that catalog shortly after
it starts and every few hours, with or without a console open. Plugins from
other marketplaces, from a folder, a git repository or an archive, and a
project's copies never update themselves: the user reviews each update.

A new version goes in without a review only when it asks for nothing new over
what the user approved. It waits for the review if any of these is true:

- it names a power or a hook the installed copy lacks, or changes its
  `runtime`;
- it adds `start`, an action or `terminal_chats`;
- it adds an address to `hosts`, names this computer in its first list, or
  drops the list;
- it marks a tool `read_only` that was not before, or adds a composer button;
- it adds a Claude Code part, or adds or changes a hook, an MCP or language
  server, a monitor, the plugin's `settings.json`, or an `allowed-tools`,
  `tools`, `hooks`, `mcpServers` or `permissionMode` line in the front matter
  of a Markdown file;
- it takes a limit off a Markdown file: drops its `tools` line or widens the
  list, removes a `disallowedTools` entry, or leaves a `permissionMode` such
  as `plan`;
- it adds, removes or renames an App, or lets its App do more (`mcp`, a new
  permission word, another default permission);
- it needs a setting the user has not filled in, or a saved value no longer
  fits;
- a secret would go elsewhere: its `sendTo` changes, it stops being a
  secret, or, where the plugin has a secret, the value another setting has for
  this user changes or a new setting brings an address;
- it is made by a command, or this computer requires SHA-256 pins and the
  entry names none.

An older version than the installed one is never put back. The daemon compares
what a plugin declares, not what its code does. It waits
while the plugin is in use (a chat on its App, a call into it, a program that
has spoken in the last 15 minutes, or a Claude turn under way for a plugin
with Claude Code parts) and tries again later. A failed update leaves the
installed copy. The plugin stays on or off as it was, and keeps its settings,
secrets and captured model catalog.

A console that is open takes the new pages without going blank: a view
switches once its new page has drawn and the user is not in the old one, and
a composer button's page once the button is at rest (`idle`).

## Plugins written for a sibling layout

Some apps use a plugin layout built from Claude Code's: the same skills,
commands, agents, hooks and MCP servers, with its manifest in a folder of
its own (`.zcode-plugin/plugin.json`). OpenRemote installs such a plugin
as it is. At install it rewrites the **staged copy** (never the source)
into Claude Code's layout, and the review lists what changed under
**Adapted** and what it could not keep under **Left out**:

- Adapted: the manifest becomes Claude Code's (Claude Code's own manifest
  wins where both speak; authors, links, component paths and settings in
  the shapes Claude Code takes); the layout's path variables take Claude
  Code's names and the plugin's name and id are written in; a program
  hook becomes Claude Code's exec form with its time limit in seconds; an
  MCP server loses the fields Claude Code has no word for (its start
  folder, an off switch; `timeoutMs` becomes `timeout`) and a server with
  a `url` and no type is typed `http`; settings a plugin reads but never
  declares are declared, empty.
- Left out, each with its reason: an MCP server that signs in through an
  account at the plugin's publisher, a hook or server turned off in the
  plugin, one that needs an address only the publisher's app provides or
  a script this copy doesn't carry, and the plugin's own panels.
- A plugin with nothing left to run is refused with the reason, and
  Discover says so before install.

Catalogs in that layout work too: a `marketplace.json` at the top of the
folder (read when there is no `.claude-plugin/marketplace.json`), with a
top-level `pluginRoot` placed under every relative source. A download
source, `{"source": "url", "type": "zip", "url", "sha256", "path"}`, must
name a `sha256`, which is checked before anything is unpacked; its link
must be https (plain http only to this machine itself), and only the
folder `path` names inside the zip is unpacked. Names and descriptions
given per language read in English.
