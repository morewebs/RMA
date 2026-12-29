---
name: rma-setup
description: Use when someone wants to install or set up RMA (rma.sh, formerly OpenRemote), check on or steer Claude Code, Codex or other coding agents from a phone or another computer, add a Linux server to RMA, connect rma-mcp, or find out why an RMA setup is not working.
---

# Set up RMA

RMA runs coding agents (Claude Code, Codex, OpenCode and others) on this computer and lets the user reach them from other devices. A small background program, the daemon, does the work. `rma-cli` controls it, so nearly everything here happens in the terminal.

Setup is done when an agent has **replied in a real chat** and that chat has been **seen from where the user wanted it**: on their phone, on their other computer, or in the agent that drives it through rma-mcp. Report anything short of that as unfinished, and say which part.

## 1. Pick the route

| The user wants | Route |
| --- | --- |
| Read, start and steer chats from a phone, no account | Steps 2 to 4, then **Pair a phone** |
| Answer permission requests from a phone or another computer | Steps 2 to 4, then **Sign in** |
| Reach a Linux server from RMA elsewhere | **Add a server** only |
| Let an agent outside RMA drive RMA chats | Steps 2 to 4, then **Connect rma-mcp** |

A paired phone cannot answer permission requests. If the user expects to approve things while away, tell them now: that needs the free account.

## 2. Install

Runs on Windows x64, Mac, and x86_64 Linux. Needs Node 18.17 or newer. The package brings both `rma-cli` and `rma-mcp`.

```sh
rma-cli daemon status          # answers? already installed, go to step 3
npm install -g @morewebs/rma
rma-cli --version              # the first run downloads the program and checks its SHA-256
```

No Node, or the user wants the desktop app: send them to https://rma.sh/#download. If the desktop app is already installed, the npm package is still fine to add: it controls that app's daemon, and `daemon status` then says `desktop`. The desktop app brings its own daemon and shows the pairing QR code under **Mobile**. Its installers are not code-signed, so Windows and macOS ask before the first open. That approval is the user's to give.

## 3. Start it

```sh
rma-cli daemon start
rma-cli status
```

`daemon start` leaves a running daemon alone, the desktop app's included. One started this way does not come back after a restart, and closing the terminal can end it on Mac and Linux. When the user will rely on it while away, have them install the desktop app and keep it open. It takes over from this daemon and keeps the same chats and pairings.

## 4. Prove an agent answers

```sh
rma-cli app list
rma-cli chat new --app claude --workspace "<absolute project path>" --title "Setup check" --prompt "Reply with the single word: ready" --wait 90
```

Use the name `app list` shows for `--app`, and test the app the user means to use. `signed_in` there can be out of date, so only the reply counts. If the turn fails with a sign-in error, the user signs in with that app's own command (`claude`, `codex login`), then run the chat again. If it stops on a permission request instead, `rma-cli approval list` shows it; that one is for the user to answer.

This uses a little of the user's plan. RMA shows chats started in RMA. A session already running in a plain terminal is not one of them.

## Pair a phone

```sh
rma-cli pair --remote          # prints a link: works once, for 5 minutes
rma-cli pair --list            # the phone appears here once connected
```

Without `--remote` the phone can only read. The connection is encrypted and passes through moreweb's relay, account or not. Have the phone in hand before running it. The user opens the link on the phone and taps **Connect phone**. If `qrencode` is installed, pipe the link to `qrencode -t ansiutf8` for a code to scan.

`pair --list` proves the phone connected. Ask the user whether they see the test chat on it; only they can prove that.

The link is a key: whoever opens it can read every chat on this computer, private ones included, and start, stop and instruct its agents. Give it to the user in this conversation and nowhere else. For teammates, the answer is Teams in RMA, with their own accounts. Starting a team needs an account with Team, turned on by request at https://rma.sh/pricing#plans; the people invited need only a free account. Cancel an unused link with `rma-cli pair --cancel`, and undo a pairing with `rma-cli pair --revoke <id>`.

## Sign in

```sh
rma-cli cloud signin --open              # the user signs in in their browser
rma-cli cloud status                     # signed in, and this device's id
rma-cli device set-kind <id> machine     # lets their other devices use this computer
rma-cli chat sync <chat id>              # chats are private to this computer until synced
```

Chats started from another signed-in device are synced already; only chats started here need `chat sync`. The chat id is the first line `chat new` printed.

Then the user signs in with the same account at https://rma.sh/app/ or in the [Android app](https://play.google.com/store/apps/details?id=space.moreweb.openremote), and opens the synced chat. If they came for approvals, prove one: have them ask in that chat for something that needs permission, and answer it from the other device.

Before `set-kind`, tell them: every device on the account can then start chats here and answer their permission requests, so only sign in devices they trust.

## Add a server

For x86_64 Linux with systemd. The server needs neither Node nor `rma-cli`. Work as the user the agents should run as, not root. The trust warning under **Sign in** applies here too: every device on the account can drive this server.

1. The user mints a command on a computer already signed in: **Machines > Add a machine**, or `rma-cli cloud enroll`. It works once, for an hour.
2. Run that command on the server. It installs a service that only connects out, so no ports need opening.
3. Check it:

```sh
systemctl --user is-active openremote
loginctl show-user "$USER" -p Linger     # must be yes, or it stops at logout
```

If linger is `no`: `sudo loginctl enable-linger $USER`.

4. The coding agent must be installed and signed in on the server. The service looks in `~/.local/bin`, `~/.npm-global/bin`, `~/.bun/bin`, `/usr/local/bin` and `/usr/bin`.
5. The user starts a chat on the server from their computer. Its reply is the proof.

## Connect rma-mcp

```sh
claude mcp add --scope user rma -- rma-mcp --scopes machines:read,chats:read,chats:create,chats:prompt,chats:control
```

On Windows, put `cmd /c` before `rma-mcp`. These scopes leave out `approvals:answer`, so permission requests stay with the user. Add `approvals:answer` only if they ask for it. The user answers in the RMA app, or with `rma-cli approval list` and `rma-cli approval answer`.

The agent can do nothing until the user allows it. Its first call is refused, and RMA then asks the user what the agent may do, one switch for each permission. **The user answers, not you**: in RMA on that computer, on another device signed in to their account, or with `rma-cli mcp-app allow <name>` in their own terminal. One switch lets the agent choose how much chats may do without asking. They can change it later in Settings > Connected apps.

Tell the user what this covers: it is their say over the apps they connect. A program that runs as them can still go around it. In RMA 0.6.25 and older nothing is asked, and an agent that can start or change chats can also pick their permission mode.

`claude mcp list` must show `rma` connected. A session that was already open does not see it, so the proof is a new one: "Use RMA to start a Codex chat that replies ready."

Inside a chat that RMA started, team tools are already there. Skip this and ask for "an RMA team worker on Codex".

## Tell the user

End with what was proved, what was not, and these, when they apply:

- The computer has to stay on, awake and online.
- A paired phone starts and steers chats, in text only. Permission requests wait at the computer.
- There is no iPhone app yet. Use https://rma.sh/app/ in Safari.
- Agents run with the user's own permissions. RMA does not sandbox them.
