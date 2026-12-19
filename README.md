<p align="center">
  <a href="https://rma.moreweb.space/">
    <picture>
      <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/header-light.svg">
      <img src="docs/assets/readme/header-dark.svg" width="100%" alt="RMA by moreweb">
    </picture>
  </a>
</p>

<h1 align="center">Claude Code and Codex, working together.</h1>

<h3 align="center">Claude delegates. Codex reports. You approve.</h3>

<p align="center">
  Ask Claude Code to start a Codex worker, and Anthropic's agent hands the task to OpenAI's.<br>
  Codex works in its own git branch, and its report comes back to Claude Code by itself.
</p>

<p align="center">
  <b>$0 for RMA, and RMA never bills for AI.</b> Claude Code and Codex run on the Claude or ChatGPT plan you already pay for, or your own API key.<br>
  Free and open source for Windows, macOS, Linux and Android.
</p>

<p align="center">
  <a href="https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.exe"><img src="docs/assets/readme/get-rma.svg" width="272" height="50" alt="Download RMA for Windows x64"></a>
  <br>
  <sub>16 MB · <a href="#download">macOS, Linux and Android</a> · No account needed on one computer · Not code-signed yet (<a href="#download">what to expect</a>)</sub>
</p>

<p align="center">
  <a href="https://github.com/morewebs/RMA/releases/latest"><img src="https://img.shields.io/github/v/release/morewebs/RMA?label=release&amp;style=flat-square&amp;labelColor=28323f&amp;color=3b5065" alt="Latest RMA release" height="20"></a>
  <a href="#download"><img src="https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux%20%C2%B7%20Android-28323f?style=flat-square" alt="Windows, macOS, Linux and Android" height="20"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Apache--2.0-28323f?style=flat-square" alt="Apache-2.0 license" height="20"></a>
  <a href="docs/cloud-trust-model.md"><img src="https://img.shields.io/badge/end--to--end%20encrypted-28323f?style=flat-square" alt="End-to-end encrypted: read the trust model" height="20"></a>
</p>

<!-- HERO: 13 s of the team clip, cut from Video-Studio/RMA/Team-Launch -->
<p align="center">
  <img src="docs/assets/readme/hero-team.webp" width="100%" alt="In RMA, a Claude Code chat starts a Codex worker in its own git branch. You approve the commit Codex asks to make, and the worker's report comes back to Claude Code by itself.">
  <br>
  <sub>A real RMA session, sped up where marked. Nothing in it is staged.</sub>
</p>
<!-- /HERO -->

