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
//! On a Mac the same driver collects its changes to a folder first, so the old name can also be the one that goes
//! first, and the file has no name at all, or half of one ([`is_somewhere`]). If the previous version of a file is
//! lost that way, or because the stick damaged it, only the new library is left to go to, and [`NO_WAY_BACK`] says so.
//!
//! **Folders cut in half.** A new folder gets its name first, too, and only then the two entries that make it a folder
//! [OBS `FATVolume.m`, same source]. The disk check turns one that was cut in between into an empty file [OBS
//! `lib_fsck_msdos/dir.c`], which is in the way of everything that belongs in the folder ([`clear_the_way`]).
//!
//! A journal without the lengths, from an older version, is recovered exactly as it always was, but for the folders.
use super::{
    copy, create_dir_all, in_stored_form, is_appledouble, rename, same_file_contents, sqlite_companion_of, sync_dir, write,
    Publication, PublicationEntry,
};
use std::{collections::{BTreeMap, BTreeSet}, io, path::{Path, PathBuf}};

/// Where each moved audio file comes from, by where it goes.
type Moves = BTreeMap<PathBuf, PathBuf>;
/// How long a file is in the new generation and in the previous one, where it exists.
type Lengths = BTreeMap<PathBuf, (Option<u64>, Option<u64>)>;
const LENGTHS: &str = ".lengths.json";
/// Names a previous file that is lost, see [`without_previous`]. Going back without it would leave a mix of both
/// libraries.
const NO_WAY_BACK: &str = ".no-way-back";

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
    clear_the_folders(root, journal, entries, moves)?;
    let Some(lengths) = recorded(journal)? else { return Ok(()) };
    if back { can_go_back(journal)?; }
    for entry in entries.iter().filter(|entry| !is_appledouble(&entry.path)) {
        let Some(&(new, old)) = lengths.get(&entry.path) else { continue };
        let target = root.join(&entry.path);
        if let Some(from) = moves.get(&entry.path) {
            let source = root.join(from);
            let (from, to) = if back { (&target, &source) } else { (&source, &target) };
            one_name(from, to, new)?;
            is_somewhere([from, to], new, &[from, to])?;
            continue;
        }
        let kept = |folder: &str| journal.join(folder).join(&entry.path);
        let (image, previous) = (journal.join(&entry.path), kept(".previous"));
        if back {
            // The way there may have ended in a move, too.
            if length(&previous)? == old { one_name(&image, &target, new)?; }
            // The new file is put away, then the previous one put back. The receipt may be there as it was sealed.
            let rejected = kept(".rejected");
            for published in [new, length(&kept(".sealed"))?] {
                if length(&previous)? == old { one_name(&target, &rejected, published)?; }
            }
            if length(&previous)? != old || length(&rejected)? == new || length(&image)? == new { one_name(&previous, &target, old)?; }
            // What lies beside the target under a short name can be the new file, and just as long.
            if !is_somewhere([&previous, &target], old, &[&previous])? { return Err(no_library_is_whole(&entry.path.to_string_lossy())); }
            continue;
        }
        // The previous file is set aside, then the new one put in its place.
        if length(&image)? == new {
            one_name(&target, &previous, old)?;
            if !is_somewhere([&target, &previous], old, &[&target, &previous])? { without_previous(journal, entry, &target, &previous)?; }
        }
        if [old, new].contains(&length(&previous)?) { one_name(&image, &target, new)?; }
        // The receipt is the one file written over a published one. FAT erases that before it writes the new name.
        let sealed = kept(".sealed");
        if length(&sealed)?.unwrap_or(0) == 0 { continue; }
        // An older version that finds it missing puts the previous one back, and refuses the device from then on.
        let refusal = journal.join(".incomplete");
        let refused = std::fs::read(&refusal).is_ok_and(|path| path == entry.path.to_string_lossy().as_bytes());
        if refused || (length(&image)?.is_none() && length(&target)?.unwrap_or(0) == 0) { copy(&sealed, &target)?; }
        if refused { remove(&refusal)?; }
    }
    Ok(())
}

/// Every folder this publication, or its way back, may have been making when the stick was pulled out.
fn clear_the_folders(root: &Path, journal: &Path, entries: &[PublicationEntry], moves: &Moves) -> io::Result<()> {
    let mut tops = vec![root.to_path_buf()];
    for kept in [".previous", ".sealed", ".rejected"] {
        let top = journal.join(kept);
        if !clear_the_way(journal, &top)? && top.is_dir() { tops.push(top); }
    }
    let folders: BTreeSet<&Path> = entries.iter().map(|entry| &entry.path).chain(moves.values()).filter_map(|path| path.parent()).collect();
    for top in tops {
        for folder in &folders { clear_the_way(&top, &top.join(folder))?; }
    }
    Ok(())
}

/// The first save on a stick makes the library's own folders before it has a journal. What is left of one that was cut
/// makes the whole stick unreadable for the app, so this looks for it before anything is read. Only an empty file goes.
pub fn clear_the_first_folders(root: &Path) -> io::Result<()> {
    for folder in ["Contents", "PIONEER/rekordbox", "PIONEER/USBANLZ", ".PIONEER/rekordbox", ".PIONEER/USBANLZ"] {
        clear_the_way(root, &root.join(folder))?;
    }
    Ok(())
}

