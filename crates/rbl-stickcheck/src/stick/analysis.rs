//! Waveforms, beat grids and cues: the `ANLZ0000` files of one song.

use super::library::Listed;
use crate::{clock, read::{export_hash, Reader}, Level, Problem};
use rbl_anlz::{Anlz, CueEntry};
use rbl_export::ManifestTrack;
use std::{io, path::Path};

const EXTENSIONS: [&str; 3] = ["DAT", "EXT", "2EX"];

/// Reads the files that are there, and the ones that should be.
pub(super) fn read(root: &Path, listed: &Listed, record: Option<&ManifestTrack>, reader: &mut Reader) -> Vec<(&'static str, io::Result<Vec<u8>>)> {
    if listed.analysis.is_empty() {
        return Vec::new();
    }
    let base = root.join(listed.analysis.trim_start_matches('/'));
    EXTENSIONS.into_iter().filter_map(|extension| {
        let read = reader.read(&base.with_extension(extension));
        let expected = extension == "DAT" || record.is_some_and(|record| record.analysis_extensions.iter().any(|e| e == extension));
        match read {
            Err(error) if error.kind() == io::ErrorKind::NotFound && !expected => None,
            read => Some((extension, read)),
        }
    }).collect()
}

/// `found_ms` is the length of the song, when it is whole.
pub(super) fn look(
    listed: &Listed, record: Option<&ManifestTrack>, files: Vec<(&'static str, io::Result<Vec<u8>>)>, cues: &[(i64, i64)],
    found_ms: Option<u64>, problems: &mut Vec<Problem>,
) {
    let file = listed.path.trim_start_matches('/');
    let mut add = |level, code, text: String| problems.push(Problem { level, code, file: file.to_owned(), text });
    if listed.analysis.is_empty() {
        add(Level::Warning, "no-analysis", "It was never analysed: no waveform, beat grid or cues, and no sync.".into());
        return;
    }
    let (mut dat, mut ext) = (None, None);
    for (extension, read) in files {
        // By its path, because the songs' files are all called the same.
        let its = format!("Its analysis file {}", Path::new(listed.analysis.trim_start_matches('/')).with_extension(extension).display());
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                add(Level::Error, "missing-analysis", format!("{its} is missing from the stick, so waveform, beat grid or cues will not show."));
                continue;
            }
            Err(error) => {
                add(Level::Error, "unreadable", format!("{its} cannot be read back from the stick: {error}."));
                continue;
            }
        };
        let recorded = record.and_then(|record| record.analysis_hashes.get(extension));
        if recorded.is_some_and(|recorded| *recorded != export_hash(&bytes)) {
            add(Level::Error, "changed-analysis", format!("{its} is not what the export wrote."));
        }
        match rbl_anlz::parse(&bytes) {
            Err(error) => add(Level::Error, "damaged-analysis", format!("{its} is damaged: {error}.")),
            Ok(parsed) => {
                if parsed.path().is_some_and(|path| path != listed.path) {
                    add(Level::Error, "wrong-analysis", format!("{its} belongs to another song: {}.", parsed.path().unwrap_or_default()));
                }
                match extension {
                    "DAT" => dat = Some(parsed),
                    "EXT" => ext = Some(parsed),
                    _ => {}
                }
            }
        }
    }
    let Some(dat) = dat else { return };
    grid(&dat, &mut add);
    cue_lists(&dat, ext.as_ref(), cues, found_ms, &mut add);
}

fn grid(dat: &Anlz, add: &mut impl FnMut(Level, &'static str, String)) {
    let beats = dat.beat_grid().unwrap_or_default();
    if beats.is_empty() {
        add(Level::Warning, "no-beat-grid", "It has no beat grid, so sync, quantize and beat jumps do not work.".into());
    } else if beats.windows(2).any(|pair| matches!(pair, [one, next] if next.time_ms <= one.time_ms)) {
        add(Level::Error, "damaged-beat-grid", "The beats of its grid are out of order.".into());
    }
}

/// Older players read the cues in `DAT`, newer ones those in `EXT`. Hot cues A
/// to C and memory cues stand in both.
fn cue_lists(dat: &Anlz, ext: Option<&Anlz>, one: &[(i64, i64)], found_ms: Option<u64>, add: &mut impl FnMut(Level, &'static str, String)) {
    let old = dat.legacy_cue_entries();
    let new = ext.map(Anlz::cue_entries).unwrap_or_default();
    let places = |cues: &[CueEntry]| -> Vec<(u32, u32)> {
        let mut places: Vec<_> = cues.iter().filter(|cue| cue.hot_cue <= 3).map(|cue| (cue.hot_cue, cue.time_ms)).collect();
        places.sort_unstable();
        places.dedup();
        places
    };
    if ext.is_some() && places(&old) != places(&new) {
        add(Level::Warning, "cues-disagree", format!("Older players would show {} cues and newer ones {}.", old.len(), new.len()));
    }
    // Slots D to P are stored one higher than their place, after the active loop.
    let slot = |kind: i64| match kind { 5.. => kind - 1, 4 => 0, _ => kind };
    if !one.is_empty() && !new.is_empty() {
        let mut ours: Vec<_> = new.iter().map(|cue| (i64::from(cue.hot_cue), i64::from(cue.time_ms))).collect();
        let mut theirs: Vec<_> = one.iter().map(|(kind, time)| (slot(*kind), *time)).collect();
        ours.sort_unstable();
        theirs.sort_unstable();
        let same = ours.len() == theirs.len() && ours.iter().zip(&theirs).all(|(a, b)| a.0 == b.0 && a.1.abs_diff(b.1) <= 1);
        if !same {
            add(Level::Warning, "cues-disagree", format!("The analysis file has {} cues and exportLibrary.db has {}, or in other places.", ours.len(), theirs.len()));
        }
    }
    let cues = if new.is_empty() { &old } else { &new };
    if let Some(found) = found_ms {
        for cue in cues.iter().filter(|cue| u64::from(cue.time_ms) > found) {
            add(Level::Warning, "cue-after-end", format!("It has a cue at {}, but is only {} long.", clock(u64::from(cue.time_ms)), clock(found)));
        }
    }
}
