#!/usr/bin/env bash
# Builds the iPhone app and runs it on a connected iPhone (or a simulator),
# with the console bundled in, as it ships: no dev server for the phone to
# reach over the network.
#
# The phone: connected by cable (or paired over Wi-Fi in Xcode), unlocked,
# this Mac trusted, and Developer Mode on (Settings > Privacy & Security >
# Developer Mode; the phone restarts). The first launch of a build signed by
# a personal team also needs Settings > General > VPN & Device Management >
# trust the developer.
#
# Usage: scripts/apple/ios-run.sh [store|dev] [device name]
#   With no device name the Tauri CLI lists what is connected and asks.
#   `xcrun devicectl list devices` shows the names.
set -euo pipefail
. "$(dirname "$0")/lib.sh"

need_mac
mode="${1:-store}"
device="${2:-}"
set_mode "$mode"
need_team
"$(dirname "$0")/ios-prepare.sh" "$mode"

say "tauri ios run ($IDENTIFIER)"
if [ -n "$device" ]; then
  tauri ios run "$device" ${CONFIG_ARGS[@]+"${CONFIG_ARGS[@]}"}
else
  tauri ios run ${CONFIG_ARGS[@]+"${CONFIG_ARGS[@]}"}
fi
