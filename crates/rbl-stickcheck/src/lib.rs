//! Reads a finished stick back and says whether a player can play all of it.
//!
//! An export checks its own work while it runs: both libraries agree, every
//! file they name exists. This crate looks at the result afterwards, as the
//! person who takes the stick to a club needs it. [`check_stick`] reads every
//! song again from the drive, compares it with the checksum the export
//! recorded, decodes it to the end, and compares both player libraries with
//! each other and with the files. [`check_songs`] looks at a plain folder of
//! songs before any export, for files that are empty, cut off or not music.
//!
//! Both only read. Nothing here writes to the stick, takes its lock or
//! finishes an interrupted export, so a check is safe at any time.

mod folder;
mod listing;
mod names;
mod players;
mod read;
mod song;
mod stick;
mod work;

use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf};

pub use folder::{check_song, check_songs};
pub use names::{fat_faults, NameFault};
pub use players::{advice, judge, Playable, PLAYERS};
pub use read::export_hash;
pub use song::{inspect, Facts, Fault, Kind, Song};
pub use stick::check_stick;

/// How much a problem matters to somebody about to play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Worth knowing, nothing to do.
    Note,
    /// Plays on some players and not on others, or may sound wrong.
    Warning,
    /// A song or the whole stick will fail, or there is no way to tell.
    Error,
}

/// One thing the check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub level: Level,
    /// A stable name for this kind of problem, for a translation or a button.
    pub code: &'static str,
    /// The file it is about, relative to the folder checked. Empty when it is
    /// about the whole stick.
    pub file: String,
    /// One sentence for a person.
    pub text: String,
}

/// The one answer a check ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Ready,
    ReadyWithWarnings,
    NotReady,
    /// Stopped before everything was looked at, which proves nothing.
    Unfinished,
}

/// What a check looked at and what it found.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub folder: String,
    /// When the export on the stick was made, by its own record.
    pub exported: Option<String>,
    /// Songs the library lists, or music files found in a plain folder.
    pub songs: usize,
    pub playlists: usize,
    pub playlist_entries: usize,
    /// Bytes read back.
    pub bytes: u64,
    /// Songs whose checksum equals the one the export recorded.
    pub songs_as_exported: usize,
    /// Songs compared with the original they were copied from.
    pub songs_like_original: usize,
    /// Songs decoded to the end.
    pub songs_decoded: usize,
    /// Playing time of the songs, in seconds.
    pub music_seconds: u64,
    pub formats: BTreeMap<String, usize>,
    /// Whether the reads asked the system to go to the drive, past its memory.
    pub from_drive: bool,
    pub free_bytes: Option<u64>,
    /// Time spent waiting for the drive, and time altogether.
    pub read_seconds: f64,
    pub seconds: f64,
    pub cancelled: bool,
    pub problems: Vec<Problem>,
}

impl Report {
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        match self.problems.iter().map(|problem| problem.level).max() {
            Some(Level::Error) => Verdict::NotReady,
            _ if self.cancelled => Verdict::Unfinished,
            Some(Level::Warning) => Verdict::ReadyWithWarnings,
            Some(Level::Note) | None => Verdict::Ready,
        }
    }

    pub(crate) fn add(&mut self, level: Level, code: &'static str, file: impl Into<String>, text: impl Into<String>) {
        self.problems.push(Problem { level, code, file: file.into(), text: text.into() });
    }

    /// Worst first, then by file: several songs are looked at at a time, and two reports of one stick should be the same.
    pub(crate) fn sort(&mut self) {
        self.problems.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.file.cmp(&b.file)));
    }
}

/// How far the check has got.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// Where a source recorded in the export can be read now, or `None` when it
/// cannot. An app whose folder moves between updates answers for its own files.
pub type FindSource<'a> = &'a (dyn Fn(&str) -> Option<PathBuf> + Sync);

/// How thorough a check is.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    /// Ask the system for the bytes on the drive and not the copy it may still
    /// have in memory. It is a request, not a promise: what an export has just
    /// written can still be answered from memory, so only a check after the
    /// stick was unplugged and plugged in again proves what the drive holds.
    pub from_drive: bool,
    /// Decode every song to the end. Without it only headers, lengths and
    /// checksums are compared.
    pub decode: bool,
    /// Also read each original again and compare it with the copy.
    pub find_source: Option<FindSource<'a>>,
    /// The stick has been in a player since the export. Players write play
    /// history into the libraries, so a library that differs from the one the
    /// export wrote is then expected and only its contents are judged.
    pub used_since_export: bool,
    /// Songs decoded at the same time; 0 for one per processor core.
    pub workers: usize,
    /// Songs longer than this many bytes are read twice, once for the checksum and once by the decoder, and not held
    /// in memory: several long recordings at once would fill that of a tablet.
    pub hold: u64,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { from_drive: true, decode: true, find_source: None, used_since_export: false, workers: 0, hold: 256 << 20 }
    }
}

impl std::fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("from_drive", &self.from_drive)
            .field("decode", &self.decode)
            .field("find_source", &self.find_source.is_some())
            .field("used_since_export", &self.used_since_export)
            .field("workers", &self.workers)
            .field("hold", &self.hold)
            .finish()
    }
}

/// Milliseconds as a player shows them, `2:31`.
pub(crate) fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// A byte count in the unit a person would use.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} bytes"),
        1_000..=999_999 => format!("{} KB", bytes / 1_000),
        1_000_000..=999_999_999 => format!("{}.{} MB", bytes / 1_000_000, bytes % 1_000_000 / 100_000),
        _ => format!("{}.{} GB", bytes / 1_000_000_000, bytes % 1_000_000_000 / 100_000_000),
    }
}
