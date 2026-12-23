# Native Chat Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show existing and newly persisted Codex and Claude Code chats in RMA, with live local updates and no manual import.

**Architecture:** A daemon-owned native chat catalog reconciles provider sources into a private read model. Read-only App adapters own discovery and history; RMA reads snapshots and revision invalidations without turning observed chats into executable sessions.

**Tech Stack:** Rust, Axum, Tokio, existing `notify`, Codex App Server, Claude Code JSONL, React 19 and the existing authenticated SSE parser.

**Spec:** [Native chat sync](../../design/native-chat-sync.md). This plan delivers the first release only. Native continuation, cross-device sharing and other Apps each require their own sign-off.

## Global Constraints

- Windows first. Use `B:\rust-target\moreweb\rma-native-chat-sync` for Cargo output if the RAM disk is available and writable.
- Local source access is off until explicitly enabled. No vendor file writes, credential reads, model calls, or Cloud/Guest/peer/MCP exposure in this slice. Preserve current RMA session and Cloud contracts.
- Source coverage is explicit. A vendor surface doesn't count as supported until a chat created on that surface passes the live gate. Do not conflate a handoff with discovery.
- Local visible update target: p95 under one second after persistence with 1,000 files and a warm index. Successful reconciliations repair missed notifications; schedule the next pass within 30 seconds of the previous one finishing.
- No chat content or private paths in diagnostics, fixtures, or verification reports. Use scratch profiles and synthetic data. No new runtime dependency for the Claude reader or watcher.

## Review Focus

- Active logs finish a partial or multi-byte UTF-8 record across multiple writes; publish it exactly once after the line completes (Task 1).
- A source is unreadable during archive/move or downtime; keep the last good snapshot and reconcile, never treat a failed scan as a mass deletion (Task 2).
- Vendor filters, archive pagination, and newer record types silently hide chats unless explicitly covered (Task 3).
- A duplicated native ID in separate homes never merges; an exact existing RMA binding stays one sidebar row; an unresolved binding is not guessed (Tasks 2 and 5).
- Making a catalog route local-only is insufficient if existing sync or read streams leak its rows, titles, revisions, or paths (Task 4).

---

### Task 1: Read-only history and cursor contract

**Files:** Create `daemon/crates/openremote-daemon/src/native_chats/{mod.rs,tail.rs}`; register in `daemon/crates/openremote-daemon/src/lib.rs`. Place parser tests beside the module.

**Interfaces:**
- `NativeKey { app: String, source: SourceId, native_id: String }`; `SourceId` is an opaque persisted ID for a locally approved canonical root. HTTP clients use an opaque encoding/lookup ID, never a file path.
- `NativeReader::scan(&self, root: &SourceRoot) -> ScanReport` returns entries, status, and whether absence is authoritative. `NativeReader::history(&self, entry: &NativeEntry, request: HistoryRequest) -> Result<HistoryPage, HistoryError>` returns an ordered page and opaque cursors scoped to chat and generation. Histories can return `ResetRequired` or `Unavailable`, not an empty success on failure.
- Use append cursors for new committed bytes and separate older-page cursors. Where the provider gives ordered item IDs, prefer them; otherwise use generation plus stable record coordinates. Keys and cursor bounds are validated before opening a source.

- [ ] Write `partial_utf8_commits_once`: split a JSON line inside a UTF-8 code point, assert zero items until newline, then one item, then none from the returned cursor.
- [ ] Write `oversized_corrupt_and_unknown_lines_do_not_hide_next_message`: force the parser's injected test byte limit; assert a gap for bad or oversized completed lines, no spoofed item for an unrecognized type, and the following valid item. Write `old_cursor_rejected_after_replace` for truncation and an atomic replacement of the same length.
- [ ] Run `cargo test --locked -p openremote-daemon --lib native_chats::tail`; expect failing/missing contract until implemented.
- [ ] Implement a bounded complete-record reader, stable file identity and replacement check. Page capped payloads rather than load arbitrarily large files; use an explicit truncation marker for display payload caps, never for native identity. Do not block the Tokio executor on file reads.
- [ ] Run the same command; require all contract tests to pass.

### Task 2: Catalog, file watcher, and catch-up

