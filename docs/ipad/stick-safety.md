# Sticks that play

Two promises stand behind everything here that writes a stick: a stick the app calls finished plays in the club, and a
stick that was pulled out too early can be put right. This page says what keeps them, how that was tested, and what is
still open.

What is here so far is the engine, and the way to a stick: the person picks it once in Apple's dialog, and the app finds
it again (`src-tauri/src/mobile/`). It refuses a folder on a stick, and a stick that is open for reading only. Until a
stick from an iPad has played on a real player, it asks for one that nobody needs.

## What can go wrong

| What | What takes care of it | State |
| --- | --- | --- |
| A song is broken before it goes onto the stick: half a download, an empty file | `rbl-stickcheck songs` | In a terminal. The app checks the songs of "Import Track" and names the broken ones, but not yet those in an imported folder |
| A song or a library is damaged on the stick | `rbl-stickcheck stick`, after the stick was unplugged and plugged in again | In a terminal. The app has only upstream's setting "Verify all files (slower)". It is off at first. With it, the next save starts by comparing every file with the record of the last one. It stops if one differs, and repairs nothing |
| A player does not take a song's format | `rbl-stickcheck` names the players. Upstream's setting "Maximum CDJ compatibility" converts most of these songs. It is off at first, and it copies a WAV above 48 kHz as it is | In the engine |
| The stick is pulled out, or the app is closed, during a save | Upstream's journal, and `half_done.rs` in this fork. The next save to the same stick finishes or undoes the one that was cut off | In the engine. The Sync window says that such a stick needs recovery, but the app does not repair it by itself yet |
| The iPad locks itself during a save, and iPadOS stops the app | `src-tauri/src/mobile/awake.rs` keeps the screen on until the save has ended | In the app. A person can still leave it |

Upstream says "verified" once its two libraries agree with each other and with the files it has just written. It does
not listen to the songs, and it copies a broken original as faithfully as a good one. See [the crate's
README](../../crates/rbl-stickcheck/README.md).

## What a pulled stick holds

A save has three parts.

1. **Prepare.** Everything new goes into a hidden folder on the stick. A stick pulled out now plays the previous
   library.
2. **Swap.** The hidden folder becomes the journal, and its files move to their places one after the other.
3. **Clean up.** The previous files are deleted. A stick pulled out now plays the new library.

A first save has no library to play until the two catalogs are in place, about two thirds to three quarters of the way
through its swap.

Only the swap is delicate. FAT32, the format of nearly every DJ stick, has no move that happens at once.

- **A file can have two names.** The new name is written first, and the old one is erased after it. The system's disk
  check then cuts one of the two to 0 bytes.
- **On a Mac it can have none.** A Mac collects its changes to a folder before it writes them, so the old name can go
  first. One of GitHub's Macs left seven sticks like that.
- **A new folder is not a folder yet.** It gets its name first, and then the two entries that make it one. The disk
  check turns a folder without them into an empty file, and that is in the way of everything that belongs in the folder.

Upstream's recovery does not know these states. It takes the empty name for the file, or it refuses the stick, however
often it is asked.

## What this fork changes

The rules are in `crates/rbl-core/src/durable/half_done.rs`, and `durable.rs` beside it calls them. A few lines in
`crates/rbl-export/src` and in `src-tauri/src/commands.rs` let the next save get past such a stick.

- **The journal records both versions of every file:** their length and date, and a checksum for the catalogs and the
  app's own list. So the recovery can tell a file from its emptied name, and a whole one from one that was cut short.
- **The new library, or else the previous one.** If every new file is there, the recovery finishes the swap. If one is
  lost, it puts the previous library back. If that one is not whole either, it keeps the library that has its catalogs
  and says what is missing. The next save writes that again. So a lost file no longer makes the app refuse a stick for
  good.
- **What others wrote stays.** A player or another program may have used the stick in the meantime. Their files are told
  by the date, because a move does not change it. A wrong clock in the player and another time zone do not matter.
- **All folders are made before the first file moves.** That makes the swap about half as long. If a pull left an empty
  file where one of the library's folders should be, the recovery and every save take it away. They also take away a
  `.db-journal` beside the library that a player has finished with. An empty file outside the library's own folders
  stays.
- **Files are swapped in another order:** new songs first, then the catalogs, removed songs last. A player finds a
  library that plays at far more moments, even if nobody repairs the stick.

