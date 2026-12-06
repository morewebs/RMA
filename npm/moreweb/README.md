# OpenRemote

Launch [OpenRemote](https://github.com/morewebs/OpenRemote), a desktop app
for running your coding agents side by side:

```sh
npx moreweb
```

Requires Windows x64 and Node.js 18.17 or later. On the first run, the
launcher downloads and verifies the two portable binaries from the current
stable release, then opens the app. Later launches reuse the verified local
copy. For macOS and Linux, use the [desktop downloads](https://github.com/morewebs/OpenRemote/releases/latest).

```sh
npx moreweb --update   # Fetch the newest release and open it
npx moreweb --version  # Show the cached or available app release
npx moreweb --where    # Show the paths to both portable binaries
```

The portable app shares chats and settings with an installed copy of
OpenRemote. Windows may show a warning because the portable binaries
are unsigned.
