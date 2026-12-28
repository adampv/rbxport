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

It ends with 0 when everything plays, 1 when something will not, 2 when it could not run. `--json` prints the whole report.

A folder that a cloud service keeps online has to be made available offline first: the check reads every byte.
Recordings above 256 MB are compared by checksum and not decoded.

Which player takes which format is in `src/players.rs`, collected from the manuals.
