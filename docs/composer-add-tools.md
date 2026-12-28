# Add to chat

The + control opens one menu in New chat and existing chats. On phones it is a bottom sheet with separate Camera, Photos and Files actions, and Paste from clipboard. Desktop uses an anchored menu with one row for files and photos.

Files accepts UTF-8 text and source files, Markdown, CSV/TSV, JSON, text PDFs, DOCX and XLSX. Parsing happens on the selecting device. Document chips show preparation, preview, retry and removal; the extracted text is included as named reference content in the message. Images keep the existing image protocol. Apps without image support can still receive documents.

Documents are limited to 10 MB each, 200,000 extracted characters each and 500,000 characters together. A draft can contain 10 attachments. The assembled message must also fit the existing local or peer request limit. Scanned PDFs, encrypted files and unsupported binaries explain what could not be read; there is no OCR or external conversion. Text extraction does not retain charts, document images or spreadsheet formatting.

The + menu brings things into the message, and the / menu is what the chat does: neither repeats the other. A row appears only where there is something behind it.

- **The open page**, by its title. Choosing it adds the page's text, or its link where the browser cannot read the text. A screenshot, a region and a picked element are buttons on the same row (on a computer, while the row is pointed at or has the keyboard), each only where the browser's reported capabilities support it. Other open pages have a list of their own.
- **Issue or PR**, for a project in git. The list is the project's open ones, read with `gh` on the machine the chat runs on. A pull request brings its failing checks and open review comments.
- **Changes**, for a project in git: the diff against the last commit, untracked files included (`GET /git/diff`). A diff too long for one attachment is cut, and says so. A machine with an older RMA says it needs an update.
- **Another chat** points the message at it, as picking it from @ does.
- **Project file** opens the @ list.
- **Plugin actions** of the plugins that are on.

Issues, pull requests and changes become document attachments, so they can be previewed and removed before the message goes. Opening the menu does not grant plugin access or send a message.

Split panes have independent composer identities. Changing projects or machines ends old plugin grants. A first prompt that fails after opening its chat restores the typed request and prepared attachments there. Queued reference content stays inert to OpenRemote's commands and chat-reference grants when edited and sent again.

## Verification

Run the ordinary checks from the repository root:

```sh
npm test
npm run build
npm run build:web
```

The browser smoke check uses the real React views, document workers, sandboxed plugin bridge, and WebConsoleProvider with sample App/account/peer responses. With `npm run dev` running and an isolated Chromium DevTools endpoint available:

```sh
node scripts/composer-smoke.mjs
```

`OPENREMOTE_CDP_URL` defaults to `http://127.0.0.1:9444`; `OPENREMOTE_UI_URL` defaults to `http://127.0.0.1:5175`. Screenshots and temporary sample documents go under `.scratch/composer-qa`. The check closes only the browser tab it creates. It sends no messages to an actual App or account.

The check covers narrow/typical phone and desktop menus, reduced viewport height, keyboard dismissal/focus, separate file chooser paths, document imports and preview, local send/queue, first-send recovery, split cancellation, late clipboard results, a real plugin frame and project-grant revocation, and photo-only/mixed delivery through the web provider's peer transport. The production document workers were also exercised from both desktop and `/app/` web bundles.

Physical camera capture, OS clipboard permissions and native browser webviews still need device testing. The smoke check validates the camera picker request and browser-independent flows, not the hardware result.
