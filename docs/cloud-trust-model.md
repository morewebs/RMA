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

## The five tiers

| tier | what the gate checks on top of the pinned link |
|---|---|
| Sync | nothing. Any device of the account may copy synced chat logs, and the account's Global plugin records and copies. |
| Machine | this computer must be a machine (`mesh().kind() == "machine"`), and its local `/cloud/trust` policy must consent to the calling peer (`peer_may_drive`). A phone may drive a machine when consented. |
| Chat | this computer must be a machine, its `/cloud/trust` policy must consent to the calling peer, and the chat must be synced and executing here. A private chat answers 404, the same answer as a chat that does not exist. Two Machine rows still reach a private chat of a bot's, without naming it: answering the bot's question and deciding its call (`/bots/{id}/questions/{qid}/respond`, `/approvals/{id}/decide`). |
| Read | the chat must be synced and executing here (`synced_here`, checked in `peer_gate` before the handler runs), the same 404 as the Chat tier otherwise. This computer need not be a machine: any device that shows a synced chat may read its pictures, as any device may copy its events. |
| Machine MCP | the caller must be the account's hosted gateway: the one device the registry lists with kind `web` and created by `enrollment`, a pair no sign-in and no install code produces. It must not be in `denied_remote_peers`, and the owner must have Machine MCP on here, in the account this computer is in now. A request with no device behind it, or one the registry says nothing about, is refused. Then the handler checks that the call came through this computer's own link. This computer need not be a machine, and none of the rows above open. `allow_remote_control` and `allowed_remote_peers` do not apply: this tier has a switch of its own, off by default. |

## Plugin updates this computer takes by itself

One thing on this computer installs a plugin with nobody pressing: the daemon's
own update of a plugin from OpenRemote's marketplace, for this machine or for
every device (`plugin_runtime/updates.rs`). It runs only the version that
catalog offers, only when the fetched copy asks for nothing beyond the install
record the user approved, and no peer route starts it or chooses what it
fetches. Anything more waits for the user: among other things a new power, hook,
program in `bin/`, output style or tool grant, or a setting that would take up a
value the user saved earlier, secrets included.

The catalog is trusted only from OpenRemote's own repository on github.com. No
other marketplace can be added under any spelling of its name, and while one
added earlier is still there, nothing updates by itself.

A Global plugin updated this way is told to the account like any other install,
unless the account already has that version. The record is dated just after the
one it replaces, not now, so a removal made on any device since then stays the
newer word, and a removal this computer has already heard of is never written
over. A peer's record of a newer copy can make this computer read the official
catalog again; what it fetches still comes from there. The rules are under
Updates in [plugins/authoring.md](plugins/authoring.md).

## The rows

332 rows: 5 Sync, 268 Machine, 55 Chat, 1 Read, 3 Machine MCP. "Sessions" and "chats" are the same thing; the API calls them
sessions.