/// The same for a folder that is about to be made. Only what lies in the library can be left of a save, so an empty
/// file in the way of any other folder stays, on a stick as on a computer.
pub(super) fn clear_the_way_in_a_library(folder: &Path) -> io::Result<bool> {
    let top = |at: &&Path| at.file_name().is_some_and(|name| name == "Contents" || name == "PIONEER" || name == ".PIONEER");
    match folder.ancestors().find(top).and_then(Path::parent) {
        Some(stick) => clear_the_way(stick, folder),
        None => Ok(false),
    }
}

/// Removes the empty file that is left of a folder, if there is one on the way from `top` to `folder`. Says whether
/// there was.
pub(super) fn clear_the_way(top: &Path, folder: &Path) -> io::Result<bool> {
    for at in folder.ancestors().take_while(|at| *at != top && at.starts_with(top)) {
        match at.symlink_metadata() {
            Ok(found) if found.is_file() && found.len() == 0 => return remove(at).map(|()| true),
            Ok(_) => break,
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// Goes on when the previous version of a file is lost. The replay insists on one for a file it replaces, so it gets
/// the new version, which is whole.
fn without_previous(journal: &Path, entry: &PublicationEntry, target: &Path, previous: &Path) -> io::Result<()> {
    write(&journal.join(NO_WAY_BACK), entry.path.to_string_lossy().as_bytes())?;
    if target.try_exists()? { remove(target)?; }
    if !entry.present { return Ok(()); }
    if let Some(folder) = previous.parent() { create_dir_all(folder)?; }
    copy(&journal.join(&entry.path), previous).map(drop)
}

/// Whether a file of `bytes` bytes is still at one of its two places. Where the old name goes first, it may be at
/// neither. Then half of a name may be left at one of those in `look`, and becomes a whole one again.
fn is_somewhere(places: [&Path; 2], bytes: Option<u64>, look: &[&Path]) -> io::Result<bool> {
    let Some(bytes) = bytes else { return Ok(true) };
    for path in places {
        let lost = match length(path)? { Some(found) => found == 0 && bytes > 0, None => !path.try_exists()? };
        if !lost { return Ok(true); }
    }
    for path in look { if long_name_again(path, bytes)? { return Ok(true); } }
    Ok(false)
}

fn can_go_back(journal: &Path) -> io::Result<()> {
    match std::fs::read(journal.join(NO_WAY_BACK)) {
        Ok(lost) => Err(no_library_is_whole(&String::from_utf8_lossy(&lost))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn no_library_is_whole(lost: &str) -> io::Error {
    io::Error::other(format!(
        "Neither library on this device is whole any more, because {lost} is lost. Erase the device and save to it again."
    ))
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
        (None | Some(0), Some(0)) if bytes > 0 => if long_name_again(from, bytes)? { remove(to) } else { Ok(()) },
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
/// short name FAT keeps for old systems: `LONGNA~1.MP3` for `Long name.mp3`. Gives such a file its long name back.
fn long_name_again(missing: &Path, bytes: u64) -> io::Result<bool> {
    let Some(short) = under_short_name(missing, bytes)? else { return Ok(false) };
    rename(&short, missing)?;
    missing.parent().map_or(Ok(()), sync_dir)?;
    Ok(true)
}

/// Finds it by the form of the short name and by its length.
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

/// A stick can say that it holds a file before it does. A new file that is lost, empty, or shorter than it was when
/// it was written must not become part of a library, and an old one must not pass for it. So the previous library
/// comes back, and the next save starts from there.
pub(super) fn refuse_lost(root: &Path, journal: &Path, entries: &[PublicationEntry], moves: &Moves) -> io::Result<()> {
    let Some(lengths) = recorded(journal)? else { return Ok(()) };
    for entry in entries.iter().filter(|entry| entry.present && !is_appledouble(&entry.path)) {
        let Some(&(Some(bytes), _)) = lengths.get(&entry.path) else { continue };
        let target = root.join(&entry.path);
        let waiting = moves.get(&entry.path).map_or_else(|| journal.join(&entry.path), |from| root.join(from));
        if target.is_dir() || length(&waiting)? == Some(bytes) { continue; }
        // A file that was never set aside is still the old one.
        let its_turn_has_come = moves.contains_key(&entry.path) || entry.had_target != Some(true)
            || journal.join(".previous").join(&entry.path).try_exists()?;
        if its_turn_has_come && length(&target)?.is_some_and(|found| found > 0 || bytes == 0) { continue; }
        return go_back(root, journal, &entry.path, moves.contains_key(&entry.path));
    }
    Ok(())
}

/// A song that was only moving is in neither library then. The next save sees that and writes it again.
fn go_back(root: &Path, journal: &Path, lost: &Path, moved: bool) -> io::Result<()> {
    can_go_back(journal)?;
    write(&journal.join(".rollback"), b"1")?;
    Publication::rollback_at(root, journal)?;
    Err(io::Error::other(format!(
        "The interrupted save lost {}, so the previous library was put back{}. Save to this device again.",
        lost.display(), if moved { ", without that song" } else { "" }
    )))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "half_done_tests.rs"]
mod tests;
