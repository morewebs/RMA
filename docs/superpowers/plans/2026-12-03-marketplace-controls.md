# Marketplace Controls Implementation Plan

> **For agentic workers:** Execute inline, using the checkboxes to track implementation and verification.

**Goal:** Give marketplace Install actions a compact pill and make installed plugins switchable from Discover and Installed.

**Architecture:** Keep install review unchanged. Render the shared React switch from the daemon's confirmed state and use the existing enablement mutation and refresh path. The Plugins view owns the pending write and reports failures.

**Tech stack:** React, existing CSS tokens, Node's test runner, Chromium mock preview.

## Review focus

An update must not hide a switch. A broken catalog source must not prevent controlling the installed copy. A refusal must keep the previous state. Pending writes must not steal keyboard focus or accept duplicate activation. Compact visuals must still have touch targets.

- [x] Pin the installed/uninstallable distinction and switch wiring in `src/plugins.test.js` and `src/plugins-wiring.test.js`; verify the new expectations fail first.
- [x] Update `PluginCard.jsx`, `PluginDiscover.jsx`, `PluginsView.jsx`, and the shared `Toggle.jsx`. Keep the neutral inline variant in `toggle.css` and the pill button in `plugins.css`.
- [x] Run the full frontend tests and build. Exercise the mock UI with available, enabled, disabled, updateable, and rejected-change fixtures at desktop and narrow widths.
