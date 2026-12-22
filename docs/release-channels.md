# The release channels

Google Play follows both channels: see `play-publishing.md`.

Two channels, two workflows. Stable is `.github/workflows/release.yml`. Nightly
is built and published by `.github/workflows/ci.yml` on `main`. Their feeds,
keys and in-app update behaviour are in `docs/releasing-updates.md`.

## Stable

A `v*` tag. Its release is the newest release in the repo, so these URLs
always point at the latest stable build:

```
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-Setup-x64.exe
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-Setup-x64.msi
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-x86_64.AppImage
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-amd64.deb
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-x86_64.rpm
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-universal.dmg
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-arm64.apk
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-armv7.apk
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-universal.apk
https://github.com/morewebs/RMA/releases/latest/download/openremote-daemon-linux-x86_64
https://github.com/morewebs/RMA/releases/latest/download/SHA256SUMS
https://github.com/morewebs/RMA/releases/latest/download/OpenRemote-windows-x64.exe
https://github.com/morewebs/RMA/releases/latest/download/openremote-daemon-windows-x64.exe
https://github.com/morewebs/RMA/releases/latest/download/SHA256SUMS-portable-windows-x64
```

Every published release carries both names for each bundle: the versioned
one Tauri produces (`RMA_0.6.16_x64-setup.exe`) and the version-free
one above. A version bump never edits a download link anywhere.

`SHA256SUMS` lists every other file of the release by name
(`scripts/publish-stable.sh` writes it). The `.rpm` starts with the first tag
after it was added to the Linux job.

On Android, choose `OpenRemote-arm64.apk` for 64-bit ARM Android or
`OpenRemote-armv7.apk` for 32-bit ARM Android. Each is a complete installable
APK with only that native architecture. The universal APK includes all four
supported architectures and remains the fallback. Starting with 0.5.1, the
publish job requires both ARM downloads as well as the universal APK, and
the Android job verifies their signatures and native-library architectures.

The GitHub Android job sets `VITE_ANDROID_DISTRIBUTION=github` for the
frontend build. About checks the public GitHub latest-release API each time
it opens and shows the result beside the version. A newer stable release
offers its universal APK in the external browser; Android handles the user's
installation confirmation and signature checks. Failed checks offer Retry
instead of reporting that the app is current. The request times out after
15 seconds and is cancelled when About closes.

Only native Android builds with this explicit value show the badge. Future
Google Play builds must use `VITE_ANDROID_DISTRIBUTION=play` (or leave it
unset); their frontend bundle omits the GitHub update component. Do not reuse
the GitHub frontend bundle for a Play build.

The version-free names start with the first tag after this landed - v0.3.2
predates them, so its release page has only the versioned assets.

## The npm channel

`npm install -g @morewebs/rma` installs the `rma` launcher from `npm/` once
that package is published. The old `@morewebs/openremote` package and the new
launcher use the same portable cache. Each is published separately from the app.

`npx moreweb` is the no-global-install entry point on Windows x64. The public
`moreweb` package ships the same launcher, uses the same cache, and is versioned
and published separately from `@morewebs/rma`.

To publish an update to `moreweb`, bump `npm/moreweb/package.json`, run
`node --test npm/pack-moreweb.test.mjs npm/bin/openremote.test.mjs`, then pack
from the repository root and publish that tarball from an authenticated terminal:

```sh
mkdir npm-dist
node npm/pack-moreweb.mjs npm-dist
npm publish ./npm-dist/moreweb-<version>.tgz --access public
npx --yes moreweb@<version> --help
```

Replace `<version>` with the manifest version. The pack script prints the
exact filename and integrity for the upload. Do not publish the staging
manifest directly: the build step supplies the executable.

