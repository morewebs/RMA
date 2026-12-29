# Harness plugins

A plugin can add a harness to OpenRemote without a change to the daemon or the
console. The plugin ships a driver: a small program that starts the harness's
own CLI and reports what it does in the daemon's own vocabulary. This page is
the contract. The Freebuff plugin is the worked example; the daemon's
`fixture-driver` crate is the smallest one.

A harness plugin is an ordinary OpenRemote plugin (see the Plugins view): a
folder installed from a folder, a git repository or an archive, with the same
powers disclosure. The `harness` block below is the only new part.

## The folder

```
my-harness/
  openremote.json
  bin/windows-x64/my-harness-driver.exe
  bin/linux-x64/my-harness-driver
  bin/macos/my-harness-driver
  mark.svg
  README.md
```

`openremote.json` is the plugin manifest, with a `harness` block:

```json
{
  "api": 1,
  "name": "my-harness",
  "version": "0.1.0",
  "description": "My harness as an OpenRemote harness",
  "runtime": "process",
  "powers": ["run_programs", "network", "agent_tools"],
  "harness": {
    "api": 1,
    "id": "my-harness",
    "name": "My Harness",
    "driver": {
      "windows": "bin/windows-x64/my-harness-driver.exe",
      "macos": "bin/macos/my-harness-driver",
      "linux": "bin/linux-x64/my-harness-driver",
      "default": "bin/my-harness-driver"
    },
    "args": [],
    "icon": "mark.svg",
    "models": null,
    "default_model": null,
    "models_file": "models.json",
    "settings": "live",
    "permission_modes": [
      {"w": "ask", "l": "Ask first"},
      {"w": "auto", "l": "Run without asking"}
    ],
    "default_permission": "ask",
    "fast": false,
    "prompt_suggestions": false,
    "mcp": true,
    "commands": true,
    "one_prompt_at_a_time": true,
    "prompt_on_command_line": false,
    "steers_mid_turn": false,
    "attachments": false,
    "accounts": {
      "home_env": "MY_HARNESS_HOME",
      "remove_env": ["MY_HARNESS_API_KEY"],
      "login": ["--login"],
      "status": ["--status"],
      "logout": ["--logout"],
      "sign_in": "page"
    }
  }
}
```

- `api` stays 1.
- `runtime` must describe a program (`"process"`), and the harness block adds
  `run_programs` to the powers the user approves.
- `harness.api` is this contract's version. Version 1 is the only one.
- `id` is lowercase letters, digits and dashes, up to 64. It must be unique on
  the machine and must not be one of `claude`, `codex`, `grok`, `pi`,
  `opencode`, `agy`, `kilo`, `muse`, `freehand`.
- `name` is shown verbatim in the console.
- `icon` is optional: the harness's mark, a relative path inside the plugin
  folder to an `.svg` or `.png` of at most 128 KiB (a PNG at most 1024 x 1024
  pixels; no part of the path starting with a dot). The daemon hands it to the
  console as a data URL on the harness row (`icon_data_url`), and the console
  shows it as an image, never as inline markup, so a script in an SVG does not
  run. A missing or unusable file shows the generic mark and changes nothing
  else. A plugin does not need `requires` to have an icon.
- `driver` is a path inside the plugin folder, chosen by
  `std::env::consts::OS` (`windows`, `macos`, `linux`), with `default` as the
  fallback. `win32` and `darwin` are accepted as aliases. An absolute path or
  one containing `..` is refused.
- `models` is optional. When present it is an array in the shape the console
  already uses: `{"model": "...", "display_name": "...", "reasoning_efforts":
  ["..."], "is_default": true}`. `null` means the harness advertises nothing
  before a chat runs, and the console leaves the model slot reserved. Two more
  fields are optional on each entry: `detail`, a short second line in the
  harness's own words (a cost tier such as `3x · Recommended`), and `note`, the
  notice the harness prints under a name (`May use data for AI training`), which
  is shown as the row's hover title.
