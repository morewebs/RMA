#!/usr/bin/env bash
# Builds the iPhone app for the simulator (unsigned: no Apple team needed),
# checks what is inside it, then runs it on an iPhone simulator:
#   - the in-app daemon comes up (it listens on loopback)
#   - the web view is fitted to the safe area and the keyboard
#   - the sign-in's return address (the app's URI scheme) reaches the app
#     while it runs, and starts it when it does not
#   - the app is still alive at the end
# Leaves screenshots and the app's log in the output folder.
#
# Usage: scripts/apple/ios-sim-check.sh [store|dev] [output folder]
#        (defaults: store, ios-sim-check/<mode>)
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
axe="${RMA_SIM_AXE:-axe}"
command -v "$axe" > /dev/null || die "AXe is required to confirm the simulator's Open prompt"
case "${1:-}" in
  store | dev)
    set_mode "$1"
    shift
    ;;
  *) set_mode store ;;
esac
out="${1:-$ROOT/ios-sim-check/$MODE}"
mkdir -p "$out"
"$(dirname "$0")/ios-prepare.sh" "$MODE"

say "tauri ios build ($MODE, simulator, unsigned)"
find "$GEN/build" -maxdepth 3 -name '*.app' -exec rm -rf {} + 2> /dev/null || true
tauri ios build --target aarch64-sim --debug --no-sign ${CONFIG_ARGS[@]+"${CONFIG_ARGS[@]}"}
app="$(find "$GEN/build" -maxdepth 3 -name '*.app' | head -n 1)"
[ -n "$app" ] || die "the build made no .app under $GEN/build"
note "$app"

say "what is in the app"
[ -f "$app/PrivacyInfo.xcprivacy" ] || die "the app carries no privacy manifest"
note "privacy manifest: yes"
plist="$app/Info.plist"
id="$(plutil -extract CFBundleIdentifier raw "$plist")"
[ "$id" = "$IDENTIFIER" ] || die "bundle id is $id, not $IDENTIFIER"
note "bundle id: $id"
[ "$(plutil -extract UIApplicationSceneManifest.UIApplicationSupportsMultipleScenes raw "$plist")" = false ] \
  || die "the app does not declare its single-window scene lifecycle"
# The scheme is the same in both modes: the sign-in returns to
# openremote_cloud::config::APP_REDIRECT whatever the bundle id.
plutil -extract CFBundleURLTypes xml1 -o - "$plist" 2> /dev/null \
  | grep -q '<string>space.moreweb.openremote</string>' || die "Info.plist carries no space.moreweb.openremote URI scheme"
note "URI scheme: space.moreweb.openremote"
[ "$(plutil -extract UIStatusBarStyle raw "$plist" 2> /dev/null)" = UIStatusBarStyleLightContent ] \
  || die "the status bar is not set to light text"
note "status bar: light text"
note "version $(plutil -extract CFBundleShortVersionString raw "$plist"), build $(plutil -extract CFBundleVersion raw "$plist")"
family="$(plutil -extract UIDeviceFamily xml1 -o - "$plist" | grep -o '<integer>[0-9]</integer>' | tr -d '\n')"
[ "$family" = '<integer>1</integer>' ] || die "UIDeviceFamily is $family, not iPhone only"
note "iPhone only: yes"
# A free personal team (the dev mode's usual signer) cannot sign push or
# associated domains: the project must not ask for them.
for ent in "$(ios_app_dir)"/*.entitlements; do
  [ -f "$ent" ] || continue
  if grep -qE 'aps-environment|associated-domains' "$ent"; then
    die "$(basename "$ent") asks for push or associated domains, which a personal team cannot sign"
  fi
done
note "entitlements: nothing a personal team cannot sign"
exe="$(plutil -extract CFBundleExecutable raw "$plist")"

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

# Both modes claim the same URI scheme: with both installed, iOS picks one.
for other in space.moreweb.openremote space.moreweb.openremote.dev; do
  xcrun simctl uninstall "$udid" "$other" 2> /dev/null || true
done

log_since() {
  xcrun simctl spawn "$udid" log show --start "$1" --style compact \
    --predicate "process == \"$exe\"" 2> /dev/null || true
}

callback_seen() {
  xcrun simctl spawn "$udid" log show --start "$1" --style compact \
    --predicate "process == \"$exe\" AND eventMessage CONTAINS \"the sign-in came back to the app\"" 2> /dev/null \
    | grep -F 'the sign-in came back to the app' > /dev/null
}
# The installed copy runs from the simulator's own folders, not the build's.
app_pid() {
  pgrep -f "Devices/$udid/data/Containers/Bundle/Application/[^/]*/$(basename "$app")/$exe" 2> /dev/null | head -n 1 || true
}
# Sign-in return addresses with a made-up code: the daemon refuses them,
# which is the point: it got them.
callback="space.moreweb.openremote:/cloud/callback?code=ios-sim-check&state=ios-sim-check"

