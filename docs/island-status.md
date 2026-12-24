# The island: where it stands

The island is a small always-on-top window for your chats, at the top of the
screen or in a corner. It is on `main`, so nightly builds carry it, switched
off. No stable release has it yet.

**It has never run in the real desktop app.** Everything below was checked with
unit tests and in headless Edge against the mock preview, with sample data.
Treat "built" as built and tested in code, not as seen working on your desktop.

## Turn it on and try it

1. Run `npm run tauri:dev`. The dev app has its own identity, so it can run
   beside an installed RMA. It builds the daemon and the shell first, which
   needs several GB on the Rust build drive.
2. Open **Settings > Window & shortcuts > Island** and switch on **Show the island**.
   It is off until you do.
3. Start a chat that runs for a while. The compact island appears at the top of
   the main display. Press it to open it.
4. Let a chat ask for permission or ask a question. The island opens on the
   card and stays until you answer or fold it.
5. To use keys (Esc, Ctrl+P, Ctrl+arrows), set **Shortcut to open the island**.
   The island does not take the keyboard just because you click it.
6. To see Claude Code and Codex from a terminal or an editor, switch on
   **Chats running outside RMA**. It is the same choice as **Show history** in
   **Settings > Apps**, so their past chats also show in the sidebar.
7. Switching **Show the island** off removes the window.

To look at it without the desktop app, run `npm run dev:mock` and open
`http://127.0.0.1:5176/?window=island` (see [mock preview](mock-preview.md)).
The settings controls are disabled in a browser.

## Never tried on a real desktop

Check these first.

- Turning the island on and off.
- Clicking through beside the island to the app underneath.
- That it stays out of Alt+Tab and the taskbar, and never takes the keyboard
  on hover or click. Taking the keyboard to type and giving it back.
- Placement under a taskbar at the top, on screens with different scaling, and
  in all four corners. Choosing, unplugging and rearranging displays.
- CPU use while folded and compact.
- The open-island shortcut.
- Opening or popping out a chat from the island.
- Starting a chat, choosing a folder, and answering a real request.
- Dropping a real file from Explorer, the file picker, and the file arriving in
  a chat's composer.
- Opening a real mail compose window. The new Outlook may not support it, and
  any failure currently reads "No mail app is set up".
- Sounds. They may stay silent until the first click inside the island.
- App usage with signed-in accounts, and its lines in the tray menu.
- A real Claude Code or Codex chat in a terminal showing up and finishing.
- **Run in my terminal** with a real App. The launch itself was tried once on
  Windows with a stand-in program: the folder and the words arrived whole.
- Monitor names in **Show on**.
- macOS and Linux. No build was made for either.

## What is built

| Item | State | Missing or limited |
|---|---|---|
| 1. Window, click-through, placement, data | partial | Notification deliveries do not reach the island. Untried in a real window. |
| 2. Folded, compact and open | partial | No launch greeting. |
| 3. Auto-fold, pin, fold, Esc | built | Keys need the island to have the keyboard. |
| 4. Folded content and clock | partial | "What's playing" is not offered. |
| 5. Display choice | built | On Windows by the monitor's name, or its number where it gives none. |
| 6. Slots and colours | partial | Apps and Bots only: a chat outside RMA takes its App's slot. No slots for services. |
| 7. Faces, overview, opening a chat | partial | Faces are Bot faces, not a companion. No Ask tab. The changes card covers chats RMA runs, not ones outside it. |
| 8. Requests and in-island keys | partial | No limit of 5 waiting requests and no timeout. Keys for actions that do not exist yet are absent. |
| 9. Quick settings | built | No hooks badge, as RMA has no hooks status here. |
| 10. App usage | built | The tray lines need the island on and RMA kept in the tray. |
| 11. New chat | built | "Run in my terminal" is for Claude Code and Codex, on Windows only, without a file. |
| 12. File drop | partial | "Ask about it" opens New chat with the file. No drop into apps RMA merely watches. Windows only. 10 MB limit, images included. |
| 13. Email a dropped file | partial | Through the computer's mail app on Windows only. No direct send. |
| 14. Corner mode | partial | No dragging into a corner: use the **Position** setting. The corner header has no sound button and shows at most two usage figures. |
| Settings section | built | Disabled in a browser. |

**Chats outside RMA** are read from the logs Claude Code and Codex keep, so
RMA sees that one is working, what it said last and that it finished. It cannot
see that one is waiting for permission: it reads as working. One that was closed
mid-turn reads as working for up to ten minutes. RMA cannot answer or steer
them, and **Open** shows the conversation in RMA, not the terminal window.

Nothing is blocked outright. Most gaps wait for work that is not on this branch
(companion, attention, services, quick ask, media). Controls
whose backing does not exist are hidden.

Smaller limits: the final line of an answer shows only for the chat in front,
and a turn you stop may show the finished mark for a few seconds.

## Web and phone

- The web build contains no island window. The Island settings tab is hidden.
- On a phone the settings tab is hidden, the shell code is compiled for desktop
  only, and the island keys are not listed. The desktop web bundle that a phone
  build packages does include the island's page, which nothing on a phone opens.
  No Android or iOS build was made.

## Checks

2026-12-23: the outside chats, the changes card, the terminal launch, the tray
lines, monitor names and the New chat shortcut were type-checked and looked at
in the mock preview. Their tests run on GitHub.

2026-12-22, before those: all passed: `npm test` (2722), `npm run lint` (one notice that the Biome config
is for an older schema), `check-tab-acl` and its self-test, `npm run build`,
`npm run build:web`, and in `src-tauri` `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings` and `cargo test` (136).
No new npm or Cargo dependencies.
