# The island: where it stands

The island is a small always-on-top window for your chats, at the top of the
screen or in a corner. It is on the `coucou/island` branch only. It is not
merged, pushed or released, so an installed RMA does not have it.

**It has never run in the real desktop app.** Everything below was checked with
unit tests and in headless Edge against the mock preview, with sample data.
Treat "built" as built and tested in code, not as seen working on your desktop.

## Turn it on and try it

1. In this worktree run `npm run tauri:dev`. The dev app has its own identity,
   so it can run beside an installed RMA. It builds the daemon and the shell
   first. Check the Rust build drive has room: it had 1.8 GB free on
   2026-12-22, which may not be enough.
2. Open **Settings > Preferences > Island** and switch on **Show the island**.
   It is off until you do.
3. Start a chat that runs for a while. The compact island appears at the top of
   the main display. Press it to open it.
4. Let a chat ask for permission or ask a question. The island opens on the
   card and stays until you answer or fold it.
5. To use keys (Esc, Ctrl+P, Ctrl+arrows), set **Shortcut to open the island**.
   The island does not take the keyboard just because you click it.
6. Switching **Show the island** off removes the window.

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
- App usage with signed-in accounts.
- macOS and Linux. No build was made for either.

## What is built

| Item | State | Missing or limited |
|---|---|---|
| 1. Window, click-through, placement, data | partial | Chats running in other apps and notification deliveries do not reach the island. Untried in a real window. |
| 2. Folded, compact and open | partial | No launch greeting. |
| 3. Auto-fold, pin, fold, Esc | built | Keys need the island to have the keyboard. |
| 4. Folded content and clock | partial | "What's playing" is not offered. |
| 5. Display choice | partial | Displays are listed by number, size and position, not by monitor name. |
| 6. Slots and colours | partial | Apps and Bots only: no slots for apps RMA merely watches, or for services. |
| 7. Faces, overview, opening a chat | partial | Faces are Bot faces, not a companion. No Ask tab and no diff card. |
| 8. Requests and in-island keys | partial | No limit of 5 waiting requests and no timeout. Keys for actions that do not exist yet are absent. |
| 9. Quick settings | built | No hooks badge, as RMA has no hooks status here. |
| 10. App usage | partial | No tray lines. |
| 11. New chat | partial | No "Run in my terminal" and no shortcut straight to New chat. |
| 12. File drop | partial | "Ask about it" opens New chat with the file. No drop into apps RMA merely watches. Windows only. 10 MB limit, images included. |
| 13. Email a dropped file | partial | Through the computer's mail app on Windows only. No direct send. |
| 14. Corner mode | partial | No dragging into a corner: use the **Position** setting. The corner header has no sound button and shows at most two usage figures. |
| Settings section | built | Disabled in a browser. |

Nothing is blocked outright. Most gaps wait for work that is not on this branch
(companion, attention, services, quick ask, media, outside apps). Controls
whose backing does not exist are hidden.

Smaller limits: the final line of an answer shows only for the chat in front,
and a turn you stop may show the finished mark for a few seconds.

## Web and phone

- The web build contains no island window. The Island settings tab is hidden.
- On a phone the settings tab is hidden, the shell code is compiled for desktop
  only, and the island keys are not listed. The desktop web bundle that a phone
  build packages does include the island's page, which nothing on a phone opens.
  No Android or iOS build was made.

## Checks on 2026-12-22

All passed: `npm test` (2722), `npm run lint` (one notice that the Biome config
is for an older schema), `check-tab-acl` and its self-test, `npm run build`,
`npm run build:web`, and in `src-tauri` `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings` and `cargo test` (136).
No new npm or Cargo dependencies.
