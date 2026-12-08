# OpenRemote daemon lifecycle implementation plan

> For agentic workers: Use the executing-plans skill to implement this plan inline.

**Goal:** Make normal desktop quit drain the daemon and leave useful evidence of unexpected daemon exits.

**Architecture:** Reuse the desktop sidecar stop path for Tauri exit requests; serialize stop and spawn, and inhibit respawn after quit starts. Preserve the existing diagnostic file even for silent exits.

**Tech stack:** Rust, Tauri 2, Tokio.

- [x] Intercept ordinary Tauri exits and reuse graceful stop; leave updater restart handling intact.
- [x] Keep the desktop grace period above the full daemon shutdown bound and record silent exits.
- [x] Verify formatting, compile and Rust tests.
- [ ] Verify Windows tray quit and unexpected-exit recovery in a live dev window.
