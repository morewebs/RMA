# In-place App switching implementation plan

**Goal:** Continue the same RMA chat with another App without navigating away or sending a message automatically.

**Architecture:** Keep the RMA chat ID and append-only history independent from its current App's native conversation. The executor records a checked binding change and a visible handoff note. The next send opens a fresh native conversation and reuses the existing bounded transcript carry.

**References:** [Cloudroom thread switching](https://github.com/davidondrej/cloudroom/blob/350ce7f0ae500ae1bfeba0c9fcc804a7215e4dcf/gui/apps/server/src/services/threads/thread-harness-switch.ts), [T3 Code portable handoffs](https://github.com/pingdotgg/t3code/blob/212236267201d2d3398c97991ebd7bb5933b4b1e/docs/user/portable-handoffs.md).

**Constraints:** No new chat, no native conversation ID or grants from a different App, no mid-turn interruption or automatic resend. Keep queued messages paused and retain the unsent draft. Use the existing peer trust tier and public “App” terminology.

- [x] Test the receipt-backed switch API: same ID, title, workspace and history; no extra turn; next prompt receives history once; busy, stale and unavailable choices do not change the App.
- [x] Implement the executor switch in the supervisor, coordinated with idle stop, move and resume. Persist the new App configuration and a note together; add the HTTP route, peer forwarding and trust documentation.
- [x] Wire the existing App picker to the switch action in place. Merge the binding from API responses and live events without wiping the draft or transcript, and remove the old new-chat workaround.
- [x] Verify Rust integration, frontend tests, desktop and web bundles, and the App picker in a compact and split chat.
