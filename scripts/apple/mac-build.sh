#!/usr/bin/env bash
# Builds the Mac app (.app and .dmg) on this Mac: for this Mac's chip, or for
# Apple silicon and Intel in one with --universal (what the release ships).
#
# Signing:
#   - APPLE_SIGNING_IDENTITY set ("Developer ID Application: <name> (<team>)",
#     see `security find-identity -v -p codesigning`): signed with it, and
#     notarized by Apple when the build also has APPLE_API_ISSUER,
#     APPLE_API_KEY and APPLE_API_KEY_PATH (or APPLE_ID, APPLE_PASSWORD and
#     APPLE_TEAM_ID). That is the build other people can open.
#   - otherwise ad-hoc signed (src-tauri/tauri.macos.conf.json): it opens on
#     the Mac that built it.
#
# Usage: scripts/apple/mac-build.sh [--universal]
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
universal=0
case "${1:-}" in
  --universal) universal=1 ;;
  "") ;;
  *) die "unknown option '$1' (use --universal or nothing)" ;;
esac
need_node_modules
cd "$ROOT"

args=(--bundles app,dmg)
# Where cargo, and so the Tauri bundler, writes.
out="${CARGO_TARGET_DIR:-src-tauri/target}"
mkdir -p src-tauri/binaries
if [ "$universal" = 1 ]; then
  say "the daemon for Apple silicon and Intel"
  rustup target add aarch64-apple-darwin x86_64-apple-darwin > /dev/null
  for t in aarch64-apple-darwin x86_64-apple-darwin; do
    (cd daemon && cargo build -p openremote-daemon -p openremote-cli --locked --release --target "$t")
    for name in openremote-daemon rma-cli; do
      cp "${CARGO_TARGET_DIR:-daemon/target}/$t/release/$name" "src-tauri/binaries/$name-$t"
    done
  done
  for name in openremote-daemon rma-cli; do
    lipo -create -output "src-tauri/binaries/$name-universal-apple-darwin" \
      "src-tauri/binaries/$name-aarch64-apple-darwin" \
      "src-tauri/binaries/$name-x86_64-apple-darwin"
  done
  target=universal-apple-darwin
  args+=(--target "$target")
  bundle="$out/$target/release/bundle"
else
  say "the daemon for this Mac"
  OR_RELEASE=1 node scripts/sync-daemon.mjs
  bundle="$out/release/bundle"
fi

signed=0
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  signed=1
  export APPLE_SIGNING_IDENTITY
  args+=(--config "$(node -e 'console.log(JSON.stringify({ bundle: { macOS: { signingIdentity: process.argv[1] } } }))' "$APPLE_SIGNING_IDENTITY")")
  if [ -n "${APPLE_API_KEY:-}${APPLE_ID:-}" ]; then
    note "signing as $APPLE_SIGNING_IDENTITY, and notarizing"
  else
    warn "signing as $APPLE_SIGNING_IDENTITY without notarizing: other Macs will refuse to open it"
  fi
else
  note "ad-hoc signed: it opens on this Mac (set APPLE_SIGNING_IDENTITY for a build to hand out)"
fi

say "tauri build"
find "$bundle/dmg" -name '*.dmg' -delete 2>/dev/null || true
tauri build "${args[@]}"

app="$(find "$bundle/macos" -maxdepth 1 -name '*.app' | head -n 1)"
dmg="$(find "$bundle/dmg" -maxdepth 1 -name '*.dmg' | head -n 1)"
[ -n "$app" ] && [ -n "$dmg" ] || die "the build made no .app or .dmg under $bundle"

say "checking the signature"
codesign --verify --deep --strict "$app"
codesign -dvv "$app" 2>&1 | grep -E '^(Authority|Signature|TeamIdentifier)=' | head -n 5 | sed 's/^/    /'
if [ "$signed" = 1 ]; then
  spctl --assess --type execute -vv "$app" 2>&1 | sed 's/^/    /' || warn "Gatekeeper does not accept this app yet (not notarized?)"
fi

say "built"
note "$app"
note "$dmg"
note "open it: open \"$app\"   (or open the .dmg and drag RMA to Applications)"
