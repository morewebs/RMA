# Develop RMA

## Run the console locally

From the repository root:

```sh
npm install
npm run dev:mock       # Real UI with sample API data at http://127.0.0.1:5176
npm run dev            # Console only at http://127.0.0.1:5175; needs a backend
npm run tauri:dev      # Build the daemon and open the isolated desktop dev app
```

The mock preview needs no daemon, provider keys, or installed coding Apps. See
[mock preview](mock-preview.md) for fixture scenarios. Restart `tauri:dev` after
Rust changes. The desktop dev app uses a separate bundle identity so it can
run alongside an installed copy of RMA.

## Find your way around

| Path | What lives there |
| --- | --- |
| [`src/`](../src/) | React console shared by desktop, Android, and web |
| [`src-tauri/`](../src-tauri/) | Tauri desktop and Android shell |
| [`daemon/`](../daemon/) | Rust daemon, Cloud transport, coding App drivers, CLI, and test fixtures |
| [`packages/sdk/`](../packages/sdk/) | JavaScript and TypeScript client for the daemon's HTTP/SSE API |
| [`npm/`](../npm/) | `@morewebs/rma` launcher and CLI/MCP entry points |
| [`scripts/`](../scripts/) | Build, mock preview, and verification scripts |

## Run the daemon or test Cloud locally

Run `npm run daemon` from the root to build and stage the sidecar (set
`OR_RELEASE=1` for a release build). From `daemon/`, `cargo run` starts the
daemon directly and prints `READY 127.0.0.1:<port>`. The default data directory
is `~/.openremote`, with the bearer token in `~/.openremote/token`; use
`OPENREMOTE_DATA_DIR` to isolate test data.

From `daemon/`, run `cargo run -p fake-cloud` to try Cloud mode without a moreweb
account. It prints the `OPENREMOTE_*` environment variables to use locally.

## Verify a change

From the repository root:

```sh
npm test
node scripts/check-tab-acl.mjs
npm run build
npm run build:web
```

From each Rust workspace (`daemon/` and `src-tauri/`):

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Before a release, use the [integration verification guide](integration-verification.md)
for installed-App smoke checks and [release channels](release-channels.md) for
build and update verification.
