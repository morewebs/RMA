# The Mac and iPhone apps

RMA builds for Apple in two shapes:

| | Mac | iPhone |
|---|---|---|
| What it is | The desktop app: local chats, the daemon as a sidecar, the built-in browser, the tray | A Cloud app, like Android: it drives your machines and runs no chats of its own |
| Where it ships | A universal `.dmg` on GitHub Releases, updated in the app | The App Store (TestFlight first) |
| Signing | Developer ID and notarization when the secrets exist, ad-hoc otherwise | The team that owns `space.moreweb.openremote` |
| Built by | `release.yml` on a tag, or `scripts/apple/mac-build.sh` | `apple.yml`, or `scripts/apple/ios-*.sh` |

The Mac app does not go to the Mac App Store: an App Store app must run in
the App Sandbox, and the sandbox does not let the daemon start the coding
Apps (Claude Code, Codex and the rest) that are installed on the Mac.

Everything below runs on a Mac. Xcode builds the Apple apps, and the Tauri
CLI's `ios` commands exist only on macOS.

## Set up a Mac

1. Install Xcode from the App Store and open it once. Add the iOS platform if
   Xcode asks (Settings > Components).
2. Install [Homebrew](https://brew.sh), Node (LTS) and
   [rustup](https://rustup.rs).
3. Check out the repo and run:

```sh
scripts/apple/doctor.sh --fix
```

It installs the Rust targets, CocoaPods, XcodeGen and the console's packages,
and lists anything that still needs a hand (Xcode's first launch, a signing
certificate).

## The Mac app

```sh
npm run tauri:dev                       # the dev app, under the dev bundle id
scripts/apple/mac-build.sh              # .app and .dmg for this Mac's chip
scripts/apple/mac-build.sh --universal  # Apple silicon and Intel, as released
```

A build without `APPLE_SIGNING_IDENTITY` is ad-hoc signed and opens on the
Mac that built it. With a Developer ID identity, and an App Store Connect API
key in `APPLE_API_ISSUER`, `APPLE_API_KEY` and `APPLE_API_KEY_PATH`, the build
is signed and notarized, and opens on any Mac.

```sh
scripts/apple/mac-check.sh              # build, start as Finder does, check, quit
```

`mac-check.sh` builds with `mac-build.sh`, starts the app through
LaunchServices (as Finder does, without a terminal's `PATH`), checks that its
daemon sidecar listens, keeps a screenshot in `mac-check/`, and checks that
quitting leaves no daemon behind. The `apple.yml` workflow runs it, after
`doctor.sh`, on every push to `main` and `apple`.

Things to try by hand on a Mac build: start RMA from Finder, and check that
the installed coding Apps are found and a local chat runs.

## The iPhone app

The iPhone app shares the Android app's shell (`src-tauri/src/mobile.rs`):
the daemon runs inside the app, Cloud sign-in comes back through the
`space.moreweb.openremote:` scheme, and the console uses its phone layout.
The built-in browser is Android-only for now (its pages are a Kotlin plugin),
so the iPhone console leaves it out.

The Xcode project (`src-tauri/gen/apple/`) is not committed: it carries the
signing team. `scripts/apple/ios-prepare.sh` makes it and applies what RMA
needs on top of `tauri ios init`:

- the app icon from `src-tauri/icons/ios/` (opaque RGB: App Store Connect
  refuses an icon with an alpha channel)
- the privacy manifest, `src-tauri/apple/PrivacyInfo.xcprivacy`
- iPhone only (`TARGETED_DEVICE_FAMILY` 1)

`src-tauri/Info.ios.plist` (the display name and the URI scheme) is merged by
the Tauri CLI on every build.

As on Android, the shell keeps the web view clear of the status bar, the
home indicator and the keyboard (`ios::fit_to_safe_area` in `mobile.rs`:
the view follows the safe area and the keyboard's top), so the console sees
no insets and lays out as it does on Android. **Sign in** opens the moreweb
page with Apple, Google, and email and password options in `ASWebAuthenticationSession`
(`src-tauri/apple/WebAuthentication.m`). iOS
dismisses the session and returns the callback to the in-app daemon. The
registered URI scheme also supports the copy-link fallback in the phone's
browser. Ordinary links do not use the authentication session.

Ordinary links open in Safari. A site that runs on one of the user's machines
(`localhost` in the app) opens over the app instead, in an
`SFSafariViewController` (`src-tauri/apple/SafariPage.m`): the app carries that
page itself, and iOS would put it to sleep behind Safari.

### Check it without a phone

```sh
scripts/apple/ios-sim-check.sh          # the store identity
scripts/apple/ios-sim-check.sh dev      # the dev identity
```

It builds the app for the simulator (unsigned: no Apple team needed) and
checks what is inside: the privacy manifest, the URI scheme, the light status
bar, iPhone only, and no entitlement a free personal team cannot sign. Then
it runs the app on an iPhone simulator: the in-app daemon comes up, the web
view is fitted to the safe area, and the sign-in's return address
(`space.moreweb.openremote:/cloud/callback`, with a made-up code the daemon
refuses) reaches the running app and starts a stopped one. Screenshots and
the app's log go to `ios-sim-check/<mode>/`. The `apple.yml` workflow runs
both modes on every push to `main` and `apple`.

Install one identity at a time on a phone: both claim the same URI scheme,
and iOS hands an external browser's callback back to only one of them.

### Configure the moreweb sign-in page

For the public client `openremote-desktop`, configure the production issuer
`https://auth.moreweb.space/v1/auth` with these settings:

1. Show email and password fields and **Continue with Google** on
   `/oauth/authorize`. For the mobile callback, also show **Sign in with
   Apple**. RMA opens the page without a `provider` parameter. When the
   user chooses Apple, add `provider=apple` to the authorization request
   and preserve its `state` and PKCE challenge.
2. Register `https://auth.moreweb.space/v1/auth/callback/google` as the
   authorized redirect URI for the Google web client. Keep its secret on the
   server. Preserve the original RMA authorization request through Google.
3. In Apple Developer, associate the Services ID `space.moreweb.openremote.signin`
   with the primary App ID `space.moreweb.openremote`. Register
   `auth.moreweb.space` and the return URL
   `https://auth.moreweb.space/v1/auth/callback/apple`. The issuer handles
   Apple's `form_post` response. Keep the Apple private key on the server
   and register the sending address for Apple's private email relay.
4. Use the authorization code flow with PKCE (`S256`) and the scopes
   `openid profile email`. Send the one-time code and original `state` to
   `space.moreweb.openremote:/cloud/callback` on phones, to
   `http://127.0.0.1:PORT/cloud/callback` on desktops (the daemon chooses
   `PORT`), or to `https://rma.moreweb.space/app/` on the web.
5. Support code exchange and refresh at `/oauth/token` and revocation at
   `/oauth/revoke`. The app uses `https://api.moreweb.space/v1/openremote/devices`
   to register the phone and `wss://api.moreweb.space/v1/openremote/relay`
   for the link to the Mac.

On an iPhone, tap **Sign in** and confirm the system prompt. Choose **Sign in
with Apple**, cancel at Apple, and check that the moreweb page offers a retry.
Close the sheet and check that RMA shows **Sign in** again. Test each method
with a test account, signing out between attempts. After sign-in, the sheet
should close and Cloud should list the machines linked to that account.
For a new Apple account, also check **Hide My Email** and confirm that a
second sign-in opens the same account. The simulator script tests callback
delivery with a made-up code, so it can't verify an account.

### Two identities

| Mode | Bundle id | For |
|---|---|---|
| `store` | `space.moreweb.openremote` | The App Store app, signed by the team that owns that id |
| `dev` | `space.moreweb.openremote.dev` | A phone signed by any other team, a free personal team included |

A bundle id belongs to the first team that registers it, anywhere at Apple,
so only the owning team should ever build `store`. Every script takes the
mode as its first argument; switching modes makes the Xcode project again.

### Run it on an iPhone

On the phone: connect it by cable, unlock it, tap Trust, and turn on
Settings > Privacy & Security > Developer Mode (the phone restarts). Then:

```sh
scripts/apple/ios-run.sh dev     # signed by your own team
scripts/apple/ios-run.sh store   # signed by the team that owns the store id
```

The app is built with the console bundled, as it ships, so the phone needs
no network path to this Mac. A build signed by a free personal team expires
after 7 days, and its first launch needs Settings > General > VPN & Device
Management > trust the developer.

### TestFlight and the App Store

```sh
scripts/apple/ios-testflight.sh
```

It builds the App Store package (`.ipa`) and, with `APPLE_API_KEY`,
`APPLE_API_ISSUER` and `APPLE_API_KEY_PATH` set, uploads it. Without the key,
drag the `.ipa` into Apple's Transporter app. The `apple.yml` workflow does the
same on a manual run with `upload` on (GitHub offers a manual run only for a
workflow on the default branch).

## Build numbers

`bundle.iOS.bundleVersion` in `src-tauri/tauri.ios.conf.json` is the iPhone
build number (`CFBundleVersion`), and it equals `bundle.android.versionCode`
(`src/apple-config.test.js` holds them together): bump both with every
release. A second TestFlight upload of the same version needs a higher
number: `RMA_IOS_BUILD=<n>` for the script, or the workflow's `build` input.

## Secrets

| Secret | Used by | What |
|---|---|---|
| `APPLE_CERTIFICATE` | `release.yml` | base64 of the Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | `release.yml` | the `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | `release.yml` | `Developer ID Application: <name> (<team id>)` |
| `APPLE_API_ISSUER` | both | the App Store Connect API key's issuer ID |
| `APPLE_API_KEY` | both | the key's ID |
| `APPLE_API_KEY_P8` | both | the text of `AuthKey_<id>.p8` |
| `APPLE_DEVELOPMENT_TEAM` | `apple.yml` | the 10-character team ID |

The API key needs Admin access: with it Xcode makes the App Store
provisioning profile on the runner. Without the certificate secrets the Mac
release stays ad-hoc signed, as before; with the certificate but no API key
the release job stops rather than ship a signed app that is not notarized.
