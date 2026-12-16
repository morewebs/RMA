#!/usr/bin/env bash
# Builds the iPhone app for the simulator (unsigned: no Apple team needed),
# checks what is inside it, then starts it on an iPhone simulator and checks
# that it runs: the in-app daemon comes up and the app is still alive after
# a while. Leaves a screenshot and the app's output in the output folder.
#
# Usage: scripts/apple/ios-sim-check.sh [output folder]   (default: ios-sim-check/)
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
out="${1:-$ROOT/ios-sim-check}"
mkdir -p "$out"
"$(dirname "$0")/ios-prepare.sh" store

say "tauri ios build (simulator, unsigned)"
find "$GEN/build" -maxdepth 3 -name '*.app' -exec rm -rf {} + 2>/dev/null || true
tauri ios build --target aarch64-sim --debug --no-sign
app="$(find "$GEN/build" -maxdepth 3 -name '*.app' | head -n 1)"
[ -n "$app" ] || die "the build made no .app under $GEN/build"
note "$app"

say "what is in the app"
[ -f "$app/PrivacyInfo.xcprivacy" ] || die "the app carries no privacy manifest"
note "privacy manifest: yes"
plist="$app/Info.plist"
id="$(plutil -extract CFBundleIdentifier raw "$plist")"
[ "$id" = space.moreweb.openremote ] || die "bundle id is $id"
plutil -convert xml1 -o - "$plist" | grep -q '<string>space.moreweb.openremote</string>' || die "Info.plist has no URI scheme"
plutil -extract CFBundleURLTypes xml1 -o - "$plist" > /dev/null || die "Info.plist has no CFBundleURLTypes"
note "bundle id, URI scheme: yes"
note "version $(plutil -extract CFBundleShortVersionString raw "$plist"), build $(plutil -extract CFBundleVersion raw "$plist")"
family="$(plutil -extract UIDeviceFamily xml1 -o - "$plist" | grep -o '<integer>[0-9]</integer>' | tr -d '\n')"
[ "$family" = '<integer>1</integer>' ] || die "UIDeviceFamily is $family, not iPhone only"
note "iPhone only: yes"

say "an iPhone simulator"
udid="$(xcrun simctl list devices available -j | node -e '
  const all = JSON.parse(require("fs").readFileSync(0, "utf8")).devices
  const phones = Object.entries(all)
    .filter(([runtime]) => runtime.includes("iOS"))
    .sort(([a], [b]) => b.localeCompare(a, undefined, { numeric: true }))
    .flatMap(([, list]) => list.filter((d) => d.name.startsWith("iPhone") && !d.name.includes("SE")))
  if (phones[0]) console.log(phones[0].udid + " " + phones[0].name)
')"
[ -n "$udid" ] || die "no iPhone simulator is available (Xcode > Settings > Components)"
name="${udid#* }"
udid="${udid%% *}"
note "$name ($udid)"
xcrun simctl boot "$udid" 2> /dev/null || true
xcrun simctl bootstatus "$udid" -b > /dev/null

say "install and launch"
xcrun simctl install "$udid" "$app"
xcrun simctl launch --terminate-running-process \
  --stdout="$out/stdout.txt" --stderr="$out/stderr.txt" "$udid" space.moreweb.openremote
up=0
for _ in $(seq 1 60); do
  if grep -q 'the in-app daemon is up' "$out/stderr.txt" "$out/stdout.txt" 2> /dev/null; then
    up=1
    break
  fi
  sleep 1
done
# Time for the console to draw, and for a late crash to happen.
sleep 15
xcrun simctl io "$udid" screenshot "$out/iphone.png" > /dev/null
alive=0
xcrun simctl spawn "$udid" launchctl list 2> /dev/null | grep -q 'space.moreweb.openremote' && alive=1
xcrun simctl terminate "$udid" space.moreweb.openremote 2> /dev/null || true
xcrun simctl shutdown "$udid" 2> /dev/null || true

note "screenshot: $out/iphone.png"
grep -h 'openremote:' "$out/stderr.txt" "$out/stdout.txt" 2> /dev/null | sed 's/^/    /' | head -n 20 || true
[ "$up" = 1 ] || die "the in-app daemon did not say it is up (see $out/stderr.txt)"
[ "$alive" = 1 ] || die "the app was not running 15 seconds after it started (a crash? see $out/stderr.txt)"
say "the app runs on the simulator"
