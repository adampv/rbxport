//! What a stick holds when it is pulled out in the middle of a publication, and how to go on from there.
//!
//! **Order.** Files are swapped one after the other, so a player reads a pulled stick with only some of them
//! swapped. [`Turn`] sees to it that it still finds a library that plays at almost every moment: the previous
//! one until the catalogs are swapped, the new one from then on.
//!
//! **Moves cut in half.** FAT, the format of nearly every DJ stick, has no atomic move. The driver writes the new
//! name first and erases the old one after it [OBS `FATVolume.m`, msdosfs-788.100.31, Apple's driver for `FSKit`],
//! so a stick pulled between the two writes holds one file under two names. The system's disk check, which that
//! driver demands before it mounts such a stick for writing, lets the name it meets first keep the contents and
//! cuts the other to 0 bytes [OBS `lib_fsck_msdos/dir.c`, same source]. A publication's own checks know only moves
//! that happened and moves that did not. They take the empty name for the file, or refuse that stick for good.
//!
//! So the journal also records how long every file has to be ([`prepare`]). With that, the empty name can be told
//! from the file and removed ([`settle`]), as if the pull had come just before or just after the move, and a file
//! that is lost or empty is never taken for a published one ([`refuse_lost`]).
//!
//! A journal without that record, from an older version, is recovered exactly as it always was.
use super::{
    copy, in_stored_form, is_appledouble, rename, same_file_contents, sqlite_companion_of, sync_dir, write,
    Publication, PublicationEntry,
};
use std::{collections::BTreeMap, io, path::{Path, PathBuf}};

/// Where each moved audio file comes from, by where it goes.
type Moves = BTreeMap<PathBuf, PathBuf>;
/// How long a file is in the new generation and in the previous one, where it exists.
type Lengths = BTreeMap<PathBuf, (Option<u64>, Option<u64>)>;
const LENGTHS: &str = ".lengths.json";

/// When a file takes its turn, first to last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    /// Nothing is written: the name has to stay free.
    StaysFree,
    /// Nothing on the stick uses it yet.
    New,
    /// The previous library plays the new version just as well.
    Replaced,
    /// Missing for the new library until here, and for the previous one from here on.
    Moved,
    /// What `SQLite` left beside the previous catalog must never meet the new one.
    CatalogCompanion,
    Catalog,
    /// Only the previous library used it.
    Removed,
}

/// Whether players read `path` to find out what is on the stick.
fn catalog(path: &Path) -> bool {
    ["PIONEER/rekordbox", ".PIONEER/rekordbox"].iter().any(|folder| path.starts_with(folder))
}

fn turn(entry: &PublicationEntry, moves: &Moves) -> Turn {
    match (entry.present, entry.had_target == Some(true)) {
        (false, false) => Turn::StaysFree,
        (false, true) if catalog(&entry.path) && sqlite_companion_of(&entry.path).is_some() => Turn::CatalogCompanion,
        _ if catalog(&entry.path) => Turn::Catalog,
        _ if moves.contains_key(&entry.path) => Turn::Moved,
        (true, false) => Turn::New,
        (true, true) => Turn::Replaced,
        (false, true) => Turn::Removed,
    }
}

/// Puts the entries in the order of their [`Turn`] and writes the lengths into the stage. The last step before
/// the publication's intent. Files with the same turn keep the order they came in, and so does a publication
/// without a catalog, which does not lead from one library to the next.
pub(super) fn prepare(root: &Path, stage: &Path, entries: &mut [PublicationEntry], moves: &Moves) -> io::Result<()> {
    if entries.iter().any(|entry| catalog(&entry.path)) { entries.sort_by_key(|entry| turn(entry, moves)); }
    let mut lengths = Lengths::new();
    for entry in entries {
        let new = moves.get(&entry.path).map_or_else(|| stage.join(&entry.path), |from| root.join(from));
        lengths.insert(entry.path.clone(), (length(&new)?, length(&root.join(&entry.path))?));
    }
    write(&stage.join(LENGTHS), &serde_json::to_vec(&lengths)?)
}