### Sync tier

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /sync/summary` | Sync | list every synced chat on this computer: id, executor device, head, created_at, updated_at, last_prompt_at (when the user last sent it a message), bot_id (the bot a chat belongs to, when it has one), its App, title, folder and status, who or what started it (the lead of a worker with the start of its brief, a bot's other bots, a rule's id), and what it waits on a person for (an approval or a question, with the question's first 240 characters, never the command an approval is about), and the plan limit that stopped it (its App, when it resets and what RMA does then), plus deletion tombstones. All of it is in the log the next route hands out; it is here so that a list can name a chat without reading that log | see a private chat at all: the store filters to chats with an executor (`store.rs`, `summaries`) |
| `GET /sync/sessions/{id}/events` | Sync | read a synced chat's event log verbatim, from an event number (`seq >= from`, `store.rs`): the whole transcript, tool inputs and outputs included. A chat that began as a run of an automation rule and was synced later says so, and names the rule by its id | read a private chat (404, `sync.rs`, `range`), read a tombstoned chat (410), or write anything into the log through this route |
| `GET /sync/plugins` | Sync | list the account's Global plugin records this computer holds: name, marketplace, version, runtime, the powers the installing device approved, the content hash, removed or not (`plugin_runtime/global.rs`) | install anything, here or on the caller: a record is shown to the user on the caller for review (a caller whose own copy updates itself from the official marketplace takes the version from there, not from this record) |
| `GET /sync/plugins/{id}/archive` | Sync | copy the files of a plugin installed here for every device, in slices, only while they are exactly the bytes the caller names. The receiver checks the whole archive against the record's sha256 before unpacking it, takes only a .tar.gz, and unpacks within a size cap | copy a plugin installed for this machine or a project (404), another version (409), its settings or secrets (kept outside the plugin's folder) |
| `GET /notices` | Sync | read the static third-party license notices bundled into the daemon binary | read arbitrary files or mutate state |

### Machine tier

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /capabilities` | Machine | learn this machine's daemon version, harnesses (with a plugin App's mark as an image), platforms, and what the daemon can do | change anything |
| `GET /app-usage` | Machine | read App account labels, plan names, remaining percentages, reset times and credit balances from this machine's Codex, Claude Code and Grok sign-ins | see local-only ChatGPT plan accounts, read credentials or raw billing responses, choose a destination, or run a model turn (Claude Code may be started to ask it for its limits) |
| `GET /machines` | Machine | see the machines this daemon knows, with their synced chats | see a private chat: `for_peer` filters each machine's session list to chats that run here (`http.rs`) |
| `GET /machine/status` | Machine | read this computer's name, system, processor type, RMA release, free disk space, whether it is short of memory or processor, how RMA is kept running, and what would take it offline (sleep, sign-out, FileVault) | read a file, a chat or a program's name. The first read in an hour also has this computer ask GitHub which release is the newest |
| `POST /machine/update` | Machine | move RMA here to a newer release, at once, which stops the chats that work here, or once none does | choose what is installed: the program comes from RMA's own releases, its signature must be made with the updater's key for exactly that file and version, and an older or equal release is refused. A release that does not come online within two minutes is taken back. 409 where RMA runs with its app or nothing would start it again |
| `DELETE /machine/update` | Machine | drop an update that waits or downloads, or the word of one that failed | stop one that is already restarting (409) |
| `POST /machine/restart` | Machine | start RMA here again, which stops the chats that work here | restart the computer or another program. 409 where nothing would start RMA again |
| `GET /machine/log` | Machine | read the last 64 KB of what RMA wrote to its own log here, with known secrets taken out | read any other file. Private chats' ids are taken out, as in the other logs |
| `PUT /machine/name` | Machine | change this computer's name in the account, 1 to 64 characters | change its system's host name, or another device |
| `GET /machine/files/places` | Machine | name this computer's home folder, its Desktop, Documents and Downloads, and its disks | read what is in them |
| `GET /machine/files/list` | Machine | list a folder: names, sizes, times and which are links, up to 10,000 entries | list RMA's own data folder, which holds its keys, or read a file. That folder is refused on every row below too, whatever link leads to it, and is not shown in its parent |
| `GET /machine/files/about` | Machine | read one file's or folder's size, time and whether it can be written | read what is in it |
| `GET /machine/files/read` | Machine | read up to 1 MB of a file, from any place in it, with the rights of the account RMA runs in | read what that account may not. A file that changed since the reader began is refused, so the parts are never those of two files |
| `GET /machine/files/text` | Machine | read a text file of up to 2 MB | read a file that is not text |
| `PUT /machine/files/text` | Machine | save a text file, over what the console last read of it | overwrite a file that something else changed meanwhile, unless the person chose to (409). Written to the audit log |
| `GET /machine/files/find` | Machine | search names, or lines of text, under a folder for up to 12 seconds, 200 results at most | search RMA's own data folder |
| `GET /machine/files/changes` | Machine | read which entries of a folder git calls changed | run a hook or a program the repository names: git is started with both off |
| `POST /machine/files/create` | Machine | make an empty file or a folder | replace anything. Written to the audit log |
| `POST /machine/files/rename` | Machine | rename a file or a folder | replace anything, or rename the home folder or one that holds RMA's data. Written to the audit log |
| `POST /machine/files/copy` | Machine | copy files and folders on this computer | replace anything: a taken name gets a number. Written to the audit log |
| `POST /machine/files/move` | Machine | move files and folders on this computer | replace anything, or move the home folder or one that holds RMA's data. Written to the audit log |
| `POST /machine/files/delete` | Machine | move files and folders to RMA's bin, where they stay for 30 days, or delete them at once when asked to, which a disk without room for a bin needs | delete the home folder, a disk, or a folder that holds RMA's data. Written to the audit log |
| `GET /machine/files/work/{id}` | Machine | read how far a copy, a move, a delete or a restore is | see anything else this computer does |
| `DELETE /machine/files/work/{id}` | Machine | stop one | undo what it did: a half-made copy is taken away, and what was moved stays moved |
| `GET /machine/files/bin` | Machine | list what is in the bin: names, where they were and when they were deleted | read them |
| `DELETE /machine/files/bin` | Machine | delete what is in the bin for good | delete anything else. Written to the audit log |
| `POST /machine/files/bin/{id}/restore` | Machine | put back what one press deleted | replace anything: a taken name gets a number. Written to the audit log |
| `GET /machine/files/upload` | Machine | read how much of an upload arrived, to go on from there | read what arrived |
| `PUT /machine/files/upload` | Machine | send one part of a file, up to 1 MB. The file gets its name when the last part is in | replace a file, unless the person chose to (409). Written to the audit log when it is whole |
| `DELETE /machine/files/upload` | Machine | give up an upload, which deletes what arrived | delete anything else |
| `GET /machine/terminals` | Machine | list the terminals open on this computer, their titles and folders, and the shells it can open | read what is on their screens |
| `POST /machine/terminals` | Machine | start one of this computer's own shells in a folder, as the account RMA runs in. A shell can do whatever that account can, reading RMA's data folder included, so this row is as much power as SSH to that account | start another program, become another account, or open more than 32. RMA's own keys and tokens are not in the shell's environment. Written to the audit log, without what is typed |
| `DELETE /machine/terminals/{id}` | Machine | end a terminal's shell and what runs in it | end another program. Written to the audit log |
| `GET /machine/terminals/{id}/output` | Machine | read a terminal's output, up to its last 1 MB, waiting up to 15 seconds for more | read a terminal that is closed: its output is kept in memory only, and goes with it or an hour after its shell ended |
| `POST /machine/terminals/{id}/input` | Machine | type into a terminal, 256 KB at most, each numbered part once | start a shell again that ended (404) |
| `PUT /machine/terminals/{id}/size` | Machine | set a terminal's columns and rows | anything else |
| `GET /machine/ports` | Machine | list the ports programs on this computer listen on, with each program's name and project folder where RMA's account sees them | list RMA's own ports, or read what a program answers |
| `GET /harnesses/{id}/models` | Machine | make this machine probe a harness for its model list (the probe starts the harness CLI briefly) | choose a model, or talk to a harness that is not installed |
| `POST /harnesses/{id}/catalog/refresh` | Machine | refresh a plugin harness's model catalog on this machine | refresh a harness that is not installed |
| `GET /harnesses/{id}/settings` | Machine | read an App's native configuration (providers, models, compaction, permissions) and sanitized auth metadata | read API keys, OAuth tokens, or sensitive headers (returned as redacted placeholders) |
| `PUT /harnesses/{id}/settings` | Machine | update an App's native configuration on this machine, preserving existing redacted secrets | overwrite corrupt config files without `force_overwrite_invalid`, or read secrets back |
| `PATCH /harnesses/{id}/preferences` | Machine | turn an App's suggestions for the next message on or off in RMA on this machine | change the App's own files, or read what an App suggested |
| `POST /harnesses/{id}/provider-auth` | Machine | save or remove a write-only provider API key, switch credential, or sign out of ChatGPT for an App | read stored API keys or OAuth tokens back |
| `GET /fs/dirs` | Machine | list directories anywhere the daemon's user can read, for the folder picker | read a file's contents |
| `GET /commands` | Machine | ask a harness for its slash commands and agents, read through the harness's own backend here (the same list the console's `/` menu shows) | run one |
| `GET /files` | Machine | enumerate file and folder names under a folder it names, or under this computer's home folder by default: paths only, ranked for a query, truncated | read file contents; the walk lists names |
| `GET /link-preview` | Machine | have this machine fetch a public web page's title, description and site name, up to 512 KB of HTML in 5 seconds and its picture in 5 more, for a link in a chat it names | fetch anything for a chat whose bot is limited to its folder, or one this machine doesn't run: only the address comes back; reach a private, loopback or link-local address: the address is checked, pinned, and checked again at each redirect (`link_preview.rs`). No cookies or sign-in are sent and only the read words come back |
| `GET /link-picture` | Machine | have this machine fetch a public web picture for the chat, with the same address checks | reach a private address, or get anything whose bytes are not a picture |
| `GET /acp/harnesses` | Machine | list custom ACP harness configurations on this machine | read local secrets outside the ACP config |
| `PUT /acp/harnesses` | Machine | save custom ACP harness configurations and re-probe them on this machine | overwrite reserved built-in harness IDs |
| `POST /harnesses/{id}/signin` | Machine | start a harness's own interactive login on this machine (device code only for Codex peers) | start Codex's local browser sign-in, complete it alone (see the next row), or read the credential afterwards |
| `GET /harnesses/{id}/signin` | Machine | poll that login's view, including its user-facing URL or code | view a local Codex browser sign-in or read Codex's raw CLI diagnostics |
| `POST /harnesses/{id}/signin/input` | Machine | type answers into that login prompt, so the harness on this computer ends up authenticated as whatever the peer chose. For OpenCode and Freehand the answer is the address their sign-in page ended on, held to the same rule as for an added account (`…/signin/{run}/input`) | get at an existing credential: that is a fresh login |
| `POST /harnesses/{id}/signin/stop` | Machine | abandon that login | stop a local Codex browser sign-in |
| `GET /harnesses/{id}/accounts` | Machine | list the machine's managed App account IDs, labels and sign-in status, and whether RMA knows who signed in | see local-only ChatGPT plan accounts or read provider credentials, identities or local configuration paths |
| `POST /harnesses/{id}/accounts` | Machine | create an account record for an App that supports it | sign in or change the App's existing login |
| `PATCH /harnesses/{id}/accounts/{account}` | Machine | rename a managed account, or disconnect it, which signs it out and stops the chats running on it | remove its chats, rename the default provider sign-in, or disconnect an account while it is signing in |
| `POST /harnesses/{id}/accounts/order` | Machine | put the managed accounts it can see in a new order | see, move or confirm the existence of a local-only ChatGPT plan account |
| `GET /harnesses/{id}/accounts/{account}/models` | Machine | read the models one managed account can use. This machine asks the App on that account, which starts it briefly | read a local-only ChatGPT plan account's models or confirm that it exists (404), or read what the App said when it fails |
| `POST /harnesses/{id}/accounts/{account}/remove` | Machine | delete a managed account and erase its saved sign-in on this machine, stopping the chats running on it | delete its chats or transcripts, a ChatGPT plan account, or the App's own sign-in |
| `POST /harnesses/{id}/accounts/{account}/signin` | Machine | start Codex's device authorization, or another App's own login command, in a separate configuration | start a local Codex browser or ChatGPT plan sign-in, add a key (`PUT /harnesses/{id}/accounts/{account}/key` is not a peer route), complete provider approval, or reconnect to a different provider identity |
| `GET /harnesses/{id}/accounts/{account}/signin/{run}` | Machine | poll the matching run's sign-in link, one-time code and result. For an App other than Codex these are the lines its login command prints | view a local Codex browser sign-in, get the page that returns to a server on this machine, read Codex's raw diagnostics, or read saved credentials |
| `POST /harnesses/{id}/accounts/{account}/signin/{run}/stop` | Machine | stop the matching sign-in run | stop a local Codex browser sign-in or a different or newer run |
| `POST /harnesses/{id}/accounts/{account}/signin/{run}/input` | Machine | paste one line, such as a sign-in code, into the matching run of a named account, so that account ends up signed in as whoever the code belongs to. For OpenCode and Freehand the line is the address their sign-in page ended on, and this machine requests it from the login that waits for it | have this machine request any other address (only `127.0.0.1`, with the port, path and state in the page the App itself printed), reach a run it cannot see, reconnect an account to a different provider identity where the App names one, read the line back (the receipt says only that it was delivered), or type into the App's existing sign-in here |
| `POST /machines/{id}/harnesses` | Machine | install a harness CLI on this computer, running its owner's installer (and, with `with_runtime`, a Node runtime first) | install something that is not a known harness, or install one already present (409) |
| `POST /machines/{id}/harnesses/{harness}/update` | Machine | update an installed built-in App on this computer using its owner's update command | update an uninstalled App, a plugin/custom ACP App, or an App already updating (409) |
| `POST /harnesses/updates/check` | Machine | check upstream stable release versions for installed built-in Apps on this machine | mutate App binaries or read credentials |
| `POST /sessions` | Machine | create a chat here: harness, folder, model, effort, model endpoint, bot, and the harness's permission word, optionally in a new git worktree of that folder on a branch of its own (`worktree`). A chat a peer creates is synced | name another device (400, a chat runs where it is created), create on a phone (409), use a folder that is not an existing absolute path (422), or create a private chat |
| `POST /sessions/from-shared` | Machine | make a chat here that starts with messages the caller sends, read from a chat a teammate shares: App, model, effort and permission word. It is synced, belongs to no project and stays stopped | run anything (the next message does, through its own row), name a folder, or make it on a phone (409) |
| `POST /sessions/with-app-account` | Machine | create a synced chat on this machine with a ready managed account for its App. The executor stores the account ID with the chat | use another machine's account, combine a managed account with a custom endpoint, or fall back to the App's existing login |
| `GET /projects` | Machine | list this machine's projects | - |
| `POST /projects` | Machine | add or update a project entry (store metadata only) | point a project at a folder that is not an absolute existing directory |
| `DELETE /projects/{id}` | Machine | delete a project entry | delete the folder on disk |
| `GET /model-endpoints` | Machine | list custom model endpoints: names, harnesses, base URLs, model ids | see their API keys: the store hands metadata only (`http.rs`, `list_model_endpoints`) |
| `POST /model-endpoints` | Machine | add or update a custom model endpoint on this machine, at any address. Its model list can then be read (below) and chats can run on it | read back stored API keys, point a saved key at another address without entering it again, or have the new address checked (`POST /connections/checks`) before it was tested on this computer |
| `POST /model-endpoints/default` | Machine | set or clear the default custom model endpoint for a harness on this machine | invent an endpoint that does not exist |
| `DELETE /model-endpoints/{id}` | Machine | delete a custom model endpoint on this machine | affect chats on other machines |
| `POST /model-endpoints/{id}/enabled` | Machine | enable or disable a custom model endpoint on this machine | read stored API keys |
| `GET /model-endpoints/{id}/models` | Machine | make this machine fetch the endpoint's live model list (a network call with the stored key, the key is not returned) | read the key, or use it against another address |
| `GET /connections` | Machine | list the model servers connected here: name, address, Apps, model ids, last check | see that a ChatGPT plan is connected, or read a key |
| `POST /connections/checks` | Machine | make this machine check a server that is already connected, which can send up to two short test messages to it, and read what the server answered | name an address, check one that another device entered before it was tested on this computer (403), or check a ChatGPT plan (`models/routes.rs`, `begin`) |
| `GET /connections/checks/{id}` | Machine | follow a check of a connected server | follow the check of a server being added on this computer (404) |
| `PATCH /connections/{id}` | Machine | rename a connected server, turn it on or off here or for one App, make it an App's default, or correct a model's type | change its address, or touch a ChatGPT plan (404) |
| `POST /connections/{id}/key` | Machine | replace a connected server's key | read the saved key, or send it to another address |
| `DELETE /connections/{id}` | Machine | remove a connected server and its key from this machine | remove a ChatGPT plan or end its sign-in (404) |
| `GET /model-defaults` | Machine | read which connection and model speech uses, by id | read an address or a key |
| `PUT /model-defaults` | Machine | choose the voice models this machine and its plugins use, among those connected | choose a ChatGPT plan, or connect a server |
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
| `GET /plugins/{id}/voice/{kind}` | Machine | read the name of the voice model an enabled JS plugin would use, if it was given that speech power | read which server it is on, its address or its key |
| `POST /plugins/{id}/transcribe` | Machine | send up to 25 MB of audio through an enabled JS plugin that was given `speech_to_text`, to the voice model chosen on this machine, and read the text back | choose another model or address in the request, use a ChatGPT plan, or read the server's address or key (`models/voice.rs`) |
| `POST /plugins/{id}/speak` | Machine | have an enabled JS plugin that was given `text_to_speech` read text aloud with the voice model chosen on this machine, and get the audio back | the same limits as `transcribe` |
| `GET /mcp-servers` | Machine | list configured MCP servers on this machine | - |
| `POST /mcp-servers` | Machine | add or update an MCP server on this machine | - |
| `DELETE /mcp-servers/{id}` | Machine | delete an MCP server on this machine | - |
| `POST /mcp-servers/{id}/enabled` | Machine | enable or disable an MCP server on this machine | - |
| `POST /mcp-servers/{id}/key` | Machine | acknowledge an MCP server's changed key or fingerprint | - |
| `GET /automations` | Machine | list scheduled and webhook automation rules, with the days and times they run at, and recent runs on this machine | read webhook secrets, or learn the id of a private chat a run opened, or that such a run waits for an approval |
| `POST /automations` | Machine | create or update an automation rule on this machine, and choose which managed account of its App the rule runs on, by ID | choose a local-only ChatGPT plan account, or read an account's credentials |
| `DELETE /automations/{id}` | Machine | delete an automation rule on this machine | delete past chats created by the rule |
| `POST /automations/{id}/enabled` | Machine | enable or disable an automation rule on this machine | - |
| `POST /automations/{id}/run` | Machine | trigger an automation rule immediately on this machine. The chat it opens is private, so the answer is empty | start overlapping runs for the same rule, or learn the new chat's id or anything of its record |
| `GET /agents/settings` | Machine | read agent delegation limits and settings on this machine | - |
| `POST /agents/settings` | Machine | update agent delegation limits and settings on this machine | - |
| `GET /mcp-apps` | Machine | list the apps that use this machine through `rma-mcp`, or wait to: the name each gives itself, what it asked for, what it was allowed, and when it was first and last seen | see what an app did |
| `PUT /mcp-apps/{id}` | Machine | allow such an app some or all of what it asked for, or refuse it. It holds from the app's next call | allow what the app did not ask for, add an app, or ask in an app's name (`POST /mcp-apps/ask` is a console route). A phone paired by QR code reaches none of these rows |
| `DELETE /mcp-apps/{id}` | Machine | forget an app, which then has to be allowed again | - |
| `POST /git/places` | Machine | query git branch and worktree labels for chat folders on this machine | modify git state or read file contents |
| `GET /git/diff` | Machine | read the diff of a project folder on this machine against `HEAD`, untracked files included, or with `stat` only how many files changed | modify git state or the staging area |
| `GET /bots` | Machine | list bots on this machine (optionally with full config, soul, memory) | - |
| `POST /bots` | Machine | create a bot on this machine, and choose which managed account of its App it runs on, by ID | choose a local-only ChatGPT plan account, or read an account's credentials |
| `GET /bots/templates` | Machine | list starter bot templates | - |
| `POST /bots/import` | Machine | scan or import a bot from a folder on this machine | import raw secrets rejected by the bot validator |
| `GET /bots/{id}` | Machine | read a bot's configuration on this machine | - |
| `PATCH /bots/{id}` | Machine | update a bot's configuration on this machine, and choose which managed account of its App it runs on, by ID | choose a local-only ChatGPT plan account, or read an account's credentials |
| `PUT /bots/{id}` | Machine | replace or update a bot's configuration on this machine, and choose which managed account of its App it runs on, by ID | choose a local-only ChatGPT plan account, or read an account's credentials |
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
| `GET /bots/{id}/activity` | Machine | read a bot's activity audit log on this machine | learn the id of a private chat: a line that names one says `private` |
| `GET /limits/rules` | Machine | list what is done by itself when an App hits a limit on this machine: each rule's App, folder, address, body, wait and message, its latest runs, and the App chosen for all limits of another | read a header's value, or learn the id of a private chat a rule went on with |
| `POST /limits/rules` | Machine | create or change such a rule. This machine then sends the request the rule describes, also to an address on its own network, and writes the rule's message in the chat the limit stopped | act on a private chat: a rule a peer created or changed is followed for synced chats only; read a header's value, or have a kept value sent to another scheme, host or port; reach a cloud metadata address; have a redirect followed |
| `POST /limits/rules/test` | Machine | have this machine send a rule's request now, and learn its status | read the answer's body or headers, and everything the row above refuses |
| `DELETE /limits/rules/{id}` | Machine | delete a limit rule and its header values | - |
| `POST /limits/rules/{id}/enabled` | Machine | enable or disable a limit rule | - |
| `PUT /limits/switches/{app}` | Machine | choose the App this machine's chats go on in when another App hits a limit, or none | move a private chat: a switch a peer chose is for synced chats only; choose another account of the same App |
| `GET /bots/{id}/automations` | Machine | list a bot's saved automations on this machine | - |
| `PUT /bots/{id}/automations` | Machine | update a bot's saved automations on this machine | store raw secret strings |
| `GET /bots/{id}/guard` | Machine | list a bot's Safety Guard rules on this machine | - |
| `PUT /bots/{id}/guard` | Machine | update a bot's Safety Guard rules on this machine | override hardcoded high-risk guards |
| `GET /bots/{id}/questions` | Machine | list open and resolved Needs You questions for a bot, the ones its private chats asked included | learn the id of a private chat that asked (`session_id` is left out, `without_private_chats` in `http.rs`) |
| `POST /bots/{id}/questions/{qid}/respond` | Machine | answer an open Needs You question for a bot; the answer is sent as a message to the chat that asked, which is started again if it was stopped, under its own permission word. This holds for a private chat too: the peer's words reach it as the owner's answer | answer a question that does not exist, change an answer a chat was given (409), learn the id of a private chat, or read what it does with the answer |
| `POST /bots/{id}/questions/{qid}/dismiss` | Machine | dismiss an open Needs You question for a bot | take back an answer that was given (the question is returned as answered) |
| `GET /bots/attention` | Machine | read the combined Needs You inbox (questions, approvals, check-in items, routine warnings), what private chats of the bots ask included | read the chats themselves or secrets, or learn the id of a private chat |
| `GET /bots/groups` | Machine | list multi-bot collaboration groups on this machine | - |
| `POST /bots/groups` | Machine | create or update a multi-bot collaboration group | reference invalid bot IDs |
| `DELETE /bots/groups/{group_id}` | Machine | delete a multi-bot collaboration group | delete the member bots |
| `POST /bots/{id}/duplicate` | Machine | clone a bot's configuration and soul into a new bot | copy secret values or private chats |
| `GET /bots/{id}/preferences` | Machine | read per-actor roster preferences for a bot | - |
| `POST /bots/{id}/preferences` | Machine | update per-actor roster preferences (pin, hide, mute) for a bot | alter bot permissions or secrets |
| `POST /bots/{id}/reset` | Machine | snapshot and reset a bot's memory on this machine | delete the bot or erase memory undo snapshots |
| `GET /bots/{id}/delegation` | Machine | read a bot's allowed peer-bot delegation list | - |
| `PUT /bots/{id}/delegation` | Machine | update a bot's peer-bot delegation allowlist | delegate to itself or bypass 3-hop handoff limits |
| `POST /bots/test-connection` | Machine | run an SSRF-checked connection test against a remote AG-UI endpoint | reach blocked loopback/private hosts or read back secrets |
| `POST /bots/{id}/stop-handoff` | Machine | cancel an active scratch handoff session for a bot | stop unrelated chats |
| `GET /routines` | Machine | list scheduled routines, goals, and merged status bands | learn the id of a private chat a routine or goal goes to |
| `POST /routines` | Machine | create a repeating routine on this machine | schedule below the 15-minute cadence floor or exceed the per-user cap |
| `POST /routines/read` | Machine | parse a natural-language schedule sentence into a draft routine | execute a routine directly |
| `PATCH /routines/{id}` | Machine | change the words, time or state of a routine, goal or proactive check | schedule below the 15-minute cadence floor, exceed the per-user cap, or move it to another bot |
| `DELETE /routines/{id}` | Machine | delete a scheduled routine, goal or proactive check | delete past chats created by the routine |
| `POST /routines/{id}/pause` | Machine | pause a scheduled routine | - |
| `POST /routines/{id}/resume` | Machine | resume a paused routine and clear failure counters | exceed the per-user enabled routine cap |
| `POST /routines/{id}/run` | Machine | trigger a routine run immediately on this machine | bypass bot active checks, or learn the id of a private chat it ran in |
| `GET /routines/{id}/runs` | Machine | list execution history records for a routine | learn the id of a private chat a run was in |
| `GET /event-routines` | Machine | see what can start a routine on this machine besides the clock, whether its GitHub sign-in works, and the GitHub repositories of its projects | learn who is signed in or read a credential |
| `POST /event-routines` | Machine | create a routine that starts when something happens, or put one in the place of an older record | read or renew the web address of one, or exceed the per-user cap |
| `GET /goals` | Machine | list outcome goals across bots on this machine | - |
| `POST /goals` | Machine | create a goal for a bot on this machine | mix conflicting ends_when_met and recurring flags |
| `POST /goals/{id}/pause` | Machine | pause an active goal | - |
| `POST /goals/{id}/resume` | Machine | resume a paused goal | - |
| `POST /goals/{id}/complete` | Machine | mark a goal completed and pause single-goal linked routines | disable routines linked to other active goals |
| `POST /goals/{id}/progress` | Machine | append a progress note to a goal | - |
| `POST /goals/{id}/triggers` | Machine | attach an event trigger specification to a goal | bypass webhook ACLs |
| `GET /check-ins` | Machine | list proactive check-in schedules on this machine | - |
| `POST /check-ins` | Machine | create a proactive check-in schedule for a bot | bypass read-only Look Around constraints |
| `GET /check-in-items` | Machine | list surfaced proactive check-in findings | - |
| `POST /check-in-items/{id}/dismiss` | Machine | dismiss a proactive check-in finding | - |
| `POST /check-in-items/{id}/feedback` | Machine | record usefulness feedback on a proactive check-in finding | - |
| `GET /bots/{id}/check-in-note` | Machine | read a bot's learned check-in note (`CHECKIN_LEARNED.md`) | - |
| `PUT /bots/{id}/check-in-note` | Machine | update a bot's learned check-in note | modify `SOUL.md` or secrets |
| `GET /chief-of-staff` | Machine | read Personal Chief of Staff configuration and active status | - |
| `POST /chief-of-staff/set-up` | Machine | initialize Personal Chief of Staff coverage and cadence | exceed the per-sweep bot cap |
| `PUT /chief-of-staff/instructions` | Machine | update versioned Chief of Staff instructions | - |
| `POST /chief-of-staff/instructions/reset` | Machine | restore default Chief of Staff instructions | - |
| `GET /chief-of-staff/closed-items` | Machine | list archived Chief of Staff closed items | - |
| `POST /chief-of-staff/sweep` | Machine | run a bounded Chief of Staff coordination sweep | sweep more than the configured max bots per pass |
| `GET /memories` | Machine | list structured personal and bot-scoped memory records | read memories belonging to another actor |
| `POST /memories` | Machine | add a structured memory fact on this machine | bypass deduplication |
| `POST /memories/batch-decide` | Machine | confirm, pause, or decline pending memory review items | bypass review states on unreferenced records |
| `PATCH /memories/{id}` | Machine | edit a memory fact's content or review state | - |
| `DELETE /memories/{id}` | Machine | delete a structured memory record | - |
| `GET /memory-sources` | Machine | list configured connected-app memory sources | read connector credentials |
| `POST /memory-sources` | Machine | register a connected-app memory source | read raw secrets |
| `DELETE /memory-sources/{id}` | Machine | remove a connected-app memory source | delete already-confirmed memories |
| `GET /memory-imports/prompt` | Machine | fetch the standardized cross-assistant memory extraction prompt | mutate state |
| `POST /memory-imports` | Machine | preview or import bullet-point facts into structured memory | duplicate existing normalized facts |
| `GET /approvals` | Machine | list pending policy approval cards on this machine, those of private chats included | learn the id of a private chat |
| `POST /approvals` | Machine | create a pending approval card for a bot action | auto-approve the action |
| `POST /approvals/{id}/decide` | Machine | approve, deny, or mark a pending approval card did-it-myself; the decision is sent as a message to the chat that made the call, a private one too. An approval starts that chat again if it was stopped; a refusal does not | decide an approval ID that does not exist, put its own words in the chat, or learn the id of a private chat |
| `GET /approval-preferences` | Machine | read approval preferences (such as Extra Vigilant mode) | - |
| `PATCH /approval-preferences` | Machine | update approval preferences on this machine | disable hardcoded Safety Guard protections |
| `PUT /approval-preferences` | Machine | replace approval preferences on this machine | disable hardcoded Safety Guard protections |
| `GET /conversation-grants` | Machine | list active conversation-scoped tool grants | learn the id of a private chat |
| `DELETE /conversation-grants/{id}` | Machine | revoke a conversation-scoped tool grant | - |
| `GET /boundaries` | Machine | list Cedar-style action boundary rules on this machine | - |
| `PUT /boundaries` | Machine | validate and save Cedar-style action boundary rules | save invalid boundary actions (fail-closed) |
| `POST /boundaries/translate` | Machine | translate a plain-English boundary description into a draft rule | activate the rule without saving |
| `POST /boundaries/replay` | Machine | replay a candidate boundary rule against historical audit events | mutate audit logs or active boundaries, or learn the id of a private chat |
| `POST /what-if/check` | Machine | simulate layered policy evaluation for a hypothetical action | execute the simulated tool |
| `GET /what-if/explanations/{id}` | Machine | read a plain-language explanation of one recorded audit event | modify audit history |
| `GET /audit-events` | Machine | query immutable policy and bot audit events | delete or alter audit events, or learn the id of a private chat |
| `GET /audit-events/export` | Machine | export filtered audit events as formula-safe CSV (self-audited) | export more than 5,000 rows or inject spreadsheet formulas, or learn the id of a private chat |
| `GET /artifacts` | Machine | list typed versioned artifacts on this machine | - |
| `POST /artifacts` | Machine | create a strict typed artifact (document, slides, dashboard, sheet, diagram, page) | bypass schema validation |
| `GET /artifacts/{id}` | Machine | fetch a typed artifact and its current content, and whether a page is drawn only on a click, by the chat it names and the bot that made it | - |
| `PATCH /artifacts/{id}` | Machine | update artifact metadata (such as title) | bypass version history on content |
| `DELETE /artifacts/{id}` | Machine | delete an artifact on this machine | delete unrelated files on disk |
| `PUT /artifacts/{id}/content` | Machine | replace an artifact's content with `if_version` optimistic locking | overwrite a newer version (409) or invalid schema |
| `POST /artifacts/{id}/edits` | Machine | apply atomic exact text edits to an artifact with `if_version` locking | apply ambiguous edits or stale versions |
| `POST /artifacts/{id}/patches` | Machine | apply atomic RFC 6902 JSON Patch operations with `if_version` locking | apply stale versions or invalid schemas |
| `GET /artifacts/{id}/versions` | Machine | list version metadata snapshots for an artifact | - |
| `POST /artifacts/{id}/versions/{v}/restore` | Machine | restore an artifact to a prior version snapshot | erase version history |
| `POST /artifacts/{id}/comment-threads` | Machine | add a comment thread to an artifact | - |
| `PUT /artifacts/{id}/sharing` | Machine | update an artifact's visibility and sharing state | read secrets |
| `GET /artifacts/{id}/export` | Machine | export a typed artifact (including OOXML ZIP archives) | read arbitrary files outside the artifact store |
| `GET /recordings` | Machine | list sanitized Teach-a-Bot demonstration recordings | read redacted passwords or tokens |
| `POST /recordings` | Machine | store a Teach-a-Bot recording after sensitive-field sanitization | persist raw secrets or passwords |
| `GET /learning/settings` | Machine | read local Automatic Learning settings | - |
| `PATCH /learning/settings` | Machine | update local Automatic Learning settings | bypass cadence clamping |
| `GET /learning/proposals` | Machine | list Automatic Learning improvement proposals | - |
| `POST /learning/proposals` | Machine | create a pending Automatic Learning improvement proposal | auto-apply changes without approval |
| `POST /learning/proposals/{id}/approve` | Machine | approve a pending Automatic Learning proposal | - |
| `POST /learning/proposals/{id}/reject` | Machine | reject a pending Automatic Learning proposal | - |
| `POST /learning/runs` | Machine | record or trigger a local Automatic Learning run | - |
| `POST /sessions/route` | Machine | deterministically route a prompt by `@handle` or unique connected-App holder across active visible bots | enumerate hidden or deleted bots |
| `GET /search` | Machine | search active visible bots and synced conversations executing here by title or message content. With `messages`, only the messages that match: the chat, its name, App and bot, when, and the words around the match | see private chats, their number, or how many of them match (filtered out for peers before the search), read what RMA added to a message for the App, match sessions solely by bot name, or search the chats of other Apps on this machine (`GET /native-chats/search` is for its own console only) |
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
| `GET /receipts/{request_id}` | Machine | query the idempotency receipt for a prior request ID on this machine | mutate state, or read a private chat's id or record from the result |
| `GET /diagnostics` | Machine | read redacted daemon version, schema, counts, and harness availability | read transcripts, paths, or secrets |
| `POST /state/backup` | Machine | write a timestamped backup of the daemon store inside the daemon's own data folder | write to a caller-chosen path |

