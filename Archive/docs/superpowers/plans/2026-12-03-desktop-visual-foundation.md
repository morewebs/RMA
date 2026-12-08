# Desktop visual foundation implementation plan

**Goal:** Give OpenRemote a coherent desktop surface and validate it on the marketplace without replacing working view or native-window architecture.

**Architecture:** Extend the existing global base tokens, then consume them at their existing seams: shell, shared panel and dialog CSS, and the marketplace. No new UI library, preference or backend change.

**Tech stack:** React 19, Vite, CSS, Tauri 2, Node test runner.

**Spec:** [Desktop visual foundation](../specs/2026-12-03-desktop-visual-foundation.md)

## Order and checks

- [x] Capture pre-change Discover, Settings and New chat using the real app entry and an in-memory sample HTTP backend. Record viewport, DPR, font loading and computed geometry.
- [x] Move reset ownership to both entry points. Add semantic surface, text, state, spacing, radius and component metrics to base; preserve existing consumers via aliases. Put fallback keyboard focus in base and keep contextual focus rules.
- [x] Apply roles in the desktop bar and sidebar, reuse typography and control sizes in common panels/modals, and derive the picker surface from the palette. Preserve phone drawer and caption controls.
- [x] Give Discover one reading measure and a consistent result-row grid. Remove redundant boundaries/insets, keep source and warning labels, unify search and filter controls and install action variants. Keep tabs, picker, modal, search, data and install contracts.
- [x] Compare matched wide and narrow captures and inspect at fractional DPR and compact browser width. Exercise tab arrows/Home/End, search/reset, filter Escape/focus return, and details/install review. Run Node tests, both Vite builds and check the final diff.

## Review focus

- An odd result, one-line descriptions and long title/status combinations must not make adjacent cells overlap.
- A narrow split pane must wrap controls based on available space rather than assuming a narrow window.
- Disabled window actions and persistent nav selection must not look like keyboard focus.
- Touch, reduced motion and keyboard behavior must survive CSS changes.
- A catalog warning and marketplace/source disambiguation must stay visible; no install should run during visual verification.
