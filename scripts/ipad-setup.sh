#!/usr/bin/env bash
# Gets a Mac ready to build the iPad app. Start it as often as you like: it only does what is still missing, and it
# stops with one instruction when something needs you.
#
#   scripts/ipad-setup.sh
set -euo pipefail
cd "$(dirname "$0")/.."
PATH=$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin # a Terminal window from before an installation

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
if ! xcrun simctl list runtimes | grep -q "^iOS $sdk "; then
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
[ "$(node -p 'process.versions.node.split(".")[0]')" -ge 22 ] || you "Your Node is too old for rbxport:" "brew install node"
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
  until [[ $id =~ ^[A-Za-z][A-Za-z0-9-]*(\.[A-Za-z0-9-]+)+$ ]]; do read -r -p "Identifier: " id; done
  mkdir -p "$(dirname "$config")"
  printf '{ "identifier": "%s", "bundle": { "iOS": { "developmentTeam": "%s" } } }\n' "$id" "$team" > "$config"
fi
done_with "$config"

if [ ! -d "$project/rbxport.xcodeproj" ]; then
  pnpm tauri ios init --ci --skip-targets-install --config "$config"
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

This Mac is ready. The rest needs the iPad:

1. In Xcode > Settings > Accounts, sign in with the Apple account of your team, if you have not.
2. Connect the iPad with a cable, unlock it and tap Trust.
3. On the iPad, switch on Settings > Privacy & Security > Developer Mode, and let it restart. The switch is only there
   after step 2.
4. If your team has never used an iPad, add this one at https://developer.apple.com/account > Devices > +. The number it
   asks for is the identifier in Xcode > Window > Devices and Simulators.
5. Run scripts/ipad-install.sh. It shows the name of your iPad and says how to go on.
EOF