**The whole drive is flushed at the end.** Apple's FAT driver for iOS marks a stick as "in use" and takes that mark off
only when the whole drive is flushed, not after a single file (`FATVolume.m`). A stick that keeps the mark is checked and
repaired at the next plug-in, though nothing is wrong with it. So the iPad asks for that flush at the end of every save
and when it lets go of a stick (`crates/rbl-core/src/durable/whole_drive.rs`).

The record is written by the save itself. A save that the official app began has none, and is recovered as well as the
official app does it, no better, but for the folders. The other way round, the official app can give up on a stick that
this fork was saving to. So put a pulled stick back into the app that was writing it.

## How it was tested

**Every single write.** Eight real saves were recorded and played back through a small model of Apple's FAT driver,
written after [its published source](https://github.com/apple-oss-distributions/msdosfs) (msdosfs-788.100.31, the
branches for iOS). The model ends with exactly the files of the real save. The stick was "pulled out" after every single
write, 8,695 times. Then Apple's own disk check repaired it, compiled from the same source without a change and told to
repair everything (`-y`). Then the app's recovery got it.

| Save | Moments in the swap: v1.14.1 → this fork | Something missing if it goes into a player as it is | The app cannot repair it |
| --- | --- | --- | --- |
| Two new songs | 197 → 113 | 4 → 4 | 48 → 0 |
| New cues for a song | 158 → 109 | 10 → 10 | 36 → 0 |
| Two songs taken off | 199 → 115 | 100 → 4 | 48 → 0 |
| Two songs off, two on | 277 → 137 | 180 → 4 | 72 → 0 |
| All of that, a new recording of a song, and a song that moves to another folder | 425 → 201 | 327 → 31 | 117 → 0 |
| The same with covers, long names and accents, like a real library | 511 → 273 | 413 → 31 | 145 → 0 |
| The first save, eight songs onto an empty stick | 358 → 169 | no library yet | 98 → 0 |
| The same with covers, long names and accents | 455 → 251 | no library yet | 128 → 0 |

In 2 of the 31 moments a new recording replaces the old one, in 12 a waveform or cue file is replaced, in 3 a song whose
artist was changed has already moved to its new folder, and in 14 the catalogs are swapped one after the other. Before
and after the swap of an update, no pull left a song or a library missing.

The system's check alone does not finish such a stick. It makes it worse, because it empties one of two names: 31
moments became 47. After the app's recovery it was 0. The first save ends with the whole library, or with none if the
pull came before its swap or during the very first write of it.

**The next save.** Every different stick that a pull in four of these saves can leave, 1,912 of them, got another whole
save. Two of them stopped it for good at first: the folder for the covers had been cut in half. Since that is repaired,
all of them end with a whole library, and nothing of the save that was cut off is left. The test in the repository now
cuts every folder that a save can make: for songs that are new, moved or converted, for waveforms, for covers and for
the XDJ-R1.

**A second pull, during the repair.** Of the sticks that a pull in the swap of the big update leaves, every fifth was
repaired by the app, and that repair was cut after every single write as well, 7,763 times in all. After the next check
and recovery, the whole new library was there every time.

**Random saves.** 90,000 small saves put on, replaced, moved and took off files. Each was cut at a random move, in the
order of an iPad or of a Mac, some once more while they were taken back. Then up to three files were emptied, cut short,
garbled or deleted, and up to two repairs were cut as well. Every time the next save could start. Where there was still
something to repair at the end, the recovery left the best library that could be made of the files and said what was
lost. This test is in the repository (`half_done_tests.rs`), with 1,500 saves.

**A closed app.** With the stick left in, all eight saves were stopped before the first and after every file operation,
at 3,197 points. The recovery always brought back the whole new library or the whole previous one, or none if a first
save had not begun its swap. The official v1.14.1 already did the same with its own version of two of these saves, at
889 points.

Apart from the random saves, these were measurements made once, with programs that are not in this repository. What they
taught is in the tests in `half_done_tests.rs` and `crates/rbl-export/tests/after_a_pull.rs`.

**On a Mac.** `crates/rbl-stickcheck/tests/pulled_stick.rs` does it with Apple's real driver. One of GitHub's Macs saves
to a FAT32 disk image, and the test copies that image again and again while the save runs. Each copy is a pulled stick:
it is plugged in, repaired, saved to once more and checked (`ipad-stick.yml`). An early run found the files that had
lost both names. The last run, with the finished code, had time for 20 copies, 15 of them from the swap:

- 19 came back whole. The app would have refused 6 of them without the list of both versions. In 3 a file had lost its
  name: the app said which one and put the previous library back, and the next save wrote the new one.
