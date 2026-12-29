# Live UI with sample data

Run `npm run dev:mock` and open <http://127.0.0.1:5176/#new>.

This runs the actual app entry point, React components, CSS, routing and Vite
hot reload. Save a UI change and it appears immediately. There are no copied
pages, alternate components or builds to keep in sync. Only the HTTP API is
mocked by `scripts/mock-preview/backend.mjs`, through a development-only Vite
middleware in `scripts/mock-preview.mjs`.

The preview starts with sample projects, chats, transcripts, installed Apps and
model choices. Creating chats, sending messages, renaming/deleting chats,
changing chat settings, registering projects and editing agent settings use
in-memory data. Chat replies arrive through the real client's SSE connection.
File attachments still use the app's real local document-ingestion code.

Port 5176 has separate browser storage from the real dev server on 5175.
The preview supplies a dummy connection and skips onboarding automatically.
It neither reads real credentials nor starts an agent or daemon. State resets
when the mock process restarts. UI preferences remain in the preview origin's
browser storage.

Use `usage` for App limits of every shape: two Antigravity accounts that report
different limits, Claude Code, Codex with credits, Grok, Muse Code, a long account name and an
account that could not be checked. `POST {"kind": "low"}` to `/__mock/__preview/usage`
for limits that ran out, `"older"` for a daemon that sends labels alone, `"none"`
for no accounts, and `"usage"` to put it right.

To see the limits in an outage, `POST {"out": true}` to
`/__mock/__preview/outage`, and `false` to end it.

Open <http://127.0.0.1:5176/?mobile#new> for the phone app. The page is then the
account's phone, signed in, with the sample chats on its computers. In `empty` it
is a phone that has not signed in yet.

Add `app_waiting: true` to the reset below for an app that waits to be allowed to
use RMA (Settings > Connected apps).

Add `machine_mcp: 'expired'` to a `cloud` reset for a computer that is still
connected but whose account sign-in ended (Teams, Settings > Account).

In `cloud`, `POST {"names": ["Firefox on Windows"]}` to `/__mock/__preview/join`
adds devices to the account while you watch.

For empty, error or Cloud states, reset the sample backend from the browser's
developer console, then reload:

```js
await fetch('/__mock/__preview/reset', {
  method: 'POST',
  body: JSON.stringify({ scenario: 'empty' }),
})
location.reload()
```

Scenarios: `default`, `empty`, `error`, `cloud`, `questions`, `attention`, `island`, `showcase`, `team`,
`models`, `sidebar`, `automations`, `usage`, `media`. In `questions`,
open **Polish the chat composer** to try a radio question, a checkbox
question, a custom answer, and an existing queued message. They affect sample API data,
not the real app's behavior. Use `attention` to compare a chat with two
outstanding requests and a separate approval in the **Needs you** section.
Use `showcase` for a sample calendar project with parallel chats, a pending
command, board activity, and a PR review bot asking before it posts a comment.
Use `team` for a chat with four workers: one working, one with a question, one idle
in a worktree and one stopped.
Use `models` for Models: see below.
Use `bots` for Bots with a full list: bots with earlier conversations, a group,
one bot waiting for an answer, and a bot's chat that has a folder. Its Claude Code
history holds one log RMA made itself, which no list may show, and one from a
terminal. `first-bot` has no bots yet. To have a bot's routine finish a run while
you watch, `POST {"bot": "morning-repo-digest"}` to `/__mock/__preview/routine`.
`bot-events` is `bots` with routines that start when something happens, in every
state: working, waiting out a limit, off, one from before events worked, and one
that needs GitHub, which is signed out there.
Use `automations` for saved rules of every kind and their runs: one waiting for an
approval, one failed, and one from before a run's chat named its rule. **Run now**
opens a chat that asks for an approval, unless the rule's permission is Bypass
permissions; answering it ends the run and frees the rule.
Use `media` for **Polish the chat composer** with every card an agent can put in a
chat (picture, sound, video, PDF, page, link, artifacts), a reply that names local
and web files, and sources with their marks.
Use `sidebar` for a full sidebar: four projects, one of them empty, a chat with
two workers, a failed chat, a right-to-left title and loose chats. To have a chat
ask for an approval while you watch, in any scenario,
`POST {"chat": "atlas-search"}` to `/__mock/__preview/approval`.
The web console signs in to an account with one computer. For more computers
(up to three) and a longer list, `POST {"machines": 3, "chats": 200}` to
`/__mock/__preview/cloud`, then reload. `"older": true` makes them computers
whose list does not name its chats, and `"delay": 600` slows each chat's log.
Use `issues` for the Issues & pull requests page: a project with both, an empty
one, a slow one, and one for each reason GitHub cannot be read (no GitHub
remote, signed out, no GitHub CLI, no connection). PR #144 has a failing check
and a review comment, #143 has neither. The `rma` project answers in every
scenario.
Use `outside` for chats that began in another App: one ready to continue, one open
and working in VS Code, one RMA cannot tell about, one archived, one with two
different copies, one with 220 questions and one with 45 tool steps. Search
everything finds their messages too.
`POST {"open": false}` to `/__mock/__preview/outside` closes the busy one there.
Use `search` for Search everything: the chats of `bots`, plus four with words worth
looking for, two of them in Persian. To make the old kiosk chat an archived one, set
`openremote-archived-chats` to `["search-archived"]` in the browser's local storage.
`POST {"delay": 800}` to `/__mock/__preview/search` for slow answers, `{"step": 1}`
for a daemon that has just started and answers in parts, `{"fail": true}` for a
search that fails, `{"fail": "outside"}` when only other Apps' chats fail, and
`{}` to put it right.
Use `machines` for the Machines page: servers that are idle, working, asking, out of
disk, offline, too old, with a changed key and with an update that failed, and SSH
hosts that each end differently when they are installed. `"crowd": 40` beside the
scenario adds 40 more, and `"alone": true` leaves only this computer.
Set **Settings > Appearance > Color theme** to Light for product captures.