- `default_model` is optional and is shown before the first turn.
- `models_file` is optional. It names a file inside the plugin folder that the
  driver writes a model catalog into, in the shape `{"captured_at": <ms>,
  "default": "...", "models": [...]}`. The daemon reads it whenever it re-probes
  the harness, and a usable file wins over `models`: it is this machine's own
  reading, and `captured_at` is what the console's capture age shows. A file
  that is missing, malformed, empty or outside the plugin folder is not an
  error; the manifest's `models` list stands in. The Freebuff plugin is the
  example: its driver's `--catalog` mode writes `models.json`. An update
  replaces the plugin's folder, so the daemon copies this one file over from
  the old copy (a plain file up to 4 MiB, reached through no link) unless the
  new version ships its own. It is left out when a Global plugin's copy is
  compared with, or sent to, another device.
- `settings` is optional. The only word it takes is `"live"`, which says the
  driver can change the model on a running chat, between turns. The daemon then
  passes a model change straight to the driver and refuses it while a turn is
  working, because the driver cannot see the session's status. Without the key
  a change is stored on the chat and an idle driver is restarted onto it,
  resuming the same conversation (a working turn has to finish first). Any
  other word is refused at install, naming `live`, rather than being read as
  start-time.
- `permission_modes` is optional: the harness's own permission words, each a
  `{"w": "<word>", "l": "<label>"}` row (a bare string is accepted and is its
  own label). The console's permission picker lists them and the chosen word
  arrives as `spawn.permission_mode`, verbatim. Empty or absent means no
  permission picker. A word listed twice, or a row with an empty word or label,
  is refused at install.
- `default_permission` is optional: the word a fresh chat starts with. It must
  be one of `permission_modes`, or the plugin is refused at install.
- `fast` is optional (default `false`). `true` says the harness has a fast mode
  of its own and the driver reads `spawn.fast`; the console then offers the
  fast toggle.
- `mcp` is optional (default `false`). `true` says the driver hands
  `spawn.mcp_servers` and `spawn.allowed_tools` to its CLI. Without it both
  lists arrive empty. With it the driver gets the user's own MCP servers;
  OpenRemote's own tools also need powers the user approved at install (the
  top-level `powers`, shown on the install screen like `run_programs`):
  - `agent_tools`: OpenRemote's per-chat server (id `openremote`: the
    browser, the team and chat tools) and its pre-approved browser tools. Only
    then does the daemon tell the agent about the tools and offer team tools.
  - `agent_tools` and `read_chats`: also its pre-approved tools that read
    other chats (`mcp__openremote__agents_*`).

  A user server's command can carry a key, so a plugin should declare `mcp`
  only when its driver really hands the servers to its CLI.
- `commands` is optional (default `false`). `true` says the driver answers
  `--commands <folder>` (see "Commands" below), and the composer's `/` and `@`
  menus list what it answers. Without it no process starts for a menu, and the
  harness's own commands still run when typed.
- `one_prompt_at_a_time` is optional. Absent or `true`, a message sent while a
  turn runs is refused by the daemon before it reaches the driver. `false` says the driver takes a second `prompt` mid-turn on its
  own wire, which then opens a new turn.
- `prompt_on_command_line` is optional. `true` says the driver hands the
  prompt to its CLI on the command line, which Windows caps at 32,767
  characters, so RMA adds less to each message: 12,000 bytes of carried
  history instead of 40,000, and 4,000 characters of plugin context instead of
  8,000. Absent, it is `true` for a driver that takes one prompt at a time and
  `false` for one that takes more. Say `false` when the prompt goes to the CLI
  in a file or on its input. A daemon older than this field ignores it.
- `steers_mid_turn` is optional (default `false`). `true` says a message sent
  while a turn runs lands inside that turn, and the harness closes the whole
  run with one `turn_completed`; the daemon files it under the running turn.
  It implies `one_prompt_at_a_time: false`, and saying both `true` is refused
  at install.
- `attachments` is optional (default `false`). `true` says the driver reads
  the pictures a message carries (`prompt.images`, below), and the composer
  offers its attach button for the harness. Without it the composer offers
  none, and a message that carries pictures is refused before it reaches the
  driver, in a sentence naming the harness.
- `accounts` is optional. It says the harness can run on several accounts, and
  how (see "Accounts" below). Without it the harness runs on its own sign-in
  only. An OpenRemote older than this block ignores it.

## Accounts

