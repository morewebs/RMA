# Sidebar Search Implementation Plan

**Goal:** Open app-wide search from the sidebar by default, while letting users restore inline chat and project filtering.

**Architecture:** Reuse the existing CommandPalette and its focus and shortcut handling in each shell. Store the sidebar presentation in the existing local preferences and build searchable destinations from each shell's available routes and records.

**Tech Stack:** React, Vite, existing console stores, Node tests.

**Spec:** The sidebar Search control defaults to the Ctrl+K popup; Settings can restore the inline chat and project search.

## Constraints and review focus

- Preserve the dedicated Ctrl+K shortcut in either mode, read the live customized key label, and keep project-specific filtering available.
- Match titles before aliases, use visible routes and authorized records only, and take users to the chosen item instead of performing an action by accident.
- Keep dialog focus and dismissal working with keyboard and narrow drawers. Do not introduce background transcript crawling or external search requests.

## Work

- [x] Validate the stored preference and add the sidebar launcher and shared settings control. Test default, migration, and persistence.
- [x] Add available views, setting targets, workspace records, and loaded messages to the shared palette. Test matching, platform availability, and correct destinations.
- [x] Redesign the shared palette with a prominent query field, optional category scopes and clearer result selection. Keep the keyboard path instant and make the panel fit above the mobile keyboard.
- [x] Build the desktop and web bundles. Verify click and keyboard flows, focus restoration, narrow layout, Android Back behavior in the fixture, and settings persistence in Chromium.

Search uses existing app catalogs and messages already loaded in the session store. It does not download unseen transcripts or index local files or external content.