**Files:** Create `daemon/crates/openremote-daemon/src/native_chats/{catalog.rs,sources.rs}`. Modify `daemon/crates/openremote-daemon/src/app.rs`. Use `command_watch.rs` as a reference for `notify` lifecycle.

**Interfaces:**
- `NativeCatalog::snapshot(&self, query: CatalogQuery) -> CatalogPage`; `lookup(&self, id: NativeChatId) -> Option<NativeEntry>`; `subscribe(&self) -> tokio::sync::watch::Receiver<CatalogRevision>`. Revisions pair a daemon boot epoch with a monotonic number; stale snapshot/page cursors require a restart from the first page.
- `set_enabled(&self, source: SourceId, enabled: bool) -> Result<(), SourceError>` changes local preferences. Startup loads only previously enabled roots; source IDs survive a daemon restart. No endpoint accepts an arbitrary transcript pathname.
- Externally originated file events are reconciliation hints, including events arriving during initial scan. Transient errors update status independently from visible entries. On disable, close source watches and make its cached transcript inaccessible.

- [ ] Write `initial_scan_then_append_then_reconcile_is_idempotent`, using fake watcher notifications and a manual timer: include an update during enumeration, drop a later notification, and assert convergence with one key and the latest revision.
- [ ] Write `archive_rename_preserves_identity_and_missing_scan_is_not_delete` and `equal_native_id_in_distinct_homes_is_two_chats`. Include duplicate delivery, canonical root aliases, two conflicting copies, temporary permission errors, and re-enable after restart.
- [ ] Run `cargo test --locked -p openremote-daemon --lib native_chats::catalog`; expect the new contracts to fail first.
- [ ] Implement a bounded dirty-work queue with coalescing, priority for the viewed chat, and global rescan on watcher overflow. Separate metadata from transcript reads. Treat absent roots and failed scans as unavailable; only a complete, successful scan can remove missing entries. Never traverse symlinks or reparse points that escape the approved root. Use entry-level invalidation for modified files, and batch publication of snapshot revisions.
- [ ] Repeat the test; require success. Exercise the real watcher on Windows once, with fixture files only, independently of fake-clock tests.

### Task 3: Codex and Claude Code readers

**Files:** Create `daemon/crates/openremote-daemon/src/native_chats/{codex.rs,claude.rs}` and synthetic fixtures in `daemon/crates/openremote-daemon/tests/fixtures/native_chats/`. Modify `daemon/crates/openremote-daemon/src/app_accounts.rs` to enumerate only approved steady home locations, separate from sign-in resolution.

**Interfaces:** Both readers implement `NativeReader`. They return namespace-bound native IDs, display metadata, archived/availability state, and supported capabilities. Native locator paths stay server-side.

- [ ] Write `codex_active_and_archive_all_pages_and_sources`: fixture at least one `appServer` and one `exec` record, multiple pages, a missing or stale state-db entry, and archive movement. Assert no omitted top-level chat and no twin. Verify subagent lineage is not misrepresented as an independent top-level chat.
- [ ] Write `claude_uses_stored_cwd_and_only_top_level_sessions`: include an encoded project key, missing workspace, `CLAUDE_CONFIG_DIR` override, a custom project key, nested subagent logs, a duplicate file and an interrupted write. Assert same-ID handoff is one chat and a fork with a new ID is separate. Include a symlink or junction that tries to leave the root.
- [ ] Run `cargo test --locked -p openremote-daemon --lib native_chats`; expect reader-contract failures first.
- [ ] Codex: start from a read-only census of persisted rollout files under approved default/override and managed homes; include active and archived roots. Use supported read-only history RPCs when runtime verification shows parity and the command can operate under the local privacy contract. Explicitly pass all eligible source kinds and providers and exhaust active and archived cursors. Do not use scan-and-repair RPCs against live homes for discovery; a database-only miss cannot hide an on-disk chat. Verify child/fork lineage from persisted metadata when supported.
- [ ] Claude: reuse configuration resolution in `openremote-claude/src/conversations.rs`; enumerate supported project stores and read supported top-level JSONL, using SDK enumeration/reads as a parity check. Do not reconstruct cwd from the encoded name. If Desktop-created sessions use another documented store, measure and add a separate approved namespace or leave the case unverified.
- [ ] Repeat the test; require success. Use provider schema and scratch profiles to probe exact surface behavior without consuming a model turn where possible. If a signed-in native test must send a prompt, use an authorized scratch account and synthetic content.