With an `accounts` block, a person can add accounts to the harness beside the
sign-in it already has. OpenRemote gives each one a private folder and never
looks into it: the driver signs in, answers who is signed in, and signs out.

- `home_env` names the variable that holds the account's folder. OpenRemote
  sets it for the three commands below and for every chat on the account, and
  the driver keeps the harness's login and state there. When it is not set, the
  driver runs on the harness's own sign-in, as always.
- `remove_env` (optional) lists the variables that would point the harness at
  another credential, such as an API key. They are removed wherever `home_env`
  is set, so a chat never runs on a key of the machine instead of its account.
- `login`, `status` and `logout` are arguments for the driver, after `args`.
  Each runs once in the plugin folder and exits.
  - `login` signs in and exits 0 when it worked. It prints the address of the
    sign-in page, which the console shows. Its output is shown to the person,
    so it must hold no token. A line with an email address in it is left out.
  - `status` prints one JSON line and exits 0:
    `{"signed_in": true, "identity": "user-1"}`. `identity` is any word that
    always stands for the same account, best its ID at the provider. It is kept
    on this machine to check that a reconnect is the same account, and never
    shown. An exit code other than 0 means there is no answer, not that nobody
    is signed in. It is asked before a chat starts and ended after 20 seconds,
    so answer from files where you can.
  - `logout` removes the login, wherever the harness keeps it, the system's
    credential store included, and leaves the chats. It exits 0 when no login
    is left, also when there was none. It runs when the person disconnects or
    deletes the account, and is ended after 50 seconds.
- `sign_in` is `"page"` when the person only signs in on the page and `login`
  notices by itself, or `"paste"` when the page may show a code, which `login`
  reads as a line from its stdin.
- `identity` (optional, default `true`): `false` says `status` can't tell whose
  login it is and answers `null`. The console then says that a reconnect can't
  be checked. With `true`, a signed-in answer without an identity is an error.

A name in `home_env` or `remove_env` is letters, digits and underscores, not
starting with a digit. `RMA_*`, `OPENREMOTE_*` and the system's own, such as
`PATH`, `HOME`, `USERPROFILE` and `TEMP`, are refused at install.

Three more things are the driver's part:

- Bring the person's own setup (settings, skills) into a new account's folder
  if they should apply there. Never copy a login.
- Point the harness's credential store at the account too. A harness that
  keeps one login per computer, whatever its folder, can't have accounts.
- `--probe`, `--catalog` and `--commands` run without an account.

## Probe

At startup and after any plugin change, the daemon runs:

```
my-harness-driver --probe
```

It must print one JSON line and exit:

```json
{"available": true, "version": "1.2.3", "signed_in": true, "reason": null}
```

- `available` false hides the harness from pickers and shows `reason` in the
  Plugins list.
- `version` is the harness CLI's version, verbatim.
- `signed_in` is `true`, `false`, or `null` when the driver cannot tell. A
  guessed sign-in is worse than none.
- `reason` is one sentence for a person, and `null` when the harness is fine.

The probe must not start a chat or reach the network if it can avoid it. It is
bounded at five seconds.

## Catalog refresh (`--catalog`)

A driver whose manifest names `models_file` may also implement `--catalog`:

```
my-harness-driver --catalog
```

Triggered by `POST /harnesses/{id}/catalog/refresh` (bounded at 60 seconds),
it probes the harness's live model catalog, writes `models_file` inside the
plugin folder in the `{"captured_at": <ms>, "default": "...", "models": [...]}`
shape, and prints the JSON to stdout.

## Commands

A driver whose manifest says `"commands": true` is asked for the composer's
menus when one opens:

```
my-harness-driver --commands <folder>
```

`<folder>` is the chat's workspace (or the home folder before a chat has one);
the driver's working directory stays the plugin folder. It must print one JSON
line and exit 0:

```json
{"commands": [{"name": "review", "description": "Review the diff", "argument_hint": "<path>", "aliases": ["r"]}],
 "agents": [{"name": "planner", "description": "Plans before it edits"}]}
```

- `commands` fill the `/` menu and `agents` the `@` menu. Only `name` is
  required; an entry without one is skipped. `{}` is an honest empty answer.
- A driver that cannot list them prints `{"reason": "<one sentence>"}`. The
  menu keeps what an earlier answer listed and asks again next time; so does a
  non-zero exit, output that is not JSON, or no answer within twenty seconds.
