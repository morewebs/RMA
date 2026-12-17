#!/usr/bin/env bash
# Builds the App Store package (.ipa) of the iPhone app and, with an App
# Store Connect API key, uploads it to TestFlight.
#
# Signing is automatic: Xcode makes the App Store profile for the team that
# owns space.moreweb.openremote. On this Mac that is the Apple ID signed in
# under Xcode > Settings > Accounts. Without one (CI), the API key below.
#
# The upload (optional; without it, drag the .ipa into Apple's Transporter app):
#   APPLE_API_KEY       the key's ID (App Store Connect > Users and Access >
#                       Integrations > App Store Connect API)
#   APPLE_API_ISSUER    the issuer ID shown above the keys
#   APPLE_API_KEY_PATH  the downloaded AuthKey_<ID>.p8
#
# The build number (CFBundleVersion) is bundle.iOS.bundleVersion in
# src-tauri/tauri.ios.conf.json. Each upload of the same version needs a
# higher one: RMA_IOS_BUILD=<number> overrides it for this build.
#
# Usage: scripts/apple/ios-testflight.sh
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
set_mode store
need_team
"$(dirname "$0")/ios-prepare.sh" store

build_args=(--export-method app-store-connect)
if [ -n "${RMA_IOS_BUILD:-}" ]; then
  case "$RMA_IOS_BUILD" in
    *[!0-9]*) die "RMA_IOS_BUILD must be a whole number, not '$RMA_IOS_BUILD'" ;;
  esac
  build_args+=(--config "{\"bundle\":{\"iOS\":{\"bundleVersion\":\"$RMA_IOS_BUILD\"}}}")
fi

say "tauri ios build (App Store)"
# An older package left behind must not be the one found below.
find "$GEN/build" -name '*.ipa' -delete 2>/dev/null || true
tauri ios build "${build_args[@]}"

ipa="$(find "$GEN/build" -name '*.ipa' 2>/dev/null | head -n 1)"
[ -n "$ipa" ] || die "the build made no .ipa under $GEN/build"
say "built $ipa"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
unzip -q -o "$ipa" 'Payload/*.app/Info.plist' -d "$tmp"
plist="$(find "$tmp" -name Info.plist | head -n 1)"
note "version $(plutil -extract CFBundleShortVersionString raw "$plist"), build $(plutil -extract CFBundleVersion raw "$plist")"

if [ -z "${APPLE_API_KEY:-}" ] || [ -z "${APPLE_API_ISSUER:-}" ]; then
  note "not uploaded: set APPLE_API_KEY, APPLE_API_ISSUER and APPLE_API_KEY_PATH,"
  note "or open Transporter (Mac App Store), sign in, and drag in the file above."
  exit 0
fi

# altool reads the key from a fixed folder, by its file name.
keys="$HOME/.appstoreconnect/private_keys"
key="$keys/AuthKey_${APPLE_API_KEY}.p8"
if [ ! -f "$key" ]; then
  [ -n "${APPLE_API_KEY_PATH:-}" ] && [ -f "$APPLE_API_KEY_PATH" ] \
    || die "no $key: set APPLE_API_KEY_PATH to the downloaded AuthKey_${APPLE_API_KEY}.p8"
  mkdir -p "$keys"
  install -m 600 "$APPLE_API_KEY_PATH" "$key"
fi

say "uploading to App Store Connect"
xcrun altool --upload-app --type ios --file "$ipa" \
  --apiKey "$APPLE_API_KEY" --apiIssuer "$APPLE_API_ISSUER"
say "uploaded: it shows in App Store Connect > TestFlight once Apple has processed it (minutes, sometimes an hour)"
