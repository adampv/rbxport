//! The check of a plain folder of songs, before any export.

use crate::{
    names, players::{advice, judge, Playable}, read::{Reader, Sound}, size, song::Song, work, Level, Options, Progress, Report,
};
use std::{collections::BTreeMap, io, path::{Path, PathBuf}, time::Instant};

/// The endings RBXport imports.
const SONGS: [&str; 9] = ["mp3", "m4a", "aac", "flac", "wav", "aiff", "aif", "ogg", "opus"];

/// Endings that downloads, converters and sync programs leave on a file they
/// did not finish.
const UNFINISHED: [&str; 11] =
    ["___tmp", ".tmp", ".temp", ".part", ".partial", ".crdownload", ".download", ".opdownload", ".filepart", ".!ut", ".icloud"];

fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or_else(String::new, |(_, extension)| extension.to_lowercase())
}

pub(crate) fn is_song(path: &str) -> bool {
    SONGS.contains(&extension(path).as_str())
}

/// A file whose name says it is a song nobody finished writing.
fn is_unfinished(name: &str) -> bool {
    let name = name.to_lowercase();
    UNFINISHED.iter().any(|ending| {
        name.strip_suffix(ending).is_some_and(|rest| SONGS.iter().any(|song| rest.ends_with(&format!(".{song}"))) || *ending == "___tmp")
    })
}

struct Found {
    path: PathBuf,
    /// Relative to the folder checked, with `/` on every system.
    file: String,
    size: u64,
}

/// Every file below `root`, in order of name.
fn walk(root: &Path, report: &mut Report) -> Vec<Found> {
    let mut found = Vec::new();
    let mut folders = vec![(root.to_owned(), String::new())];
    while let Some((folder, relative)) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                report.add(Level::Error, "unreadable", relative, format!("This folder cannot be read: {error}."));
                continue;
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let file = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
            // `metadata` follows a link; a broken one is reported like a file.
            match std::fs::metadata(entry.path()) {
                Ok(meta) if meta.is_dir() => {
                    if !name.starts_with('.') {
                        folders.push((entry.path(), file));
                    }
                }
                Ok(meta) => found.push(Found { path: entry.path(), file, size: meta.len() }),
                Err(error) => report.add(Level::Error, "unreadable", file, format!("This file cannot be read: {error}.")),
            }
        }
    }
    found.sort_by(|a, b| a.file.cmp(&b.file));
    found
}

/// Reads one song and says what is wrong with it.
///
/// # Errors
/// When the file cannot be read to its end.
pub fn check_song(path: &Path, options: &Options<'_>) -> io::Result<Song> {
    Reader::new(options).song(path)?.inspect(&extension(&path.to_string_lossy()), options.decode)
}

/// Reads every song in a folder and says which ones are not worth exporting.
/// `progress` is told after each song and may answer `false` to stop.
#[must_use]
pub fn check_songs(root: &Path, options: &Options<'_>, progress: &mut dyn FnMut(&Progress) -> bool) -> Report {
    let started = Instant::now();
    let mut report = Report { folder: root.to_string_lossy().into_owned(), from_drive: options.from_drive, ..Report::default() };
    if !root.is_dir() {
        report.add(Level::Error, "no-folder", "", "There is no such folder.");
        return report;
    }
    let mut songs = Vec::new();
    for found in walk(root, &mut report) {
        let name = found.file.rsplit('/').next().unwrap_or_default().to_owned();
        if name.starts_with("._") || name == ".DS_Store" {
            continue;
        }
        if is_unfinished(&name) {
            report.add(Level::Warning, "leftover", found.file, format!("A leftover of a download or conversion that did not finish ({}). It is not imported.", size(found.size)));
        } else if is_song(&name) {
            songs.push(found);
        } else if song_in_disguise(&name) {
            report.add(Level::Warning, "leftover", found.file, "Its name ends in a dot or a space after the format, so it is not imported.");
        }
    }
    shared_names(&songs, &mut report);
    report.songs = songs.len();
    let mut state = Progress { total: songs.len(), bytes_total: songs.iter().map(|song| song.size).sum(), ..Progress::default() };
    let mut reader = Reader::new(options);
    let mut same: BTreeMap<(u64, u64), Vec<String>> = BTreeMap::new();
    let jobs = songs.into_iter().map(|found| (reader.song(&found.path), found));
    work::each(jobs, options.workers, |(read, found)| look(read, &found, options.decode), |(file, song, sum, problems)| {
        for (level, code, text) in problems {
            report.add(level, code, file.clone(), text);
        }
        if let Some(song) = song {
            report.songs_decoded += usize::from(song.decoded);
            report.music_seconds += song.facts.found_ms.unwrap_or(0) / 1000;
            *report.formats.entry(song.facts.kind.name().to_owned()).or_default() += 1;
        }
        state.done += 1;
        state.bytes_done += sum.map_or(0, |(size, _)| size);
        if let Some(sum) = sum.filter(|(size, _)| *size > 0) {
            same.entry(sum).or_default().push(file);
        }
        let go_on = progress(&state);
        report.cancelled |= !go_on;
        go_on
    });
    for mut files in same.into_values().filter(|files| files.len() > 1) {
        files.sort();
        let first = files.remove(0);
        report.add(Level::Note, "same-song", first, format!("The same file is here {} times, also as {}.", files.len() + 1, files.join(", ")));
    }
    report.bytes = reader.bytes;
    report.read_seconds = reader.waited.as_secs_f64();
    report.seconds = started.elapsed().as_secs_f64();
    report.sort();
    report
}

