#!/usr/bin/env bash
# Makes the iPhone app's Xcode project (src-tauri/gen/apple, not committed:
# it holds the signing team) and applies RMA's settings to it:
#   - the app icon, flattened to no alpha channel (src-tauri/icons/ios/),
#     since App Store Connect refuses an icon with one
#   - the privacy manifest (src-tauri/apple/PrivacyInfo.xcprivacy)
#   - iPhone only (TARGETED_DEVICE_FAMILY 1)
# The sign-in's URI scheme is in src-tauri/Info.ios.plist, which the Tauri CLI
# merges on every build, so it needs nothing here.
#
# Safe to run again: it makes the project again only when the identity or
# the team it was made for changed.
#
# Usage: scripts/apple/ios-prepare.sh [store|dev]   (see set_mode in lib.sh)
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
set_mode "${1:-store}"
detect_team
[ -n "$APPLE_DEVELOPMENT_TEAM" ] || warn "no signing team: the project can be made and compiled, not signed or installed"
need_node_modules

stamp="$GEN/.rma-identity"
want="$IDENTIFIER ${APPLE_DEVELOPMENT_TEAM:-unsigned}"
if [ -d "$GEN" ] && [ "$(cat "$stamp" 2>/dev/null || true)" != "$want" ]; then
  say "the Xcode project was made for another identity or team: making it again"
  rm -rf "$GEN"
fi
if [ ! -d "$GEN" ]; then
  say "tauri ios init ($IDENTIFIER)"
  # init refuses an empty team. Without one (a compile-only CI run) the
  # project gets a placeholder that can never sign; the stamp says
  # "unsigned", so a later run with a real team makes the project again.
  APPLE_DEVELOPMENT_TEAM="${APPLE_DEVELOPMENT_TEAM:-0000000000}" \
    tauri ios init --ci ${CONFIG_ARGS[@]+"${CONFIG_ARGS[@]}"}
  printf '%s\n' "$want" > "$stamp"
fi

app_dir="$(ios_app_dir)"
spec="$GEN/project.yml"
[ -f "$spec" ] || die "no project.yml in $GEN"

say "app icon"
icons="$GEN/Assets.xcassets/AppIcon.appiconset"
[ -d "$icons" ] || die "no AppIcon.appiconset in $GEN/Assets.xcassets"
cp "$ROOT"/src-tauri/icons/ios/*.png "$icons/"
# Every image the asset catalog names must exist, or Xcode drops the icon.
node -e '
  const fs = require("fs"), path = require("path")
  const dir = process.argv[1]
  const images = JSON.parse(fs.readFileSync(path.join(dir, "Contents.json"), "utf8")).images ?? []
  const missing = images.map((i) => i.filename).filter((f) => f && !fs.existsSync(path.join(dir, f)))
  if (missing.length) { console.error("missing icon files: " + missing.join(", ")); process.exit(1) }
' "$icons"
if sips -g hasAlpha "$icons"/*.png | grep -q 'hasAlpha: yes'; then
  die "an icon in $icons has an alpha channel; App Store Connect refuses it"
fi

say "privacy manifest"
cp "$ROOT/src-tauri/apple/PrivacyInfo.xcprivacy" "$app_dir/PrivacyInfo.xcprivacy"
plutil -lint "$app_dir/PrivacyInfo.xcprivacy" > /dev/null

say "iPhone only"
if ! grep -q 'TARGETED_DEVICE_FAMILY' "$spec"; then
  perl -0pi -e 's/^(\s+)ENABLE_BITCODE: false\n/$1ENABLE_BITCODE: false\n$1TARGETED_DEVICE_FAMILY: "1"\n/m' "$spec"
fi
grep -q 'TARGETED_DEVICE_FAMILY: "1"' "$spec" \
  || die "could not set TARGETED_DEVICE_FAMILY in $spec (the Tauri template changed?)"

# New projects get this from tauri.ios.conf.json. Update existing projects
# in place too: the Rust static library cannot link an SDK framework itself.
for framework in AuthenticationServices SafariServices; do
  if ! grep -q "sdk: $framework.framework" "$spec"; then
    FRAMEWORK="$framework" perl -0pi -e 's/^([ \t]+- sdk: )UIKit\.framework$/$&\n$1$ENV{FRAMEWORK}.framework/m' "$spec"
  fi
  grep -q "sdk: $framework.framework" "$spec" \
    || die "could not add $framework to $spec (the Tauri template changed?)"
done

# The project file is made from project.yml: make it again so the manifest
# (a file in the *_iOS folder, which project.yml lists as sources) and the
# device family are in it.
if ! command -v xcodegen > /dev/null; then
  command -v brew > /dev/null || die "xcodegen is missing and Homebrew is not installed (https://brew.sh)"
  say "installing xcodegen"
  brew install xcodegen
fi
say "xcodegen"
(cd "$GEN" && xcodegen generate --spec project.yml --quiet)

pbx="$(find "$GEN" -maxdepth 2 -name project.pbxproj -path '*.xcodeproj/*' | head -n 1)"
[ -n "$pbx" ] || die "no project.pbxproj under $GEN"
grep -q 'PrivacyInfo.xcprivacy in Resources' "$pbx" || die "the privacy manifest is not in the app's resources ($pbx)"
for framework in AuthenticationServices SafariServices; do
  grep -q "$framework.framework in Frameworks" "$pbx" || die "$framework is not linked ($pbx)"
done
grep -Eq 'TARGETED_DEVICE_FAMILY = "?1"?;' "$pbx" || die "the project is not iPhone only ($pbx)"
if grep -Eq 'TARGETED_DEVICE_FAMILY = "1,2";' "$pbx"; then die "a build setting still targets iPad ($pbx)"; fi

say "ready: $GEN ($IDENTIFIER)"
