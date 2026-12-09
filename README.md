<div align="center">

<a href="https://rma.moreweb.space">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/header-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/header-light.svg">
    <img alt="RMA by moreweb - Open-source command center and remote control for your AI coding agents" src="docs/assets/readme/header-dark.svg" width="100%">
  </picture>
</a>

<p>
  <a href="https://rma.moreweb.space"><strong>Website</strong></a> &nbsp;·&nbsp;
  <a href="https://rma.moreweb.space/app/"><strong>Web Console</strong></a> &nbsp;·&nbsp;
  <a href="https://github.com/morewebs/RMA/releases/latest"><strong>Latest Release</strong></a> &nbsp;·&nbsp;
  <a href="https://github.com/morewebs/rma-sdk"><strong>Plugin SDK</strong></a> &nbsp;·&nbsp;
  <a href="docs/cloud-trust-model.md"><strong>Trust Model</strong></a> &nbsp;·&nbsp;
  <a href="SECURITY.md"><strong>Security</strong></a>
</p>

<br>

<a href="https://rma.moreweb.space">
  <img alt="RMA desktop console running Claude Code alongside a synced Android phone approving a Codex command over end-to-end encrypted sync" src="docs/assets/readme/hero.png" width="100%">
</a>

<p>
  <strong>Your AI coding agents, on every machine you own.</strong><br>
  Run Claude Code, Codex, Grok Build, Pi, OpenCode, and Antigravity side by side.<br>
  Approve commands, inspect diffs, and steer turns from your desk, any browser, or your Android phone.
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/apps-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/apps-light.svg">
  <img alt="Supported coding Apps: Claude Code, Codex, Grok Build, Pi Agent, OpenCode, Antigravity, plus ACP and Plugin Apps" src="docs/assets/readme/apps-dark.svg" width="100%">
</picture>

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## One window for every coding App

RMA wraps the coding agent CLIs already installed on your hardware behind a single Rust daemon (`openremote-daemon`) and a fast Tauri 2 + React 19 console. Local chats never leave your computer and need no account.

<p align="center">
  <img alt="RMA four-pane desktop workspace running Claude Code, Codex, Grok Build, and OpenCode simultaneously with live approvals, steering, and work timers" src="docs/assets/readme/showcase-multipane.png" width="100%">
</p>

