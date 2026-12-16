#!/usr/bin/env bash
# Builds the Mac app with mac-build.sh, starts it the way Finder does
# (through LaunchServices, so without a terminal's PATH), and checks that it
# runs:
#   - the daemon sidecar ships inside the app, built for this Mac
#   - the app starts its daemon, which listens on loopback
#   - the app is still alive after a while
#   - quitting the app leaves no daemon behind
# Leaves a screenshot in the output folder.
#
# Usage: scripts/apple/mac-check.sh [output folder]   (default: mac-check/)
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
out="${1:-$ROOT/mac-check}"
mkdir -p "$out"
"$(dirname "$0")/mac-build.sh"
cd "$ROOT"

bundle="${CARGO_TARGET_DIR:-src-tauri/target}/release/bundle"
app="$(find "$bundle/macos" -maxdepth 1 -name '*.app' | head -n 1)"
[ -n "$app" ] || die "no .app under $bundle/macos"
app="$(cd "$(dirname "$app")" && pwd)/$(basename "$app")"
exe="$(plutil -extract CFBundleExecutable raw "$app/Contents/Info.plist")"
id="$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")"

say "what is in the app"
sidecar="$app/Contents/MacOS/openremote-daemon"
[ -x "$sidecar" ] || die "the app carries no daemon sidecar ($sidecar)"
archs="$(lipo -archs "$sidecar")"
grep -qw "$(uname -m)" <<< "$archs" || die "the sidecar is built for $archs, not this Mac ($(uname -m))"
note "$id, $exe, daemon sidecar for $archs"

say "start it as Finder does"
if pgrep -f "$app/Contents/MacOS/$exe" > /dev/null; then
  die "this build of the app is already running: quit it first"
fi
open "$app"
pid=""
for _ in $(seq 1 30); do
  pid="$(pgrep -f "$app/Contents/MacOS/$exe" | head -n 1 || true)"
  [ -n "$pid" ] && break
  sleep 1
done
[ -n "$pid" ] || die "the app did not start"
note "app pid $pid"
daemon=""
for _ in $(seq 1 60); do
  daemon="$(pgrep -f "$sidecar" | head -n 1 || true)"
  if [ -n "$daemon" ] && lsof -nP -a -p "$daemon" -iTCP -sTCP:LISTEN 2> /dev/null | grep -q 127.0.0.1; then
    break
  fi
  daemon=""
  sleep 1
done
[ -n "$daemon" ] || die "the app's daemon never listened on loopback"
lsof -nP -a -p "$daemon" -iTCP -sTCP:LISTEN 2> /dev/null | sed -n '2,$s/^/    /p'
note "daemon pid $daemon"
# Time for the console to draw, and for a late crash to happen.
sleep 20
screencapture -x "$out/mac.png" 2> /dev/null || warn "no screenshot (screen recording not allowed here)"
kill -0 "$pid" 2> /dev/null || die "the app died within 20 seconds of starting"
note "still running after 20 seconds"

say "quit"
osascript -e "tell application id \"$id\" to quit" > /dev/null 2>&1 || true
for _ in $(seq 1 15); do
  kill -0 "$pid" 2> /dev/null || break
  sleep 1
done
if kill -0 "$pid" 2> /dev/null; then
  note "the app stayed open after Quit (it lives in the menu bar): stopping it"
  kill "$pid" 2> /dev/null || true
  sleep 3
fi
left=0
for _ in $(seq 1 15); do
  pgrep -f "$sidecar" > /dev/null || {
    left=0
    break
  }
  left=1
  sleep 1
done
[ "$left" = 0 ] || die "the daemon kept running after the app quit"
note "no daemon left behind"

say "the Mac app starts from Finder, runs its daemon and quits cleanly"
note "screenshot: $out/mac.png"
