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

The App keeps all of this in its own history. `own_words` in
`ledger/parts.rs` takes it out again wherever RMA reads that history, so a new
part needs its mark in `tags` there.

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
calls gets them as counts. For the messages it left out it names, in at most
2,000 of those bytes, the files that were changed and the commands that failed
and did not work later (a command by its program or the agent's own words for
it, never its arguments). The new message is not shortened. Earlier
attachments, other tool inputs, outputs and approvals are not part of the
excerpt.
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
note, how to add a server, plugin context. The sender's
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
path (`{"tool_list": n}` or `{"tool_result": n}`, in characters). It does so
after the App has its answer, for at most two seconds, and ignores a failure.
Pictures are not counted, and for an App that loads tools on demand only the
tools it shows from the start are.

## How each part is kept small

**Every App is told in one line what the server holds** (MCP's
`instructions`): the user's shared browser, chats they @-mention, worker
agents and plugins. An App that keeps tools from the model until it searches
for them, as current Codex and OpenCode do, has only that to go by. Claude Code
gets a shorter line instead: it names every listed tool to the model anyway,
also the ones it defers, so the line only says that using them can add tools.

**Tools are listed as a chat comes to need them (Claude Code).** The server
is started with `--staged` for Claude Code only
(`supervisor/composer.rs`, `stages_tools`). It declares
`tools.listChanged`, says in its one line that more tools can come, and lists:

- `read_chat`, always. A mention arrives in the very message that needs the
  tool, so a list change sent then would race the model's first request.
- `show`, always, but for a bot limited to its folder: the one way an agent puts a picture, sound, video, page,
  document or artifact in the chat. It has one line of description and costs
  about 86 tokens.