- The answer is cached per workspace. A `commands_listed` event (below) with a
  name the cached list lacks makes the next menu ask again.
- Like the probe, it must not start a chat. Its stderr is discarded.

## Session protocol

For each chat the daemon starts one driver process and speaks JSON lines over
its stdin and stdout. Every daemon message is a command; every driver message
is an event. The driver writes nothing but JSON to stdout. Write diagnostics
to stderr; the daemon forwards them to the chat.

Commands from OpenRemote:

| type | fields | meaning |
|------|--------|---------|
| `spawn` | `cwd`, `model`, `permission_mode`, `effort`, `resume`, `fast`, `mcp_servers`, `allowed_tools` | start the harness for this chat; `cwd` is the chat's workspace, `resume` is a `session_ref` from an earlier run |
| `prompt` | `text`, `images` | send a user prompt; `images` only when the message carries pictures |
| `interrupt` | none | cancel the turn in progress |
| `answer` | `harness_ref`, `choice` | answer an approval the driver reported |
| `settings` | `model`, `effort`, `fast` | apply a live change, or refuse with `settings_refused` |
| `shutdown` | none | end the chat and the driver |

Events from the driver:

| type | fields |
|------|--------|
| `initialized` | `session_ref`, `model`, `permission_mode` |
| `model_reported` | `model` |
| `title` | `title` |
| `settings_refused` | `message` |
| `commands_listed` | `names` |
| `text` | `text` |
| `text_delta` | `text` |
| `reasoning`, `reasoning_delta` | `text` |
| `thinking_tokens` | `tokens` |
| `tool_started` | `tool_use_id`, `name`, `input` |
| `tool_result` | `tool_use_id`, `name`, `text`, `is_error`, `images` |
| `approval_requested` | `harness_ref`, `request`, `kind`, `options`, `tool_name`, `summary`, `interrupts_turn`, `session_grant` |
| `decision_closed` | `harness_ref` |
| `turn_completed` | `subtype`, `coarse`, `is_error`, `error_message` |
| `prompt_suggested` | `text` |
| `context_used` | `used`, `window` |
| `turn_cost` | `cost_usd` |
| `compacted` | none |
| `stderr` | `line` |
| `closed` | none |

Rules:

- `spawn` is answered by `initialized`. `session_ref` is the harness's own
  conversation id, which `resume` will be given on a later start. Without one,
  send an empty string.
- `model_reported` is the harness's own reading of the model a chat is on, after
  a start or a change; the console's chip follows it. `settings_refused` is one
  sentence saying why a change did not happen, and it lands as a note in the
  chat. Both are optional, and a driver that cannot read the model sends
  neither.
- `title` is what the harness itself calls the conversation. Send it when your
  CLI names or renames one. It replaces the start of the first message as the
  chat's name, and never a name the user typed. A driver whose CLI writes no
  titles sends none.
- `spawn.mcp_servers` is a list of `{"id", "command", "args"}` and
  `spawn.allowed_tools` names the tools that may run without asking, as
  `mcp__<server>__<tool>`. What they hold depends on the manifest's `mcp` and
  the approved powers (see `mcp` above); both are always lists, empty when
  nothing is handed. Hand them to your CLI's own MCP configuration.
- `prompt.images` is a list of `{"mime", "data"}`: the picture's type
  (`image/png`, `image/jpeg`, `image/gif` or `image/webp`, read from its
  bytes) and its bytes in base64, up to 10 pictures of 5 MB each. It is sent
  only to a driver whose manifest says `attachments`, and only when the
  message carries pictures, so a prompt of words alone is the same
  `{"type":"prompt","text":"..."}` line it always was. Hand the pictures to
  your CLI in its own image form.
- `prompt_suggested` is the harness's guess at the user's next message, shown
  in the empty message box and never sent by itself. Send it after that turn's
  `turn_completed`, at most once a turn, and only when `spawn.prompt_suggestions`
  is true: the user can turn it off. It needs `"prompt_suggestions": true` in
  the manifest, which is what puts the switch on the App's page. A guess that
  arrives once another turn has started is dropped.
