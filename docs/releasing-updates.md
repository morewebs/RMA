# In-app updates

Two apps come from this codebase: RMA (stable) and RMA Nightly (installer
artifacts retain the legacy `OpenRemote-*` filenames alongside `RMA-*` aliases
for updater continuity).
They are separate installs with their own product name, identifier, data folder,
feed and updater key, so a nightly install is never offered a stable build, or
the reverse.

Each app checks its own feed thirty seconds after it starts, then every two
hours while it runs. Automatic checks can be turned off in the console. On
Windows the app fetches a newer installer in the background as soon as a check
finds it, keeps the bytes in memory, and verifies each file it takes against its
signature. It installs from memory when the user confirms, and the daemon is
stopped first. An update whose signature does not verify is refused. On Linux,
nightly AppImages also install and restart from the signed download; other
Linux builds use the release page.

## Smaller Windows updates

Besides its own installer, a Windows release ships up to three signed files for
the app to choose from, and the app takes the smallest route it can use:

- **a patch** from the previous release's uncompressed installer
  (`OpenRemote-Setup-x64.patch.zst`, or the nightly's own name). It only exists
  when the previous release stored its installer, and the app only uses it when
  it kept that exact installer;
- **the whole new installer, packed** (`OpenRemote-Setup-x64.update.zst`, about
  11 MB);
- **the release's own installer**, the LZMA one a fresh download gets (about
  10 MB). An app with nothing else still updates from it.

The patch and the packed installer come from an uncompressed build of the same
app (NSIS `compression: none`, 43.6 MB). An LZMA installer changes almost
everywhere when the app changes, so two of them cannot be patched small; the
uncompressed one changes where the app did. The release builds it second, from
the same source, and `scripts/make-update-delta.sh` makes the files and signs
them. A build without the signing key makes none of them.

After an update lands, the app keeps its uncompressed installer packed at zstd
level 3 (about 14 MB) in its data folder, under `updates/`, as the base for the
next patch. A fresh install has no base, so its first update is the packed
installer; every later update is a patch. Only the installed version's base is
kept. The level is a trade: level 19 gives 11.2 MB but takes about 13 seconds,
on the install path.

Measured on this machine: a 2 KiB change to the uncompressed installer gives a
6 KB patch. Making a patch takes about 10 seconds and under a gigabyte of
memory on the release machine. Each Windows build now also runs a second NSIS
build and builds `scripts/delta-tool`, so a release takes longer.

Both stable and nightly updater public keys are committed in
`src-tauri/tauri.conf.json` and `src-tauri/tauri.nightly.conf.json`. An app
built with an empty public key says updates aren't switched on and never asks
the network.

## Servers

A machine without the app runs the daemon alone and is updated from the console,
when its owner presses Update. Each stable release has that program for every
system, with a signature beside it:

- `openremote-daemon-linux-x86_64` and `openremote-daemon-linux-aarch64`
- `openremote-daemon-macos-universal`
- `openremote-daemon-windows-x64.exe`

They are signed with the stable updater key
(`node scripts/delta.mjs sign --version <v> <file>`). The signature names the
release and the file, and a machine refuses a program whose signature names
another. A release that does not come online within two minutes is undone: the
one before it runs again. A release without these files or their signatures is
not published.

`install/install.sh` and `install/install.ps1` install that program and keep it
running. The Machines workflow runs both against a real SSH server, with a good,
a broken and a wrongly signed release (`scripts/machines-e2e.sh`).

## Feeds and pages

| | stable | nightly |
|---|---|---|
| feed (`latest.json`) | `https://github.com/morewebs/RMA/releases/latest/download/latest.json` | `https://raw.githubusercontent.com/morewebs/RMA/nightly-feed/latest.json` |
| Windows installer | `.../releases/latest/download/OpenRemote-Setup-x64.exe` | `.../releases/download/nightly-<stamp>/OpenRemote-Nightly-Setup-x64.exe` |
| Linux AppImage | `.../releases/latest/download/OpenRemote-x86_64.AppImage` | `.../releases/download/nightly-<stamp>/OpenRemote-Nightly-x86_64.AppImage` |
| release page (the badge opens it) | `.../releases/tag/vX.Y.Z` | `.../releases/tag/nightly-<stamp>` |

The feed is the one endpoint in `src-tauri/tauri.conf.json` (stable) or
`src-tauri/tauri.nightly.conf.json` (nightly). `latest.json` carries Tauri's
fields plus `page`, which the plugin ignores.

The nightly job updates the feed only after the dated prerelease is public.
The stable feed is unchanged. Earlier nightlies that read the frozen `nightly`
release must install a newer dated build once to switch feeds.

## Keys

Make one key pair per channel, and keep the private keys and their passwords
outside the repository:

```sh
npx tauri signer generate -w ~/.tauri/openremote-stable.key
npx tauri signer generate -w ~/.tauri/openremote-nightly.key
```

The command prints each public key. Losing a private key means the next release
cannot reach installed copies as an update, and users reinstall by hand.

