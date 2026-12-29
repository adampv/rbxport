# rbxport for iPad (unofficial, in progress)

This fork is an attempt to run [rbxport](https://github.com/chrisle/rbxport), a DJ library manager that
prepares USB sticks for CDJ players, on an iPad.

**There is nothing to install yet.** The app has not run on a real iPad. For a Mac, Windows or Linux
computer, use [the original project](https://github.com/chrisle/rbxport). This fork is not made or
supported by its authors, so please do not send them iPad problems.

## How it works

It is the same program, not a rewrite. rbxport is a web-style interface on top of a Rust engine, joined by
Tauri, and Tauri also builds iPad apps. This fork adds a thin iPad layer next to upstream's code. That is
what lets every new rbxport release be merged in.

| Branch | What it is |
| --- | --- |
| `main` | A copy of upstream's `main`. Nobody edits it, and the update job does not need it. |
| `ipad` | The iPad version |
| `draft/...` | iPad work that still has to be tried on a real iPad |
| `sync/v...` | A short-lived branch that merges one upstream release |

## What is here

| Piece | Where |
| --- | --- |
| Touch, menu button and iPad sizes | `src/ipad/`, `vite.ipad.config.ts` |
| Choosing sticks, folders and songs in Apple's dialog | `src-tauri/src/mobile/` |
| "Test This iPad": tries what no document says | `src/ipad/trial.ts`, `src-tauri/src/mobile/trial.rs` |
| Starting without desktop windows and menus | `src-tauri/src/mobile/`, `src-tauri/tauri.ios.conf.json` |
| Finding songs again after an app update | `crates/rbl-db/src/app_folder.rs` |
| The list of picked USB drives | `crates/rbl-devices/src/ipad.rs` |
| Repair of a stick that was pulled out during a save | `crates/rbl-core/src/durable/half_done.rs` |
| Check of a finished stick: will every song on it play? Also runs on a computer today | `crates/rbl-stickcheck/` |
| A stand-in player, to try PRO DJ LINK without one | `crates/rbl-link/examples/link_standin.rs` |
| Two scripts that get a Mac ready and put the app on an iPad | `scripts/ipad-setup.sh`, `scripts/ipad-install.sh` |
| Build on GitHub's Macs, with a start in a simulated iPad | `.github/workflows/ipad-build.yml` |
| Daily look for a new upstream release, offered as a pull request with a report | `.github/workflows/ipad-update.yml` |

- [Rules for iPad code](../docs/ipad/README.md)
- [Building the app and putting it on your own iPad](../docs/ipad/building.md)
- [What keeps a USB stick whole](../docs/ipad/stick-safety.md)
- [Trying PRO DJ LINK without a player](../docs/ipad/link-test.md)
- [Bringing over an upstream release](../docs/ipad/updating.md)

## Licence

GPL-2.0-or-later, like rbxport itself. See [LICENSING.md](../LICENSING.md). rbxport is by Chris Le and its
contributors.