### Task 4: Console-only endpoints and isolation

**Files:** Create `daemon/crates/openremote-daemon/src/http/native_chats.rs` and `daemon/crates/openremote-daemon/tests/e2e_native_chats.rs`; modify `daemon/crates/openremote-daemon/src/{http.rs,openapi.rs}`.

**Interfaces:** Authenticated local `GET /native-chats/sources`, `PUT /native-chats/sources/{id}` with `{enabled}`, paginated `GET /native-chats`, `GET /native-chats/{id}/history`, and `GET /native-chats/stream`. The stream sends latest boot epoch and revision on subscribe and on future change, not names/content. Load snapshot after subscribing; process notices newer than the applied snapshot and reset the cursor on new boot epoch. These routes belong only to `router`, not `api_routes`, `peer_router`, the Guest router, or forwardable routes. Do not route native revisions through the existing peer-visible workspace stream.

- [ ] Write `catalog_updates_and_history_reopens_without_duplication`: seed two sources, force multiple pages, disconnect the stream, append while disconnected, reconnect, page from stored cursor and assert each item exactly once.
- [ ] Write `native_chat_data_stays_local`: with a fake Cloud peer and paired Guest test client, assert catalog and transcript endpoints are inaccessible, and a synthetic private marker never arrives via existing session list, sync, workspace SSE, MCP, or diagnostics. Verify no source is readable with the local token while disabled and unauthenticated loopback requests fail.
- [ ] Run `cargo test --locked -p openremote-daemon --test e2e_native_chats`; expect the endpoint tests to fail before wiring.
- [ ] Wire local-only routes, caps for pages and streams, bounded retries with stale status, and distinct cursor reset handling. Audit forwarding and shared middleware. Keep executable session, existing peer routes, and RMA transcript schemas unchanged.
- [ ] Repeat the test; require success. If any later change exposes a route to peers, update `docs/cloud-trust-model.md` in that change and repeat the permission gate.

### Task 5: Console integration and release gate

Use the existing Chats list, project groups, and command palette. There is no standalone history inbox. Put the one-time opt-in beside Chats and provider controls under Settings > Apps.

**Files:** Modify `src/api/daemon.js`, `src/state/console.jsx`, `src/Sidebar.jsx`, and the existing App and Settings composition. Create `src/state/native-chats.js`, `src/state/native-chats.test.js`, and a source-aware native transcript view. Record supported surfaces in `docs/integration-verification.md`.

**Interfaces:** `nativeChatIndex(nativeRows, rmaSessions)` projects the sidebar without modifying RMA identity. Use the same RMA row for a verified match; native-only rows link to a read-only pane with App/source provenance, history paging, and stale/unsupported states. No composer, approvals, relocation or delete action for native-only rows. Catalog settings controls are local only. Older daemons that do not implement these routes keep the existing console.

- [ ] Write tests for one exact match, ambiguous match, separate homes, archive and restore, stale revisions and restart, and old-daemon 404. Assert a selected native chat does not change when another chat is discovered. Assert no RMA APIs for send/delete/authorize are invoked when a native-only row is selected.
- [ ] Run `node --test src/state/native-chats.test.js`; expect failure before adding the projection. Read the design laws/tips skills before implementing the UI.
- [ ] Hook up snapshot plus invalidations using the existing authenticated SSE parser, with catch-up and teardown on backend change. Add source controls, coverage/health feedback, and a stable read-only view. Do not poll every transcript or move the selected chat during live updates.
- [ ] Repeat the focused test. Run `npm test`, `npm run build`, `npm run build:web`, and the relevant daemon suites and format/lint checks. In standard and compact console sizes, verify that source status and live messages don't shift the existing selected chat or reading position unless the user is following the live edge.
- [ ] Run the Windows scratch release gate in the spec. Verify CLI, editor and Desktop-created chats individually for both Apps. For each claimed source, record unique counts against a native census, no duplicates on existing RMA or cross-surface views, p95 notification latency, and catch-up after daemon restart. Run with archived sources, disabled sources, and a second home. If a required source can't be exercised, report it as unverified rather than calling it supported.

## Landing

Keep each task independently testable. Put the feature behind local opt-in
until the live gate passes. No commits or rollout to user data as part of
approving this plan; use reviewable commits when implementation is authorized.
