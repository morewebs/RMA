<p align="center">
  <img src="brand/openremote-mark.svg" width="48" height="48" alt="RMA">
</p>

<h1 align="center">Your coding agents, from anywhere.</h1>

<p align="center">
  RMA is an open-source workspace for Claude Code, Codex, and the agents you already use.<br>
  Start a chat on your computer. Pick it up on your phone.
</p>

<p align="center">
  <a href="https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.exe"><img src="docs/assets/readme/get-rma.svg" width="272" height="50" alt="Download RMA for Windows x64"></a>
</p>

<p align="center"><a href="#get-rma">macOS, Linux &amp; Android downloads</a></p>

<p align="center">
  <a href="https://github.com/morewebs/RMA/releases/latest"><img src="https://img.shields.io/github/v/release/morewebs/RMA?label=release&amp;style=flat-square&amp;labelColor=28323f&amp;color=3b5065" alt="Latest RMA release" height="20"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Apache--2.0-28323f?style=flat-square" alt="Apache-2.0 license" height="20"></a>
  <a href="docs/cloud-trust-model.md"><img src="https://img.shields.io/badge/local--first-28323f?style=flat-square" alt="Local-first: read the trust model" height="20"></a>
</p>

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/assets/readme/handoff-compact.webp">
    <img src="docs/assets/readme/handoff-wide.webp" width="100%" alt="A Codex chat waiting for approval on desktop, with the same Allow and Deny controls on Android in Cloud mode.">
  </picture>
  <br>
  <sub>Same Codex chat, same pending approval. Cloud mode shown.</sub>
</p>

## Get RMA

| Platform | Download |
| :--- | :--- |
| **Windows**<br><sub>x64</sub> | [![Download the Windows x64 EXE installer](docs/assets/readme/downloads/exe.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.exe) [![Download the Windows x64 MSI package](docs/assets/readme/downloads/msi.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.msi) |
| **macOS**<br><sub>Universal</sub> | [![Download the universal macOS DMG](docs/assets/readme/downloads/dmg.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.dmg) |
| **Linux**<br><sub>x64</sub> | [![Download the Linux x64 AppImage](docs/assets/readme/downloads/appimage.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-x86_64.AppImage) [![Download the Linux x64 Debian package](docs/assets/readme/downloads/deb.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-amd64.deb) |
| **Android**<br><sub>8 or later</sub> | [![Download the universal Android APK](docs/assets/readme/downloads/apk.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.apk) |

Start in **Local** on your computer. Pick a coding App you've already installed, open a project, and start a chat. No moreweb account required.

<sub>Desktop installers are unsigned. <a href="https://github.com/morewebs/RMA/releases/latest">Release notes and all files</a> · <a href="https://github.com/morewebs/RMA/releases/latest/download/SHA256SUMS">Checksums</a></sub>

## Your agents, without the tab juggling

- **Work side by side.** Run as many chats as you like, and split the workspace into up to four panes to follow Claude Code, Codex, Grok Build, Pi, OpenCode, Antigravity, Kilo Code, or [other Apps](docs/harness-plugins.md) at once. Queue a follow-up or steer a turn while it runs.
- **Step away without stopping the work.** With Cloud mode, resume a synced chat or answer an approval in a browser or on Android. Your agents still run on your own machines, and traffic is end-to-end encrypted.
- **Keep it local if you prefer.** Local chat history stays on your computer. [Pair a phone browser](docs/guest-pairing.md) without an account to read and send messages, not approve commands.

<details>
<summary>See four Apps in one workspace</summary>

![RMA split into four panes with Claude Code, Codex, Grok Build, and OpenCode](docs/assets/readme/showcase-multipane.png)

</details>

<details>
<summary>Explore more ways to use RMA</summary>

- **Kilo Code:** Open **Apps → Kilo Code → Install** on the machine that will run it. To set up a provider, launch Kilo in a terminal and run `/connect`. If Kilo isn't on your PATH yet, run `~/.kilo/bin/kilo` on macOS/Linux or `& "$HOME\.kilo\bin\kilo.exe"` in PowerShell. Then choose Kilo Code when starting a chat in RMA.
- **Task Board and automations:** See what's running and what needs you, or schedule a chat to run on a machine you choose.
- **Bots and Plugins:** Give bots persistent instructions and memory, or add tools, skills, views, and App drivers. [Browse plugins](https://github.com/morewebs/OpenRemote-plugins) · [Build with the SDK](https://github.com/morewebs/rma-sdk).
- **Headless installs:** Set up a Linux host via **Cloud → Machines → Add a machine**. The [npm launcher](npm/README.md) for Windows x64 is not on npm yet. For other APKs or packages, see [all release files](https://github.com/morewebs/RMA/releases/latest).

</details>

## What RMA does

- **Runs the official tools.** Claude Code, Codex, Grok Build, Pi Agent, OpenCode and Antigravity each run through their own command-line tool and your own account. Kilo Code and any other Agent Client Protocol agent work too.
- **No limit on chats.** Run as many chats and team workers as your machines can handle. Up to four share one window, and Race sends one prompt to two, three or four Apps.
- **Approval modes per chat.** Manual, Accept edits, Plan, Auto or Bypass permissions, changeable mid-chat. Approval cards show the command or diff before it runs.
- **Agent teams.** A chat's agent can start workers on any installed App, from any vendor, each optionally in its own git worktree on its own branch, and hear back when they finish.
- **Review and undo.** The Changes view diffs every file a chat touched. Every turn is snapshotted, so you can put its files back or fork the chat.
- **Every machine, no network setup.** Your laptop, a home server and a VPS join one account through an end-to-end encrypted relay that forwards ciphertext only. No VPN, Tailscale, SSH tunnel or port forwarding.
- **Switch mid-chat.** Change the model, effort, fast mode or the App itself inside a chat. Each App's slash commands pass through, including `/goal` in Claude Code, Codex and Antigravity.
- **Clients.** Windows, macOS and Linux desktop apps, an Android app and a web console. No iPhone app yet.

Every feature, one line each: [rma.moreweb.space/features](https://rma.moreweb.space/features).

## License

Apache-2.0 since v0.6.17 (14 December 2026). Releases up to v0.6.16 were AGPL-3.0-only.

<p align="center">
  <a href="https://rma.moreweb.space/">Website</a> ·
  <a href="https://rma.moreweb.space/app/">Web console</a> ·
  <a href="docs/development.md">Develop RMA</a> ·
  <a href="docs/cloud-trust-model.md">Trust model</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center">
  <sub>Built by <a href="https://moreweb.space">moreweb</a> · <a href="LICENSE">Apache-2.0</a> · <a href="THIRD-PARTY_NOTICES.md">Third-party notices</a></sub>
</p>