fn recorded(journal: &Path) -> io::Result<Option<Lengths>> {
    match std::fs::read(journal.join(LENGTHS)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn length(path: &Path) -> io::Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(found) => Ok(found.is_file().then_some(found.len())),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Finishes or undoes the moves a pull cut in half, before the journal is replayed, or rolled back with
/// `back`. What it cannot prove it leaves to the ordinary checks, which refuse rather than guess.
///
/// A file can also be empty because this generation or the other really holds an empty one. So each move is
/// looked at only when the file of the move before it, or of the one after it, is whole where it has to be.
pub(super) fn settle(root: &Path, journal: &Path, entries: &[PublicationEntry], moves: &Moves, back: bool) -> io::Result<()> {
    let Some(lengths) = recorded(journal)? else { return Ok(()) };
    for entry in entries.iter().filter(|entry| !is_appledouble(&entry.path)) {
        let Some(&(new, old)) = lengths.get(&entry.path) else { continue };
        let target = root.join(&entry.path);
        if let Some(from) = moves.get(&entry.path) {
            let source = root.join(from);
            if back { one_name(&target, &source, new)?; } else { one_name(&source, &target, new)?; }
            continue;
        }
        let kept = |folder: &str| journal.join(folder).join(&entry.path);
        let (image, previous) = (journal.join(&entry.path), kept(".previous"));
        if back {
            // The way there may have ended in a move, too.
            if length(&previous)? == old { one_name(&image, &target, new)?; }
            // The new file is put away, then the previous one put back.
            let rejected = kept(".rejected");
            if length(&previous)? == old { one_name(&target, &rejected, new)?; }
            if length(&rejected)? == new || length(&image)? == new { one_name(&previous, &target, old)?; }
            continue;
        }
        // The previous file is set aside, then the new one put in its place.
        if length(&image)? == new { one_name(&target, &previous, old)?; }
        if length(&previous)? == old { one_name(&image, &target, new)?; }
        // The receipt is the one file written over a published one. FAT erases that before it writes the new name.
        let sealed = kept(".sealed");
        if length(&sealed)?.is_some_and(|bytes| bytes > 0) && length(&image)?.is_none() && length(&target)?.unwrap_or(0) == 0 {
            copy(&sealed, &target)?;
        }
    }
    Ok(())
}

/// One file of `bytes` bytes was being moved from `from` to `to`: leaves it under one of the two names.
fn one_name(from: &Path, to: &Path, bytes: Option<u64>) -> io::Result<()> {
    let Some(bytes) = bytes else { return Ok(()) };
    match (length(from)?, length(to)?) {
        // The move had happened, all but the old name.
        (Some(0), Some(whole)) if whole == bytes && bytes > 0 => remove(from),
        // It had not, or the file is empty anyway.
        (Some(whole), Some(0)) if whole == bytes => remove(to),
        // It had not, but half of the old name is gone too.
        (None | Some(0), Some(0)) if bytes > 0 => match under_short_name(from, bytes)? {
            Some(short) => {
                rename(&short, from)?;
                from.parent().map_or(Ok(()), sync_dir)?;
                remove(to)
            }
            None => Ok(()),
        },
        // No check has run. The two names may share one place on the stick, so removing either could lose both.
        (Some(one), Some(other)) if one == bytes && other == bytes && same_file_contents(from, to)? => {
            Err(io::Error::other(format!(
                "{} has two names on this device, as happens when it is unplugged during a save. Let the system check \
                 the device first (on a Mac: Disk Utility, First Aid), then try again. Nothing was changed.",
                to.display()
            )))
        }
        _ => Ok(()),
    }
}

fn remove(emptied: &Path) -> io::Result<()> {
    in_stored_form(emptied, |path| std::fs::remove_file(path))?;
    emptied.parent().map_or(Ok(()), sync_dir)
}

/// A long name can lie across two sectors of its folder. A pull between erasing the two leaves the file under the
/// short name FAT keeps for old systems: `LONGNA~1.MP3` for `Long name.mp3`. Finds it by that form and its length.
fn under_short_name(missing: &Path, bytes: u64) -> io::Result<Option<PathBuf>> {
    let Some(folder) = missing.parent().filter(|folder| folder.is_dir()) else { return Ok(None) };
    let extension = |path: &Path| path.extension().map(|text| text.to_string_lossy().to_uppercase().chars().take(3).collect::<String>());
    let mut found = None;
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.len() <= 12 && name.contains('~') && extension(&path) == extension(missing) && length(&path)? == Some(bytes)
            && found.replace(path).is_some()
        {
            return Ok(None); // Two of them: no way to tell.
        }
    }
    Ok(found)
}

/// Goes back to the previous generation when a published file is gone, or empty and must not be. A replay takes
/// whatever is no longer in the journal for published, so the library would list a song that does not play.
pub(super) fn refuse_lost(root: &Path, journal: &Path, entries: &[PublicationEntry], moves: &Moves) -> io::Result<()> {
    let Some(lengths) = recorded(journal)? else { return Ok(()) };
    for entry in entries.iter().filter(|entry| entry.present && !is_appledouble(&entry.path)) {
        let Some((Some(1..), _)) = lengths.get(&entry.path) else { continue };
        let target = root.join(&entry.path);
        let waiting = moves.get(&entry.path).map_or_else(|| journal.join(&entry.path), |from| root.join(from));
        if target.is_dir() || length(&target)?.is_some_and(|bytes| bytes > 0) || waiting.try_exists()? { continue; }
        write(&journal.join(".rollback"), b"1")?;
        Publication::rollback_at(root, journal)?;
        return Err(io::Error::other(format!(
            "The interrupted save lost {}, so the previous library was put back. Save to this device again.",
            entry.path.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "half_done_tests.rs"]
mod tests;
