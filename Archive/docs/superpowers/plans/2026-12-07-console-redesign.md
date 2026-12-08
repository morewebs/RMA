# OpenRemote console redesign implementation plan

**Goal:** Put chats and Bots first, replace outlined-card chrome, and give bots recognizable faces and a brief-first setup.

**Architecture:** Keep existing routes and persistence; organize discovery in the sidebar and give Bots its own scoped visual layer. Apply the same border-light hierarchy to the feature drop without changing daemon or Cloud contracts.

**Tech Stack:** React, Vite, Phosphor, code-native SVG, Node test runner.

## Work
- [x] Sidebar: keep Bots visible; group Board, Feed and Issues under Work and Automations, Skills and Plugins under Setup in More tools. Preserve route IDs and current platform/mode behavior. Check keyboard open, choose and dismiss.
- [x] Bots: carry a persistent SVG face from templates and creation into the roster and detail. Use one primary action per state, keep policy visible, and move technical configuration behind disclosure. Keep existing file import, connectors, memory, groups and storage.
- [x] Other feature surfaces: give Board and Feed job-specific layouts, flatten lists in Skills, Issues and ACP, and quiet the contextual tooling, decision and settings chrome. Preserve command behavior and safety/confirmation affordances.
- [x] Verify Node console tests, desktop/web bundle builds and mock-preview navigation, new/edit bot, templates and supporting surfaces. Separate real-daemon and native-device checks from browser mock evidence.

## Review focus
Hidden routes must stay reachable. Face IDs must survive rename and save without changing old bot records. Long template copy, narrow windows, focus and reduced motion must work. Approval warnings, destructive affordances and import sanitation stay intact.
