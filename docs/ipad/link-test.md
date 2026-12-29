# Testing PRO DJ LINK without a player

`crates/rbl-link/examples/link_standin.rs` plays the part of a CDJ-3000 on your Mac. It announces itself, opens the
library on the iPad, looks up a song, reads the whole file and shows up in the app as a player that plays it. It only
reads. A real player is still the last word.

## On the Mac

Close rekordbox and rbxport on the Mac first, because they use the same network ports. Run these in Terminal: macOS lets
tools that were started there use the local network.

```sh
cargo run --release -p rbl-link --example link_standin                      # lists the networks
cargo run --release -p rbl-link --example link_standin -- en7               # all checks, about 20 seconds
cargo run --release -p rbl-link --example link_standin -- en7 --load        # waits for a song sent from the iPad
cargo run --release -p rbl-link --example link_standin -- en7 --watch 7200  # a set of two hours
```

Take the network that the iPad is on, too: the same Wi-Fi, but not a guest network, or the adapter with the cable to the
iPad. Then open ☰ > Preferences > PRO DJ LINK in the app and tap Connect to PRO DJ LINK.

## The first evening

1. **Does iPadOS allow it at all?** Apple's documents ask for a permission, `com.apple.developer.networking.multicast`,
   which only the Account Holder of a developer team can request. The published source of iPadOS 26 blocks only multicast
   and 255.255.255.255, and rbxport sends to the network's own address, for example 192.168.1.255. Nobody has reported
   yet what iPadOS 27 does. So try it without the permission. "Seen on the network" has to say PASS.
2. Run the checks on Wi-Fi, then with a cable. Compare the checksum with the song's file.
3. Run `--watch 600`. Switch to another app, lock the iPad, pull the cable out. The printed timeline shows when the iPad
   went quiet and when it was back.

Do not add that permission to the project before Apple has granted it. The app cannot be signed with it.

## What to expect today

- Behind another app, or on a locked iPad, LINK stops within about 30 seconds. iPadOS has no background mode for it.
- It may not come back by itself. One network error ends the announcements for good, while the player still shows as
  connected (`crates/rbl-link/src/beacon.rs`). Until that is fixed, switch LINK off and on again.
- The app shares every file it can read, not just the music (`crates/rbl-link/src/files.rs`). Use it only on a network of
  your own.
- The simulator is no test for this. It [does not support](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)
  iPadOS's check of the local network.