- `browser_tabs` and `browser_tab_open`, always (`browser::tools::ENTRY`), so
  an agent finds the browser on its own. The rest of the browser tools once
  the chat has the browser in play: its agent called a real browser tool
  (kept by this device in the store's `browser_used` set, never in the
  chat's events, never cleared while the chat lives), the user shared a
  page, a picture of one or a picked element with the chat from the browser
  (`POST /sessions/{id}/browser/shared`, the console's own call, kept in the
  same set; a share with the home screen's composer reaches the chat it
  becomes), or the user turned on Settings > Browser > Give every chat my
  tabs and browser tools (`agent_tabs`). They are in full where Claude Code
  keeps a tool from the model until it is needed, and in the short form below,
  with `rma_tool_schema`, where it sends them all (another provider's model,
  an older version; `loads_tools_on_demand`, and `short` in the gates).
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

The daemon answers what is open at `GET /sessions/{id}/tools/gates`. The
server reads that when it starts, when the client lists, and after each tool
call while a gate is still shut, and sends `notifications/tools/list_changed`
when one opened. Nothing runs on a timer or waits on the daemon in between:
when the user shares a page or turns on `agent_tabs`, a running chat is listed
the browser's tools after its next RMA tool call, and a chat that starts later
has them from the start. A held request for every idle chat would save one step
in those chats only.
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
The model is shown `read_chat`, `show`, `browser_tabs`, `browser_tab_open`,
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
tool definitions on demand by default, on Bedrock and Google Cloud too, and
since 2.1.304 behind a gateway. Setting the variable would only change chats
behind a gateway on an older version, where it can break them.

**Consolidated team tools and compressed unstaged browser schemas.** Team
orchestration defaults (`compact_tools: true`) consolidate the 8 `agents_*`
tools into two action-routed tools: `agents_query` (read-only: `harnesses`,
`list`, `read`, `wait`, `diff`, `machines`) and `agents_act` (mutating: `spawn`,
`message`, `interrupt`, `resume`, `stop`, `stop_all`, `clean`), while
every worker also receives `agents_report` (leaf workers receive only that) and
all harnesses also get
`RMA_CHAT_ID` / `RMA_DATA_DIR` in their environment for zero-schema-cost
orchestration via `rma-cli team`. When `mcp-chat` runs unstaged (Codex,
OpenCode, ACP, plugin Apps), `browser_tabs` and `browser_tab_open` keep their
full schemas, the remaining 16 browser tools keep their exact names and
read/write annotations with compact stubs that name their arguments
and their choices (`(ref, button?: left|right|middle, double?)`), and
`rma_tool_schema` returns any full schema on demand. A browser call with an argument the tool does not have, or without one
it needs, is refused with the arguments it takes. The `element` label of
earlier releases and what is left over from their tool names still pass. For the team pair it also gives what their listing
leaves out, at no cost per request (`GET /sessions/{id}/agents/tools?detail=true`):
what each argument means (`start_id` is the retry key, a wait's `timeout_s`
has its limit), what each action does, and the classic tool of each action,
asked for by its own name (`agents_spawn`). Refusals, reports and worker briefs name the tools the
chat is listed: `agents_act(action:"stop")` in compact mode, `agents_stop` in
classic mode. A message's `mode` is `queue` (the default), `steer`, or
`release`, which also sends on what an interrupt, a stop or a failed turn
held in the worker's queue; a queued message to a held queue is refused with
those ways to send it, since it would never run. `agents_act`
still takes `report` with `status`, but does not list it: a chat with a lead
has `agents_report` for a note. `machine` starts a worker on another of the
user's machines, and `agents_query` `machines` lists those with the Apps each
has for workers.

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
their worker permissions without fetching model catalogs. Each App's line also
says how much of its tightest plan limit is left and when that resets, or
"unknown". Pass a single
`harness` for that App's model and effort catalog. A worker runs with the
permission set for its App in Settings, else with its lead chat's, else with
the App's default. A worker's first brief
includes only the shared-workspace constraint and applicable team guidance.
A final report pushed to the lead is at most 4,000 characters, keeping the
sender and conclusion, and one cut short ends with the exact call that gives
the whole message (`before` and `tail:1`). Wait divides a 12,000-character
excerpt budget among the reports it returns. Progress notes accept up to 4,000
characters; explicit `agents_message` handoffs retain their separate limit.

**Waiting for workers costs one line.** A spawn answers that the report arrives
as a message, so the lead can end its turn. A wait that comes back empty names
only the workers whose state changed since the lead was last told, failed, or
wait for the user, then counts the team in one line; `list` has everyone. It
lasts up to 240 seconds on Codex (which is given 670 seconds for RMA's server),
110 on Claude Code (which moves an MCP call to the background after 120) and 40
on other Apps, by default as long as it may. A message queued for the lead ends
one wait. One steered into its turn ends every wait that runs, and one that
starts before the agent has read it: that is, before the agent writes or thinks
something after a later tool result. RMA cannot see the reading itself, so a
message ends at most two waits made one after the other
(`supervisor/team.rs`, `Steers`), and a subagent's waits do not end again and
again for a message meant for the lead. The
server says how long it keeps the request open (`holds_s`); a chat still running
an older server gets the 40 seconds that one can take. A wait made through
`rma-mcp` ends within 45 of the start of its tool call, since its clients can
give a call up after a minute: `team spawn --wait` waits for what the start of
the worker left, and says so when that is too little to wait at all.

**Reading a chat starts at its newest message.** `agents_query` `read` (and
`agents_read`) gives the newest message, with the ones before it only while
all fit in 2,000 bytes, and at most 8,000 bytes. `tail` asks for a number of
messages in full, up to 40,000 bytes. `read_chat` gives up to 40,000 bytes as
before. Both cut between messages, say which ones they gave, and name the
`before` that gives earlier ones. A tool call is one line: its name with the
file, the agent's own description of a command or else its program and
subcommand, the host of an address, and whether it failed. Repeated calls are
one line, and past ten different ones the earlier are counted. Arguments are
never given whole, since they can hold secrets. Carried history and plugins
that read chats get tool names only, as before.

**A worker's diff starts with an overview.** One that fits 12,000 characters is
given whole. A longer one opens with every changed file and its counts, then
whole files that fit; `page` gives the next ones and `path` one file or folder
inside the worker's. Lock files and minified files are only counted unless
named. For a worker in a shared folder the answer says that it shows everything
uncommitted there, whoever changed it, and which files the worker's own edit
tools named.

`browser_snapshot` delivers at most 8,000 UTF-8 bytes of page content
at once, plus a tab header and untrusted-content wrapper. Pass its returned
`cursor` for the next chunk on the same tab. The daemon keeps a long snapshot
for five minutes after its last page was read, so a page that keeps changing is
still read to its end; a later chunk says when the page has changed since. It
is dropped when the tab goes to another address or closes. `ref` reads one
element with what it holds, and the parts of a page (main, a table, a dialog, a
form) have refs for that. `find` gives only the lines with some text, each
under the lines it sits in. The underlying renderer's 60,000-character limit
applies to the page or to the one element, and the cut says so.

`browser_logs` gives at most 16,000 UTF-8 bytes at once. The browser hands over
each line once, so the daemon keeps what did not fit, up to 1,000 lines for
each chat, tab and kind, and says how many remain. Errors, warnings and failed
requests come first, repeated lines are one line with a count, and loaded
pictures, styles, scripts and fonts are only counted. `filter` asks for
`errors` alone, or for `all` in order, those files included. Lines lost because
the page wrote more than is kept are counted. `browser_evaluate` output is
bounded at 16,000 UTF-8 bytes with an explicit truncation notice.

**A plugin tool's answer is at most 32,000 characters.** A longer one is saved
whole in the chat's own folder (`tool-results/`, the newest 20, deleted with
the chat), and the agent gets the file's path and the beginning of the text.
Claude Code may read that folder without asking. Structured data that is too
long is saved and left out, never cut. Pictures and the error mark stay as they
are, and an answer that cannot be saved is passed on whole.

**`rma-mcp` answers outside agents briefly** (`openremote-cli/src/mcp/`).
A wait returns the reply (up to 32,000 characters), how the turn ended, what is
waiting for an answer, and the `from_seq` that reads the turn in full;
`include_events` adds the raw events. `rma_read_chat` starts at the newest
messages and counts messages and steps, not streamed pieces; `from_seq` reads
on from a place, and `next_seq` is the next one. Lists carry the fields a chat
is picked by (`full` for all) and the `total`, and issue texts only with
`bodies`. Results are compact JSON. One past the server's limit loses whole
rows and says how many.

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

**A bot's long tools are listed in short.** `SHORT_TOOLS` in `bots/mcp.rs`
(`bot_memory_search`, `manage_memory`, `create_routine`, `artifact_read`,
`artifact_create`, `artifact_edit` and `artifact_patch`) are listed like the
browser's: one sentence, the arguments by name with their choices and the
fields of a list's items, and the same read mark. The sentence says what the
names alone would get wrong: that a fact skips the owner's review only when
`user_message` quotes their request, or that a browser wait's `gone` is a text. This holds for every App but
a Pi that loads tools on demand, which gets them in full. `rma_tool_schema` is
listed beside them and gives the whole schema. A call that leaves out an
argument or has one the tool does not take is refused with the arguments it
takes, before the owner is asked to approve it. A number, a yes or no, a list
or an object sent as text is read as what it says, since the short listing does
not give its kind. The bot tools Pi shows from the start stay in full for every
App.

**Bot tools answer briefly.** A question returns its id, a write to an artifact
its id, kind, title and version. `artifact_read` gives at most 32,000 characters
at a time, and lists versions and comments only with `history`. The old names
`bot_ask_user` and `bot_handoff` still work but are not listed, nor is
`bot_schedule_list`: `list_routines` answers with all that is scheduled.

**An artifact is right the first time.** A refused `artifact_create` makes the
bot send the whole content again, so its listing says what `content` holds for
each kind, and a refusal gives the full shape of that kind
(`ArtifactKind::shape`). The text of a page or a document on its own, or a
page as `{html}`, is taken as what it is.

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

**Adding a server is one hint, and only for who asks for it.** Off by default,
and then a chat is told nothing: no hint, no tool, no line in any help. While
Settings > Context > Add servers is on, a chat of the user's own that runs here
gets `<servers>rma-cli server add --help</servers>` once per conversation, and
the command tells the rest when the agent needs it. With the blank line before
it that is 13 tokens in cl100k_base and 14 in o200k_base; CI counts it
(`scripts/hint-tokens.py`) and fails at 15. Bots, workers, chats on a ChatGPT
plan and Apps used without RMA's tools get none, nor does a chat whose
`rma-cli` is not the one beside the daemon.

**The tabs note and plugins' words can be turned off** in the same place. A
plugin's hooks still run and may still refuse a call or shorten its output;
only the text they add stays out.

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
object. A chat whose Claude Code loads tool definitions on demand is listed the
tools past the 64th too, with the name and the description prefix alone. RMA
decides this from the version it found installed, the model and the settings
(`openremote-claude/src/config.rs`, `loads_tools_on_demand`), after
[Claude Code's own rules](https://code.claude.com/docs/en/mcp#configure-tool-search):
2.1.221 or later, or 2.1.304 behind a gateway where `ENABLE_TOOL_SEARCH` is not
`true`; a Claude model of generation 4 or later, or 4.5 on Google Cloud; and not
on Microsoft Foundry, where some deployments refuse it, nor with
`CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS` on, `ENABLE_TOOL_SEARCH` at `false` or
`auto`, or `ToolSearch` denied. Anything RMA cannot tell counts as no. Other
Apps, and Claude Code in those cases, can send every listed tool with every
request and some models take at most 128 of them, so they stop at 64: there the
description of `plugin_tool_info` says how many
are missing, and called without a name it lists those and says that turning off
plugins makes room. It names no other way to run them: a call through a shell
would pass by the rules the user set for the tool. `plugin_tool_info` reads the
exact reviewed schema on demand, one tool at a time, in pages of at most 6 KiB.
It can't run tools or read another project's catalog. The agent still calls the original tool name,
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
plus the `instructions` string. The test
`mcp_chat::tests::what_a_chat_pays_per_request` prints them and fails if
they grow past its bounds, each about 2 percent above the figure:

```sh
cd daemon && cargo test -p openremote-daemon --lib what_a_chat_pays -- --nocapture
```

| Chat | Before (`cad3ff6`) | Classic staged | Compact staged (Claude Code) | Compact unstaged (Codex / OpenCode / ACP / plugin Apps) |
|---|---|---|---|---|
| Plain chat (never browses, no workers) | 3,725 (30 tools) | 682 | 640 | 1,509 (22 tools with `rma_tool_schema`) |
| Chat that browses | 3,725 | 2,199 | 2,156 | 1,509 |
| Chat that browses, every tool sent | 3,725 | - | 1,494 | 1,509 |
| Team lead (has workers, no browser) | 3,725 | 1,250 | 640 | 1,509 |
| Worker (reports up, no browser) | - | 431 | 372 | - |
| Worker with sibling messaging | - | 621 | 706 | - |
| Bot session (interactive, may hand work to another bot) | - | - | 1,637 | 2,441 |
| 32 compact plugin tools (+ `plugin_tool_info`) | - | 1,853 (additive) | 1,853 (additive) | 1,853 (additive) |

The compact columns are what the test printed on GitHub on 2026-12-29. The
classic column and the last bot figure were computed
from the source, counted as the test counts. The bot row is every tool such a chat lists: the 640 of a plain chat
and 997 for the bot's own 15 and `rma_tool_schema`. Before its
long tools were listed in short and the wording was tightened, it was 2,246.

On Pi 1.0.0 and later a plain chat that can start workers is shown 1,382
tokens (its six entry tools, in full) out of the 2,898 its RMA server lists;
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