| Capability | What it does |
| --- | --- |
| **Up to four split panes** | Run Claude Code, Codex, Grok Build, Pi, OpenCode, Antigravity, ACP, or plugin Apps side by side in saved layouts (`Ctrl+\` / `Ctrl+Shift+\`). |
| **Approvals before execution** | Shell commands and edits stop on an explicit `Allow` / `Deny` card with inline diffs, scoped per chat, on desktop or phone. |
| **Queue and steer mid-turn** | Type follow-ups while an agent works; press `Ctrl+Enter` to steer the current turn immediately without killing context. |
| **Quiet conversation rail** | Tool bursts fold into one readable line (`Read backoff.rs, ran a command, edited backoff.rs`) with a live dot-ring timer while work runs. |
| **Agent teams** | A lead agent can spawn worker chats, delegate tasks across Apps, and report back while you track the whole team in the sidebar. |
| **Built-in agent browser** | Visible browser tabs agents can inspect, screenshot, and drive, with one-click **Take over**, private tabs, and bookmark import. |
| **Keyboard first and private** | `Ctrl+K` command palette, rebindable shortcuts, picture attachments, and one-switch **Privacy mode** that blurs titles, paths, and transcripts. |

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## Architecture and end-to-end encrypted remote control

Local use stays strictly on `127.0.0.1` with a local bearer token. When you sign in to **Cloud mode** (or run your own relay), your laptops, home servers, and Linux VPS boxes join one workspace without VPNs, Tailscale, or open inbound ports.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/arch-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/arch-light.svg">
    <img alt="RMA architecture: desktop, Android, web, and CLI controllers connect over an end-to-end encrypted relay or local loopback to openremote-daemon on your machines, talking directly to provider APIs" src="docs/assets/readme/arch-dark.svg" width="100%">
  </picture>
</p>

- **Zero stored chats on the relay**: Cloud mode forwards end-to-end encrypted ciphertext (Noise / AES-GCM) and decrypts only on your enrolled devices. Read the route-by-route [Cloud trust model](docs/cloud-trust-model.md) or deploy your own via [self-hosting the relay](docs/self-hosting-relay.md).
- **Direct provider connections**: Each coding App talks straight to its own API provider using credentials on your machine. Nothing is proxied through moreweb.
- **Guest QR pairing (no account)**: Scan a one-time QR code from the desktop console to drive that computer's local chats from your phone browser over the encrypted outbound relay.
- **One-command Linux servers**: Open **Cloud > Machines > Add a machine** to generate a single-use token and install `openremote-daemon` as a non-root background `systemd` service:

```sh
curl -fsSL https://rma.moreweb.space/install.sh | sh -s -- <code>
```

<p align="center">
  <img alt="RMA Cloud Machines view showing Studio Workstation, helsinki-vps, home-rack, and Pixel 9 Pro online and hosting synced chats" src="docs/assets/readme/showcase-machines.png" width="100%">
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## Persistent Bots, Task Board, and Plugins

RMA extends beyond interactive sessions into continuous background workflows that still keep a human in the loop.

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/readme/showcase-bots.png">
        <img alt="RMA Bots workspace showing PR Reviewer with custom visor avatar, Safety Guard, GitHub connector, SOUL.md, and MEMORY.md" src="docs/assets/readme/showcase-bots.png" width="100%">
      </a>
      <br><br>
      <strong>Persistent Bots with Safety Guard</strong><br>
      Define long-lived assistants backed by <code>SOUL.md</code> and snapshot-undoable <code>MEMORY.md</code>, connected to GitHub, Slack, Discord, Telegram, Linear, Google, or HMAC webhooks. High-risk actions (<code>sudo</code>, <code>rm -rf</code>, force push, secret files, SQL drops) always pause for explicit approval.
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/readme/showcase-board.png">
        <img alt="RMA Kanban Task Board showing Pending, In progress, Review, and Settled lanes synced directly from active agent sessions" src="docs/assets/readme/showcase-board.png" width="100%">
      </a>
      <br><br>
      <strong>Live Task Board and Automations</strong><br>
      Track work across <code>Pending</code>, <code>In progress</code>, <code>Review</code>, and <code>Settled</code> lanes synced automatically from live agent states. Trigger chats on cron schedules or inbound webhooks on whichever machine you choose.
    </td>
  </tr>
</table>

### Plugins, ACP, CLI, and SDK

- **Scoped Plugins**: Install JavaScript (sandboxed), WebAssembly (sandboxed), native process, or Claude content plugins from a marketplace, git repo, or local folder. Every capability (**Power**: `run_programs`, `agent_tools`, `read_chats`, `network`, `microphone`) is reviewed and approved per device.
- **ACP and custom Apps**: Wire any [Agent Client Protocol](docs/harness-plugins.md) CLI with zero custom code, or ship a dedicated App driver plugin.
- **Standalone CLI and local MCP**: Releases include native `rma-cli` and stdio `rma-mcp` binaries alongside the HTTP/SSE daemon API.
- **Build extensions**: See **[morewebs/rma-sdk](https://github.com/morewebs/rma-sdk)** (CLI scaffolder, JSON Schemas, Rust/TS helpers, 10 runnable examples, and installable agent skills via `npx skills add morewebs/rma-sdk`) and **[morewebs/OpenRemote-plugins](https://github.com/morewebs/OpenRemote-plugins)** for official plugins.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## Install

### Quick start via npm

Requires Node 18.17 or newer:

```sh
npm install -g @morewebs/rma
rma
```

This installs the terminal door (`npm/`), shipping `rma` (desktop launcher), `rma-cli` (native CLI), and `rma-mcp` (local stdio MCP server). On Windows x64, the first `rma` downloads the portable desktop build (~28 MB into `%LOCALAPPDATA%\moreweb\openremote\<release>\`), verifies its SHA-256 checksums against `SHA256SUMS-portable-windows-x64`, and launches it. Subsequent runs work offline, `rma --update` upgrades in place, and data/settings are shared with the standard Windows installer. On macOS and Linux, use the platform installers below (or `rma-cli` / `rma-mcp` from the terminal).

### Direct downloads

Every stable release publishes version-free asset names under `https://github.com/morewebs/RMA/releases/latest/download/<name>`, so links stay stable across upgrades (legacy `OpenRemote-*` aliases remain published alongside `RMA-*`).

| Platform | Direct download | Status |
| --- | --- | --- |
| **Windows 10+** | [RMA-Setup-x64.exe](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.exe) (NSIS) · [RMA-Setup-x64.msi](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.msi) | Primary desktop platform |
| **Linux x64** | [RMA-x86_64.AppImage](https://github.com/morewebs/RMA/releases/latest/download/RMA-x86_64.AppImage) · [RMA-amd64.deb](https://github.com/morewebs/RMA/releases/latest/download/RMA-amd64.deb) · [daemon](https://github.com/morewebs/RMA/releases/latest/download/openremote-daemon-linux-x86_64) | Supported (glibc 2.28+ daemon) |
| **macOS (Universal)** | [RMA-universal.dmg](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.dmg) | Early (ad-hoc signed, not notarized) |
| **Android 8.0+** | [RMA-universal.apk](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.apk) · [arm64](https://github.com/morewebs/RMA/releases/latest/download/RMA-arm64.apk) · [armv7](https://github.com/morewebs/RMA/releases/latest/download/RMA-armv7.apk) | Signed release APK |
| **Browser** | [rma.moreweb.space/app/](https://rma.moreweb.space/app/) | Zero-install Cloud & QR console |
| **CLI & Checksums** | [All release assets](https://github.com/morewebs/RMA/releases/latest) · [SHA256SUMS](https://github.com/morewebs/RMA/releases/latest/download/SHA256SUMS) | Includes `rma-cli-*` & `rma-mcp-*` |

> **Code-signing note**: Desktop installers are currently unsigned. Windows SmartScreen prompts once (**More info > Run anyway**) and macOS requires **Open Anyway**. In-app desktop updates verify release signatures (`latest.json`, with delta patches on Windows), the Android APK is signed, and every release ships `SHA256SUMS`. See [release channels](docs/release-channels.md) for nightly builds and verification details.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## Develop from source

### Repository layout

| Path | Role |
| --- | --- |
| `src/` | React 19 + Vite console UI (shared across desktop, Android, and static `/app/` web bundle) |
| `src-tauri/` | Tauri 2 frameless desktop and Android shell (custom titlebar, updater, tray, native browser webview) |
| `daemon/` | Rust workspace (`openremote-daemon`, `openremote-cloud`, `openremote-bots`, `openremote-acp`, `openremote-browser`, `openremote-cli`, App drivers, `fake-cloud`, `fixture-agent`) |
| `packages/sdk/` | Zero-dependency JS/TS client for the daemon HTTP/SSE API |
| `npm/` | `@morewebs/rma` npm launcher fetching checksum-verified portable Windows releases |
| `scripts/` | Build staging (`sync-daemon.mjs`), live mock preview (`mock-preview.mjs`), ACL guard (`check-tab-acl.mjs`), and smoke suites |
| `docs/` | Architecture, [cloud trust model](docs/cloud-trust-model.md), [plugin authoring](docs/plugins/authoring.md), [self-hosting relay](docs/self-hosting-relay.md), and [mock preview](docs/mock-preview.md) |

### Run locally

```sh
npm install
npm run dev:mock       # live UI + hot reload + sample backend on port 5176 (no daemon or keys needed)
npm run dev            # console only (port 5175)
npm run tauri:dev      # build the Rust daemon and open an isolated dev desktop window
```

Restart `npm run tauri:dev` after Rust daemon changes; frontend edits hot reload automatically. The dev build uses an isolated bundle identity so it never interferes with an installed copy of RMA.

<details>
<summary><strong>Daemon, fake Cloud, and full test &amp; CI verification commands</strong></summary>

<br>

**Stage or run the Rust daemon directly** (prints `READY 127.0.0.1:<port>` on stdout; data lives in `~/.openremote`, override with `OPENREMOTE_DATA_DIR`, bearer token in `~/.openremote/token`):

```sh
npm run daemon         # debug sidecar; OR_RELEASE=1 for release
cd daemon && cargo run
```

**Test Cloud mode locally without a moreweb account** (prints the `OPENREMOTE_*` environment exports):

```sh
cd daemon && cargo run -p fake-cloud
```

**Test and CI verification suites**:

```sh
npm test                                    # console, npm, script, and SDK suites
node scripts/check-tab-acl.mjs              # Tauri webview capability boundary guard
cd daemon && cargo fmt --all --check
cd daemon && cargo clippy --all-targets --locked -- -D warnings
cd daemon && cargo test --locked            # unit + e2e against fixture-agent
```

See [integration verification](docs/integration-verification.md) for installed-CLI smoke checks and pre-release live verification.

</details>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/divider-light.svg">
  <img alt="" src="docs/assets/readme/divider-dark.svg" width="100%">
</picture>

## Security, limits, and license

- **Execution model**: Coding Apps run locally with your operating system user's permissions; RMA adds approval gates, per-device plugin power reviews, and Bot Safety Guards, but it is not an OS sandbox.
- **Security disclosures**: See [SECURITY.md](SECURITY.md) or open a [private security advisory](https://github.com/morewebs/RMA/security/advisories/new).
- **Trademarks**: Coding App names and brand marks belong to their respective owners; RMA is not affiliated with them.
- **License**: RMA is free and open-source software licensed under **AGPL-3.0-only** (see [LICENSE](LICENSE) and [THIRD-PARTY_NOTICES.md](THIRD-PARTY_NOTICES.md)).

<br>

<div align="center">
  <sub>Built by <a href="https://moreweb.space">moreweb</a> · <a href="https://rma.moreweb.space">rma.moreweb.space</a> · <a href="https://github.com/morewebs/RMA/releases">Releases</a> · <a href="https://github.com/morewebs/rma-sdk">SDK</a></sub>
</div>
