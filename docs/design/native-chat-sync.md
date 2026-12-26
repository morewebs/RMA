# Native chat sync

RMA should show the chats a person already has, not just the ones they started
in RMA. Start a Codex or Claude Code chat outside RMA, see it appear without
refreshing, and see new messages as the App saves them. It's the same chat
when switching surfaces, not a copy with a new conversation ID.

## Continuing a chat

A Codex or Claude Code chat opens in the ordinary chat view and has a message
box. Opening it writes nothing. The first message makes it an RMA chat on the
App's own session: the same ID, in the App's own storage and folder. Its past is
copied into RMA's log, and turns added in the App later are read in before the
next message goes out.

**What it runs with.** The chat keeps the model, effort and permission its log
last names, however far back that is. The log is read again when the chat goes
on, so a change made in the App meanwhile counts. A change made in the message
box comes before both. A mode RMA has no word for becomes the nearest one that
allows no more, for example Claude's `dontAsk` becomes Manual, and Codex's
read-only becomes Plan. Only when the log names no permission does the last one
picked in RMA apply. When the log can't be read, RMA asks the person to choose.
If the first message fails, the chat exists already: what is picked after that
is changed on it before the next message.

**Which turns are RMA's.** Claude Code writes the program into each record, and
Codex names each turn, so RMA keeps the names of its own latest turns. Matching
by the message's text is left for logs without either. Notes alone, such as a
compaction, are never a missed turn.

**Where the log is.** It is looked for by its conversation when it is no longer
where it was, compressed ones included. If it can't be read, the message is not
sent and stays in the box.

RMA says a chat is open elsewhere only on evidence, and checks again when a
message is sent:

- **Claude Code** keeps a list of its live sessions, with the process of each.
  The process has to be running, and has to be the one that was listed.
- **Codex** holds the chat's log open while it works in it. A lock file that was
  left behind proves nothing.
- **Either App**: an unfinished turn in a log written in the last 20 seconds,
  unless the turn is one of RMA's own.

These checks run before every message, not only the first, while RMA has no turn
of its own under way in the chat.

A chat that is open elsewhere takes no message in RMA. "Continue in a copy" forks
it instead. A Codex chat that is open but idle in its App holds nothing RMA can
see. When there is an unfinished turn and no evidence of a program, RMA says that
it can't tell and lets the person continue. In a chat that was continued already
it says so once, as a note. A lookup that fails counts the same way.

Archived chats, chats with two different copies and chats whose folder is gone
can't be continued until that is put right in the App or on disk.

## What existed before

- `GET /sessions` calls `Supervisor::session_index`, which loads RMA's own
  store. The console already has a workspace revision stream and a polling
  fallback, but neither can discover chats the store does not know about.
- RMA's Codex driver starts or resumes a specific thread through App Server.
  Its managed App accounts use separate steady homes. RMA can locate a
  Claude Code transcript by ID for recovery or workspace moves. Neither is
  an external chat catalog.
