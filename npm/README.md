# @morewebs/rma

The terminal door into [RMA](https://github.com/morewebs/RMA) -
one window for the agent harnesses on this computer (Claude Code, Codex,
grok, pi, opencode, agy), run side by side.

```sh
npm install -g @morewebs/rma
rma
```

This package is a launcher, not the app. The first `rma` downloads the
prebuilt desktop app from the current release (about 28MB, into
`%LOCALAPPDATA%\moreweb\openremote\<release>\`), checks both binaries against
the release's own SHA256SUMS, and starts the console. Later runs use that copy
and need no network.

```sh
rma --update     # move to the newest release, then start it
rma --version    # which release is cached or available
rma --where      # the path it would start
rma --help
```

Windows x64 only for now. On macOS and Linux the launcher says so and points
at the `.dmg`, `.AppImage` and `.deb` on the release page.

The app is unsigned. Windows may scan, and occasionally quarantine, the
binaries on first write; if a launch fails, delete
`%LOCALAPPDATA%\moreweb\openremote` and run `rma` again.

It carries the same identity as an installed copy (`space.moreweb.openremote`),
so both read the same chats, settings and paired phone, and either one hands a
launch to a window that is already open. Two consequences worth knowing:
autostart, if you switch it on, points at the cached copy and `--update`
replaces that copy, so check autostart after an update; and an older cached
release can open data a newer install wrote, so `--update` rather than
alternating between the two.

AGPL-3.0-only. Harness names and marks belong to their owners; RMA is
not affiliated with them.
