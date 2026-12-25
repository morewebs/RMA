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
`models`. In `questions`,
open **Polish the chat composer** to try a radio question, a checkbox
question, a custom answer, and an existing queued message. They affect sample API data,
not the real app's behavior. Use `attention` to compare a chat with two
outstanding requests and a separate approval in the **Needs you** section.
Use `showcase` for a sample calendar project with parallel chats, a pending
command, board activity, and a PR review bot asking before it posts a comment.
Use `team` for a chat with four workers: one working, one with a question, one idle
in a worktree and one stopped.
Use `models` for Models: see below.
Set **Settings > Appearance > Color theme** to Light for product captures.

To start in a scenario, set `OPENREMOTE_MOCK_SCENARIO`; to use another port, set
`OPENREMOTE_MOCK_PORT`.

## Models

The `models` scenario has Claude Code, Codex, OpenCode, Kilo Code, Pi and
Freehand installed, and four connections: a ChatGPT plan, a working server
("My server"), a server that stopped answering ("GPU box") and a voice server
("Whisper"). Ollama is found on this computer and not connected yet. Each of
the five chats stands on a different source: a server, the plan, the App's own
models, the failed server and a connection that was removed.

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

Send a message starting with `demo work` to watch a turn with steps, thinking
and a sentence between them: the live work line, its timer and the step swap.
Unimplemented backend actions return a readable
501 error rather than claiming success. Add API fixtures as new backend-driven
features need them; frontend-only changes need no fixture updates.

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
