# What OpenRemote adds to an agent's requests

OpenRemote never writes a system prompt. What it adds reaches the model in
these ways, and each is kept small because it is paid again and again:

1. **Tool definitions** from each chat's `openremote` MCP server
   (`daemon/crates/openremote-daemon/src/mcp_chat.rs`). Every tool listed is
   sent with every model request: every step of a turn, not just every
   message.

2. **The open-tabs note** added to a delivered message
   (`browser/mod.rs`, `tabs_note`). It stays in the conversation, so every
   note is paid for the rest of the chat.

3. **The bot brief** put in front of a bot chat's message (`app.rs`,
   `bot_brief`), inside `<rma-bot-brief>`. It stays in the conversation, and
   is sent again only when the conversation lost it or the brief itself
   changed (another bot, brief mode, `SOUL.md`, connector or the tools it
   names).

4. **Plugin turn-hook context** appended to a message that opens a turn
   (`plugin_runtime/hooks.rs`), one `<rma-plugin-context>` block per plugin.
   It stays in the conversation, so it is paid for the rest of the chat and
   grows with every turn a plugin adds to. `session_start` context goes the
   same way, once per conversation, and `tool_end` context beside a tool's
   result.

5. **Carried history**, for a chat whose App starts a fresh conversation, and
   **a line naming the sender** when another agent sent the message.

