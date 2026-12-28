#!/usr/bin/env bash
# Builds the iPad app, signs it, installs it over the old one and starts it. The library on the iPad stays.
# Needs a Mac that is set up as in docs/ipad/building.md, and the iPad on a cable, unlocked.
#
#   scripts/ipad-install.sh "Name of the iPad"             without a name it lists the devices
#   scripts/ipad-install.sh --debug "Name of the iPad"     a slower app, but the kind that GitHub's Macs build, too
#
# `pnpm tauri ios run` would do the same in one step, but stops with "Couldn't load -exportOptionsPlist" in the
# Tauri version that rbxport uses. Tauri repaired that in 2.12.5.
set -euo pipefail
cd "$(dirname "$0")/.."

config=src-tauri/gen/local.json
stop() { echo "$1" >&2; exit 1; }
[ -f "$config" ] || stop "$config is missing: step 3 in docs/ipad/building.md."
[ -d src-tauri/gen/apple ] || stop "The Xcode project is missing: step 4 in docs/ipad/building.md."
kind=()
if [ "${1-}" = --debug ]; then kind=(--debug); shift; fi
if [ $# -eq 0 ]; then
  xcrun devicectl list devices
  stop "Start this again with the name of the iPad."
fi
id=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["identifier"])' "$config")

# In a final build, Xcode 27 hides the functions of Tauri's Swift parts from Rust, unless there is debug data.
# Tauri repaired that in 2.12.3.
xcode=$(xcodebuild -version | sed -n 's/^Xcode \([0-9]*\).*/\1/p')
if [ "$xcode" -ge 27 ]; then export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only; fi

app=src-tauri/gen/apple/build/arm64/rbxport.ipa
rm -f "$app"
pnpm tauri ios build ${kind[@]+"${kind[@]}"} --export-method debugging --config "$config"
[ -f "$app" ] || stop "The build ended without $app."
xcrun devicectl device install app --device "$1" "$app"
xcrun devicectl device process launch --terminate-existing --device "$1" "$id"