- `thinking_tokens.tokens` is the turn's thinking-token count, as the harness
  reported it. Send it once a turn, before that turn's `turn_completed`; the
  console shows it beside the turn. It is optional.
- `tool_result.images` is optional: a list of `{"mime", "data"}` (MCP's
  `mimeType` is read too) for the pictures a tool answered with, such as a
  screenshot. The daemon keeps each one whose bytes are a PNG, JPEG, GIF or
  WebP of up to 25 MB, and drops the rest; the result's `text` still says
  what happened.
- `decision_closed.harness_ref` names an ask from an earlier
  `approval_requested` that the harness settled without the console's
  answer: it timed out, or the user answered in the harness's own window.
  The console retires the card and a chat that was waiting on it goes back
  to working. An answer the user gives after the daemon has read the close is
  refused and never written; one already written before the close arrived
  stands. Send it only for an ask you reported and have not been answered.
- A `harness_ref` may be reused for a new ask, after a `decision_closed` or
  in place of an older ask that was never answered. The console shows the
  new ask as a card of its own; an answer to the older card is refused, so
  every `answer` the driver reads is for its newest ask under that
  reference.
- `commands_listed.names` are the command names the harness listed as the chat
  started. It is optional; it only tells the daemon its cached `/` menu is
  behind.
- `approval_requested.options` is a list of `{"id", "label"}`; an option
  without a label is shown as its id. `kind` is `approval` or `question`.
  `interrupts_turn` lists the option ids that end the turn instead of
  continuing it: the daemon does not mark the chat working again after one,
  and your own `turn_completed` settles it. `session_grant` lists the option
  ids that allow the tool for the rest of the chat: the daemon records
  `tool_name` on the chat. Both are optional; an option in neither continues
  the turn and grants nothing.
- `turn_completed.coarse` is `completed`, `interrupted` or `failed`, and
  `subtype` is the harness's own final word. A turn that ended in an error
  says `is_error: true` and puts the harness's own explanation in
  `error_message`.
- A second prompt while a turn is open is refused by the daemon before it
  reaches the driver, unless the manifest says `one_prompt_at_a_time: false`
  or `steers_mid_turn: true`. Only then does a driver receive a `prompt`
  mid-turn.
- On `interrupt`, send Escape (and Ctrl-C if your harness needs it), wait up to
  five seconds for your own end-of-turn signal, then emit
  `{"type":"turn_completed","subtype":"interrupted","coarse":"interrupted","is_error":false}`.
  That is the only boundary a driver may synthesize. Never synthesize a
  successful turn.
- On `shutdown`, end the harness and exit. The daemon kills the driver after
  three seconds.
- Unknown event types and unknown fields are ignored by this daemon, so a
  newer driver does not break an older one. Keep stdout JSON-only.

## What the console shows

Whatever the events say, and no more. A harness whose manifest declares no
models gets no model picker. A driver that never reports an approval gets no
approval cards. A driver that never reports context or cost gets no ring and
no cost row. That is deliberate: a dead control is worse than a missing one.

## Install and trust

A harness plugin runs a program as you, outside any sandbox. The install
screen says so because the plugin declares `run_programs`; read it before
approving. The daemon passes the driver no Cloud secrets, no daemon token and
no store: it inherits your environment, as every harness child does. Your MCP
servers and OpenRemote's own tools reach it only as far as its manifest's
`mcp` and the `agent_tools` / `read_chats` powers you approved allow.

While a chat on the plugin's harness is running, the driver executable lives
inside the plugin folder, so on Windows the plugin cannot be updated or
removed until that chat is stopped. OpenRemote refuses with the chat named
instead of an access-denied.

## Try a driver by hand

A driver is a program. Run it and type a command:

```sh
echo '{"type":"spawn","cwd":"."}' | ./my-harness-driver
echo '{"type":"prompt","text":"hello"}' | ./my-harness-driver
```

The second command prints the events a one-turn session produces. If you see
anything that is not JSON on stdout, fix that first.

## Reference

- `daemon/crates/fixture-driver/` in the OpenRemote repository: the smallest
  complete driver, with `--probe` and a scripted turn.
- `examples/harness-plugin/`: a copyable template.
- The Freebuff plugin: a real driver that owns a terminal, tails a transcript
  and maps it onto these events.