Claude Code, Codex, OpenCode, ACP, Pi 0.99.0 and later, and plugin Apps whose
manifest says `"mcp": true` (and granted `AgentTools`) get the tools and the
tabs note. Antigravity and older Pi get neither, and nor does Grok unless a
plugin with tool hooks is on: its chats then start from an agent file that names
RMA's MCP server, unless the user's own default agent
[cannot be added to](plugins/authoring.md#hooks). A Pi with MCP turned off
or taken over by another extension gets neither too. Bot briefs and hook
context do not depend on either. A Pi or Grok team worker is briefed with
`rma-cli team` rather than the team tools.

When a chat switches Apps, it keeps its RMA history but starts a fresh native
conversation. The first plain message includes a marked excerpt of earlier
messages and tool names, budgeted at 40,000 bytes. It keeps the message that
began the chat (up to 6,000 bytes of it) and the newest messages, cuts between
messages, and says how many it left out. A message with more than eight tool
calls gets them as counts. The new message is not shortened. Earlier
attachments, tool inputs, outputs and approvals are not part of the excerpt.
Choosing an App does not start a turn or send the excerpt.

An App that takes a prompt on its command line gets less, because Windows caps
a command line at 32,767 characters: 12,000 bytes of history (down to 4,000
beside a long bot brief) and 4,000 characters of plugin context. Of the built-in
Apps none does: Grok reads its prompt from a file and Antigravity from its
input. A plugin App says so with
[`prompt_on_command_line`](harness-plugins.md).

## One ledger for what a chat has been told

`daemon/crates/openremote-daemon/src/ledger/` puts every message together and
remembers what each chat's agent has. The order is: bot brief, the owner's late
answers to a bot, carried history, the sender's line, the message, the tabs
note, plugin context. The sender's
line sits directly on the message, so carried history is never credited to
another agent.

The brief, the tabs note and each plugin's `session_start` words are told once.
They are due again when they changed, when the conversation is a new one
(`/clear`, another App, a move it could not follow, a rewind), or when the App
compacted it. Carried history is not sent again after a compaction. Two things
do not make a brief due: the bot writing its own memory, and setting the brief
mode the chat already has, as each run of a routine bound to a chat does.

A part counts as told only once the message carrying it reached the App, and
the conversation it was written for is still the chat's. A turn that fails or
is stopped before its App named a conversation (Grok stopped as it starts)
told nothing, and the history it carried waits for the next message. Opening
words that found no room in a message wait for the next one too. The record is `ledger.json` in the chat's own folder, so it outlives a restart; it
is never synced and is deleted with the chat. One that is missing or cannot be
read means everything is told again.

The record holds sizes, part names, a digest of the brief and digests of tab
addresses, never the text of a part. `GET /sessions/{id}/added-context` returns
the characters added by part, for the last message, for the conversation since
it began or was last compacted, and for the chat, with the size of RMA's tool
list and tool results. The console shows the conversation's figure as "Added by
RMA" in the context card and in `/status`, at four characters to a token. A
chat's MCP server is another process, so it reports through `POST` on the same
path (`{"tool_list": n}` or `{"tool_result": n}`, in characters).

## How each part is kept small

**Tools are listed as a chat comes to need them (Claude Code).** The server
is started with `--staged` for Claude Code only
(`supervisor/composer.rs`, `stages_tools`). It declares
`tools.listChanged`, sends a one-line hint about staged discovery, and lists:

- `read_chat`, always. A mention arrives in the very message that needs the
  tool, so a list change sent then would race the model's first request.
- `browser_tabs` and `browser_tab_open`, always (`browser::tools::ENTRY`), so
  an agent finds the browser on its own. The rest of the browser tools once
  the chat has the browser in play: its agent called a real browser tool
  (kept by this device in the store's `browser_used` set, never in the
  chat's events, never cleared while the chat lives), the user shared a
  page, a picture of one or a picked element with the chat from the browser
  (`POST /sessions/{id}/browser/shared`, the console's own call, kept in the
  same set; a share with the home screen's composer reaches the chat it
  becomes), or the user turned on Settings > Browser > Give every chat my
  tabs and browser tools (`agent_tabs`).
- `agents_query` and `agents_act` when the chat can start or manage workers
  (when `compact_tools` is on, the default); leaf workers that cannot spawn
  receive only `agents_report`, and a worker that can also start workers gets
  `agents_report` beside the pair, so its notes run without asking as a
  leaf's do. When `compact_tools` is off, Claude Code stages
  `agents_harnesses` and `agents_spawn` first and reveals the management tools
  once a worker exists. A read-only chat (plan mode, or a scheduled Look
  Around or Memory Upkeep run) is listed only the team tools that read, and
  none at all until it has workers or a lead: a worker would do what it may
  not.
- Plugin agent tools, as before.

The daemon answers what is open at `GET /sessions/{id}/tools/gates` and wakes
waiting staged servers via `GET /sessions/{id}/tools/gates/wait` (`App::gate_notify`).
The server reads gates when it starts, when the client lists, after each tool
call, and while idle on `wait` (bounded 25s long-poll) whenever a gate is still
shut, sending `notifications/tools/list_changed` immediately when the user
shares a browser tab or toggles `agent_tabs` — with no background polling timer.
What the server has seen open stays open, so a tool a running chat has used is
never taken away.

Why only Claude Code: its client re-lists on `list_changed` for a server
that declares `tools.listChanged` (checked in Claude Code 2.1.317). Codex
0.167.0 has that behind `mcp_tool_list_changed`, a feature "under
development" and off by default, and a plugin's App may ignore it. A tool
those Apps could never be told about would be a lost feature, so they are
listed everything from the start, at the shorter sizes below.

**Pi 1.0.0 and later loads RMA's tools on demand.** RMA's extension
(`openremote-pi/src/mcp-extension.js`) registers RMA's server as deferred.
The model is shown `read_chat`, `browser_tabs`, `browser_tab_open`,
`agents_query`, `agents_act` and `agents_report`, and in a bot's chat
`ask_person`, `message_bot`, `bot_memory_append` and `bot_memory_read`
(`ENTRY_TOOLS`), whichever the chat is offered, and finds the rest with Pi's own tool search, one extra
step the first time. The user's own servers are deferred whole. The extension
starts `mcp-chat` with `OPENREMOTE_MCP_ON_DEMAND=1`: a listed tool then costs
nothing until Pi loads it, so every tool is listed with its full schema,
plugins' included, and there is no `rma_tool_schema`. What each action of the
team pair does is said in its `action` argument. A Pi older than 1.0.0, one
whose version cannot be read, or one with tool search turned off shows every
tool from the start.

OpenRemote does not set `ENABLE_TOOL_SEARCH`. Claude Code already loads
tool definitions on demand on Anthropic's own API by default; setting the
variable would only change chats on a custom endpoint, Bedrock or Vertex,
where it can break them.

**Consolidated team tools and compressed unstaged browser schemas.** Team
orchestration defaults (`compact_tools: true`) consolidate the 8 `agents_*`
tools into two action-routed tools: `agents_query` (read-only: `harnesses`,
`list`, `read`, `wait`, `diff`, `machines`) and `agents_act` (mutating: `spawn`,
`message`, `interrupt`, `resume`, `stop`, `stop_all`, `clean`, `report`), while
every worker also receives `agents_report` (leaf workers receive only that) and
all harnesses also get
`RMA_CHAT_ID` / `RMA_DATA_DIR` in their environment for zero-schema-cost
orchestration via `rma-cli team`. When `mcp-chat` runs unstaged (Codex,
OpenCode, ACP, plugin Apps), `browser_tabs` and `browser_tab_open` keep their
full schemas, the remaining 16 browser tools keep their exact names and
read/write annotations with compact stubs, and `rma_tool_schema` returns any
full schema on demand. For the team pair it also gives what their listing
leaves out, at no cost per request (`GET /sessions/{id}/agents/tools?detail=true`):
what each argument means (`start_id` is the retry key, a wait's `timeout_s`
runs 1 to 40), what each action does, and the classic tool of each action,
asked for by its own name (`agents_spawn`). Refusals, reports and worker briefs name the tools the
chat is listed: `agents_act(action:"stop")` in compact mode, `agents_stop` in
classic mode. A message's `mode` is `queue` (the default), `steer`, or
`release`, which also sends on what an interrupt, a stop or a failed turn
held in the worker's queue; a queued message to a held queue is refused with
those ways to send it, since it would never run. Workers start on this
machine only for now: `machine` says so in its schema ("local" is the one
value that works), and `agents_query` `machines` lists this machine with the
Apps workers may use and says other machines cannot take workers yet.

**Shorter definitions for every App.** The browser's 22 tools are 18:
`browser_tabs` takes `select` or `downloads` (was `browser_tab_select`,
`browser_downloads`), `browser_navigate` takes `url` or `direction` (was
`browser_go`), and `browser_logs {kind}` replaces `browser_console` and
`browser_network`. A call that names two actions at once is refused, never
guessed at. Only tools that read were merged with tools that read, so the
reading ones still run without asking. A merge does widen a grant within its
class: a chat whose user allowed one of the old tools for the rest of the
chat (say `browser_console`) has now allowed the merged tool, and with it
the other actions it took in (`browser_network`'s kind). A read grant never
grows into a write, because no merge crossed that line. Calls by the old names still work
(`browser::tools::current_name`). The `tab`, `ref` and `element` parameter
descriptions, repeated across most tools, are a few words each, and the
team tools' descriptions keep their contract and drop the repetition. Browser
actions no longer ask the model to repeat a natural-language label for a
target: the engine only uses its ref. Old calls that include a label still work.

**Tool results start small.** `agents_harnesses` lists available Apps and
their worker permissions without fetching model catalogs. Pass a single
`harness` for that App's model and effort catalog. A worker's first brief
includes only the shared-workspace constraint and applicable team guidance.
A final report pushed to the lead is at most 4,000 characters, keeping the
sender and conclusion. Wait divides a 12,000-character excerpt budget
among the reports it returns. Use `agents_read` for a condensed transcript
or the worker's chat for the original. Progress notes accept up to 4,000
characters; explicit `agents_message` handoffs retain their separate limit.

`browser_snapshot` delivers at most 8,000 UTF-8 bytes of page content
at once, plus a tab header and untrusted-content wrapper. Pass its returned
`cursor` for the next chunk on the same tab. If the snapshot changed, start
again without the cursor. The underlying renderer's 60,000-character
limit still applies, and refs are still the renderer's. `browser_logs` and
`browser_evaluate` outputs are bounded at 16,000 UTF-8 bytes with an explicit
truncation notice.

**Bot briefs are short.** A brief (`openremote-bots`, `brief.rs`) caps
`SOUL.md` at 6,000 bytes and `MEMORY.md` at 8,000 bytes. A longer memory keeps
its opening and its newest end, and says how many bytes are hidden; a Memory
Upkeep brief carries the whole file. What RMA adds around them stays under
1,700 bytes, connector etiquette not counted. It names only the bot tools the
chat lists, and none when the chat's App has no RMA tools. When an
update of RMA rewords the brief, each bot chat is sent it once more.
An upkeep turn has no tools: it is told how to mark its reply, and the daemon
saves that reply as the new memory when it was made from the file as it still
is. No upkeep runs when memory has not changed since the last one.

**A long memory is read in pages, and never replaced unseen.**
`bot_memory_read` gives at most 8,000 bytes at a time. RMA keeps which parts of
the file each chat has seen, in its brief or in pages
(`bots/memory_view.rs`), and refuses `bot_memory_update` until the chat has
seen all of the file as it is now; the refusal says where to read on. A
conversation that was compacted or started over has seen nothing. The owner's
own editor is not limited.

**What a bot waits for comes once.** Each of these is one message in the chat
that asked, queued when that chat is busy (`bots/loops.rs`, `bots/settle.rs`):
the owner's answer to a question, with the question cut to 200 characters; the
owner's decision on a call, a few sentences; and the result of work handed to
another bot, its last message, capped at 4,000 characters like a worker's
report. When the work failed, the reason comes first inside the same
`<handoff-result>` wrapper: it can be a provider's words. An answer whose chat is
gone goes with the brief of the bot's next chat instead, in
`<rma-owner-answers>`, to one chat only.

A message counts as told once the App took it (`supervisor/tell.rs`,
`ledger/owed.rs`); until then it is tried again, at most three times, and then
waits in the chat's queue. A decision is dropped from the queue when its call has
run meanwhile. Work handed on is reported by the first turn that does not end
only to wait for an answer, a decision or a result. A refusal never starts a
stopped chat, and a result never starts one somebody stopped. A handoff made on
another bot's result counts from that bot's place in the line, so two bots reach
the limit of three hops unless a person writes in between.

**Bot tools answer briefly.** A question returns its id, a write to an artifact
its id, kind, title and version. `artifact_read` gives at most 32,000 characters
at a time, and lists versions and comments only with `history`. The old names
`bot_ask_user` and `bot_handoff` still work but are not listed.

**A webhook is a short form of its body**, about 8,000 bytes at most. The whole
body is saved in the bot's workspace and named; if it cannot be saved the
message is sent without that.

**The tabs note is change-only.** A chat without the browser in play gets no
note. A chat with it gets every tab the first time (at most 5, then "and N
more (browser_tabs lists them)"), then only the tabs opened, moved to
another address (a new query counts), or closed since it was last told, and
nothing when nothing changed. A conversation that lost its notes is told
every tab again. The note shows each
address without its query and fragment, cut to 80 characters, and each
title cut to 60, to keep it short. That is not a privacy boundary:
`browser_tabs` gives the agent the whole address. Private tabs the user has
not handed to agents never reach the daemon, so they are never in a note.

**Hook context is capped per message.** Each plugin gets at most 4,000
characters and all plugins together 8,000, or 4,000 for an App that takes its
prompt on the command line; the block's own tags are not counted. Longer
replies are cut. All plugins together have 8 seconds, and a late reply is
dropped. A `/` command, a message steered into a running turn and the
Direct integration level get none. `session_start` context counts toward the
same caps. The context on one tool result is capped at 4,000 characters for
all plugins together, `session_start` context that goes there included. A plugin can also make a tool's output shorter there; RMA itself
never adds to one.

**Plugin tools are capped at install review.** A plugin offering more than
16 agent tools, a description over 1,024 characters or an input schema over
4,096 bytes is refused when the user reviews the install, with the reason
(`plugin_runtime/manifest.rs`, `tool_budget`). A plugin installed before
the caps keeps working; the daemon notes on stderr that it is over.

**Plugin-heavy chats get compact definitions.** If a chat's approved plugin
definitions together exceed 8 KiB of serialized JSON, RMA lists up to 64
original tools by name with a 48-byte description prefix and a generic argument
object. `plugin_tool_info` reads the exact reviewed schema on demand, one
tool at a time, in pages of at most 6 KiB. It can't run tools or read
another project's catalog. The agent still calls the original tool name,
so granting a call does not grant a gateway to other tools. Third-party MCP
servers are not compressed by RMA.

**Read-only tools run without asking.** The read-only RMA tools (browser reads,
team reads, `read_chat`, `plugin_tool_info`, and in a bot's chat the bot tools
that only read) reach Claude Code through
`--allowedTools`, Grok through `--allow` and Codex as
`mcp_servers.<server>.tools.<tool>.approval_mode = "approve"`, except
`agents_report`, which sends a note to the lead and so still asks on Codex.
OpenCode gets an allow rule for each, after the rules of its permission mode
(`openremote_read_chat`), in Manual, Accept edits and Plan; permissions the
user wrote are left as they are.
On Pi, RMA's extension does the asking: the same list, and any tool its server
marks read only, runs without a question. Grok cannot ask, so plugins' tools
marked read only are in its `--allow` list too.

## Measured cost per model request

Tokens are chars / 4 of the JSON the server sends: the `tools/list` result,
plus the `instructions` string where it is sent. The test
`mcp_chat::tests::what_a_chat_pays_per_request` prints them and fails if
they grow past its bounds:

```sh
cd daemon && cargo test -p openremote-daemon --lib what_a_chat_pays -- --nocapture
```

| Chat | Before (`cad3ff6`) | Classic staged | Compact staged (Claude Code) | Compact unstaged (Codex / OpenCode / ACP / plugin Apps) |
|---|---|---|---|---|
| Plain chat (never browses, no workers) | 3,725 (30 tools) | 666 | 642 | 1,433 (21 tools with `rma_tool_schema`) |
| Chat that browses | 3,725 | 2,266 | 2,242 | 1,433 |
| Team lead (has workers, no browser) | 3,725 | 1,190 | 642 | 1,433 |
| Worker (reports up, no browser) | - | 428 | 366 | - |
| Worker with sibling messaging | - | 603 | 712 | - |
| Bot session (interactive, may hand work to another bot) | - | - | about 2,182 (computed) | - |
| 32 compact plugin tools (+ `plugin_tool_info`) | - | 1,853 (additive) | 1,853 (additive) | 1,853 (additive) |

The bot row is every tool such a chat lists: the 642 of a plain chat and 1,540
for the bot's own 16. It was computed from the source, not yet printed by the
test. It used to say 1,271, which left out the memory,
routine, artifact and delegation tools; the real figure then was about 2,346.

On Pi 1.0.0 and later a plain chat that can start workers is shown 1,341
tokens (its five entry tools, in full) out of the 2,941 its RMA server lists;
Pi's own tool search comes on top and is not counted.

These are what the server sends. Claude Code's own default deferral on
Anthropic's API may keep some of it out of a given request; OpenRemote does
not count on it.

The tabs note, with 5 typical tabs (a pull request, docs, a search, a spec
page, a dev server):

| | Before | After |
|---|---|---|
| Chat that never used the browser | 220 per message | 0 |
| First message once the browser is in play | 220 | 163 |
| Later message, tabs unchanged | 220 | 0 |
| Later message, one tab opened and one closed | 220 | 58 |
| 50 messages, tabs unchanged | about 11,000 kept in history | 163 |

The most RMA can add to one message, with every part at its cap (bot brief,
carried history, sender's line, tabs note, plugin context). The test
`ledger::tests::what_one_message_can_carry` puts such a message together,
prints it and fails if it grows past its bounds:

```sh
cd daemon && cargo test -p openremote-daemon --lib what_one_message_can_carry -- --nocapture
```

| App | Bytes | About |
|---|---|---|
| Takes its prompt in a file or on its input | 65,432 (computed) | 16,400 tokens |
| Takes its prompt on the command line | 25,220 (computed) | 6,300 tokens |
| The next message, nothing changed | 0 | 0 |

These estimates cover the built-in definitions, not the host App's own
tools or actual provider token accounting. The plugin regression separately
checks that a 32-tool fixture catalog takes less than 8 KiB in the compact
list while retaining the exact reviewed definitions on demand.
