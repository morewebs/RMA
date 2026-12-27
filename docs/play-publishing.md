# Publishing to Google Play

`.github/workflows/play.yml` publishes `space.moreweb.openremote` to Google
Play. Nobody starts it: it runs after CI and Release, every three hours, and on
demand (Actions > Google Play > Run workflow). Each run asks what Play is
missing and publishes only that. A manual run with **build only** builds and
verifies both bundles, leaves them on the run, and needs no Google setup. The rules are in `scripts/play-publish.mjs`.

| Play track | What it gets | Version name and code |
|---|---|---|
| Production | The newest stable release (`v*` tag) | from `tauri.conf.json` at the tag |
| Internal testing | The newest nightly's commit | the nightly version; minutes since the Unix epoch |

## Why production waits

Google's review restarts when a newer release replaces the one being reviewed,
and the API does that by default. With a release every day, nothing would ever
reach users. So:

- While anything is in review, nothing new is submitted. Every commit uses
  `changesInReviewBehavior=ERROR_IF_IN_REVIEW`, so a review cannot be cancelled
  even if the state changes between the check and the commit.
- When the review ends, the next run submits the newest stable release.
  Versions released in between never reach Play. GitHub has all of them.
- A rejected version is reported once, as an issue and a failed run, and is not
  sent again. The next stable release is.
- A release left for a person in Play Console (managed publishing, "send for
  review") also holds the queue.

## Internal testing

The sideloaded nightly (`space.moreweb.openremote.nightly`) is a different app,
so Play cannot take its APK. The workflow builds the same commit again as an
app bundle: stable package name, Play upload key, no sideload updater.

- On a tester's phone it **replaces** the stable app and shares its data. The
  RMA Nightly APK still installs beside it.
- The nightly code is far above stable's (tens of millions against tens), so a
  tester gets stable from Play again only after leaving the test and
  reinstalling.
- Google does not review internal releases. If Play still refuses one while a
  production review is running, the run warns and a later one retries; internal
  testing is behind until then.

## Foreground service declaration

Play Console > App content > Foreground service permissions asks why RMA uses
`FOREGROUND_SERVICE_DATA_SYNC`, and wants a video. The service is
`phone/WorkService.kt`: it follows a task that the person started, after they
leave RMA, and stops when the task ends or needs them. The video is
[foreground-service.mp4](assets/play/foreground-service.mp4), recorded on an
emulator with a made-up computer and task. GitHub Pages serves it at
<https://morewebs.github.io/RMA/docs/assets/play/foreground-service.mp4>, and
the declaration links there, so do not move it. A new foreground service type
needs its own answer and video before Play takes the build.

## One-time setup

Already true of the listing: the app is published, and Play App Signing holds
the signing key.

1. **GitHub environment** `google-play`, deployable from `main` only, with the
   secrets `ANDROID_PLAY_UPLOAD_KEYSTORE_BASE64`, `..._PASSWORD` and `..._ALIAS`.
2. **Google Cloud:** `bash scripts/play-setup.sh <project-id>`.
3. **Play Console:** invite the service account the script prints, with release
   permissions for RMA only.
4. **GitHub variables** in that environment: `GCP_SERVICE_ACCOUNT` and
   `GCP_WORKLOAD_IDENTITY_PROVIDER`, both printed by the script.
5. **Testers:** Play Console > Testing > Internal testing > Testers.

Until step 4 the workflow only warns. **The first run after it submits the
newest stable release to production.**

The upload key is the owner's `rma-play-upload.p12` (certificate SHA-256
`448530b8…c374`). If it is lost, request an upload key reset in Play Console,
then update the secrets and `UPLOAD_CERT_SHA256` in the workflow.

To pause publishing, disable the workflow in the Actions tab.
