# rbl-stickcheck

Reads a finished stick back and answers one question: will all of it play?

The export already checks that its two libraries agree. It does not read the songs back, and it copies a broken original
as faithfully as a good one. This crate closes both gaps and changes nothing on the stick.

```
cargo run --release -p rbl-stickcheck -- songs "/path/to/a folder of songs"
cargo run --release -p rbl-stickcheck -- stick "/Volumes/MY STICK"
```

`songs` finds files that are empty, cut off, damaged, not music at all, or named as another format, and leftovers of
downloads, before any export. `stick` checks a stick after the export:

- no export stopped half way, and both libraries open, agree with each other and are the files the export wrote;
- every listed song is on the stick, under exactly that name and size, with the checksum the export recorded, and with
  `--originals` still the same as the original;
- every song decodes to its end;
- its analysis files are there, belong to it, and have the beat grid and the cues the libraries have;
- its format, its name and the stick's file system suit the players.

Unplug the stick and plug it in again before the check. Until then the computer may answer from memory, whatever the
program asks for. After a stick was in a player, add `--used`: players write to the library themselves.

It ends with 0 when nothing is broken, 1 when something will not play, 2 when it could not run. Warnings do not change
that: read them, too. `--json` prints the whole report.

A folder that a cloud service keeps online has to be made available offline first: the check reads every byte.
Recordings above 256 MB are read twice, once for the checksum and once to decode them.

## When it finds something

- A song is broken, and `songs` says the same of the original: replace the original, and save to the stick again. A new
  stick does not help.
- Anything else is missing, damaged or not as the export wrote it: erase the stick or take another one, save to it, and
  check it again. Saving once more to the same stick does not repair it, because the app trusts sizes and dates.

## What the app checks itself

At the end of every save, rbxport compares its two libraries, and the files it has just written. With **Verify all files
(slower)** in Preferences › USB Export, the next save starts by comparing every file on the stick with the record of the
export. It stops when one differs, repairs nothing, and does not notice a song that was broken on the computer already.

Which player takes which format is in `src/players.rs`, collected from the manuals.
