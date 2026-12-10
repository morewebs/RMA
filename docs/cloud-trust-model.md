# What another device of your account can do to this computer

Cloud mode joins the user's own computers through moreweb's relay, end to end encrypted. Every device
of that account can reach every other device's daemon API. This page lists, route by route, what that
means in practice: what a peer can make this computer do, and what it cannot.

The gate is code, not policy: `peer_gate` in `daemon/crates/openremote-daemon/src/http.rs` serves the
same handlers the console uses, but only for the routes in `PEER_ROUTES`. If you change that list,
change this page in the same commit. A route that forwards a body the peer chose is a row, because
the peer picked every argument in it.

## How a peer's request arrives

1. The peer's daemon opens a sealed link to this one over the relay (`openremote-cloud/src/mesh.rs`).
   The link's Noise handshake, against a key pinned from the registry, is what proves the caller is a
   device of the account (`mesh.rs`, `update_devices`).
2. The request is handed to `peer_router` (`host.rs`), which runs it through `peer_gate` and then
   through the normal handler.
3. The identity the handler sees is the link's device id, plus the name and kind the registry holds
   (`PeerContext`, `mesh.rs:26-32`). The daemon token plays no part on this path.

There is no per-request human confirmation and no flag saying "a person clicked this". The console's
own "start this chat on my machine" flow sends exactly the same body over exactly the same channel
(`cloud_http.rs`, `create_remote`), so the receiving daemon genuinely cannot tell the user's click
from a peer's client. That is a property of the design, not an oversight to patch quietly.

## The four tiers

| tier | what the gate checks on top of the pinned link |
|---|---|
| Sync | nothing. Any device of the account may copy synced chat logs, and the account's Global plugin records and copies. |
| Machine | this computer must be a machine (`mesh().kind() == "machine"`), and its local `/cloud/trust` policy must consent to the calling peer (`peer_may_drive`). A phone may drive a machine when consented. |
| Chat | this computer must be a machine, its `/cloud/trust` policy must consent to the calling peer, and the chat must be synced and executing here. A private chat answers 404, the same answer as a chat that does not exist. |
| Read | the chat must be synced and executing here (`synced_here`, checked in `peer_gate` before the handler runs), the same 404 as the Chat tier otherwise. This computer need not be a machine: any device that shows a synced chat may read its pictures, as any device may copy its events. |

## The rows

129 rows: 5 Sync, 99 Machine, 24 Chat, 1 Read. "Sessions" and "chats" are the same thing; the API calls them
sessions.

