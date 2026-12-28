#!/usr/bin/env bash
# Starts the iPad app in a new simulated iPad and checks that it runs and shows a page. Needs a Mac.
#
#   scripts/ipad-simulator.sh <rbxport.app> <output folder>
#
# The output folder gets a screenshot, what the app printed, its log files, the system's log of it and any
# crash report, also when the check fails. WAIT sets the seconds between the start and the screenshot.
set -euo pipefail

app=$1 out=$2
mkdir -p "$out"
touch "$out/started"
id=$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")
name=$(plutil -extract CFBundleExecutable raw "$app/Info.plist")

# An 11-inch iPad Pro with the newest iPadOS on this Mac.
read -r runtime device < <(xcrun simctl list runtimes -j | jq -r '
  [.runtimes[] | select(.isAvailable and .platform == "iOS")] | max_by(.version | split(".") | map(tonumber))
  | .identifier + " " + ([.supportedDeviceTypes[] | select(.name | startswith("iPad Pro 11-inch"))] | last | .identifier)')
echo "Using $device with $runtime"
ipad=$(xcrun simctl create "rbxport check" "$device" "$runtime")

collect() {
  xcrun simctl spawn "$ipad" log show --last 15m --style compact --predicate "process == \"$name\"" > "$out/system.log" 2>&1 || true
  if data=$(xcrun simctl get_app_container "$ipad" "$id" data 2> /dev/null); then
    find "$data" -name '*.log*' -type f -exec cp {} "$out/" \; || true
  fi
  # The system writes a crash report a little after the crash.
  sleep "${CRASH_WAIT:-5}"
  find "$HOME/Library/Logs/DiagnosticReports" -name "$name*" -newer "$out/started" -exec cp {} "$out/" \; 2> /dev/null || true
  xcrun simctl delete "$ipad" || true
  rm -f "$out/started" "$out/ipad.bmp"
}
trap collect EXIT

xcrun simctl bootstatus "$ipad" -b # starts it and waits until it is ready
xcrun simctl install "$ipad" "$app"
pid=$(xcrun simctl launch --stdout="$out/stdout.log" --stderr="$out/stderr.log" "$ipad" "$id" | awk '{ print $NF }')
sleep "${WAIT:-30}"
xcrun simctl io "$ipad" screenshot "$out/ipad.png"

if ! kill -0 "$pid" 2> /dev/null; then
  echo "The app started and then stopped. See stderr.log and the crash report."
  exit 1
fi

# A page that failed to load leaves the screen one colour, while the app itself keeps running.
sips -s format bmp "$out/ipad.png" --out "$out/ipad.bmp" > /dev/null
python3 - "$out/ipad.bmp" <<'PY'
import collections, sys
data = open(sys.argv[1], "rb").read()
start, size = int.from_bytes(data[10:14], "little"), int.from_bytes(data[28:30], "little") // 8
pixels = collections.Counter(data[i:i + size] for i in range(start, len(data) - size + 1, size * 7))
share = pixels.most_common(1)[0][1] / sum(pixels.values())
print(f"The app runs. {share:.1%} of the screen has the same colour.")
if share > 0.98:
    sys.exit("The page looks empty. See ipad.png and stderr.log.")
PY