To start in a scenario, set `OPENREMOTE_MOCK_SCENARIO`; to use another port, set
`OPENREMOTE_MOCK_PORT`.

## App accounts

Added accounts work in every scenario, all of them made up. An App shows them in
its own settings, and a new chat, an App switch, a bot and an automation can
name one. Each App stands for one way of signing in, as in the real app
([App accounts](app-accounts.md)):

| App | Sign-in in the preview |
|---|---|
| Codex | Its own choices: a code on a page, the browser, or a ChatGPT plan |
| Claude Code, Pi, Antigravity | A page, and a field for the code it shows. Any text is accepted. Antigravity warns first that your usual account may be signed out |
| OpenCode | A page only |
| Grok Build | The console says that the App opens its page itself. Nothing opens |
| Kilo Code | A key, with an optional organization ID. The key is dropped at once |
| Muse Code | A page with a code, and a field that takes an API key instead. The key is dropped at once |
| Freehand | None: its installed version is too old, and the console says so |

The sign-in button opens the preview's own page, never a provider's. A sign-in
finishes when you choose Allow there, when you give the code, or by itself after
eight seconds.

- **Every scenario with Codex** starts with two Codex accounts: "Work" is ready
  and "Client project" is signed out. The other Apps start with none.
- **`models`** adds a ChatGPT plan to Codex, "Team" (ready) and "Old client"
  (signed out) to Claude Code, and "Work" to Kilo Code. Three Claude Code chats
  show how a chat stands: **Plan the team dashboard** is on "Team", **Update the
  client report** is on the account that is signed out, and **Check the old
  billing export** is on one that was deleted.

Codex, Grok Build, Pi, OpenCode and Muse Code list the models of the account you picked.
For the others the console says that the list comes from the existing sign-in,
as it does in the app.

## Models

The `models` scenario has Claude Code, Codex, OpenCode, Kilo Code, Pi and
Freehand installed, and four connections: a ChatGPT plan, a working server
("My server"), a server that stopped answering ("GPU box") and a voice server
("Whisper"). Ollama is found on this computer and not connected yet. Each of
the first five chats stands on a different source: a server, the plan, the
App's own models, the failed server and a connection that was removed. Three
more chats are on added accounts (see "App accounts" above).

Any other address can be connected in every scenario. A check takes about four
seconds, one step after another, and a word in the address decides the result:

| Address contains | What the check finds |
|---|---|
| `offline` | Fails to reach the server |
| `badkey` | The key is refused; it passes on Test after Replace key |
| `nomodels` | An empty model list |
| `noreply` | Models, but no reply |
| `notools` | A reply, but no tools |
| `whisper` or `voice` | Voice models only |
| `manymodels` | 300 models |
| `messages` or port 4000 | Speaks Claude Code's own format, so nothing is translated for it |
| anything else | Twelve chat models, all steps pass |

On a server you added, two models fail when tested on their own row: Mistral
Small does not reply, and MiniMax M2 replies but uses no tool. The server keeps
working.

Nothing is contacted: the address is only read for these words. A pasted key is
dropped at once.

Sign in, under ChatGPT plan, runs the real sign-in window. Its button opens a page of
the preview, never OpenAI's; choose Allow there, or wait eight seconds. Two
sign-in lines differ from the app, both changed while Vite serves the files
(`scripts/mock-preview.mjs`): signing in on this computer is offered in a
browser, and the page that opens is the preview's own.

To see ChatGPT sharing turned off, reset with
`{ scenario: 'models', chatgpt_sharing: false }`.

Dictation is installed in this scenario and runs from
`examples/plugins/dictation`. Transcription answers a fixed sentence, and speech
answers a short tone. Settings > Models offers to move the server an older
Dictation kept in its settings; accepting adds one connection in memory.

Send `demo tasks 3` in a chat to have its App run three commands, which show
above the message box. To run, fail or finish them one by one,
`POST {"chat": "atlas-search", "run": 1}` to `/__mock/__preview/tasks`, with
`fail` or `finish` in place of `run`; `"stoppable": false` with `run` starts
tasks that have no Stop.

The `/` menu has one command of each origin, and one only a terminal runs. Only
Claude Code has `/btw`.

Send a message starting with `demo work` to watch a turn with steps, thinking
and a sentence between them: the live work line, its timer and the step swap.
`demo reply 6` streams one long reply with code in it, for scrolling back and
copying. Pictures sent with a message stay with it until the scenario changes.
Unimplemented backend actions return a readable
501 error rather than claiming success. Add API fixtures as new backend-driven
features need them; frontend-only changes need no fixture updates.

The Focus timer runs on a stand-in for the desktop shell, so it works here and
outlives a reload. To hurry it, run `localStorage.setItem('mock-focus-minute', '5000')`:
a minute then lasts five seconds.

The island window is at <http://127.0.0.1:5176/?window=island>, on a plain
backdrop. The page's own mouse stands in for the shell's pointer reports. Set
its preferences in the console, then reload:
`localStorage.setItem('openremote-island-preview', '{"foldedStyle":"time","slots":["app:codex"]}')`.
The `island` scenario has two chats at work; `attention` and `questions` bring
up its request card.

This is for inspecting and iterating on UI. Continue using `npm run dev` with
a real backend or `npm run tauri:dev` to validate actual app integrations,
agent behavior, native dialogs, browser webviews and phone pairing. Normal dev
and production do not load the mock middleware or sample data.

Verify the mock API contract with `node --test scripts/mock-preview.test.mjs`.