### Sync tier (5)

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /sync/summary` | Sync | list every synced chat on this computer: id, executor device, head, updated_at, plus deletion tombstones | see a private chat at all: the store filters to chats with an executor (`store.rs`, `summaries`) |
| `GET /sync/sessions/{id}/events` | Sync | read a synced chat's event log verbatim, from an event number (`seq >= from`, `store.rs`): the whole transcript, tool inputs and outputs included | read a private chat (404, `sync.rs`, `range`), read a tombstoned chat (410), or write anything into the log through this route |
| `GET /sync/plugins` | Sync | list the account's Global plugin records this computer holds: name, marketplace, version, runtime, the powers the installing device approved, the content hash, removed or not (`plugin_runtime/global.rs`) | install anything, here or on the caller: a record is shown to the user on the caller for review |
| `GET /sync/plugins/{id}/archive` | Sync | copy the files of a plugin installed here for every device, in slices, only while they are exactly the bytes the caller names. The receiver checks the whole archive against the record's sha256 before unpacking it, takes only a .tar.gz, and unpacks within a size cap | copy a plugin installed for this machine or a project (404), another version (409), its settings or secrets (kept outside the plugin's folder) |
| `GET /notices` | Sync | read the static third-party license notices bundled into the daemon binary | read arbitrary files or mutate state |

### Machine tier (99)

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /capabilities` | Machine | learn this machine's daemon version, harnesses, platforms, and what the daemon can do | change anything |
| `GET /machines` | Machine | see the machines this daemon knows, with their synced chats | see a private chat: `for_peer` filters each machine's session list to chats that run here (`http.rs`) |
| `GET /harnesses/{id}/models` | Machine | make this machine probe a harness for its model list (the probe starts the harness CLI briefly) | choose a model, or talk to a harness that is not installed |
| `POST /harnesses/{id}/catalog/refresh` | Machine | refresh a plugin harness's model catalog on this machine | refresh a harness that is not installed |
| `GET /fs/dirs` | Machine | list directories anywhere the daemon's user can read, for the folder picker | read a file's contents |
| `GET /commands` | Machine | ask a harness for its slash commands and agents, read through the harness's own backend here (the same list the console's `/` menu shows) | run one |
| `GET /files` | Machine | enumerate file and folder names under a folder it names, or under this computer's home folder by default: paths only, ranked for a query, truncated | read file contents; the walk lists names |
| `GET /acp/harnesses` | Machine | list custom ACP harness configurations on this machine | read local secrets outside the ACP config |
| `PUT /acp/harnesses` | Machine | save custom ACP harness configurations and re-probe them on this machine | overwrite reserved built-in harness IDs |
| `POST /harnesses/{id}/signin` | Machine | start a harness's own interactive login on this machine | complete it alone (see the next row), or read the credential afterwards |
| `GET /harnesses/{id}/signin` | Machine | poll that login's view, including the vendor's words and any URL or code it shows | - |
| `POST /harnesses/{id}/signin/input` | Machine | type answers into that login prompt, so the harness on this computer ends up authenticated as whatever the peer chose | get at an existing credential: that is a fresh login |
| `POST /harnesses/{id}/signin/stop` | Machine | abandon that login | - |
| `GET /harnesses/{id}/accounts` | Machine | list the machine's managed App account IDs, labels and sign-in status | read provider credentials, identities or local configuration paths |
| `POST /harnesses/{id}/accounts` | Machine | create an account record for an App that supports it | sign in or change the App's existing login |
| `PATCH /harnesses/{id}/accounts/{account}` | Machine | rename or disconnect a managed account | remove its chats, rename the default provider sign-in, or disconnect an account while it is signing in |
| `POST /harnesses/{id}/accounts/{account}/signin` | Machine | start Codex's device authorization in a separate configuration | complete provider approval or reconnect to a different provider identity |
| `GET /harnesses/{id}/accounts/{account}/signin/{run}` | Machine | poll the matching run's provider verification link, one-time code and result | read the CLI's raw diagnostics or the saved credentials |
| `POST /harnesses/{id}/accounts/{account}/signin/{run}/stop` | Machine | stop the matching sign-in run | stop a different or newer run |
| `POST /machines/{id}/harnesses` | Machine | install a harness CLI on this computer, running its owner's installer (and, with `with_runtime`, a Node runtime first) | install something that is not a known harness, or install one already present (409) |
| `POST /sessions` | Machine | create a chat here: harness, folder, model, effort, model endpoint, bot, and the harness's permission word. A chat a peer creates is synced | name another device (400, a chat runs where it is created), create on a phone (409), use a folder that is not an existing absolute path (422), or create a private chat |
| `POST /sessions/with-app-account` | Machine | create a synced chat on this machine with a ready managed account for its App. The executor stores the account ID with the chat | use another machine's account, combine a managed account with a custom endpoint, or fall back to the App's existing login |
| `GET /projects` | Machine | list this machine's projects | - |
| `POST /projects` | Machine | add or update a project entry (store metadata only) | point a project at a folder that is not an absolute existing directory |
| `DELETE /projects/{id}` | Machine | delete a project entry | delete the folder on disk |
| `GET /model-endpoints` | Machine | list custom model endpoints: names, harnesses, base URLs, model ids | see their API keys: the store hands metadata only (`http.rs`, `list_model_endpoints`) |
| `POST /model-endpoints` | Machine | add or update a custom model endpoint on this machine | read back stored API keys |
| `POST /model-endpoints/default` | Machine | set or clear the default custom model endpoint for a harness on this machine | invent an endpoint that does not exist |
| `DELETE /model-endpoints/{id}` | Machine | delete a custom model endpoint on this machine | affect chats on other machines |
| `POST /model-endpoints/{id}/enabled` | Machine | enable or disable a custom model endpoint on this machine | read stored API keys |
| `GET /model-endpoints/{id}/models` | Machine | make this machine fetch the endpoint's live model list (a network call with the stored key, the key is not returned) | read the key, or use it against another address |
| `GET /plugins` | Machine | list built-in harnesses, installed plugins, discovered repo plugins, and pending global plugins on this machine | read plugin secrets |
| `POST /plugins/stage` | Machine | stage a plugin from a marketplace entry, folder, git repo, archive, or global sync record for review on this machine | enable or run the staged plugin before install approval |
| `POST /plugins/stage/{id}/install` | Machine | install a staged plugin on this machine with approved powers and scope | install a stage ID that does not exist |
| `POST /plugins/stage/{id}/cancel` | Machine | discard a staged plugin before installation | affect installed plugins |
| `POST /plugins/{id}/enabled` | Machine | enable or disable an installed plugin on this machine | bypass power approval for an unapproved repo plugin |
| `POST /plugins/{id}/remove` | Machine | uninstall a plugin from this machine | remove built-in harnesses |
| `GET /marketplaces` | Machine | list configured plugin marketplaces on this machine | - |
| `POST /marketplaces` | Machine | add a plugin marketplace source on this machine | install plugins automatically |
| `GET /marketplaces/catalog` | Machine | read the cached marketplace plugin catalog on this machine | - |
| `POST /marketplaces/{name}/refresh` | Machine | refresh a marketplace catalog from its source on this machine | install plugins automatically |
| `POST /marketplaces/{name}/enabled` | Machine | enable or disable a marketplace on this machine | remove installed plugins |
| `POST /marketplaces/{name}/remove` | Machine | remove a marketplace source on this machine | remove installed plugins |
| `GET /plugins/{id}/settings` | Machine | read a plugin's settings schema, non-secret values, and whether each secret is set | read secret values back |
| `POST /plugins/{id}/settings` | Machine | save plugin settings and write-only secrets on this machine | read secret values back |
| `GET /plugins/{id}/files/{*path}` | Machine | fetch an enabled, approved plugin's own UI assets to run in a sandboxed iframe | climb outside the plugin's folder or read files of a disabled/unapproved plugin |
| `POST /plugins/{id}/request` | Machine | invoke a process plugin's declared UI request handler (`ui/request`) on this machine | call a disabled plugin or bypass plugin runtime checks |
| `POST /plugins/{id}/fetch` | Machine | proxy an HTTP request through an enabled JS plugin on this machine with its declared secrets/hosts | exfiltrate secrets to undeclared hosts or bypass plugin powers |
| `POST /plugins/{id}/call` | Machine | invoke a JS plugin's approved chat bridge call (`chats/list`, `chats/read`, `chats/start`, `chats/prompt`, `chats/stop`) | bypass the plugin's approved powers or project scope |
| `GET /mcp-servers` | Machine | list configured MCP servers on this machine | - |
| `POST /mcp-servers` | Machine | add or update an MCP server on this machine | - |
| `DELETE /mcp-servers/{id}` | Machine | delete an MCP server on this machine | - |
| `POST /mcp-servers/{id}/enabled` | Machine | enable or disable an MCP server on this machine | - |
| `POST /mcp-servers/{id}/key` | Machine | acknowledge an MCP server's changed key or fingerprint | - |
| `GET /automations` | Machine | list scheduled and webhook automation rules and recent runs on this machine | read webhook secrets |
| `POST /automations` | Machine | create or update an automation rule on this machine | - |
| `DELETE /automations/{id}` | Machine | delete an automation rule on this machine | delete past chats created by the rule |
| `POST /automations/{id}/enabled` | Machine | enable or disable an automation rule on this machine | - |
| `POST /automations/{id}/run` | Machine | trigger an automation rule immediately on this machine | start overlapping runs for the same rule |
| `GET /agents/settings` | Machine | read agent delegation limits and settings on this machine | - |
| `POST /agents/settings` | Machine | update agent delegation limits and settings on this machine | - |
| `POST /git/places` | Machine | query git branch and worktree labels for chat folders on this machine | modify git state or read file contents |
| `GET /bots` | Machine | list bots on this machine (optionally with full config, soul, memory) | - |
| `POST /bots` | Machine | create a bot on this machine | - |
| `GET /bots/templates` | Machine | list starter bot templates | - |
| `POST /bots/import` | Machine | scan or import a bot from a folder on this machine | import raw secrets rejected by the bot validator |
| `GET /bots/{id}` | Machine | read a bot's configuration on this machine | - |
| `PATCH /bots/{id}` | Machine | update a bot's configuration on this machine | - |
| `PUT /bots/{id}` | Machine | replace or update a bot's configuration on this machine | - |
| `DELETE /bots/{id}` | Machine | delete a bot on this machine | - |
| `GET /bots/{id}/soul` | Machine | read a bot's `SOUL.md` on this machine | - |
| `PUT /bots/{id}/soul` | Machine | update a bot's `SOUL.md` on this machine | - |
| `GET /bots/{id}/memory` | Machine | read a bot's `MEMORY.md` on this machine | - |
| `PUT /bots/{id}/memory` | Machine | update a bot's `MEMORY.md` on this machine | - |
| `GET /bots/{id}/memory/history` | Machine | list a bot's memory snapshots on this machine | - |
| `POST /bots/{id}/memory/undo` | Machine | undo a bot's memory edit to a snapshot | - |
| `GET /bots/{id}/acl` | Machine | read a bot's access control rules on this machine | - |
| `PUT /bots/{id}/acl` | Machine | update a bot's access control rules on this machine | - |
| `POST /bots/{id}/acl/check` | Machine | evaluate a bot ACL test request | - |
| `GET /bots/{id}/connectors` | Machine | read a bot's connector configuration on this machine | read raw secrets rejected by the bot store |
| `PUT /bots/{id}/connectors` | Machine | update a bot's connector configuration on this machine | store raw secret strings |
| `POST /bots/{id}/guard/check` | Machine | evaluate a bot Safety Guard test request | - |
| `GET /bots/{id}/activity` | Machine | read a bot's activity audit log on this machine | - |
| `GET /skills` | Machine | list discovered `SKILL.md` skills across Apps on this machine | - |
| `POST /skills/toggle` | Machine | enable or disable a skill on this machine | - |
| `GET /github/issues` | Machine | list GitHub issues via `gh` CLI for a repository on this machine | mutate issues |
| `GET /github/prs` | Machine | list GitHub pull requests via `gh` CLI for a repository on this machine | mutate pull requests |
| `GET /github/prs/{number}/checks` | Machine | read CI check runs for a pull request via `gh` CLI | mutate checks |
| `GET /github/prs/{number}/comments` | Machine | read review comments on a pull request via `gh` CLI | post comments |
| `POST /github/prs/{number}/fix-prompt` | Machine | compose a prompt from failing PR checks and comments | mutate pull requests |
| `GET /push/subscriptions` | Machine | list web push subscriptions registered on this machine | - |
| `POST /push/subscriptions` | Machine | register a web push subscription on this machine | - |
| `DELETE /push/subscriptions/{id}` | Machine | delete a web push subscription on this machine | - |
| `GET /push/policy` | Machine | read push notification trigger policy on this machine | - |
| `PUT /push/policy` | Machine | update push notification trigger policy on this machine | - |
| `POST /push/test` | Machine | prepare or send an encrypted test push notification on this machine | include plaintext prompt or code content |
| `GET /receipts/{request_id}` | Machine | query the idempotency receipt for a prior request ID on this machine | mutate state |
| `GET /diagnostics` | Machine | read redacted daemon version, schema, counts, and harness availability | read transcripts, paths, or secrets |
| `POST /state/backup` | Machine | write a timestamped backup of the daemon store inside the daemon's own data folder | write to a caller-chosen path |