| Channel | Public key, committed | GitHub secret: private key | GitHub secret: password |
|---|---|---|---|
| stable | `plugins.updater.pubkey` in `src-tauri/tauri.conf.json` | `TAURI_SIGNING_PRIVATE_KEY` | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |
| nightly | `plugins.updater.pubkey` in `src-tauri/tauri.nightly.conf.json` | `NIGHTLY_TAURI_SIGNING_PRIVATE_KEY` | `NIGHTLY_TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |

The secret holding a private key is the key file's contents. The four secrets
live under Settings > Secrets and variables > Actions. The nightly build refuses
to run without its key.

## First nightly

1. Generate the nightly key pair, as above.
2. Put the nightly public key into `plugins.updater.pubkey` in
   `src-tauri/tauri.nightly.conf.json`, and commit it. Until then the nightly
   builds and publishes, but its app says updates aren't switched on.
3. Add the two `NIGHTLY_` secrets.
4. Actions > CI > Run workflow, on `main`. Check that the run passes, that
   the dated `nightly-<stamp>` release holds both installers, their `.sig` files and
   `latest.json`, and that the feed URL above lists `windows-x86_64` and
   `linux-x86_64`.
5. Install the nightly installer. After the next push to main passes CI, check
   that the installed app offers the newer nightly.

## Stable release

A stable release is cut by a `vX.Y.Z` tag, as before, with two rules the release
job enforces in its preflight:

- The tag is `v` followed by the `version` in `src-tauri/tauri.conf.json`,
  exactly. Bump the file first, then tag.
- The tagged commit is on the default branch.

Only a tag with no pre-release suffix writes `latest.json`, because the stable
app reads `releases/latest`, which a pre-release must not move. A pre-release tag
still builds and carries its signatures, and is published as a prerelease.

A stable tag must carry every desktop platform's signed update. The publish job
refuses one whose `latest.json` would lack `windows-x86_64`, `linux-x86_64`,
`darwin-x86_64` or `darwin-aarch64` (or that has no signatures at all, as a build
without the key would), because once published the release becomes
`releases/latest` and the missing platform's installed apps would stop being
offered updates. How the release is assembled and what it must carry:
[release-channels.md](release-channels.md#a-stable-release-is-made-once-by-the-release-workflow).

## MCP Registry

The publish job packs the three `rma-mcp` binaries into `rma-mcp.mcpb` with
`scripts/mcp-bundle.mjs`. After a stable release is live,
`.github/workflows/mcp-registry.yml` lists it in the official MCP Registry as
`io.github.morewebs/rma`, from `server.json` and the bundle's hash. It signs in
with the run's own identity, so there is no secret. If only that job fails, run
the workflow by hand with the release's tag.

## Nightly builds

`.github/workflows/ci.yml` builds nightlies on pushes to `main` and on manual
runs from `main`, publishing only when every CI check and nightly build passes.
It builds the Windows installer (NSIS) and the Linux AppImage inside the `shell`
job after its Rust checks pass, signed with the nightly updater key, and builds
signed Android APKs for universal, ARM64 and ARMv7 in parallel. Whenever a
stable `vX.Y.Z` release publishes through `.github/workflows/release.yml` while
`nightly-feed` is still behind that stable version, `release.yml` also publishes
a matching nightly companion (`<next-patch>-nightly.<stamp>`) so `RMA Nightly`
updates smoothly to the stable build on desktop and Android without changing
channel or signing keys. Android checks
the nightly feed in About
and downloads the universal APK from that version's dated release. It checks
the package, version and signing certificate against the installed nightly
before handing the APK to Android's installer. Android still requires user
confirmation. If Android asks to allow installs from RMA Nightly, grant
the app permission, return to About, and tap Install update again. This path
is not shipped in stable or Play builds.

- Version: `<base>-nightly.<stamp>`. The base is the `version` in
  `tauri.conf.json` with its patch number raised by one, and the stamp is the UTC
  build time as `YYYYMMDDHHmm`. For 0.5.0 at 02:15 UTC on 13 November 2026:
  `0.5.1-nightly.202611130215`.
- Each build is a dated release, `nightly-<stamp>`. The newest 20 are kept;
  older ones are deleted with their tags.
- The job copies the manifest to the `nightly-feed` branch after publication.
- Dated nightlies are prereleases and never become `releases/latest`.
- A failed build publishes nothing, so the last nightly stays up.

## Proving it

Before relying on a channel: install the build before the one you test, check
that the app offers the new version, that the daemon stops before the installer
runs, and that the app comes back on the new version with its chats.
Older nightlies that lack the in-app installer need one manual update before
they can use it. This applies to Android and to Linux AppImages.

## Group the downloads in release notes

End each `release-notes/vX.Y.Z.md` with a short **Downloads** section so people can find their file among the assets:

- **Desktop and Android:** `RMA-*`
- **CLI and MCP:** `rma-cli-*`, `rma-mcp-*`, `rma-mcp.mcpb`
- **Server daemon:** `openremote-daemon-*`

`OpenRemote-*` files stay attached so that older installs keep updating. Say so, and don't list them as downloads.