/// `song.mp3.` and `song.mp3 `, which no program takes for a song.
fn song_in_disguise(name: &str) -> bool {
    let bare = name.trim_end_matches(['.', ' ']);
    bare != name && is_song(bare)
}

/// Names a FAT32 stick cannot tell apart, in one folder.
fn shared_names(songs: &[Found], report: &mut Report) {
    let mut keys: BTreeMap<String, &str> = BTreeMap::new();
    for song in songs {
        if let Some(other) = keys.insert(names::key(&song.file), &song.file) {
            report.add(Level::Note, "name-shared", song.file.clone(), format!("Only capitals or accents tell its name from {other}. RBXport gives one of them a number on the stick."));
        }
    }
}

type Answer = (String, Option<Song>, Option<(u64, u64)>, Vec<(Level, &'static str, String)>);

fn look(read: io::Result<Sound>, found: &Found, decode: bool) -> Answer {
    let mut problems = Vec::new();
    let name = found.file.rsplit('/').next().unwrap_or_default();
    let changed: Vec<_> = names::fat_faults(name).into_iter().map(|fault| fault.to_string()).collect();
    if !changed.is_empty() {
        problems.push((Level::Note, "name-changes", format!("Its name has {}, which RBXport changes on the stick. The song plays all the same.", changed.join(" and "))));
    }
    if found.size > rbl_core::file_system::FAT_MAX_FILE_BYTES {
        problems.push((Level::Error, "too-big", format!("At {} it does not fit on a FAT32 stick, which takes files below 4.3 GB.", size(found.size))));
    }
    let sound = match read {
        Ok(sound) => sound,
        Err(error) => {
            problems.push((Level::Error, "unreadable", format!("It cannot be read: {error}.")));
            return (found.file.clone(), None, None, problems);
        }
    };
    let sum = (sound.size(), sound.sum());
    let song = match sound.inspect(&extension(name), decode) {
        Ok(song) => song,
        Err(error) => {
            problems.push((Level::Error, "unreadable", format!("It cannot be read: {error}.")));
            return (found.file.clone(), None, Some(sum), problems);
        }
    };
    problems.extend(song.faults.iter().map(|fault| (fault.level, fault.code, fault.text.clone())));
    match judge(&song.facts) {
        Playable::Everywhere => {}
        Playable::NotOn(players) => problems.push((
            Level::Note, "not-on-every-player",
            format!("{} at {} Hz is not played by {}. {}", song.facts.kind.name(), song.facts.rate, players.join(", "), advice(&song.facts)),
        )),
        Playable::Nowhere(why) => {
            if !song.faults.iter().any(|fault| matches!(fault.code, "empty" | "not-music")) {
                problems.push((Level::Warning, "unplayable-format", format!("{why} {}", advice(&song.facts))));
            }
        }
    }
    (found.file.clone(), Some(song), Some(sum), problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers_are_told_from_songs() {
        assert!(is_song("a/b.MP3") && is_song("x.aif"));
        assert!(!is_song("cover.jpg") && !is_song("mp3"));
        assert!(is_unfinished("song.wav___tmp") && is_unfinished("song.mp3.crdownload") && is_unfinished("Song.FLAC.part"));
        assert!(!is_unfinished("notes.tmp") && !is_unfinished("song.mp3"));
        assert!(song_in_disguise("song.mp3 ") && song_in_disguise("song.mp3."));
        assert!(!song_in_disguise("song.mp3") && !song_in_disguise("etc..."));
    }
}