A harness a plugin provides is a machine harness like any other: once the
plugin is installed here, `GET /capabilities` lists it and a peer may start a
chat on it through `POST /sessions`. Installing a harness plugin is therefore
also a choice about what this computer will run for every device of the
account.

### Chat tier (24)

All 23 require a machine, and a chat that is synced and executing here. What they share: none of them
can touch a private chat or point a chat at a folder this machine has not registered as a project.

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `DELETE /sessions/{id}` | Chat | delete a synced chat running here and announce a tombstone across devices | delete a private chat (404 at the gate) |
| `GET /sessions/{id}/decisions` | Chat | list pending approval or question decisions for a synced chat running here | inspect a private chat's decisions (404) |
| `POST /sessions/{id}/prompts` | Chat | send a message into the chat, which starts a turn on this machine | pick the model or the permission word for that turn; those are the chat's own settings |
| `POST /sessions/{id}/queue` | Chat | queue a message behind the running turn | bypass the queue |
| `POST /sessions/{id}/queue/resume` | Chat | release a queue the user held | - |
| `POST /sessions/{id}/queue/{item}/remove` | Chat | drop one queued message | - |
| `POST /sessions/{id}/queue/{item}/steer` | Chat | move a queued message into the running turn | - |
| `POST /sessions/{id}/steer` | Chat | inject a message straight into the running turn | - |
| `POST /sessions/{id}/settings` | Chat | change model, effort, fast, and the harness's permission word. A permission change is saved immediately and applies to the next prompt, including a queued prompt | change the permission of a reply already in progress |
| `POST /sessions/{id}/endpoint` | Chat | point a stopped chat at one of the custom endpoints already stored on this machine, or back at the harness's own provider | invent an endpoint or switch a chat bound to a managed account to an endpoint |
| `POST /sessions/{id}/interrupt` | Chat | interrupt the running turn, keeping the chat alive | - |
| `POST /sessions/{id}/stop` | Chat | stop the chat's process | - |
| `POST /sessions/{id}/resume` | Chat | start the chat again, which re-passes its stored model and permission word | choose new settings as part of the resume |
| `POST /sessions/{id}/title` | Chat | rename the chat, which every device shows | - |
| `POST /sessions/{id}/workspace` | Chat | move the chat into one of this machine's projects, named by its id, or out of every project into the home folder; an idle harness restarts there, and its conversation is copied beside the new folder (claude) or carried into the next message | name a folder: the body takes a project id, a path never parses as one (400), and an id that is not one of this machine's projects is 404; move a chat while a turn runs (409) |
| `POST /sessions/{id}/app` | Chat | switch an idle chat to an enabled, installed App on the same computer; its next message carries bounded chat context into a fresh native session | interrupt a running turn or dismiss a pending decision; use stale App selection; carry over native IDs, provider accounts, endpoints or session tool grants |
| `POST /sessions/{id}/team/stop` | Chat | stop all worker chats spawned by a synced lead chat running here | touch a private chat or another lead's workers |
| `GET /sessions/{id}/snapshots` | Chat | list recorded per-turn shadow git snapshots for a synced chat running here | inspect a private chat's snapshots (404) |
| `POST /sessions/{id}/turns/{turn_id}/revert` | Chat | revert the working tree of a synced chat to a turn's shadow snapshot (`files_only`) | revert a private chat (404) or rewind a synced append-only log (`files_and_rewind` returns conflict on synced chats) |
| `POST /sessions/{id}/fork` | Chat | fork a synced chat before a message into a new synced chat on this machine | fork a private chat (404) |
| `POST /sessions/{id}/wake` | Chat | wake an idle-sleeping synced chat on this machine | wake a private chat (404) |
| `GET /sessions/{id}/recovery` | Chat | run recovery preflight on a synced chat's native session file | inspect a private chat (404) |
| `GET /sessions/{id}/history` | Chat | read bounded transcript history and pending decisions for a synced chat running here | read a private chat (404) |
| `POST /decisions/{id}/answer` | Chat | answer any pending approval or question in the chat: allow, deny, or an "always allow" that stores a tool grant for the chat | answer a decision belonging to a private chat (404), or forge a decision id that is not pending here |

