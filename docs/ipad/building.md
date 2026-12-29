# Building the iPad app

The app is built on a Mac. One of GitHub's Macs does it for every pull request into `ipad`
(`.github/workflows/ipad-build.yml`) and keeps a screenshot, but only your own Mac can sign the app for your iPad.

## The first time

1. Install Xcode from the App Store and open it once. In Xcode > Settings > Accounts, sign in with the Apple account
   that belongs to your developer team.
2. In Terminal, get this project and let its script prepare the Mac:

   ```sh
   git clone --branch ipad https://github.com/adampv/rbxport.git ~/rbxport-ipad
   cd ~/rbxport-ipad
   scripts/ipad-setup.sh
   ```

   It gets Apple's iPadOS platform, Rust, Node, pnpm, CocoaPods and rbxport's own parts, and makes the Xcode project.
   Where it needs you, for Homebrew and Rust for example, it stops with one instruction. Follow it and start the script
   again.

   It asks two questions and keeps the answers in `src-tauri/gen/local.json`, which Git ignores. The **team ID** is
   under Membership details at [developer.apple.com/account](https://developer.apple.com/account). The **identifier** is
   yours to choose, but never change it afterwards: to the iPad, another identifier is another app with an empty
   library. A wrong team ID can be corrected in that file. The name under the icon is something else. It is in
   `src-tauri/Info.ios.plist` and can change at any time.
3. Connect the iPad with a cable, unlock it and tap Trust. In Xcode, open Xcode > Open Developer Tool > Device Hub,
   select the iPad and click Pair, if that button is there. Before Xcode 27 the window is Window > Devices and
   Simulators.
4. On the iPad, switch on Settings > Privacy & Security > Developer Mode, and let it restart. Then unlock it, tap Enable
   and enter its passcode. [Apple](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)
   shows the switch only after step 3.
5. Look for this iPad at [developer.apple.com/account](https://developer.apple.com/account) > Devices. If it is not in
   the list, add it with +. It asks for the UDID: select the iPad in the Finder, click the line below its name until the
   UDID shows up, Control-click it and copy. Do this before the first build. Later, Xcode goes on using a permission
   that does not name this iPad, until you move it away as described [below](#every-time).

## Every time

```sh
scripts/ipad-install.sh "Name of the iPad"
```

This builds the app, signs it, installs it over the old one and starts it. The library stays. Do not delete the app from
the iPad to "start clean": that deletes its library, too. Without a name, the script lists the devices it sees. After a
`git pull`, run `scripts/ipad-setup.sh` first, because an update can need new parts.

The build takes much longer than an iPad stays awake. Unlock it when the script asks for that. macOS may ask for your
password, too, before it lets Xcode use your certificate.

Nobody has put this app on a real iPad yet. If the build fails, try `scripts/ipad-install.sh --debug` with the same
name. That app is slower, but it is the kind that GitHub's Macs have built already. If that fails too, open
`src-tauri/gen/apple/rbxport.xcodeproj` once: Xcode explains problems with accounts and certificates better than the
command line does.

Delete `src-tauri/gen/apple` and run `scripts/ipad-setup.sh` again after a change of `bundle` in `tauri.ios.conf.json`,
or of Tauri.

**After a year at most the app stops opening**, because Apple's permission inside it runs out. Its data stays. The
script prints the day. Installing the app again does not move that day by itself: Xcode [uses the same
permission](https://developer.apple.com/help/account/provisioning-profiles/edit-download-or-delete-profiles) until it
has run out. For a new one before a trip, move the files in `~/Library/Developer/Xcode/UserData/Provisioning Profiles`
to another folder (before Xcode 16: `~/Library/MobileDevice/Provisioning Profiles`), install the app again, and look at
the new day.

## The first evening with the iPad

☰ > View > "Test This iPad…" finds out what no document says: whether iPadOS lets the app reserve, rename and flush
files on a stick, what it calls FAT32, how a pulled stick looks, whether the app finds it again, what happens to an app
that sleeps while it holds a stick, how much memory there is, and whether sound and touch work as expected.

You need a USB stick that nobody needs any more and ten songs in the Files app. The test writes only in a folder of its
own and deletes it at the end. Its report names no stick and no song. "Copy Report" puts it on the clipboard, for
whoever works on the app next.

At its first start the app makes an empty library, and iPadOS asks whether it may find devices on the local network.
That is for PRO DJ LINK, so allow it. Songs are analyzed as soon as they are imported. Stay in the app until that is
done, and during a sync: iPadOS stops an app that nobody looks at.

## When GitHub does not run the jobs

**"cancelled" without a single step.** No Mac was free: in this fork, GitHub gave such jobs up after 15 minutes. Nothing
is wrong with the code. "Re-run failed jobs" on the run's page tries again.

**"repository invocation blocked".** GitHub's machines are free for public repositories, but not without limit: [its
terms](https://docs.github.com/en/site-policy/github-terms/github-terms-for-additional-products-and-features#actions)
let it restrict excessive use. On 29 December 2026 it stopped every job of this fork, after almost 13 hours of Mac jobs
on one day, 10 of them for stick tests. The Actions page then said: "Workflows are not currently being run on this fork
due to the scale of GitHub Actions usage. A repository maintainer can choose to re-enable these." Nothing in the
repository is lost by that, and your own Mac can still build the app. Since then a Mac works only for a pull request
into `ipad` and when it is started by hand. Keep it that way, or the pause comes back.
