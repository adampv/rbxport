//! The check of a finished stick.

mod analysis;
mod library;

use crate::{
    listing::NamesOnStick, names, players::{judge, Playable}, read::{export_hash_of, Reader, Sound}, size,
    song::{self, Song}, work, Level, Options, Problem, Progress, Report,
};
use library::{Library, Listed};
use rbl_core::file_system::FileSystem;
use rbl_export::ManifestTrack;
use std::{collections::{BTreeMap, BTreeSet}, io, path::{Path, PathBuf}, time::Instant};

/// Free space below this leaves a player little room for its history.
const LITTLE_SPACE: u64 = 50_000_000;

/// Everything of one song, read from the stick and not looked at yet.
struct Taken {
    listed: Listed,
    record: Option<ManifestTrack>,
    /// `None` when the song is not on the stick at all.
    song: Option<io::Result<Sound>>,
    analysis: Vec<(&'static str, io::Result<Vec<u8>>)>,
    source: Option<PathBuf>,
    /// Cues of this song in `exportLibrary.db`: slot and time in milliseconds.
    cues: Vec<(i64, i64)>,
}

/// What a decoder thread found out about it.
#[derive(Default)]
struct Looked {
    problems: Vec<Problem>,
    song: Option<Song>,
    bytes: u64,
    as_exported: bool,
    like_original: bool,
}

/// Reads a whole stick back and judges it. `progress` is told after each song
/// and may answer `false` to stop.
///
/// `root` is only read. The libraries are parsed from a private copy, because
/// `SQLite` would otherwise make files next to them.
#[must_use]
pub fn check_stick(root: &Path, options: &Options<'_>, progress: &mut dyn FnMut(&Progress) -> bool) -> Report {
    let started = Instant::now();
    let mut report = Report { folder: root.to_string_lossy().into_owned(), from_drive: options.from_drive, ..Report::default() };
    let mut reader = Reader::new(options.from_drive);
    if !root.is_dir() {
        report.add(Level::Error, "no-stick", "", "There is no such folder. Is the stick still plugged in?");
        return report;
    }
    // Before anything else: a half finished export makes every other answer
    // meaningless, and only the next sync may finish it.
    if rbl_export::recovery_pending(root) {
        report.add(Level::Error, "unfinished-export", "", "An export to this stick was interrupted and not finished yet. Sync it once more, wait until it is ejected, and check it again.");
    }
    // The old library stays valid while an export copies, so a stick whose
    // last export stopped there would look perfect, without the new songs.
    let stopped = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().starts_with(".rbxport-staging-");
    if std::fs::read_dir(root).into_iter().flatten().flatten().any(|entry| stopped(&entry)) {
        report.add(Level::Error, "stopped-export", "", "The work folder of an export is still here. That export stopped before it was finished, and then the stick holds the one before it, or it could not clean up. Sync once more: when nothing is missing, that takes seconds.");
    }
    volume(root, &mut report);
    let names = NamesOnStick::read(root, &mut report);
    if let Some(library) = library::read(root, options, &mut reader, &mut report) {
        report.exported = library.record.as_ref().map(|record| record.written.clone());
        report.songs = library.songs.len();
        report.playlists = library.playlists;
        report.playlist_entries = library.playlist_entries;
        songs(root, options, &library, &names, &mut reader, &mut report, progress);
        left_over(&library, &names, &mut report);
    }
    report.bytes = reader.bytes;
    report.read_seconds = reader.waited.as_secs_f64();
    report.seconds = started.elapsed().as_secs_f64();
    report.sort();
    report
}

fn volume(root: &Path, report: &mut Report) {
    let bridge = |name: &str| matches!(name, "lifs" | "0x65735546");
    match rbl_core::file_system::of(root) {
        FileSystem::Fat => {}
        FileSystem::Other(name) if !bridge(&name) => {
            report.add(Level::Warning, "not-fat32", "", format!("The stick is not FAT32 (the system calls it {name}). FAT32 is the format every player reads; exFAT needs a newer one."));
        }
        // The name of a file system bridge says nothing about the stick.
        _ => report.add(Level::Note, "format-unknown", "", "The system does not say what format the stick has. FAT32 is the one every player reads; exFAT needs a newer one."),
    }
    report.free_bytes = fs2::available_space(root).ok();
    if let Some(free) = report.free_bytes.filter(|free| *free < LITTLE_SPACE) {
        report.add(Level::Warning, "full", "", format!("Only {} are free. A player needs some room for its play history.", size(free)));
    }
}

fn songs(
    root: &Path, options: &Options<'_>, library: &Library, names: &NamesOnStick, reader: &mut Reader, report: &mut Report,
    progress: &mut dyn FnMut(&Progress) -> bool,
) {
    let records: BTreeMap<&str, &ManifestTrack> = library.record.iter().flat_map(|record| &record.tracks).map(|track| (track.audio.as_str(), track)).collect();
    let mut state = Progress { total: library.songs.len(), bytes_total: library.songs.iter().map(|song| song.size).sum(), ..Progress::default() };
    let mut places = BTreeSet::new();
    let mut listing = Vec::new();
    for song in &library.songs {
        if !places.insert(names::key(&song.path)) {
            report.add(Level::Error, "same-file-twice", song.path.clone(), "Two songs in the library point at this one file.");
        }
        listing.push((song, names.find(&song.path, report)));
    }
    let jobs = listing.into_iter().map(|(listed, found)| {
        let record = records.get(listed.path.as_str()).map(|record| (*record).clone());
        let analysis = analysis::read(root, listed, record.as_ref(), reader);
        Taken {
            song: found.map(|path| reader.song(&path)),
            analysis,
            source: record.as_ref().filter(|record| !record.in_place).and_then(|record| options.find_source.and_then(|find| find(&record.source))),
            cues: library.cues.get(&listed.id).cloned().unwrap_or_default(),
            listed: listed.clone(),
            record,
        }
    });
    work::each(jobs, options.workers, |taken| look(taken, options.decode), |looked| {
        report.problems.extend(looked.problems);
        report.songs_as_exported += usize::from(looked.as_exported);
        report.songs_like_original += usize::from(looked.like_original);
        if let Some(song) = looked.song {
            report.songs_decoded += usize::from(song.decoded);
            report.music_seconds += song.facts.found_ms.unwrap_or(0) / 1000;
            *report.formats.entry(song.facts.kind.name().to_owned()).or_default() += 1;
        }
        state.done += 1;
        state.bytes_done += looked.bytes;
        let go_on = progress(&state);
        report.cancelled |= !go_on;
        go_on
    });
}

/// Judges one song. Runs on a decoder thread, away from the drive.
fn look(taken: Taken, decode: bool) -> Looked {
    let Taken { listed, record, song, analysis, source, cues } = taken;
    let mut looked = Looked::default();
    let file = listed.path.trim_start_matches('/').to_owned();
    let mut found_ms = None;
    match song {
        None => add(&mut looked, Level::Error, "missing-song", &file, "The library lists this song, but it is not on the stick.".into()),
        Some(Err(error)) => add(&mut looked, Level::Error, "unreadable", &file, format!("The stick does not give this file back: {error}.")),
        Some(Ok(sound)) => {
            looked.bytes = sound.size();
            if listed.size != sound.size() {
                add(&mut looked, Level::Error, "wrong-size", &file, format!("The library says {}, the stick holds {}.", size(listed.size), size(sound.size())));
            }
            let hash = sound.sum();
            // A song the export found on the stick and left alone has no record.
            if let Some(record) = record.as_ref().filter(|record| record.audio_hash != 0 && !record.in_place) {
                looked.as_exported = hash == record.audio_hash;
                if !looked.as_exported {
                    add(&mut looked, Level::Error, "changed-song", &file, "Its contents are not what the export copied. The stick has damaged it or something else wrote to it.".into());
                }
            }
            if let Some(source) = source {
                like_original(&mut looked, &file, hash, record.as_ref(), &source);
            }
            match sound {
                Sound::Whole(bytes) => found_ms = whole(&mut looked, &listed, &file, bytes, decode),
                Sound::Sum { size: held, .. } => add(&mut looked, Level::Note, "not-decoded", &file, format!("At {} it was compared by its checksum only.", size(held))),
            }
        }
    }
    analysis::look(&listed, record.as_ref(), analysis, &cues, found_ms, &mut looked.problems);
    looked
}

/// Listens to a song. Answers its length in milliseconds when it is whole.
fn whole(looked: &mut Looked, listed: &Listed, file: &str, bytes: Vec<u8>, decode: bool) -> Option<u64> {
    let extension = file.rsplit_once('.').map_or("", |(_, extension)| extension);
    let song = song::inspect(bytes, extension, decode);
    for fault in &song.faults {
        add(looked, fault.level, fault.code, file, fault.text.clone());
    }
    match judge(&song.facts) {
        Playable::Everywhere => {}
        Playable::NotOn(players) => add(looked, Level::Warning, "not-on-every-player", file, format!("{} at {} Hz is not played by {}.", song.facts.kind.name(), song.facts.rate, players.join(", "))),
        Playable::Nowhere(why) => {
            if !song.faults.iter().any(|fault| matches!(fault.code, "empty" | "not-music")) {
                add(looked, Level::Error, "unplayable-format", file, why);
            }
        }
    }
    if listed.rate != 0 && song.facts.rate != 0 && listed.rate != song.facts.rate {
        add(looked, Level::Warning, "wrong-rate", file, format!("The library says {} Hz, the file is {} Hz.", listed.rate, song.facts.rate));
    }
    let found_ms = song.facts.found_ms.filter(|_| !song.faults.iter().any(|fault| fault.level == Level::Error));
    if let Some(found) = found_ms {
        let listed_ms = u64::from(listed.seconds) * 1000;
        if listed_ms != 0 && listed_ms.abs_diff(found) > 3000 {
            add(looked, Level::Warning, "wrong-length", file, format!("The library says {}, the song is {} long.", crate::clock(listed_ms), crate::clock(found)));
        }
    }
    looked.song = Some(song);
    found_ms
}

fn like_original(looked: &mut Looked, file: &str, hash: u64, record: Option<&ManifestTrack>, source: &Path) {
    // A converted song is compared through the checksum of what it was made from.
    let expected = record.filter(|record| !record.conversion.is_empty()).map_or(hash, |record| record.conversion_source_hash);
    match export_hash_of(source) {
        Ok(original) if original == expected => looked.like_original = true,
        Ok(_) => add(looked, Level::Warning, "original-differs", file, "The original on this computer is different now. Sync again if that change was meant.".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => add(looked, Level::Note, "original-unreadable", file, format!("The original cannot be read to compare it: {error}.")),
    }
}

fn add(looked: &mut Looked, level: Level, code: &'static str, file: &str, text: String) {
    looked.problems.push(Problem { level, code, file: file.to_owned(), text });
}

/// Songs on the stick that no library lists.
fn left_over(library: &Library, names: &NamesOnStick, report: &mut Report) {
    let listed: BTreeSet<_> = library.songs.iter().map(|song| names::key(&song.path)).collect();
    let extra: Vec<_> = names.songs().filter(|(path, _)| !listed.contains(&names::key(path))).collect();
    if let Some((first, _)) = extra.first() {
        let bytes: u64 = extra.iter().map(|(_, size)| size).sum();
        report.add(Level::Note, "not-in-library", first.trim_start_matches('/'), format!("{} music files ({}) are on the stick but in no library, so a player only shows them when browsing folders. This is one.", extra.len(), size(bytes)));
    }
}