- [Codex App Server](https://learn.chatgpt.com/docs/app-server#list-threads-with-pagination--filters)
  supports paginated discovery, including a separate archive pass, and
  read-only turn/item history. The default source filter is **not** all sources.
  The installed CLI's generated schema also exposes a database-only listing;
  ordinary listing may repair metadata. Confirm actual coverage before making
  the protocol authoritative for a home.
- The [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/sessions)
  documents the local JSONL store and exposes session enumeration and reads.
  [Claude Desktop](https://code.claude.com/docs/en/desktop#coming-from-the-cli)
  can continue a CLI session under the same ID, but keeps a separate session
  list. This proves handoff, not universal Desktop discovery. Trace a
  Desktop-created test chat separately from a CLI chat opened in Desktop.

## What “all” and “real time” mean

| Source | Coverage contract |
| --- | --- |
| Codex CLI, editor, and Desktop | All persisted chats in an enabled home that the adapter can identify, including archived chats and non-default source kinds. Verify each surface with a chat created there. RMA-managed homes are separate sources, not aliases for the default home. |
| Claude Code terminal and VS Code | All persisted top-level sessions in enabled configuration roots, across projects and worktrees. Use session IDs and stored cwd, not folder-name heuristics. Scope background and subagent history separately from top-level chats. |
| Claude Desktop Code tab | Verify Desktop-created **local** sessions and a CLI-to-Desktop handoff. Advertise only the cases verified; show unavailable coverage rather than an empty result. |
| WSL, SSH, other machines | Connect the source on its own machine or environment. Neither a Windows home scan nor linking a Cloud account implies access. |
| Vendor-hosted Codex, Claude Code cloud, and ordinary ChatGPT/Claude chats | Separate sources, not implied by a local coding App. Add only with a supported, user-authorized history/channel interface; mark unavailable otherwise. Local copies of cloud-origin chats can be observed as local copies. |
| OpenCode, Pi, Kilo, Grok, Antigravity, ACP, and plugin Apps | Follow-on adapters. Each must qualify discovery, history, freshness, and handoff separately, using supported interfaces where available. |

The local release target is **p95 under one second from a persisted change to
an update in an open console** on Windows, measured with 1,000 session files
and a warm index. This is not a promise of token-by-token streaming when the
external App only writes after a message or turn. Use a supported live event
source if it demonstrably covers externally owned sessions. Dropped watcher
events heal on a successful reconciliation; schedule a reconciliation at
most 30 seconds after the previous one finishes. A burst or a backfill must
not block the RMA event stream. A chat with no persistable transcript is
not discoverable; a newly created empty file is not yet a chat.

## The seam

1. **Source adapters.** Enabled, locally approved source roots feed provider
   adapters. Each adapter supplies discovery, metadata and paged transcript
   reads, plus source-specific capability and freshness information. File
   events are hints, never proof of deletion or completeness. Attach before
   the initial scan and reconcile changes seen during the scan. File access
   is read-only, constrained to approved roots, and must reject paths
   escaping via links or reparse points. Never inspect credential stores.
2. **Native catalog.** Key chats by `(App, stable local source namespace,
   native session ID)`, not title, cwd, file path, or timestamp. The namespace
   belongs to the canonical storage root, survives daemon restart, and does
   not change when the user's App account label changes. Resolve aliases of the
   same root; never collapse equal IDs from different homes just by UUID.
   Archives and verified copies within a root retain the same key. Conflicting
   copies are not interleaved: flag the conflict and let the user choose.
   Keep the catalog separate from RMA's executable sessions and Cloud log.
3. **Transcript projection.** Page older history on demand. Normalize displayable
   messages into stable item IDs; distinguish user, assistant and
   displayable tool items. Do not show injected instructions, hidden
   reasoning, or raw provider envelopes. In v1, indicate when tool output or
   attachments cannot be rendered rather than making them look empty. An
   unfinished record isn't a parse failure; skip a malformed completed record
   with an explicit gap; never swallow the remaining valid history. Append
   on a verified prefix, invalidate the cursor on replacement, and keep the
   last good view during transient access errors. Never infer that a run is
   idle or complete from silence alone.
4. **Local read model.** Expose paginated catalog and transcript snapshots and
   local-only revision notifications. Default to disabled until the user
   enables a source. Match an existing RMA row only when its local executor,
   App, proven account/root binding and native resume ID agree. Keep that
   RMA row and its operational history; allow opening its native history
   from the same row. Never append watched records to the RMA session log
   or overwrite either transcript. Hide the external twin only on an exact,
   unique binding, not based on a match of titles or timestamps. Preserve
   native archive state and saved project paths, even for missing folders.
   Don't auto-register projects, auto-open chats, or move the selected row
   under the pointer when messages arrive.
5. **Handoff and Cloud, separately.** Local discovery must not create a
   runnable session, read provider credentials, or transfer anything to peers,
   guests, automation, plugins, MCP or telemetry. Later, explicit handoff
   through the App's supported resume path should preserve the native ID and
   permissions. RMA's own lease cannot lock an unrelated terminal or Desktop
   process. If the provider cannot prove a safe handoff, show a native open
   action or leave the chat read-only in RMA. Separately, opt in to encrypted
   mirror sharing on the source machine. Viewing a mirror on another device
   should not grant execution, expose all local sources, or copy credentials
   or vendor data directories.

## Release order

1. **Local live mirror, Codex and Claude Code.** Backfill past chats, show new
   ones live, page history, catch up after downtime, and prove no duplicates
   when the same chat is visible through two surfaces. Keep existing RMA
   chats unchanged. This slice is usable read-only and requires no model calls
   for discovery or reading.
2. **Continue the same chat.** Verify the real App's handoff, including the
   original working folder/account, live ownership, same native ID on the next
   persisted message, and protection against racing senders. Do not replace
   the ID with a fork and call it a continuation.
3. **Other devices and Apps.** Prove phone reconnect and revocation on the
   encrypted channel, then expand the supported-source matrix. Work on
   vendor cloud-only chats only once supported access is established.

The local mirror's acceptance test is a chat started on each claimed surface
while RMA is already open, with no manual import or refresh, followed by a
new message, restart, another update, and an archive or move where supported.
Record counts, latency, version and surface only, not private transcripts.