The launcher carries no binary. On its first run it follows
`releases/latest` to the current tag, downloads the three portable assets
above, and verifies both `.exe` files against
`SHA256SUMS-portable-windows-x64` before anything is spawned. It then keeps
them as `OpenRemote.exe` and `openremote-daemon.exe` under
`%LOCALAPPDATA%\moreweb\openremote\<tag>\` - the second name is the contract
the Tauri shell resolves beside itself - and records the checksums it
verified in `current.json` there. A later run checks against that record, so
it makes no request at all, and a copy that no longer matches is fetched
again rather than started.

The three assets are the same binaries the installer carries, staged from
the same build. They are deliberately outside the eight required names the
publish job enforces: the npm channel is a second door to the app, so a
release that could not produce them still publishes its installers and says
so in the run.

**A release with no portable pair is invisible to npm.** Every download
failure names the URL that answered badly and then the installer to use
instead, and nothing is spawned: the launcher fails closed rather than
starting something half-right.

### Publishing the launcher with a release

The launcher names a release, it is not part of one, so it is published by
hand when the app's version moves:

```sh
cd npm
npm publish --access public
```

It has to be a terminal you are sitting at, not CI: the account's two-factor
requirement is satisfied by approving the request in a browser, and npm is
retiring tokens that bypass it for direct publishing. A headless run gets
`E403` no matter what code it offers.

`npm/package.json` carries the app's `version` and must move with it: the
repo's tests assert the two agree, so a version bump that forgets the npm
manifest fails `npm test` rather than shipping a launcher that claims to be
a release it is not.

Installing from GitHub instead - `npm install -g morewebs/openremote` -
is not supported: npm's global install of a git dependency of this repo
produces a package directory with no launcher in it (verified on npm 10 and
11 on Windows), while an install from a published tarball works. That is
why the channel is the registry.

## A tag must match the config and be on the default branch

The release job's preflight refuses a `v*` tag unless it is `v` followed by the
`version` in `src-tauri/tauri.conf.json`, exactly. It also refuses a tag whose
commit is not on the default branch's history (GitHub's compare API must report
`identical` or `behind`). A tag pushed at a local commit, or at work on a branch
that was never merged, would otherwise publish installers built from code the
project never accepted, and move `releases/latest` and the site's download
buttons for every user. Merge first, then tag the commit that is on the default
branch.

## A stable release is made once, by the release workflow

Releases in this repository are immutable once published: GitHub takes no new
file into a published release and replaces none. The publish job
(`scripts/publish-stable.sh`) therefore assembles the release as a private
draft, checks it with `scripts/release-check.mjs`, publishes it as the latest
release, and then confirms that `releases/latest` resolves to it. The check
wants, for every platform, each version-free installer under both its
`OpenRemote-` and its `RMA-` name, the desktop update files with their
signatures, and, for a `vX.Y.Z` tag, a `latest.json` entry for
`windows-x86_64`, `linux-x86_64`, `darwin-x86_64` and `darwin-aarch64` that
points at this release's own files. A gap fails the run while the release is
still a draft, so nothing incomplete goes public.

When a platform job fails, re-run it in the same run: the other platforms'
artifacts are still there, and the publish job then builds the release from
them. When the publish job fails after creating the draft, re-run it: it
completes that draft rather than creating another.

The workflow is the only way a release for a `v*` tag is made. A release
published for the tag by any other means cannot be completed by any run, and
the release job's preflight fails such a tag before it builds; the way on is
the next version. A release published for the same version under another tag
becomes `releases/latest` in its turn, and the download links, the site and
the in-app updater all follow whatever that release carries.

## Package channels

None of these is published yet. Each needs an account or repository of its
own, so publishing one is a separate decision. The generators take a public
stable release's `SHA256SUMS` and write to `dist/channels/`:

```
gh release download vX.Y.Z --pattern SHA256SUMS
node scripts/channels/winget.mjs vX.Y.Z morewebs/RMA SHA256SUMS
node scripts/channels/cask.mjs vX.Y.Z morewebs/RMA SHA256SUMS
node scripts/channels/pkgbuild.mjs vX.Y.Z morewebs/RMA SHA256SUMS
node scripts/channels/nix.mjs vX.Y.Z morewebs/RMA SHA256SUMS
```

| Channel | Output | To publish it |
| :--- | :--- | :--- |
| winget (`moreweb.RMA`) | `winget/` | A pull request to `microsoft/winget-pkgs`. |
| Homebrew (`rma`) | `Casks/rma.rb` | A tap repository. Test the cask on a Mac first. |
| Arch (`rma-bin`) | `rma-bin/PKGBUILD` | An AUR account; add `.SRCINFO` with `makepkg --printsrcinfo`. |
| Nix | `release.json` | Copy it over `nix/release.json`; `flake.nix` reads it. |

The flake has not been built yet; run `nix flake check` on a Linux machine
before naming it anywhere public. Installs from a package manager can still be
offered the in-app update: the app cannot yet tell how it was installed.

## Nightly

Built and published by `.github/workflows/ci.yml` on pushes to `main` (and
manual runs on `main`). Windows and Linux build inside the `shell` job once its
Rust checks pass, Android builds in parallel with CI, and the publish job runs
only after every CI check and nightly build passes so the exact built artifacts
are what get published. When a stable `vX.Y.Z` tag ships through
`.github/workflows/release.yml` while `nightly-feed` is still behind that
stable version, `release.yml` also packages and publishes a matching nightly
companion (`<next-patch>-nightly.<stamp>`) after the stable release goes live
so `RMA Nightly` installs never fall behind stable. For a fresh install, open
the newest `nightly-<stamp>`
on the [releases page](https://github.com/morewebs/RMA/releases). Its assets
include the Windows NSIS installer, Linux AppImage and signed Android APKs. If
you installed a nightly that still checks the old `nightly` release, install a
newer dated build over it once to switch to the new update feed.

- The version is `<base>-nightly.<stamp>`, described in `docs/releasing-updates.md`.
  The app reports that version, so each build names itself.
- The publisher stages all installers and `latest.json` in the dated draft,
  then publishes it. The newest 20 dated releases are kept; older ones are
  deleted with their tags.
- Once the release is public, the publisher copies its manifest to the
  `nightly-feed` branch. This keeps the feed URL fixed while the release assets
  stay immutable. The old `nightly` release is frozen and no longer receives updates.
- **Always a prerelease.** That keeps `releases/latest`, and with it the site's
  download buttons, on the stable channel.
- A failed build publishes nothing, so the last nightly stays up.

### Firing it by hand

Actions > CI > Run workflow, on `main`. It runs CI and builds `main` as it
stands, publishing once every check and build passes, the same as a push to
`main`. Nightly runs are never scheduled; they run as part of CI on `main`.

## Android versionCode

Each stable release's `bundle.android.versionCode` must strictly exceed the
previous tag's, or Android refuses the update install. The release preflight
checks it for stable tags. The nightly APK uses minutes since the Unix epoch as
its version code and installs alongside stable as RMA Nightly. Check
About for a newer nightly and confirm the installation with Android. If your
installed nightly does not have that button yet, update it manually once. If
Android prompts during Cloud sign-in, choose the app that started sign-in.