- The Mac did not open the twentieth, although it had opened an exact copy of it a few seconds before. That points to
  the machine and not to the stick, but it is not proven. The test now asks the Mac several times, and prints what
  Apple's own check finds if it still says no.

The run before that had the code without its last small fix. Every copy in it came back, but GitHub lost the log that
says how many there were. There is no result with the changed test yet, because GitHub paused the fork's jobs in the
middle of it ([building.md](building.md#when-github-does-not-run-the-jobs)).

## What this does not prove

- Nothing here ran on an iPad or with a real stick yet. Pull a throwaway stick out about twenty times before trusting
  it.
- Everything above assumes that the system checks a pulled stick and repairs what it finds, before the app sees it.
  [Apple's published source](https://github.com/apple-oss-distributions/DiskArbitration) (DiskArbitration-535.0.10) does
  that, also in its parts for iOS: a quick check when the stick is plugged in, then a repair that answers every question
  with yes (`-y`). If the repair fails, it opens the stick for reading only. That was read, not seen on an iPad. In
  Apple's newest FAT code the repair may stay as quick as the check before it. Then it would repair nothing, and the
  stick would open for reading only. That is a suspicion from reading it.
- Without that check most half-done moves show two whole files under two names. On FAT the two can share one place, and
  deleting either could lose both, so the app leaves them alone and asks for the system's check. That may need a
  computer.
- A stick can say that data is written before it is, or damage other data when it loses power. No test on images shows
  that. The stick check after plugging it in again does. The recovery itself compares lengths and dates, and checksums
  only for the catalogs and its own list.
- Nobody knows yet what iPadOS calls a FAT32 stick. "Test This iPad…" in the app will say it. macOS 26 also mounts it
  with Apple's new driver and calls it `msdos`, which is a good sign. If the name is another one on an iPad, saves are
  slower (`staged_sync.rs`), a save can stop with "The destination changed since export started" (`durable.rs`), a file
  over 4 GB is refused later, and the stick check says that the stick is not FAT32, or that it does not know. The name
  then has to go into `FAT_NAMES` in `crates/rbl-core/src/file_system.rs` and into `is_msdos` in `staged_sync.rs`, but
  only if exFAT sticks have another one.
- The recorded saves come from Linux. A Mac also writes small files called `._…` beside others. Only the test on
  GitHub's Mac has them.
- Only a real player proves that a player likes a stick. Load one song in it before the first gig.

## What the app still needs

1. Look for an unfinished save whenever a stick is picked (`rbl_export::recovery_pending`, `recover`), finish it and say
   so. Today the next save does that. Opening the stick under Devices or importing from it repairs it, too, but the app
   does not say so, and which song was lost stands only in its log. Until then the Sync window says that the stick needs
   recovery, the panel under Devices calls it empty, and the app does not eject it.
2. Never a dead end: if that fails, offer to write the stick again from the library on the iPad. If the stick is open
   for reading only, say that a computer has to repair it.
3. Keep a note on the iPad from just before the swap until after the last flush, so that the app can say "this stick is
   not finished, plug it in again" even after it was closed.
4. Show "Do not unplug" with progress until the export call has returned, then "Safe to unplug".
5. Ask for time in the background during a save.
6. After every repair, compare the size of every song with the export's record. Upstream only looks whether it exists.
7. Undo a change that a player did not finish. SQLite leaves a filled `exportLibrary.db-journal` beside the library
   then, and the app stops with "The device has a rollback journal". Until it can, put the stick back into that player,
   or open it in rekordbox.
8. Run the song check for an imported folder, too, and the stick check after the save and once more after the stick was
   plugged in again. Only that last one may say "Ready".

## Before a gig

- Format the stick on a computer: FAT32, with a Master Boot Record.
- Make the first save at home. It is the long one.
- Wait until the app says "Safely ejected." On an iPad, where apps cannot eject, it will say "Safe to unplug".
- Read "Sync complete with warnings." It can mean that songs were left out.
- Unplug the stick, plug it in again and run the check. If it finds damage, the check says what to do. Saving again to
  the same stick does not repair a damaged song: the app trusts its size and date.
- If a stick was pulled out during a save, plug it in and save to it once more, in the same app, before it goes into a
  player. No player repairs it.
- On the way to the club, only add songs or take some off. Pulled out during such a save, a stick still plays at nearly
  every moment. After a new recording, new cues or another artist's name, a song can be unplayable until the stick is
  repaired.
- Copy music onto a stick only with the app, not with the Files app or the Finder. Both let through names that players
  may not find.
- Take a second stick.
