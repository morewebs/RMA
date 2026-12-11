# OpenCode chat recovery implementation plan

**Goal:** Keep working OpenCode chats live through brief disconnects, make refresh available on demand, and expose App switching in compact composers.

**Architecture:** Retry transient OpenCode stream closure inside the driver, without restarting the session or resending the prompt. Reconcile the console with the daemon through its existing chat APIs. Change App by preparing a new chat in the same pane, never by rebinding an existing transcript.

**Constraints:** Keep the visible controls anchored, use “App” in UI, preserve real failure and stop behavior, and use the Windows RAM disk for Rust output if available.

- [x] Add fixture coverage for clean EOF followed by successful completion and for repeated EOF that exhausts the retry budget. Run the OpenCode integration tests before and after the watcher change.
- [x] Pin older replay status regression and implement safe snapshot/event reconciliation in `src/state/reducer.js`.
- [x] Add `refreshChat(id)` to the desktop and web console providers, using cursor-based replay or range polling. Add a fixed Refresh chat header action and verify repeated clicks cannot overlap work.
- [x] Make the App the visible compact composer control in `ChatView.jsx` and `NewChat.jsx`. Keep Model in Chat options, with an anchor on a visible control, and verify App changes carry the draft without sending it.
- [x] Run targeted tests, full frontend tests and builds, and desktop/compact browser checks.
