#!/usr/bin/env bash
# Checks this Mac for what building RMA's Mac and iPhone apps needs, and with
# --fix installs the parts that need no decision (Rust targets, CocoaPods,
# XcodeGen, the console's packages). Xcode itself comes from the App Store.
#
# Usage: scripts/apple/doctor.sh [--fix]
set -uo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
fix=0
[ "${1:-}" = --fix ] && fix=1
problems=0
ok() { printf '  \033[32mok\033[0m   %s\n' "$*"; }
bad() {
  printf '  \033[31mfix\033[0m  %s\n' "$*"
  problems=$((problems + 1))
}
hint() { printf '       %s\n' "$*"; }

say "macOS"
ok "macOS $(sw_vers -productVersion) on $(uname -m)"

say "Xcode"
dev="$(xcode-select -p 2>/dev/null || true)"
if [ -z "$dev" ] || [[ "$dev" == *CommandLineTools* ]]; then
  bad "Xcode is not the selected developer directory (${dev:-none})"
  hint "install Xcode from the App Store, open it once, then:"
  hint "sudo xcode-select -s /Applications/Xcode.app/Contents/Developer"
else
  ok "$(xcodebuild -version 2>/dev/null | paste -sd ' ' -) at $dev"
  if ! xcodebuild -checkFirstLaunchStatus > /dev/null 2>&1; then
    bad "Xcode's first-launch setup has not run"
    hint "sudo xcodebuild -runFirstLaunch   (and accept the license: sudo xcodebuild -license accept)"
  fi
  if xcrun --sdk iphoneos --show-sdk-path > /dev/null 2>&1; then
    ok "iOS SDK $(xcrun --sdk iphoneos --show-sdk-version 2>/dev/null)"
  else
    bad "no iOS SDK: Xcode > Settings > Components, install the iOS platform"
  fi
fi

say "Homebrew, CocoaPods, XcodeGen"
if command -v brew > /dev/null; then
  ok "Homebrew $(brew --version | head -n 1 | awk '{print $2}')"
  for tool in cocoapods:pod xcodegen:xcodegen; do
    formula="${tool%%:*}"
    bin="${tool##*:}"
    if command -v "$bin" > /dev/null; then
      ok "$formula"
    elif [ "$fix" = 1 ]; then
      brew install "$formula" && ok "$formula (installed)"
    else
      bad "$formula is missing (brew install $formula)"
    fi
  done
else
  bad "Homebrew is missing: https://brew.sh"
fi

say "Node"
if command -v node > /dev/null; then
  major="$(node -p 'process.versions.node.split(".")[0]')"
  if [ "$major" -ge 20 ]; then ok "node $(node -v)"; else bad "node $(node -v) is old: install the LTS (brew install node)"; fi
else
  bad "node is missing (brew install node)"
fi
if [ -d "$ROOT/node_modules/@tauri-apps/cli" ]; then
  ok "the console's packages"
elif [ "$fix" = 1 ] && command -v npm > /dev/null; then
  (cd "$ROOT" && npm ci --no-audit --no-fund) && ok "the console's packages (installed)"
else
  bad "the console's packages are not installed (npm ci)"
fi

say "Rust"
if command -v rustup > /dev/null; then
  ok "$(rustc --version 2>/dev/null)"
  # swift-rs needs llvm-objcopy to export Swift callbacks in iOS release builds.
  xcode_major="$(xcodebuild -version 2>/dev/null | awk '/^Xcode / {print int($2)}')"
  if [ "${xcode_major:-0}" -ge 27 ]; then
    host="$(rustc -vV | sed -n 's/^host: //p')"
    if [ -x "$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-objcopy" ]; then
      ok "llvm-tools"
    elif [ "$fix" = 1 ] && rustup component add llvm-tools; then
      ok "llvm-tools (installed)"
    else
      bad "llvm-tools is missing (rustup component add llvm-tools)"
    fi
  fi
  installed="$(rustup target list --installed)"
  for t in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin x86_64-apple-darwin; do
    if grep -qx "$t" <<< "$installed"; then
      ok "target $t"
    elif [ "$fix" = 1 ]; then
      rustup target add "$t" > /dev/null && ok "target $t (installed)"
    else
      bad "target $t is missing (rustup target add $t)"
    fi
  done
else
  bad "rustup is missing: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
fi

say "signing"
idents="$(security find-identity -v -p codesigning 2>/dev/null | grep -E '"(Apple Development|Apple Distribution|Developer ID Application)' || true)"
if [ -n "$idents" ]; then
  printf '%s\n' "$idents" | sed 's/^ *[0-9]*) [0-9A-F]* /       /'
  ok "signing identities found"
else
  bad "no signing identity: Xcode > Settings > Accounts, add an Apple ID, Manage Certificates > + > Apple Development"
fi
detect_team > /dev/null
if [ -n "$APPLE_DEVELOPMENT_TEAM" ]; then ok "team $APPLE_DEVELOPMENT_TEAM"; fi

say "iPhone"
if command -v xcrun > /dev/null && xcrun devicectl list devices > /dev/null 2>&1; then
  phones="$(xcrun devicectl list devices 2>/dev/null | grep -i iphone || true)"
  if [ -n "$phones" ]; then
    printf '%s\n' "$phones" | sed 's/^/       /'
    ok "an iPhone is paired"
  else
    hint "no iPhone yet: connect it by cable, unlock it and tap Trust"
  fi
fi
hint "on the iPhone: Settings > Privacy & Security > Developer Mode on (it restarts)"

echo
if [ "$problems" -eq 0 ]; then
  say "ready"
else
  say "$problems thing(s) to fix above"
  [ "$fix" = 1 ] || note "scripts/apple/doctor.sh --fix installs the ones that need no decision"
  exit 1
fi
