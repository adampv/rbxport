#!/usr/bin/env bash
# Gets a Mac ready to build the iPad app. Start it as often as you like: it only does what is still missing, and it
# stops with one instruction when something needs you.
#
#   scripts/ipad-setup.sh
set -euo pipefail
cd "$(dirname "$0")/.."
# First rustup's commands, because a Rust from Homebrew cannot build for an iPad. The last two are for a Terminal window
# from before an installation.
PATH=$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/usr/local/opt/rustup/bin:$PATH:/opt/homebrew/bin:/usr/local/bin

config=src-tauri/gen/local.json
project=src-tauri/gen/apple
done_with() { echo "✓ $1"; }
you() { printf '\nThis one needs you. %s\n' "$1"; [ $# = 1 ] || printf '\n    %s\n' "$2"; printf '\nThen start scripts/ipad-setup.sh again.\n'; exit 1; }

[ "$(uname -s)" = Darwin ] || { echo "This needs a Mac." >&2; exit 1; }

if ! xcodebuild -version > /dev/null 2>&1; then
  [ -d /Applications/Xcode.app ] || you "Install Xcode from the App Store and open it once. It is free."
  you "Tell Terminal to use Xcode. It asks for your Mac's password:" "sudo xcode-select --switch /Applications/Xcode.app"
fi
xcodebuild -checkFirstLaunchStatus > /dev/null 2>&1 || you "Open Xcode once and let it finish its own setup, or run this:" "sudo xcodebuild -runFirstLaunch"
done_with "$(xcodebuild -version | head -1)"

sdk=$(xcrun --sdk iphoneos --show-sdk-version)
there=$(xcrun simctl list runtimes) # not in a pipe, because grep stops reading at the first match
if ! grep -q "^iOS $sdk " <<< "$there"; then
  echo "Getting the iPadOS platform from Apple. That is several GB."
  xcodebuild -downloadPlatform iOS
fi
done_with "iPadOS platform $sdk"

command -v brew > /dev/null || you "Install Homebrew, which gets the other tools. This is the line from https://brew.sh:" \
  '/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"'
command -v rustup > /dev/null || you "Install Rust, the language of rbxport's engine. This is the line from https://rustup.rs:" \
  "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
command -v node > /dev/null || brew install node
command -v pnpm > /dev/null || brew install pnpm
command -v pod > /dev/null || brew install cocoapods # Tauri makes no Xcode project without it, although this one has no use for it
node -e 'const [major, minor] = process.versions.node.split("."); process.exit(major > 22 || (major == 22 && minor >= 12) ? 0 : 1)' ||
  you "Your Node is too old: rbxport needs 22.12 or newer. Update it with the tool that installed it. It is $(node --version) at $(command -v node)"
rust=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rustup toolchain install "$rust" --profile minimal
rustup target add --toolchain "$rust" aarch64-apple-ios aarch64-apple-ios-sim
pnpm install --frozen-lockfile
done_with "Homebrew, Rust, Node and rbxport's own parts"

if [ ! -f "$config" ]; then
  echo
  echo "Two questions. The answers stay on this Mac, in $config."
  echo "Your team ID has 10 letters and digits. It is at https://developer.apple.com/account under Membership details."
  team=
  until [[ $team =~ ^[A-Z0-9]{10}$ ]]; do read -r -p "Team ID: " team; team=$(printf '%s' "$team" | tr '[:lower:]' '[:upper:]'); done
  echo "The identifier is the app's hidden name, for example com.yourname.rbexport. Never change it later: to the iPad,"
  echo "another identifier is another app with an empty library."
  id=
  until [[ $id =~ ^[A-Za-z][A-Za-z0-9-]*(\.[A-Za-z][A-Za-z0-9-]*)+$ ]]; do read -r -p "Identifier: " id; done
  mkdir -p "$(dirname "$config")"
  printf '{ "identifier": "%s", "bundle": { "iOS": { "developmentTeam": "%s" } } }\n' "$id" "$team" > "$config"
fi
done_with "$config"

if [ ! -f "$project/rbxport.xcodeproj/project.pbxproj" ]; then
  pnpm tauri ios init --ci --skip-targets-install --config "$config" ||
    you "Read the message above. If it is about the identifier, delete $config and answer again."
fi
pnpm tauri icon src-tauri/icons/icon.png --output src-tauri/gen > /dev/null # rbxport's icon instead of Tauri's
done_with "the Xcode project"

# The iPad starts with the library that is on the Mac. rekordbox notes in its settings when it was moved.
settings="$HOME/Library/Application Support/Pioneer/rekordbox6/rekordbox3.settings"
folder=
[ ! -f "$settings" ] || folder=$(sed -n 's/.*name="masterDbDirectory" val="\([^"]*\)".*/\1/p' "$settings")
library="${folder:-$HOME/Library/Pioneer/rekordbox}/master.db"
echo
if [ -f "$library" ]; then
  # shellcheck disable=SC2012 # the one way that a Mac and Linux share
  echo "The library on this Mac: $(ls -lh "$library" | awk '{ print $5 ", last changed " $6, $7, $8 }')"
else
  echo "No library on this Mac at $library"
fi

cat << 'EOF'

This Mac is ready. The rest needs the iPad, and only once:

1. In Xcode > Settings > Accounts, sign in with the Apple account of your team, if you have not.
2. Connect the iPad with a cable, unlock it and tap Trust.
3. In Xcode, open Xcode > Open Developer Tool > Device Hub, select the iPad and click Pair, if that button is there.
   Before Xcode 27 the window is Window > Devices and Simulators.
4. On the iPad, switch on Settings > Privacy & Security > Developer Mode, and let it restart. Then unlock it, tap Enable
   and enter its passcode. The switch is only there after step 3.
5. Open https://developer.apple.com/account > Devices. If this iPad is not in the list, add it with +. It asks for the
   UDID: select the iPad in the Finder, click the line below its name until the UDID shows up, Control-click it and copy.
6. Run scripts/ipad-install.sh. It shows the name of your iPad and says how to go on.
EOF
