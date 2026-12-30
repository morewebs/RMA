# RMA

One window for local and Cloud AI coding Apps (Claude Code, Codex, Grok, Pi, OpenCode, Antigravity, Muse Code, ACP, and plugin Apps). A Rust daemon wraps the CLIs and serves a Tauri 2 + React 19 console (desktop, Android, iOS, and static web bundle at `/app/`). Local chats stay on the device; Cloud mode joins the user's own devices end-to-end encrypted over the moreweb relay.

Workspace build rule (Windows RAM disk for Rust): see `../../../AGENTS.md`.

Work in the existing checkout on its current branch, even where a skill says to start a worktree. Create one only when asked, when another session's uncommitted work is in the way, or for a clean release build; commit, merge and `git worktree remove` it in the same task. Release only committed source that is on `main`.

## Terminology (Single Source of Truth)

- **App** (user-facing copy everywhere): a coding agent runtime (Claude Code, Codex, Grok, Pi, OpenCode, Antigravity, Muse Code, ACP, or plugin App). Never use `harness` in user-facing UI or CLI help; `src/app-naming.test.js` guards this. Code, daemon routes, and `docs/harness-plugins.md` retain `harness`.
- **Machine**: a computer running Apps and chats; a Cloud machine can execute synced chats for the account's other devices.
- **App account**: a provider sign-in on a machine (distinct from a moreweb Cloud account).
- **Plugin**: an installable package extending Apps with tools, skills, views, or drivers (sourced from a marketplace, git repo, or local folder).
- **Marketplace / Catalog**: a plugin source repo / its cached aggregate listing.
- **Power**: an explicit capability a plugin declares and the user reviews (`run_programs`, `agent_tools`, `network`, etc.).

## Repository Map

- `src/` - React 19 + Vite console (`src/App.jsx` `STATIC_VIEWS` owns static routes; `src/cloud.js` holds pure Cloud rules; `PickerMenu.jsx` is the single dropdown engine; modals share `dv-modal`).
- `src-tauri/` - Tauri 2 desktop + Android + iOS shell (frameless custom titlebar, updater, tray, Android native browser in `src-tauri/gen/android/.../browser/` + `mobile_browser.rs`; `mobile.rs` is the in-app daemon both phones share; iOS extras in `tauri.ios.conf.json`, `Info.ios.plist`, `apple/`, `icons/ios/`; `gen/apple/` is generated per Mac and gitignored).
- `daemon/` - Rust workspace (`openremote-daemon`, `openremote-core`, `openremote-cloud`, `openremote-bots`, `openremote-acp`, `openremote-browser`, `openremote-webpeer`, driver crates, `fake-cloud`, `fixture-agent`). Independently versioned (`0.4.x`) from the desktop app (`0.6.x`).
- `packages/sdk/` - JS/TS SDK for the daemon HTTP/SSE API.
- `npm/` - `@morewebs/rma` and `moreweb` npm launchers fetching verified portable Windows releases.
- `scripts/` - `sync-daemon.mjs` (only build script), `dev-app.mjs`, `check-tab-acl.mjs`, `smoke.mjs`, `ui-resilience-smoke.mjs`, `check-mcp-clients.mjs`; `scripts/apple/` (macOS only: `doctor.sh`, `mac-build.sh`, `mac-check.sh`, `ios-prepare.sh`, `ios-run.sh`, `ios-sim-check.sh`, `ios-testflight.sh`; CI: `.github/workflows/apple.yml`).
- `Archive/` - measured-and-killed experiments and archived historical plans (`Archive/docs/`). Never delete from it.

## Commands

Run from repo root (on Windows PowerShell with restricted script policy, use `npm.cmd`):