Plugin turn hooks (`plugin_runtime/hooks.rs`) run on the machine that runs the chat, so a chat driven
from another device reaches that machine's plugins. A peer's message (`POST /sessions`,
`POST /sessions/{id}/prompts`, the queue and steer rows) is handed to the plugins installed here that
hook turns, which may add context to it and receive the turn's messages. The driving device's plugins
are not asked.

A harness a plugin provides is a machine harness like any other: once the
plugin is installed here, `GET /capabilities` lists it and a peer may start a
chat on it through `POST /sessions`. Installing a harness plugin is therefore
also a choice about what this computer will run for every device of the
account.

### Chat tier

They all require a machine, and a chat that is synced and executing here. What they share: none of them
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
| `POST /sessions/{id}/endpoint` | Chat | point a chat with no turn under way at one of the model connections already stored on this machine, or back at the App's own provider | invent an endpoint or switch a chat bound to a managed account to an endpoint |
| `POST /sessions/{id}/interrupt` | Chat | interrupt the running turn, keeping the chat alive | - |
| `POST /sessions/{id}/stop` | Chat | stop the chat's process | - |
| `POST /sessions/{id}/resume` | Chat | start the chat again, which re-passes its stored model and permission word | choose new settings as part of the resume |
| `POST /sessions/{id}/title` | Chat | rename the chat, which every device shows | - |
| `POST /sessions/{id}/title/generate` | Chat | have the chat's App write a new title from its messages, which uses a little of the App's plan, and starts the App for that if it is not running | add to the conversation; choose the words it is asked with; use an App that writes no titles (409) |
| `GET /sessions/{id}/share` | Chat | which team the chat is shared with | see a private chat (404) |
| `POST /sessions/{id}/share` | Chat | let one of the account's teams read the chat, and hand it to people of that team (`hands`). The gateway refuses a team the account may not share with, and anyone who is not a member of it | share a private chat (404), change what the rest of the team can see of one, or hand over anything but this chat |
| `DELETE /sessions/{id}/share` | Chat | stop sharing the chat | - |
| `POST /sessions/{id}/workspace` | Chat | move the chat into one of this machine's projects, named by its id, or out of every project into the home folder; an idle harness restarts there, and its conversation is copied beside the new folder (claude) or carried into the next message | name a folder: the body takes a project id, a path never parses as one (400), and an id that is not one of this machine's projects is 404; move a chat while a turn runs (409) |
| `POST /sessions/{id}/app` | Chat | switch an idle chat to an enabled, installed App on the same computer; its next message carries bounded chat context into a fresh native session. An `app_account_id` in the body is handled, and refused, exactly as `POST /sessions/{id}/app/with-app-account` does. RMA sends an account there and not here, because an RMA from before App accounts would drop it and go on with the existing sign-in | interrupt a running turn or dismiss a pending decision; use stale App selection; carry over native IDs, provider accounts, endpoints or session tool grants |
| `POST /sessions/{id}/next-app` | Chat | save the App, stored model connection and model the chat moves to when the running reply ends, or clear that pick; with no reply running the chat moves at once. The move passes the same checks as `POST /sessions/{id}/app` and `POST /sessions/{id}/endpoint`. An `app_account_id` in the body is handled, and refused, exactly as `POST /sessions/{id}/next-app/with-app-account` does | interrupt the running reply; pick an App that is not enabled and installed here, or switch Apps while this computer is in Direct mode; invent an endpoint |
| `GET /sessions/{id}/limit` | Chat | read the App limit that stopped this chat, and which other Apps on this computer it could go on in, with the share left of each | read account labels, credentials, or a local-only ChatGPT plan's numbers |
| `POST /sessions/{id}/limit` | Chat | go on with a chat its App's limit stopped: now in another App, which stops a turn that waits for its model and then sends "continue", or by itself when the limit resets; or cancel that | act on a chat no limit has stopped; choose an account, a model connection or other words |
| `POST /sessions/{id}/app/with-app-account` | Chat | switch an idle chat as `POST /sessions/{id}/app` does, onto a signed-in managed account of the new App on this computer, named by ID. The chat never falls back to the App's existing login | choose an account that is signed out, deleted, of another App or a local-only ChatGPT plan; change the account without changing the App; read credentials |
| `POST /sessions/{id}/next-app/with-app-account` | Chat | save an App and one of its managed accounts for when the running reply ends, as `POST /sessions/{id}/next-app` does. The account is checked now and again when the chat moves | everything the two rows above refuse; combine an account with a model connection |
| `POST /sessions/{id}/team/stop` | Chat | stop every chat under a synced chat running here, workers still starting included, and the chat itself with `include_self`; roots first, and the answer names each member's outcome | touch a private chat or another lead's workers; stop more than the chat's own `POST /sessions/{id}/stop` and its workers' would |
| `GET /sessions/{id}/snapshots` | Chat | list recorded per-turn shadow git snapshots for a synced chat running here | inspect a private chat's snapshots (404) |
| `POST /sessions/{id}/turns/{turn_id}/revert` | Chat | revert the working tree of a synced chat to a turn's shadow snapshot (`files_only`) | revert a private chat (404) or rewind a synced append-only log (`files_and_rewind` returns conflict on synced chats) |
| `POST /sessions/{id}/fork` | Chat | fork a synced chat before a message into a new synced chat on this machine | fork a private chat (404) |
| `POST /sessions/{id}/move/look` | Chat | ask another of the account's machines whether it can take a synced chat, and read what would go along: how many commits and unsaved files, and the names of up to 12 files and folders git ignores, which stay | look at a private chat (404), or name a folder on either machine |
| `POST /sessions/{id}/move` | Chat | send a synced chat, its commits and its unsaved changes to another of the account's machines, which decides for itself whether this computer may (see `move` under the channels). The chat here can then only be read | move a private chat (404), a bot's or a worker's; send it to another account; send sign-ins, keys, model connections or a file git ignores |
| `GET /sessions/{id}/move` | Chat | follow that move | follow a private chat's (404) |
| `DELETE /sessions/{id}/move` | Chat | call off a move that has not arrived | undo one that has, or that may have (409) |
| `POST /sessions/{id}/move/stay` | Chat | go on here with a chat that moved, or whose move has no known end because the other machine does not answer | touch the chat on the other machine |
| `POST /sessions/{id}/as-lead` | Chat | do to a worker what its lead's agent does with its team tools: send it a message, interrupt it, stop it and the workers under it, resume it, read its diff, remove its worktree, or give it the permission its lead was given. The caller is taken from the connection, never from the body, and the worker must have been started from that device | touch a chat that device did not start as a worker, or one of a team that began here; be called by this computer itself (403); send a file or a folder |
| `GET /sessions/{id}/file` | Chat | read one file inside the folder of a synced chat running here, for a preview: a picture, a PDF, or text, up to 10 MB | reach a file outside that folder, also through a link in it (links are followed before the check, `media.rs`), a network path, a secrets file (`.env*`, private keys) or anything in `.git`, or read from a private chat (404) |
| `GET /sessions/{id}/git` | Chat | read the git status of a synced chat's own folder: branch, upstream, ahead and behind, changed files, the remote (its URL without credentials), and the chat's RMA worktree | name a folder (the chat's own is the only one), or read a private chat (404) |
| `GET /sessions/{id}/git/diff` | Chat | read the diff of that folder against `HEAD`, untracked files included, through a copy of the index (the staging area is untouched), capped at 512 KB | name a folder, or change anything |
| `POST /sessions/{id}/git/commit` | Chat | stage every change in the chat's folder and commit it with a message (on stdin) | commit while a turn runs (409), or choose files or a folder |
| `POST /sessions/{id}/git/push` | Chat | push the chat's branch to its upstream, or to `origin` with `-u` the first time, with no terminal prompt | force-push, push a detached HEAD (409), or name a remote or a refspec |
| `POST /sessions/{id}/git/pr` | Chat | push when needed, then open a GitHub pull request (title, body on stdin, draft, base branch) with this machine's own `gh` sign-in | use any credential but this machine's `gh`, or reach a private chat (404) |
| `POST /sessions/{id}/git/worktree/remove` | Chat | move a worktree chat back to the folder it came from, remove its clean worktree (files git ignores only with `discard_ignored`, after a refusal that lists them), and delete its branch only when merged | remove a worktree with uncommitted or untracked files, an operation in progress, or commits only a detached HEAD holds (409), force anything, or remove a folder that is not the chat's RMA worktree |
| `POST /sessions/{id}/wake` | Chat | start the App of a stopped synced chat on this machine because its user is writing to it; with no message for five minutes it is stopped again | send anything, or wake a private chat (404) |
| `GET /sessions/{id}/recovery` | Chat | run recovery preflight on a synced chat's native session file | inspect a private chat (404) |
| `GET /sessions/{id}/history` | Chat | read bounded transcript history (the newest events, or the first ones after a place; `readable=true` gives each message once) and pending decisions for a synced chat running here | read a private chat (404) |
| `GET /sessions/{id}/added-context` | Chat | read how many characters RMA has added to a synced chat running here, by part and plugin id, and the size of its tool list and results | read any of the text, report a size (the `POST` is local-only), or read a private chat (404) |
| `GET /sessions/{id}/context` | Chat | read what fills the context of a synced chat running here, in its App's own numbers: sizes, and the names of its skills, MCP servers and memory files (file and folder only) | read any of the text, start a stopped chat's App, or read a private chat (404) |
| `POST /sessions/{id}/context` | Chat | choose the size at which the App of an idle synced chat summarizes on its own (100,000 to 1,000,000 tokens, or the App's choice). Claude Code keeps it in this computer's Claude settings, as it does for `/autocompact` sent as a message | change any other setting, reach a running reply (409), or touch a private chat (404) |
| `GET /sessions/{id}/tasks` | Chat | list the commands the App of a synced chat running here has in the background or has waited for 30 seconds: its words for each, the command, how long it has run, and its latest line of output | read the rest of the output, see agents or workers, start a stopped chat's App, or read a private chat (404) |
| `POST /sessions/{id}/tasks/{task}/stop` | Chat | stop one of those commands, where the App lets RMA do that | name a process or a command that is not in the list, stop the reply, or touch a private chat (404) |
| `PATCH /sessions/{id}/bot` | Chat | move an idle 1:1 synced chat to another active bot, migrating only chat-bound routines and auditing `conversation.bot_changed` | move a private chat (404), a streaming chat (409), a multi-bot group chat (409), or migrate goals/check-ins off the original bot |
| `POST /sessions/{id}/carry-on` | Chat | resume or continue a synced chat after an approval or app connection finishes | touch a private chat (404) |
| `POST /sessions/{id}/members` | Chat | add an active non-deleted participant bot to a synced group conversation | touch a private chat (404) or add a deleted bot (409) |
| `DELETE /sessions/{id}/members/{bot_id}` | Chat | remove a participant bot from a synced group conversation | touch a private chat (404) |
| `POST /decisions/{id}/answer` | Chat | answer any pending approval or question in the chat: allow, deny, or an "always allow" that stores a tool grant for the chat | answer a decision belonging to a private chat (404), or forge a decision id that is not pending here |

### Read tier

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `GET /sessions/{id}/blobs/{sha}` | Read | fetch one picture, sound, video or document a synced chat that runs here carries, whole or in parts (`offset`, `length`) (a pasted picture, a page's screenshot, a picked element's picture), by its sha256, with its type | read a private chat's files (404 at the gate), one another chat holds (`held_by`, checked on every part: the file's record must name this chat, else 404), or any file that is not a stored one: the name must be a sha256 (`Blobs::is_name`). The console's own `GET /blobs/{sha}` is not a peer route |

### Machine MCP tier

| route | tier | what a peer can do | what it cannot |
|---|---|---|---|
| `POST /machine-mcp/describe` | Machine MCP | read this computer's name, system, shell, home, start folder and project folders, and the tools the owner's access level allows | learn anything while the switch is off (403 `machine_mcp_off`), or through another link (403 `wrong_endpoint`) |
| `POST /machine-mcp/call` | Machine MCP | run one tool. At `read`: read any file this user account can, outside RMA's data folder. At `edit`: also create and overwrite them. At `full`, the default: also run any shell command, in the foreground or left running | raise the access level, switch anything on, or use a tool above the level. At `read` and `edit`, reach RMA's data folder. At `full` nothing here holds a command back, see below |
| `POST /machine-mcp/cancel` | Machine MCP | stop a call that is running, with the command it runs, or keep one that has not arrived yet from starting, when the same agent made it | stop another agent's call |

This tier is a shell for whoever holds the account's sign-in for that link. Read it that way:

- With commands allowed, an agent can do what the user's own account on this computer can: read every
  file it can read, use the sign-ins it finds there, change or delete anything, and send it anywhere.
  That includes RMA's own data folder and its local token, which the file tools refuse and a command
  does not. There is no sandbox and no question per command.
- The link's address is not a secret and does not open it. Every agent signs in to the moreweb account
  with OAuth first. Whoever can do that, or holds a token an agent was given, has the shell.
- moreweb's gateway ends the encryption on this path. It holds the gateway device's key, so while the
  switch is on moreweb could make these calls itself, and it sees what agents send and get back in
  transit. It is not end-to-end encrypted from the agent to this computer.
- The caller is authenticated by its key, as on every row. That it is the gateway is what the registry
  says, over HTTPS and unsigned, so this trusts moreweb's server not to list another device that way.
- The agent's name and id are the gateway's word. They label the owner's list and keep agents from
  stepping on each other. They are not a boundary between agents: all of them act as the same user.

What the owner keeps: the switch, the level, stopping commands, a new link, the list of what was done
and its undo are console routes (`/machine-mcp` and the rest under it), which no peer reaches, the
gateway included. Turning it off is local first: the switch is written, then every running call and
command is ended, then the gateway is told. It holds with no connection. Leaving the account ends them
as well: signing out, being removed from it, or signing in to another one. Disconnecting one app at the
gateway from here ends the commands that app started. The list is a record for the
owner, not evidence: a command can reach the folder it is kept in. Only edits made with the file tools
can be undone; what a command changed is listed by its command alone.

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

## Channels, which are not rows either

Next to requests, a device of the account can open a channel: bytes both ways, for as long as both
sides want. It arrives at `DaemonHost::channel` (`host.rs`), past `peer_gate`, so each kind checks for
itself. There are three kinds.

- `port` (`features/sites/serve.rs`) connects the device to a port on this computer's own loopback
  address, so that the owner sees a dev server that runs here. It first asks what the Machine tier asks:
  this computer is a machine, and its trust policy lets that device drive it. It never connects to another
  address, to RMA's own API, or to a site of a third machine that is open here. A program that
  trusts everything on loopback trusts this too; a device that may open a terminal could reach it
  as well. A device's first look at a port, and one after half an hour away, goes in the audit log.
- `move` (`features/moves/arrive.rs`) takes in a chat that moves here from another device of the account: its
  history, its pictures, and its project with the unsaved changes. It asks what the Machine tier asks. On a
  computer that is no machine, it takes only a chat that the person at this computer asked for in the last day, and takes
  it once (`POST /moves/expect`, which is local only and not a row). Opening the window that asks lets the other
  machine learn where the chat would land here, for ten minutes, and nothing more. Whether a chat it sent is here is
  told in any case. The sender never names a path: this computer finds
  the project among the folders it already has, or makes a new one beside them, and never writes over
  files that are there. What arrives is checked against its size and its hash first. The chat uses this computer's own
  sign-ins. Each arrival goes in the audit log.
- `worker` (`features/moves/workers.rs`) takes in a worker that an agent on another device of the account starts
  here, and gives that device the worker's commits back. It asks what the Machine tier asks, with no exception
  for a computer that is no machine. The worker arrives the way a chat does, with the project's commits and its task,
  and without a history or uncommitted changes. It always works in a worktree of its own, never in a folder that was
  here. Its permission comes from the lead's machine, which gives a worker no more than its lead has; a device that may
  start chats here could choose the same itself. Its work goes only to the device it was started from. That
  device asks its own user before an agent there uses this computer for the first time. Each arrival goes in the
  audit log.

The other end is local only: `POST /sites` listens on the asking computer's loopback address, and is not a
row. While a site is open, every program on that computer can reach it, as with a dev server of its
own. It closes when the console closes it, or after half an hour without a connection.

## When a chat is handed to a teammate

Everything above is about devices of **your own account**. A teammate is another account. It never joins your
account's relay, holds no row in this list, and cannot call a route of this computer.

A chat you share is answered on a connection of its own (`features/shared_chats/`). The team reads the messages,
their pictures and the names of the steps. The people you **hand the chat to** can do more, in that one chat:

- read all of it: what the steps ran, read and answered, and what the App asks
- send, queue and steer messages, stop the reply, and go on with a held queue
- answer the App, permission requests included

So a person you hand a chat to can have the App do anything it can do on this computer. Hand a chat only to people
you would let sit at the keyboard.

What holds it to that one chat:

- **Two lists have to agree.** The gateway checks that the account is in the team and on the chat's list. This
  computer then checks its own record, which only you change. The gateway can take people off that record and
  can never add one.
- **An act runs once.** It names a word this computer gave out with the last read, and an id of its own. A copy
  sent later finds the receipt, or a word that no longer counts. The word is new after every restart.
- **The chat's own things only.** A request or a queued message of another chat is refused.
- **It ends at once** when you take the chat back, stop sharing, or the person leaves the team.
- Messages and answers of theirs are stored with their email, and the chat shows it.

What does not protect you: **the gateway says who asks.** Questions and answers are sealed for this computer, but
the key a teammate asks with is made for each question, and the gateway names its owner. Whoever controlled the
gateway could read a shared chat, and act in one that is handed over at that moment. Chats that are not handed over
cannot be acted in, whatever the gateway says.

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
of which these 262 method and path pairs are peer rows), not from driving a
chat.