| Step | What happens |
| :--- | :--- |
| **1. You ask Claude Code** | To start an RMA team worker on Codex, in [one prompt](#start-a-team-in-one-prompt). Nothing to configure in Claude Code or Codex: delegation is on by default. |
| **2. Codex does the work** | In its own git branch. Watch it in a pane beside the lead. Codex can send notes as it works, and Claude Code can send follow-ups or steer it mid-task. |
| **3. The report comes back** | By itself, even if Claude Code had gone idle. Claude Code can check the diff and reply. |
| **4. You approve** | When a worker needs permission, it asks you, not the lead. Interrupt, stop or clean up any worker. |

<p align="center">
  <a href="#download"><b>Download</b></a> ·
  <a href="#start-a-team-in-one-prompt">Start a team in one prompt</a> ·
  <a href="#codex-asks-you-not-claude-code">Who approves</a> ·
  <a href="#what-leaves-your-computer">What leaves your computer</a> ·
  <a href="#limits-plainly">Limits</a> ·
  <a href="#faq">FAQ</a>
</p>

## Download

| Platform | Download | First open |
| :--- | :--- | :--- |
| **Windows**<br><sub>x64</sub> | [![Download the Windows x64 EXE installer](docs/assets/readme/downloads/exe.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.exe) [![Download the Windows x64 MSI package](docs/assets/readme/downloads/msi.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-Setup-x64.msi)<br><sub>.exe is 16 MB</sub> | Not code-signed yet. SmartScreen asks first: choose **More info**, then **Run anyway**. |
| **macOS**<br><sub>Universal</sub> | [![Download the universal macOS DMG](docs/assets/readme/downloads/dmg.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.dmg) | Not code-signed yet. macOS blocks the first open until you approve RMA. |
| **Linux**<br><sub>x64</sub> | [![Download the Linux x64 AppImage](docs/assets/readme/downloads/appimage.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-x86_64.AppImage) [![Download the Linux x64 Debian package](docs/assets/readme/downloads/deb.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-amd64.deb) | AppImage: make it executable first (`chmod +x RMA-x86_64.AppImage`). |
| **Android**<br><sub>8 or later</sub> | [![Download the universal Android APK](docs/assets/readme/downloads/apk.svg)](https://github.com/morewebs/RMA/releases/latest/download/RMA-universal.apk) | Signed APK. |

Open RMA, pick a coding App you already use, open a project, and start a chat. No account needed on one computer. Missing an App? RMA installs it with the vendor's own installer. In-app updates are signature-checked.

<sub>No iPhone app yet: use the <a href="https://rma.moreweb.space/app/">web console</a> in Safari for now. <a href="https://github.com/morewebs/RMA/releases/latest">Release notes and all files</a></sub>

## Start a team in one prompt

1. Have Claude Code and Codex installed and signed in, with your plan or an API key.
2. In RMA, start a **New chat** with **Claude Code** and pick a project in a git repo.
3. Send this, with your own task:

```text
Start one RMA team worker on the Codex app, in its own git worktree, with this independent task: <your task>. Wait for its report, then review its diff.
```

A **Workers** bar appears on the chat. Click the Codex worker to watch it in a pane beside Claude Code. When Codex finishes, its report lands in the Claude Code chat by itself.

<sub>Name the RMA team worker, as above: that's the wording we test with. A bare "ask Codex to..." may make Claude Code run the codex command itself instead of starting a worker.</sub>

Rather switch than delegate? Move a chat from Claude Code to Codex, or back, between turns. Earlier messages come along as context.

## Codex asks you, not Claude Code

When a worker needs permission, it asks you, not the lead. The request shows up in the worker's own chat.

- Each App starts in its asking mode: Codex on-request, and Claude Code in its own default unless you pick one.
- Codex workers start in accept-edits mode, so their file edits don't ask first. Keep them in their own worktree, as the prompt above does.
- The Workers bar on the lead chat lets you interrupt, stop or clean up any worker.
- In Cloud mode, any device signed in to your account can start chats on your machines, even with approvals turned off, and answer their approvals. Sign in only devices you trust, and read [the uncomfortable part](docs/cloud-trust-model.md#the-uncomfortable-part) of the trust model.

### What leaves your computer

| What | Where it goes |
| :--- | :--- |
| **Your prompts and code** | From the Claude Code or Codex CLI to its own provider, signed in with your plan or API key. |
| **Chats in Local mode**<br><sub>default, no account</sub> | Their history stays on this computer. |
| **Synced chats in Cloud mode**<br><sub>free moreweb sign-in</sub> | Between your own devices, end-to-end encrypted (Noise: X25519, ChaChaPoly). |
| **The moreweb relay** | Forwards ciphertext and stores no chats. Like any relay, it sees connection metadata. |
| **Push notifications** | No plaintext prompt or code. |

Every route another of your devices can reach is listed, with what it can and cannot do, in the [route-by-route trust model](docs/cloud-trust-model.md) (236 rows). Report security problems as [SECURITY.md](SECURITY.md) describes.

## Away from your desk

In Cloud mode, pick up a synced chat, steer it, and answer Allow or Deny approvals from Android or any browser. Your agents keep running on your own machines. No VPN, and end-to-end encrypted.

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/assets/readme/handoff-compact.webp">
    <img src="docs/assets/readme/handoff-wide.webp" width="100%" alt="A Codex chat waiting for approval on desktop, with the same Allow and Deny controls on Android in Cloud mode.">
  </picture>
  <br>
  <sub>Illustration, sample data. One Codex chat with the same pending approval on desktop and Android, not a team.</sub>
</p>

- **No account?** [Pair a phone browser](docs/guest-pairing.md) with a QR code to chat with your computer's agents. Text only, no approvals.
- **An x86_64 Linux server?** Add it with one command from **Cloud > Machines > Add a machine**. It runs as your user, never as root, and only connects out.
- **Your own relay?** [Run it with Docker](docs/self-hosting-relay.md). A fully self-hosted Cloud is coming.

## How it works

RMA runs the real Claude Code and Codex CLIs on your computer, signed in with your own plan or API key. A Rust daemon on each computer drives them. The console that drives the daemon is built with Tauri 2 and React for desktop and Android, and the same console runs in the browser.

Claude Code, Codex and OpenCode chats get RMA's team tools over MCP, with delegation on by default. Any of the three can lead a team, and the lead can hand work to the other coding Apps you have installed.

<sub>RMA used to be called OpenRemote. Some crates, docs and the plugins repo still use that name, and agents see RMA's tools as `openremote`.</sub>

## Works with

**8 built-in Apps:** Claude Code, Codex, Grok Build, Pi Agent, OpenCode, Antigravity, Kilo Code and Freehand. Add any ACP agent or a [plugin App](docs/harness-plugins.md). Missing one? RMA installs it with the vendor's own installer.

Teams are tested with Claude Code, Codex and OpenCode as leads and workers.

<sub>RMA is an independent open-source project by moreweb. It is not affiliated with or endorsed by Anthropic, OpenAI, xAI, Google or the maker of any other App it runs.</sub>

## More in the box

A Task Board, automations on a schedule or webhook, bots with editable instructions and memory, a built-in browser agents can drive, and plugins. [Browse plugins](https://github.com/morewebs/OpenRemote-plugins) · [Build with the SDK](https://github.com/morewebs/rma-sdk)

- **Work side by side.** Run as many chats as your machines can handle. Follow up to four in one window, or use Race to send the same prompt to multiple Apps.
- **Review and undo.** See the changes a chat made and restore a turn's snapshot or fork the chat.
- **Switch mid-chat.** Change the model, effort, approval mode, or even the App itself. Each App's slash commands pass through.
- **Install on a headless machine.** Use **Cloud > Machines > Add a machine** on a Linux host. The Windows [npm launcher](npm/README.md) is not published to npm yet.

[See all features](https://rma.moreweb.space/features).

<details>
<summary>Four Apps side by side</summary>

![RMA split into four panes with Claude Code, Codex, Grok Build and OpenCode](docs/assets/readme/showcase-multipane.png)

<sub>Sample data. Four separate chats, not a team.</sub>

</details>

<details>
<summary>Task Board</summary>

![The RMA Task Board sorting chats into Pending, In progress, Review and Settled](docs/assets/readme/showcase-board.png)

<sub>Sample data.</sub>

</details>

<details>
<summary>Bots with instructions and memory</summary>

![An RMA bot with its SOUL.md instructions and MEMORY.md memory](docs/assets/readme/showcase-bots.png)

<sub>Sample data.</sub>

</details>

## Numbers, with sources

| Number | What it is | Source |
| :--- | :--- | :--- |
| **8** | Built-in Apps, plus any ACP agent or plugin App | [The App list in the console source](src/harness-names.js) |
| **4** | Panes side by side on desktop | [src/split.js](src/split.js) (`MAX_PANES`) |
| **623 tokens** | What RMA's tools add to each request of a Claude Code chat that doesn't use the browser, team leads included. 2,223 once the chat browses. Down from 3,725 before the redesign. An estimate (characters / 4). | [docs/prompt-budget.md](docs/prompt-budget.md#measured-cost-per-model-request), printed by the test `what_a_chat_pays_per_request` |
| **236** | Rows in the trust model: what another of your devices can ask this computer to do, route by route | [docs/cloud-trust-model.md](docs/cloud-trust-model.md#the-rows) |
| **16 MB** | The Windows installer (.exe) | [Latest release](https://github.com/morewebs/RMA/releases/latest) |
| **$0** | RMA, including Cloud for every machine you own. RMA never charges for AI usage. | [Pricing](https://rma.moreweb.space/pricing/) |

## Limits, plainly

- Desktop installers aren't code-signed yet, so Windows and macOS ask before the first open.
- A team runs on one computer: workers start on the same machine as their lead.
- Teams are tested on the desktop app. Following a team from the phone or browser isn't verified yet.
- Tested leads and workers: Claude Code, Codex and OpenCode. Codex leading Claude Code hasn't been run end to end yet.
- No iPhone app. On iPhone, use the [web console](https://rma.moreweb.space/app/) in Safari for now.
- Only the relay can be self-hosted. A fully self-hosted Cloud is coming.

## FAQ

**Can Claude Code and Codex work together?**<br>
Yes, in RMA, as lead and worker on one computer. Ask a Claude Code chat to start an RMA team worker on the Codex app ([exact wording](#start-a-team-in-one-prompt)). Codex works in its own git branch and reports back to Claude Code by itself, and Claude Code can send it follow-ups.

**Can Claude Code and Codex talk to each other?**<br>
As lead and worker, yes. Claude Code briefs Codex and can send follow-ups or steer it mid-task. Codex sends notes as it works and its report when it's done. Messages between two workers are off by default.

**Can I switch a chat between Claude Code and Codex?**<br>
Yes, between turns. Your next message starts the other App with the earlier messages as context.

**Is RMA made by Anthropic or OpenAI?**<br>
No. RMA is an independent open-source project by [moreweb](https://moreweb.space). It is not affiliated with or endorsed by Anthropic, OpenAI or the maker of any App it runs.

**Do I need an API key?**<br>
No. RMA runs the Claude Code and Codex you already have, signed in with your Claude or ChatGPT plan. An API key works too. RMA never charges for AI usage.

**Is RMA free?**<br>
Yes. Free and open source under Apache-2.0. Free includes Cloud for every machine you own and team accounts for up to 3 people. See [pricing](https://rma.moreweb.space/pricing/).

**Can I approve Claude Code or Codex commands from my phone?**<br>
For chats in Cloud mode, yes: on Android 8 or later, or in any browser, after a free moreweb sign-in. Without an account, [QR pairing](docs/guest-pairing.md) can read and send messages but can't approve. Following a whole team from the phone isn't verified yet.

**Is RMA safe? Why does Windows warn me?**<br>
The desktop installers aren't code-signed yet, so SmartScreen asks you to choose **More info**, then **Run anyway**. In-app updates are signature-checked, the Android APK is signed, and all the source is here. Read the [trust model](docs/cloud-trust-model.md) and the [security policy](SECURITY.md).

**Which coding agents does RMA support?**<br>
8 built-in Apps, plus any ACP agent or plugin App. See [Works with](#works-with).

<!-- FAQ: add "How is RMA different from Orca?" here once a dated, sourced comparison page exists, and link it from this one entry only. -->

## Contributing

Build and test from source with [docs/development.md](docs/development.md). Bugs and ideas go in [Issues](https://github.com/morewebs/RMA/issues). Report security problems privately, as [SECURITY.md](SECURITY.md) describes.

## License

[Apache-2.0](LICENSE) since v0.6.17 (14 December 2026). Releases up to v0.6.16 were AGPL-3.0-only. See the [RMA license notice](THIRD-PARTY_NOTICES.md#rma-license-notice) for project-specific notices.

<p align="center">
  <a href="https://rma.moreweb.space/">Website</a> ·
  <a href="https://rma.moreweb.space/app/">Web console</a> ·
  <a href="https://rma.moreweb.space/pricing/">Pricing</a> ·
  <a href="docs/cloud-trust-model.md">Trust model</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center">
  <sub>Built by <a href="https://moreweb.space">moreweb</a> · <a href="LICENSE">Apache-2.0</a> · <a href="THIRD-PARTY_NOTICES.md">Third-party notices</a></sub><br>
  <sub>Claude Code, Codex and the other App names belong to their owners.</sub>
</p>
