# Shared by the scripts in scripts/apple/. Sourced, not run.
#
# Written for the bash that ships with macOS (3.2): no associative arrays,
# and an empty array is expanded as ${a[@]+"${a[@]}"} so `set -u` holds.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
GEN="$ROOT/src-tauri/gen/apple"

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
note() { printf '    %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die() {
  printf '\033[31merror:\033[0m %s\n' "$*" >&2
  exit 1
}

need_mac() {
  [ "$(uname -s)" = Darwin ] || die "this script runs on a Mac: Xcode builds the Apple apps"
}

# The Tauri CLI this checkout pins, never a global one.
tauri() { (cd "$ROOT" && npx --no-install tauri "$@"); }

need_node_modules() {
  if [ ! -d "$ROOT/node_modules/@tauri-apps/cli" ]; then
    say "installing the console's packages (npm ci)"
    (cd "$ROOT" && npm ci --no-audit --no-fund)
  fi
}

# The identity a build runs under.
#   store  space.moreweb.openremote, the App Store app. Needs the team that
#          owns that identifier in App Store Connect.
#   dev    space.moreweb.openremote.dev (src-tauri/tauri.dev.conf.json), for
#          a phone signed by any other team, a free personal team included.
#          Bundle identifiers are unique across all of Apple, so a team that
#          registers the store identifier first takes it from the real one.
set_mode() {
  MODE="${1:-store}"
  case "$MODE" in
    store)
      IDENTIFIER="space.moreweb.openremote"
      CONFIG_ARGS=()
      ;;
    dev)
      IDENTIFIER="space.moreweb.openremote.dev"
      CONFIG_ARGS=(--config "$ROOT/src-tauri/tauri.dev.conf.json")
      ;;
    *) die "unknown mode '$MODE': use store or dev" ;;
  esac
}

# The Apple team that signs: APPLE_DEVELOPMENT_TEAM when set, otherwise the
# team of the first Apple Development certificate in the login keychain
# (Xcode makes one when an Apple ID is added under Settings > Accounts).
# Leaves APPLE_DEVELOPMENT_TEAM empty when there is none.
detect_team() {
  if [ -n "${APPLE_DEVELOPMENT_TEAM:-}" ]; then
    export APPLE_DEVELOPMENT_TEAM
    return 0
  fi
  local subject
  subject="$(security find-certificate -c "Apple Development" -p 2>/dev/null \
    | openssl x509 -noout -subject 2>/dev/null || true)"
  APPLE_DEVELOPMENT_TEAM="$(printf '%s' "$subject" | sed -n 's/.*OU *= *\([A-Z0-9]\{10\}\).*/\1/p' | head -n 1)"
  export APPLE_DEVELOPMENT_TEAM
  if [ -n "$APPLE_DEVELOPMENT_TEAM" ]; then
    note "signing team: $APPLE_DEVELOPMENT_TEAM (from the keychain; set APPLE_DEVELOPMENT_TEAM to pick another)"
  fi
}

need_team() {
  detect_team
  [ -n "$APPLE_DEVELOPMENT_TEAM" ] || die "no Apple team to sign with.
    Open Xcode > Settings > Accounts, add an Apple ID, select its team and
    click Manage Certificates > + > Apple Development. Or set
    APPLE_DEVELOPMENT_TEAM=<10-character team id> and run this again."
}

# The *_iOS folder of the generated project, and the app name before it.
ios_app_dir() {
  local dir
  dir="$(find "$GEN" -maxdepth 1 -type d -name '*_iOS' 2>/dev/null | head -n 1)"
  [ -n "$dir" ] || die "no *_iOS folder in $GEN: run scripts/apple/ios-prepare.sh first"
  printf '%s\n' "$dir"
}