```sh
npm test                                    # console + npm + script + sdk tests (node --test)
node scripts/check-tab-acl.mjs              # Tauri capability scope guard (also --self-test)
npm run build                               # desktop console bundle
npm run build:web                           # static web console -> dist-web/ (for rma-web /app/)
npm run tauri:dev                           # dev shell under isolated dev bundle id (avoids single-instance mutex collision with installed app)
npm run daemon                              # build + stage sidecar (OR_RELEASE=1 for release)
node scripts/check-mcp-clients.mjs          # probe installed Claude Code + Codex MCP clients (no model turns)
scripts/apple/doctor.sh --fix               # on a Mac: prerequisites for the Mac and iPhone builds (docs/apple.md)
scripts/apple/ios-run.sh dev                # on a Mac: the iPhone app on a connected iPhone (dev bundle id)
cd daemon && cargo fmt --all --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
cd daemon && cargo test --locked -p openremote-daemon --lib what_a_chat_pays -- --nocapture
cd src-tauri && cargo fmt --all --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

Daemon CLI subcommands: `openremote-daemon` (sidecar), `agent` (systemd service; exits 78 if unenrolled), `enroll <code>`, `status`, `unenroll`. Override Cloud backend with `OPENREMOTE_CLOUD_API`, `OPENREMOTE_AUTH_ISSUER`, `OPENREMOTE_DEVICE_NAME` (`cargo run -p fake-cloud` prints local exports).

## Core Invariants & Gotchas

- **Intentional legacy IDs (do NOT rename)**: `space.moreweb.openremote` (bundle/Android ID), `openremote-daemon` (binary), `~/.openremote` (data dir), `OPENREMOTE_*` env vars, `/v1/openremote/*` Cloud routes, `openremote-desktop` OAuth client, and dual `OpenRemote-*`/`RMA-*` release asset names keep upgrades, OAuth, and user data intact.
- **Sidecar copy gotcha**: `src-tauri/binaries/openremote-daemon-<triple>` (and `rma-cli-<triple>`, which ships beside it) is gitignored and generated by `npm run daemon`. `EBUSY` or `PermissionDenied (Os 5)` in `tauri-build` means a running dev daemon still locks `src-tauri/target/debug/openremote-daemon.exe` — quit it or set `CARGO_TARGET_DIR`. `LNK1318` on PDB usually means disk full.
- **Design & copy contracts**: Windows first (frameless, Segoe MDL2 titlebar, dark theme, Inter + Geist Mono). Respect both `@media (prefers-reduced-motion)` and `html[data-reduce-motion]`. Keep native harness vocabulary (models, efforts, approval words). No em dashes anywhere in code or copy; use spaced hyphens. Public-repo comments only (no internal process artifacts).
- **No boxes in the UI**: see "UI: content sits on the page" below. It applies to every view, new or changed.
- **Harness IDs**: `claude`, `codex`, `grok`, `pi`, `opencode`, `agy`, `muse` are reserved (`src/harness-names.js`, `src/brand-marks.jsx` verbatim owner marks); plugin and ACP harnesses use distinct IDs.
- **Version bumps**: bump `package.json`, `npm/package.json`, `src-tauri/tauri.conf.json` (and strictly increment `bundle.android.versionCode`, with `bundle.iOS.bundleVersion` in `src-tauri/tauri.ios.conf.json` set to the same number; `src/apple-config.test.js` guards it), and `src-tauri/Cargo.toml` together. Push `main` before tagging `v*`. `release.yml` alone creates releases for `v*` tags: they are immutable once published, so a release made any other way blocks its version (`docs/release-channels.md`).
- **License**: MPL-2.0 (core app and daemon). `packages/sdk`, `npm/`, and `examples/` remain Apache-2.0 (or MIT where stated). RMA is not affiliated with harness vendors.

## UI: content sits on the page

This covers every piece of UI, new or changed, from the first spec to the last CSS line. Do not put content in cards, frames, panels, pills or badges. Spacing, alignment and type do the grouping.

**Only these may have a border, fill, shadow or rounded panel:**

- a field to type in, and a real button (one action with a verb on it)
- a layer above the page: menu, dialog, tooltip
- the selected, hovered or focused state of a row, while it lasts
- text that must be kept apart to be read or copied, such as a code block

Nothing else qualifies. These are not reasons: "it can be clicked", "it groups things", "it stands out", "it looks finished", "the screen next to it does it".

**What to do instead:**

- **A file, link, sound or result is one line:** its name, then a quiet detail, on the same left edge as the text around it. The whole line is the target, and only hover shows it.
- **Pictures, video and visual previews are tiles.** Several fill one tight grid, cropped to fill, with a few pixels between them, and open large on a click. No frame, letterbox, caption bar or metadata around each.
- **Labels are plain text**, not pills. An icon stands alone, not in a circle or square.
- **Space goes to content.** The room something takes is the room its content needs. An empty or unloaded state is never larger than a line or a tile.
- **"Card" in a request, spec or plan means the content, not a box.** Do not write boxes into a spec.

**Check before showing or delivering UI:** go through every `border`, `background`, `box-shadow` and `padding` you added and name which of the four allowed uses it is. If it is none, delete it. Then look at the screen at desktop and phone width: if the eye meets outlines before content, it is not done.

## Deep References (Consult When Touching That Domain)

- **Prompt & MCP token budgets** (changing MCP tools, plugin catalog, `tabs_note`, or bot briefs): `docs/prompt-budget.md`
- **Cloud trust model & `PEER_ROUTES`** (adding/modifying peer routes or sync notes — update doc in same commit): `docs/cloud-trust-model.md`
- **Guest pairing** (relay QR pairing, permissions, rollout): `docs/guest-pairing.md`
- **Harness driver gaps & capabilities**: `docs/harness-driver-gaps.md`
- **Plugin driver & runtime protocol**: `docs/harness-plugins.md`, `docs/plugins/{authoring,protocol,js-api,ssh}.md`
- **Slash commands inventory**: `docs/slash-commands.md` (`daemon/.../src/slash.rs`, `slash_tables.rs`, `command_watch.rs`)
- **Release channels, updater keys & deltas**: `docs/release-channels.md`, `docs/releasing-updates.md`
- **Mac and iPhone builds, signing, TestFlight**: `docs/apple.md`
- **Integration & live release verification**: `docs/integration-verification.md`
- **Mock preview & self-hosted relay**: `docs/mock-preview.md`, `docs/self-hosting-relay.md`
