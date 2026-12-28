# Building the iPad app

The app is built on a Mac. GitHub's Macs do it for every change (`.github/workflows/ipad-build.yml`) and keep a
screenshot, but only your own Mac can sign the app for your iPad.

## The first time

1. Install Xcode from the App Store and open it once. In Xcode > Settings: under Components, get the iPadOS platform;
   under Accounts, sign in with the Apple account that belongs to your developer team.
2. Install [Homebrew](https://brew.sh), [Rust](https://rustup.rs), Node 24 and pnpm. Then, in the project's folder:

   ```sh
   pnpm install --frozen-lockfile
   rustup target add aarch64-apple-ios aarch64-apple-ios-sim
   ```

3. Write `src-tauri/gen/local.json`. Git ignores this file, so it stays on your Mac. The team ID is under Membership
   at developer.apple.com/account. The identifier is yours to choose, but **never change it afterwards**: to the
   iPad, another identifier is another app with an empty library.

   ```json
   { "identifier": "com.example.rbxport", "bundle": { "iOS": { "developmentTeam": "ABCDE12345" } } }
   ```

4. Make the Xcode project. It installs xcodegen, CocoaPods and libimobiledevice through Homebrew.

   ```sh
   pnpm tauri ios init --config src-tauri/gen/local.json
   pnpm tauri icon src-tauri/icons/icon.png --output src-tauri/gen   # rbxport's icon instead of Tauri's
   ```

5. Connect the iPad with a cable, unlock it and tap Trust. Then switch on Settings > Privacy & Security > Developer
   Mode on the iPad and let it restart. The switch appears only once the iPad has been connected to Xcode.

## Every time

```sh
pnpm tauri ios run --release --no-watch --config src-tauri/gen/local.json
```

This builds the app, signs it, installs it over the old one and starts it. The library stays. Do not delete the app
from the iPad to "start clean": that deletes its library, too.

Delete `src-tauri/gen/apple` and repeat step 4 after a change of `bundle` in `tauri.ios.conf.json`, or of Tauri.

**At least once a year** the app has to be installed again, because Apple's permission inside it runs out. On that day
it stops opening, but its data stays. Do it before a trip, not on one.
