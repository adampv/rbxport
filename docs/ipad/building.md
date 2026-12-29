# Building the iPad app

The app is built on a Mac. One of GitHub's Macs does it for every pull request into `ipad`
(`.github/workflows/ipad-build.yml`) and keeps a screenshot, but only your own Mac can sign the app for your iPad.

## The first time

1. Install Xcode from the App Store and open it once. In Xcode > Settings: under Components, get the iPadOS platform;
   under Accounts, sign in with the Apple account that belongs to your developer team.
2. Install [Homebrew](https://brew.sh), [Rust](https://rustup.rs), Node 24 and pnpm. Then, in the project's folder:

   ```sh
   pnpm install --frozen-lockfile
   rustup target add aarch64-apple-ios aarch64-apple-ios-sim
   ```

3. Write `src-tauri/gen/local.json`. Git ignores this file, so it stays on your Mac. The team ID is under Membership at
   developer.apple.com/account. The identifier is yours to choose, but **never change it afterwards**: to the iPad,
   another identifier is another app with an empty library.

   ```json
   { "identifier": "com.example.rbxport", "bundle": { "iOS": { "developmentTeam": "ABCDE12345" } } }
   ```

4. Make the Xcode project. It installs xcodegen, CocoaPods and libimobiledevice through Homebrew.

   ```sh
   pnpm tauri ios init --config src-tauri/gen/local.json
   pnpm tauri icon src-tauri/icons/icon.png --output src-tauri/gen   # rbxport's icon instead of Tauri's
   ```

5. Connect the iPad with a cable, unlock it and tap Trust. Then switch on Settings > Privacy & Security > Developer Mode
   on the iPad and let it restart. The switch appears only once the iPad has been connected to Xcode.

6. Tell Apple about the iPad, if the team has never used one: developer.apple.com/account > Devices > +. The number it
   asks for is the identifier in Xcode > Window > Devices and Simulators. Without a device in the team, the first build
   stops because there is nothing to sign for.

## Every time

```sh
scripts/ipad-install.sh "Name of the iPad"
```

This builds the app, signs it, installs it over the old one and starts it. The library stays. Do not delete the app from
the iPad to "start clean": that deletes its library, too. Without a name, the script lists the devices it sees.

Nobody has put this app on a real iPad yet. If the script stops, try `scripts/ipad-install.sh --debug` with the same
name. That app is slower, but it is the kind that GitHub's Macs have built already. If that stops too, open
`src-tauri/gen/apple/rbxport.xcodeproj` once: Xcode explains problems with accounts and certificates better than the
command line does.

Delete `src-tauri/gen/apple` and repeat step 4 after a change of `bundle` in `tauri.ios.conf.json`, or of Tauri.

**At least once a year** the app has to be installed again, because Apple's permission inside it runs out. On that day
it stops opening, but its data stays. Do it before a trip, not on one.

## When GitHub does not run the jobs

**"cancelled" without a single step.** GitHub drops a job when none of its Macs is free for 15 minutes. Nothing is wrong
with the code. "Re-run failed jobs" on the run's page tries again.

**"repository invocation blocked".** GitHub's machines are free for public repositories, but not without limit: [its
terms](https://docs.github.com/en/site-policy/github-terms/github-terms-for-additional-products-and-features#actions)
let it restrict excessive use. On 29 December 2026 it stopped every job of this fork, after about 14 hours of Mac jobs
in a day and a half, 10 of them for stick tests. The Actions page then said: "Workflows are not currently being run on
this fork due to the scale of GitHub Actions usage. A repository maintainer can choose to re-enable these." Nothing in
the repository is lost by that, and your own Mac can still build the app. Since then a Mac works only for a pull request
into `ipad` and when it is started by hand. Keep it that way, or the pause comes back.