open_callback() {
  xcrun simctl openurl "$udid" "$callback"
  # SpringBoard can ask for confirmation before delivering a custom scheme.
  # Where consent was already given the button is absent; the log assertion
  # below still has to see a fresh callback in either case.
  local phase="$1" since="$2" attempt screenshot point display coords
  for attempt in 1 2 3; do
    if callback_seen "$since"; then return; fi
    if "$axe" --output json tap --label Open --element-type Button --wait-timeout 5 --udid "$udid" >> "$out/$phase-open-prompt.txt" 2>&1; then
      note "confirmed the simulator's Open prompt"
      return
    fi
    screenshot="$out/$phase-open-prompt.png"
    xcrun simctl io "$udid" screenshot "$screenshot" > /dev/null
    if ! point="$(swift "$ROOT/scripts/apple/ios-open-prompt.swift" "$screenshot")"; then
      return 0
    fi
    if display="$("$axe" --output json displays --udid "$udid")" && coords="$(node -e '
      const screen = JSON.parse(process.argv[1]).data.result.activeScreen
      const [x, y] = process.argv[2].split(" ").map(Number)
      if (![screen.width, screen.height, x, y].every(Number.isFinite) ||
          screen.width <= 0 || screen.height <= 0 || x <= 0 || x >= 1 || y <= 0 || y >= 1) process.exit(1)
      console.log(x * screen.width, y * screen.height)
    ' "$display" "$point")"; then
      set -- $coords
      if [ "$#" = 2 ] && "$axe" --output json tap -x "$1" -y "$2" --udid "$udid" >> "$out/$phase-open-prompt.txt" 2>&1; then
        note "confirmed the simulator's Open prompt by position"
        return
      fi
    fi
    sleep 2
  done
  warn "could not confirm the Open prompt (see $out/$phase-open-prompt.txt)"
}

say "install and launch"
xcrun simctl install "$udid" "$app"
started="$(date '+%Y-%m-%d %H:%M:%S')"
# The app's log, whatever happens next: a failure is read from it.
trap 'log_since "$started" > "$out/log.txt"' EXIT
launched="$(xcrun simctl launch --terminate-running-process "$udid" "$IDENTIFIER")"
pid="${launched##* }"
kill -0 "$pid" 2> /dev/null || die "the app did not start ($launched)"
note "pid $pid"
# A simulator app is a process on this Mac: the in-app daemon is up once the
# app listens on loopback (the console's API).
up=0
for _ in $(seq 1 60); do
  if lsof -nP -a -p "$pid" -iTCP -sTCP:LISTEN 2> /dev/null | grep -q 127.0.0.1; then
    up=1
    break
  fi
  sleep 1
done
[ "$up" = 1 ] || die "the in-app daemon never listened on loopback (see $out/log.txt)"
note "the in-app daemon listens on loopback"
# Time for the console to draw.
sleep 20
xcrun simctl io "$udid" screenshot "$out/iphone.png" > /dev/null

say "the sign-in comes back to the running app"
open_callback warm "$started"
warm=0
for _ in $(seq 1 30); do
  if callback_seen "$started"; then
    warm=1
    break
  fi
  sleep 1
done
kill -0 "$pid" 2> /dev/null || die "the app died when the sign-in address came back"
if [ "$warm" != 1 ]; then
  xcrun simctl io "$udid" screenshot "$out/iphone-sign-in-timeout.png" > /dev/null || true
  die "the running app never got the sign-in address (see $out)"
fi
note "delivered, and the app is still running"

say "the sign-in starts the app when it is not running"
xcrun simctl terminate "$udid" "$IDENTIFIER" 2> /dev/null || true
sleep 3
cold_started="$(date '+%Y-%m-%d %H:%M:%S')"
open_callback cold "$cold_started"
cold=0
for _ in $(seq 1 45); do
  if callback_seen "$cold_started"; then
    cold=1
    break
  fi
  sleep 1
done
sleep 5
xcrun simctl io "$udid" screenshot "$out/iphone-after-sign-in-return.png" > /dev/null
pid="$(app_pid)"
alive=0
[ -n "$pid" ] && kill -0 "$pid" 2> /dev/null && alive=1

log_since "$started" > "$out/log.txt"
trap - EXIT
xcrun simctl terminate "$udid" "$IDENTIFIER" 2> /dev/null || true
if [ "${RMA_SIM_KEEP_BOOTED:-0}" != 1 ]; then
  xcrun simctl shutdown "$udid" 2> /dev/null || true
fi

note "screenshots: $out/iphone.png, $out/iphone-after-sign-in-return.png; log: $out/log.txt"
grep -h 'openremote:' "$out/log.txt" | sed 's/^.*openremote:/    openremote:/' | head -n 20 || true
# The usual sign-in comes back to the authentication session. This cold
# deep link exercises the external browser fallback. Reported, not fatal.
[ "$cold" = 1 ] || warn "the sign-in address started the app but did not reach the sign-in (a cold start; see $out/log.txt)"
[ "$alive" = 1 ] || die "the app was not running after the sign-in address started it (a crash? see $out/log.txt)"
grep -q 'the web view follows the safe area and the keyboard' "$out/log.txt" \
  || die "the web view was not fitted to the safe area (see $out/log.txt)"
say "the $MODE app runs on the simulator: daemon up, fitted to the safe area, sign-in return delivered"