## What actually protects the user in Cloud mode

- They chose the devices. Joining the account takes a sign-in in that device's system browser, or an
  enrollment code minted by a device already on it. Nothing joins silently.
- Removal is real. A revoked device's synced chats are purged here (`host.rs`, `revoked`), and its
  key stops matching the pin.
- Private chats stay private. They never leave the computer, are invisible to peers on every route
  above, and the answer is 404 rather than 403 so a peer cannot even learn one exists. The note
  channel refuses them too (see One-way notes). The one exception is what a bot asks the owner from a
  private chat: a consented device sees the question or the call in Needs You and can answer it, and
  the answer goes to that chat. It is not told which chat that is. In every Machine answer but a
  plugin's own, a private chat is known by its id, whatever the field is called: the field, list item
  or key goes, and a private chat's own record goes whole (`without_private_chats` in `http.rs`). Where
  RMA's own words name one (the activity and audit logs, the cards of calls and questions, receipts,
  the reason something failed) they say `private` in its place. What a bot itself wrote (its memory, an
  artifact's content) is not changed. The id of a chat that was deleted is known only by the name of
  its field (`names_a_chat`), so an audit export can still hold one.
- A chat runs where it was created, and only on machines. A desktop that is not a machine refuses to
  be driven at all (409 `not_a_machine`), except by agents on its own Machine MCP link once its owner
  turns that on. A phone cannot run chats.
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
  second check (the Machine MCP tier, open to one device behind a switch, is the exception). The note channel is not in that list at all, so no "cannot" column above describes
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
  **Move to Cloud** is a local decision, including for a ChatGPT plan chat.
  The transcript and worker chats sync like any other chat, including tool
  output and opaque source IDs. A trusted phone can drive the synced chat
  through the Chat tier. The executor keeps the plan credentials and runs
  inference. The person at this computer can also start a synced chat on the
  plan, or change one to it. Another device cannot: every route that takes a
  model source or an App account refuses a plan it names (`http.rs`,
  `plan_for_peer`), and a chat it starts with a bot refuses the bot's plan.
- Adding a model server (`POST /connections`), looking for local ones (`POST /connections/detect`), and
  every read and change of a ChatGPT plan connection.
- Moving a server saved in Dictation's settings to Models, or seeing that there is one to move
  (`/model-defaults/moves`): it lets more plugins use the saved key.
- What RMA adds to the chats here (`/agent-context`, Settings > Context). It holds for this computer
  alone, is never synced, and an app connected through `rma-mcp` cannot read or change it either.
- Setting up a machine over SSH (`/machine-setup/*`). A chat on this computer has three routes of it
  (`/machine-setup/agent/{chat}/*`), which answer 404 unless the user turned on **Add servers** in
  Settings > Context. They start one host and read how that chat's own run is going: the state, a
  problem by name and the new device's id, never what the host said, its key or a code to join with. A
  new host's key is confirmed in the console. The chat's id in the path says whose run it is and is no
  credential, so this is what RMA offers a chat, not a wall around an agent with a shell.
- Browser routes (`/browser/*`), daemon lifecycle routes (`/daemon/*`), `/openapi.json`, internal MCP tool routes (`/sessions/{id}/plugins/{tools,call}`, `/sessions/{id}/agents/{tools,call}`, `/sessions/{id}/bots/{tools,call}`), local secret/vault/callback/webhook/import routes (`/bots/secrets*`, `/vault/*`, `/bots/{id}/callback-token`, `/bots/callbacks/{id}`, `/bots/{id}/webhooks/*`, `/assistant-imports`), deleting a machine (`DELETE /machines/{id}`), every Cloud route (`/cloud/...`, including `/cloud/trust`), and the owner's Machine MCP routes (`/machine-mcp`, `/machine-mcp/turn-on`, `/machine-mcp/turn-off`, `/machine-mcp/settings`, `/machine-mcp/new-link`, `/machine-mcp/stop-all`, `/machine-mcp/agents/*`, `/machine-mcp/tasks/*`, `/machine-mcp/activity/*`).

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