### Read tier (1)

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /sessions/{id}/blobs/{sha}` | Read | fetch one picture a synced chat that runs here carries (a pasted picture, a page's screenshot, a picked element's picture), by its sha256, with its type | read a private chat's pictures (404 at the gate), a picture another chat holds (`held_by`: the picture's record must name this chat, else 404), or any file that is not a stored picture: the name must be a sha256 (`Blobs::is_name`). The console's own `GET /blobs/{sha}` is not a peer route |

## One-way notes, which are not rows

Some of what a peer can do is not a route. The mesh also carries notes, handled by `on_note` in
`daemon/crates/openremote-daemon/src/sync.rs`, so `PEER_ROUTES` does not gate them and no tier
applies. Five types reach it. Four of them are about chats, and none of the four can touch a private
chat; the fifth carries no chat at all and is the one described after the table. A sixth,
`plugins.global`, is handled beside them by `plugin_runtime/global.rs` and is described last.

| note | what it does on this computer | a private chat |
|---|---|---|
| `sync.watch` | subscribes the sender to a chat's live events, so its turns stream to that device. Accepted only when this computer runs the chat (`executes_here`); the same note with `on: false` unsubscribes | ignored: a private chat has no executor, so the note fails the `runs_here` check |
| `sync.events` | appends events to a chat's log, attributed to the sender. The store takes them only from the chat's executor and only in sequence, and a gap makes this computer pull the missing range (`store.rs`, `append_replicated`) | refused: a private chat names no executor, so the attribution cannot match |
| `sync.head` | makes this computer pull from the sender when the sender's head is ahead of its own (`pull`) | nothing happens: it writes nothing itself, and what comes back is checked the same way as an append |
| `sync.tombstone` | deletes a synced chat when `at >= session.updated_at`: stops it if it is running here, records the tombstone with `by` bound to the authenticated sender (`peer.device_id`), and stops syncing it (`apply_tombstone` + `tombstone_checked`) | returns before it stops, tombstones or forgets anything |
| `sync.browser` | when `accept_browser_sync` is enabled in `/cloud/trust`, merges this computer's browser settings and bookmark tree key by key by stamp (`browser/sync.rs`, `on_note`); when disabled, the note is refused and logged | nothing at all: the note names no session, so it never reaches chat data, and history, cookies, site storage and the tabs to restore are not in it |
| `sync.browser.tabs` | replaces the sender's list of open web tabs under Recent tabs when the user enables tab sharing. The mesh identifies the sender. An off note removes that device's list | the note contains no chat data or private browser tabs |
| `plugins.global` | keeps the account's newer record of a Global plugin. A live record installs, updates and grants nothing: the user is shown it under Plugins, and installing it means fetching the copy, checking it is exactly the recorded bytes, reviewing it and approving it here, where its powers are read from the copy. A removed record dated after this computer last installed or changed the plugin turns its Global copy off, and the Plugins page lists it as removed on another device: its files, settings and secrets go only when the user here removes it. A record's date is held to at most five minutes past this computer's clock, and a note's writer is the device that sent it. A copy installed here for this machine or a project is never touched. Records name a folder or file on the sending computer by its kind only | nothing at all: the note names no session |

The tombstone is a deletion, and it is the one that matters. It is also how a deletion crosses
devices: the computer where a synced chat was deleted sends one, the copies apply it, and that is why
the chat disappears on the other device. A peer that sends one deletes any synced chat id here,
running or stopped, and the code does not check that the sender is that chat's executor. It also
lands on an id this computer never held: the tombstone is recorded anyway, and a chat with that id
that syncs here later is refused from then on. Nothing in the route table above does that, and no
route undoes it: after a tombstone, `/sync/sessions/{id}/events` answers 410 and every summary skips
the chat, so deletion here is a one-way door.

A tombstone carries the time it was made, and both `apply_tombstone` and `Store::tombstone_checked` compare `stone.at` against `session.updated_at`: a stale or retried tombstone older than newer work on the chat is refused without stopping the running chat or deleting its data, and `on_note` always binds `stone.by` to the authenticated mesh sender (`peer.device_id`) rather than trusting an arbitrary id inside the payload.

`sync.browser` can be opted out locally through `PUT /cloud/trust` (`accept_browser_sync: false`), in which case incoming browser notes are logged and ignored without modifying bookmarks or settings.

One thing follows that a reader should not have to discover: `sync.events` naming an id this
computer does not hold is not only an append. The store accepts a copy that opens with a
`session.created` and names the sender as its runner, so a peer can make a synced chat appear in
this computer's Cloud list, the same shape the Sync tier's pull already allows.

`sync.browser` is the same kind of door as the tombstone, one collection further out. Any device of
the account may send it, and it writes this computer's browser settings and bookmark tree without
asking: a peer can set a value, change one the user wrote, add a bookmark or delete one, and the
result is what the next person at this computer sees. Nothing here records which device changed what,
and no route undoes it. What it cannot reach is on the other side of the same table: the note names
no session, so no chat's data takes part, and the four collections that stay device-local (history,
cookies, site storage, the tabs to restore) are not in the note at all. The merge is per key by
stamp, so every device converges on the newest write rather than the last one to arrive, and a note
a version behind cannot be mistaken for a chat one; none of that is a protection against a peer who
simply means it. Removal is: a device taken off the account stops being a device of the account, and
its notes stop arriving with its key.

The note is bounded, which is what stops a broken or hostile peer from growing this computer without
limit. One note may carry at most 5,200 rows (the two collections' ceilings together) and no row's
value may exceed 4 KiB; a note over either ceiling, or one introducing more keys than a collection
can hold, is ignored whole with a named reason (`Refused` in `browser/sync.rs`) rather than half
applied. The store itself holds at most 200 settings and 5,000 bookmarks: at a ceiling a new key is
refused and the rows already held stay. Dropping the oldest by stamp was the alternative and it is
the wrong door, because it would let a peer evict a bookmark the user made by inventing a newer one.
A local row above the value ceiling is left out of this device's own snapshot for the same reason: a
peer refuses the whole note for one, and sending it would stop this device's sync to say nothing. The
numbers sit far above a real profile (tens of settings, and bookmarks in the hundreds to low
thousands) and are pinned by a test, so raising one is a decision rather than a tweak.

The private-chat refusal is by construction in each of the four chat paths, not one shared check.
Only the tombstone path has a test (`sync.rs`,
`a_tombstone_naming_a_private_chat_is_refused_and_its_data_survives`); the other three are read
from `on_note` and `append_replicated`. The browser note goes a different way: it names no session
to refuse, its merge rules are unit tested (`browser/sync.rs`), and two daemons sharing a setting
and a bookmark deletion are driven end to end in `tests/e2e_browser_sync.rs`.

## The uncomfortable part

The approval gate guards against a harness, not against a device.

Proven end to end against this code: a machine of the same account can

- start a chat here with an approval-bypassing permission word (`POST /sessions` with
  `permission_mode: "bypassPermissions"`, which the harness's own `--permission-mode` receives; the
  word is the harness's, and the console offers exactly these words in its picker),
- convert a stopped chat to that word and let the next resume use it (`POST /sessions/{id}/settings`;
  the stopped-chat path is pinned by `tests/e2e.rs`,
  `a_picked_permission_word_survives_the_init_echo_and_resume`),
- and answer the prompts the harness asks, including "always allow", through
  `POST /decisions/{id}/answer`.

The same settings route can also change the saved word without a stop. This applies to
the next prompt, including a queued prompt, not to the current reply.

So a prompt that appears to be the user's approval may be an approval by any device of the account,
and a chat may run with approvals off before the user ever sees it. A future contributor deciding
what is safe to forward should assume a peer can do all of the above; the allowlist keeps them from
the rest of the daemon's API (`api_routes` plus the Global plugin sync routes,
of which these 128 method and path pairs are peer rows), not from driving a
chat.

## What actually protects the user in Cloud mode

- They chose the devices. Joining the account takes a sign-in in that device's system browser, or an
  enrollment code minted by a device already on it. Nothing joins silently.
- Removal is real. A revoked device's synced chats are purged here (`host.rs`, `revoked`), and its
  key stops matching the pin.
- Private chats stay private. They never leave the computer, are invisible to peers on every route
  above, and the answer is 404 rather than 403 so a peer cannot even learn one exists. The note
  channel refuses them too (see One-way notes).
- A chat runs where it was created, and only on machines. A desktop that is not a machine refuses to
  be driven at all (409 `not_a_machine`). A phone cannot run chats.
- Local trust controls (`GET`/`PUT /cloud/trust`, console-only, never in `PEER_ROUTES`): this computer can disable remote control globally (`allow_remote_control`), restrict driving to an explicit peer allowlist (`allowed_remote_peers`), block specific peers (`denied_remote_peers`), opt out of `sync.browser` (`accept_browser_sync`), keep command-plugin auto-reruns disabled by default (`auto_rerun_plugin_commands: false`), and require SHA-256 pinning for marketplace plugins (`require_plugin_sha256`).
- Actor attribution on events: `Event` carries an optional `actor_device_id` (`openremote-core/src/events.rs`), stamped by default with the writing device on `Store::append_batch` and overrideable via `Store::append_batch_as` for remote callers.
- Every action lands in the chat's own event stream: prompts, queueing, interrupts, settings
  changes, decision requests and answers are events the user's console renders.
- The console talks only to its own daemon on 127.0.0.1, with an owner-only token. A peer is never
  the console.

## What does not protect the user

- The approval gate, as above: it is a gate against a harness that asks, not against a consented device that
  answers.
- Per-handler remote actor propagation: `Event.actor_device_id` defaults to the executing device unless a handler explicitly forwards the calling `PeerOrigin` through `append_batch_as`.
- The permission word as a safety control. It is the harness's vocabulary, chosen by whoever creates
  or stops the chat, and no layer checks that the word is a cautious one.
- Anything on this page being "not available to your other devices". The gate is a list; a route
  added to `PEER_ROUTES` is open to every device of the account from that commit onwards, with no
  second check. The note channel is not in that list at all, so no "cannot" column above describes
  what a note can do (see One-way notes).
- The pins file as a last line of defence: `pins()` treats an unreadable `peers.json` as no pins at
  all, so a corrupted file re-pins whatever the registry serves (`mesh.rs:335-340`). It is a detection
  mechanism, not an authority.

## Rows that look dangerous and are not reachable by a peer

Kept here so the next reader does not have to re-derive it. These are console routes: a peer asking
gets 403 (`not available to your other devices`), and Cloud's own routes are not routed for a peer at
all (404, pinned by `tests/e2e_cloud_mesh.rs`). This section is about routes. Deleting a chat is not
refused outright: the route below is, and a peer can still delete a synced chat here through the
`sync.tombstone` note in the section above, which is also a deletion and also one-way. What is
refused on every path, route and note alike, is touching a private chat.

- Reading private chats or listing all chats (`GET /sessions`, `GET /sessions/{id}`,
  `GET /sessions/{id}/events`), and `POST /sessions/{id}/sync`.
- Browser routes (`/browser/*`), daemon lifecycle routes (`/daemon/*`), `/openapi.json`, internal MCP tool routes (`/sessions/{id}/plugins/{tools,call}`, `/sessions/{id}/agents/{tools,call}`, `/sessions/{id}/bots/{tools,call}`), deleting a machine (`DELETE /machines/{id}`), and every Cloud route (`/cloud/...`, including `/cloud/trust`).

## Unverified on this page

- The sign-in relay rows (`POST /harnesses/{id}/signin` and its input) are read from the code, not
  exercised end to end: no test drives a peer through a vendor login. The capability follows from the
  handler and the tier, but the exact vendor behaviour behind it was not reproduced.
- The `with_runtime` half of harness install (pi's Node setup) is read from `install.rs` and
  `supervisor.rs`, not run.
- `GET /model-endpoints/{id}/models` making a network call with the stored key is read from the
  handler and the endpoint store, not observed against a real gateway.
- The Read tier's `GET /sessions/{id}/blobs/{sha}` is read from `peer_gate` and `get_session_blob`
  (`http.rs`) and `held_by` (`openremote-core/src/blobs.rs`, unit tested), not driven by a peer in
  `tests/e2e_cloud_mesh.rs`.
- `POST /sessions/{id}/workspace` is driven from the console in `tests/e2e_chat_move.rs`; the peer
  path is the same handler behind the Chat tier's gate, not driven by a peer.

## If you are changing this

- Adding a route to `PEER_ROUTES` gives every device of the account that capability. Add the row here
  in the same commit, name what it cannot do, and ask whether a phone should have it.
- A route that forwards a body the console composed is still a peer row: the peer composes the body.
- If you add an actor to the event stream, this page's "what does not protect the user" section
  changes with it.
