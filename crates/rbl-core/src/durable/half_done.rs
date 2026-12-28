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
//! cuts the other to 0 bytes [OBS `lib_fsck_msdos/dir.c`, same source]. On a Mac the same driver collects its
//! changes to a folder first, so the old name can also be the one that goes first [OBS macOS 26, FAT32 image], and
//! the file has no name at all, or half of one.
//!
//! A publication's own checks know only moves that happened and moves that did not. They take the empty name for the
//! file, or refuse that stick for good. So the journal also records both versions of every file ([`prepare`]), and
//! whoever finds it later
//!
//! 1. gives every file one name again ([`Item::tidy`]), which is the same work on the way there and on the way back,
//!    because both lead through the same states,
//! 2. sees what is left of the two versions ([`Item::look`]), and
//! 3. goes on to the new library if all of it is there, else back to the previous one if that is whole. If neither
//!    is, it leaves the one that has its catalogs, and says what is missing ([`settle`], [`go_back`]).
//!
//! What became of the two versions does not depend on how far a repair gets, so a repair that is cut short as well is
//! taken up in the same direction.
//!
//! **Other programs.** What a player or another program has written in the meantime stays ([`set_aside`]). A move does not
//! change the date of a file, so whatever still has one of its two dates was written by nobody else. That works with
//! a wrong clock in the player, and in another time zone, which shifts all dates on a FAT stick alike ([`recorded`]).
//!
//! **Folders cut in half.** A new folder gets its name first, too, and only then the two entries that make it a folder
//! [OBS `FATVolume.m`, same source]. The disk check turns one that was cut in between into an empty file [OBS
//! `lib_fsck_msdos/dir.c`], which is in the way of everything that belongs in the folder ([`clear_the_way`]). So all
//! folders are made before the first file moves ([`make_the_folders`]).
//!
//! A journal without the record, from an older version, is recovered exactly as it always was, but for the folders.
use super::{
    at, check_rollback_journal_guards, create_dir_all, in_stored_form, is_appledouble, publish_as,
    recheck_rollback_journals_at_catalog, rename, rollback_journal_guards, root_unchanged, same_file_contents,
    sqlite_companion_of, sync_dir, sync_dirs, validate_paths, write, DeviceChanged, Publication, PublicationEntry,
};
use std::{
    collections::{BTreeMap, BTreeSet}, fs, io::{self, BufRead, Read}, path::{Path, PathBuf}, time::{Duration, SystemTime},
};

/// Where each moved audio file comes from, by where it goes.
type Moves = BTreeMap<PathBuf, PathBuf>;
/// Each file as it is in the new library and as it was in the previous one.
type Versions = BTreeMap<PathBuf, (Option<Version>, Option<Version>)>;
const RECORD: &str = ".versions.json";

/// The versions, and the time when this was written.
#[derive(serde::Serialize, serde::Deserialize)]
struct Record { now: i64, versions: Versions }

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

/// The app's own list of what it has put on the stick.
fn receipt(path: &Path) -> bool { path.ends_with("rbxport/manifest.json") }

/// Whether a player finds the songs through it. The other catalogs only add to these two.
fn lists_songs(path: &Path) -> bool {
    catalog(path) && path.file_name().is_some_and(|name| name == "export.pdb" || name == "exportLibrary.db")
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

/// One version of a file, as it was before the publication started.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Version {
    bytes: u64,
    /// Only for the catalogs and the receipt. Two versions of a database are often equally long, and the rest is too
    /// large to read.
    sum: Option<u64>,
    date: i64,
}

impl Version {
    fn of(file: &Path, name: &Path) -> io::Result<Option<Self>> {
        let Some(bytes) = length(file)? else { return Ok(None) };
        Ok(Some(Self { bytes, sum: (catalog(name) || receipt(name)).then(|| sum(file)).transpose()?, date: date(file)? }))
    }

    fn is_at(self, path: &Path) -> io::Result<bool> {
        Ok(length(path)? == Some(self.bytes) && match self.sum { Some(known) => sum(path)? == known, None => true })
    }
}

/// FNV-1a. It has to tell two versions apart, not to withstand anybody.
fn sum(path: &Path) -> io::Result<u64> {
    let mut file = io::BufReader::new(fs::File::open(path)?);
    let mut sum = 0xcbf2_9ce4_8422_2325_u64;
    loop {
        let read = file.fill_buf()?;
        if read.is_empty() { return Ok(sum); }
        for byte in read { sum = (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3); }
        let done = read.len();
        file.consume(done);
    }
}

fn seconds(time: SystemTime) -> i64 {
    let whole = |time: Duration| i64::try_from(time.as_secs()).unwrap_or(i64::MAX);
    time.duration_since(SystemTime::UNIX_EPOCH).map_or_else(|before| -whole(before.duration()), whole)
}

/// When a file was written. A move leaves that as it is.
fn date(path: &Path) -> io::Result<i64> { Ok(seconds(path.metadata()?.modified()?)) }

/// Whether the file still has the date it had. FAT keeps it in steps of two seconds.
fn has_date(path: &Path, then: i64) -> io::Result<bool> { Ok(date(path)?.abs_diff(then) <= 2) }

/// The last step before the publication's intent. Puts the entries in the order of their [`Turn`], records both versions
/// of every file and makes the folders. Files with the same turn keep the order they came in, and so does a publication
/// without a catalog, which does not lead from one library to the next.
pub(super) fn prepare(root: &Path, stage: &Path, entries: &mut [PublicationEntry], moves: &Moves) -> io::Result<NewFolders> {
    if entries.iter().any(|entry| catalog(&entry.path)) { entries.sort_by_key(|entry| turn(entry, moves)); }
    let mut versions = Versions::new();
    for PublicationEntry { path, .. } in &*entries {
        let new = moves.get(path).map_or_else(|| stage.join(path), |from| root.join(from));
        versions.insert(path.clone(), (Version::of(&new, path)?, Version::of(&root.join(path), path)?));
    }
    write(&stage.join(RECORD), &serde_json::to_vec(&Record { now: seconds(SystemTime::now()), versions })?)?;
    make_the_folders(root, stage, entries)
}

/// The folders a publication has made on the device. They go again if it does not start.
pub(super) struct NewFolders(Vec<PathBuf>);

impl NewFolders {
    pub(super) fn keep(mut self) { self.0.clear(); }
}

impl Drop for NewFolders {
    fn drop(&mut self) {
        // Deepest first. One that is not empty any more stays.
        self.0.sort();
        for folder in self.0.iter().rev() { let _ = fs::remove_dir(folder); }
    }
}

/// Makes every folder that a file will be moved to. From then on only names change. So a pull cannot cut a folder in
/// half, and a full stick stops the publication here, where nothing has happened yet, and not halfway.
fn make_the_folders(root: &Path, stage: &Path, entries: &[PublicationEntry]) -> io::Result<NewFolders> {
    // How many bytes of names each folder gets. A name that only comes back to its folder finds its old place free.
    let mut names = BTreeMap::<PathBuf, u64>::new();
    for entry in entries {
        let (Some(folder), Some(name)) = (entry.path.parent(), entry.path.file_name()) else { continue };
        let had_target = entry.had_target == Some(true);
        if entry.present { *names.entry(root.join(folder)).or_default() += if had_target { 0 } else { name_size(name) }; }
        if had_target { *names.entry(stage.join(".previous").join(folder)).or_default() += name_size(name); }
    }
    let unit = fs2::allocation_granularity(root)?.max(1);
    // The journal still needs a few small files.
    let (mut made, mut touched, mut needed) = (NewFolders(Vec::new()), BTreeSet::new(), 8);
    for (folder, bytes) in &names {
        let missing: Vec<PathBuf> = folder.ancestors().take_while(|at| !at.exists()).map(Path::to_path_buf).collect();
        // What a new folder starts with is taken by the time this asks for free space.
        needed += if missing.is_empty() { bytes.div_ceil(unit) } else { (64 + bytes).div_ceil(unit) - 1 };
        touched.extend(missing.iter().flat_map(|at| [Some(at.as_path()), at.parent()]).flatten().map(Path::to_path_buf));
        if folder.starts_with(root) && !folder.starts_with(stage) { made.0.extend(missing); }
        fs::create_dir_all(folder).map_err(at("create the folder", folder))?;
    }
    sync_dirs(&touched.iter().map(PathBuf::as_path).collect::<Vec<_>>())?;
    if fs2::available_space(root)? >= needed.saturating_mul(unit) { return Ok(made); }
    Err(io::Error::new(io::ErrorKind::StorageFull, "The device is too full to publish to it safely. Nothing was changed."))
}

/// FAT keeps a name in entries of 32 bytes: one for old systems, and one for every 13 letters.
fn name_size(name: &std::ffi::OsStr) -> u64 {
    32 * (1 + name.to_string_lossy().encode_utf16().count().div_ceil(13) as u64)
}

/// Empty files that are left of folders this publication needs, from a pull before there was a journal.
pub(super) fn clear_the_ways(root: &Path, paths: &[PathBuf]) -> io::Result<()> {
    let folders: BTreeSet<_> = paths.iter().filter_map(|path| path.parent()).collect();
    folders.into_iter().try_for_each(|folder| clear_the_way_in_a_library(&root.join(folder)).map(drop))
}

/// One file of a publication, and the places where its two versions can be.
struct Item {
    path: PathBuf,
    new: Option<Version>,
    old: Option<Version>,
    /// The song is the same in both libraries and only changes its place. Its `image` is the old one.
    moves: bool,
    /// Where the new version waits for its turn, and waits again on the way back.
    image: PathBuf,
    /// Where an older version of the app puts it on the way back.
    rejected: PathBuf,
    previous: PathBuf,
    target: PathBuf,
    /// The receipt gets its last lines only after the check, see [`Publication::seal`]. This is how it looks then.
    sealed: PathBuf,
}

/// What lies in a file's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found { Nothing, New, Old, Foreign }

/// What is left of a file.
#[allow(clippy::struct_excessive_bools, reason = "one for each question")]
struct Left {
    found: Found,
    /// Another program has written what was found.
    changed: bool,
    /// The new version is not in place, or not any more.
    waits: bool,
    /// Whether there is a whole copy of the new version, and one of the previous version.
    new: bool,
    old: bool,
}

impl Item {
    fn is_new(&self, path: &Path) -> io::Result<bool> {
        let Some(new) = self.new else { return Ok(false) };
        if new.is_at(path)? { return Ok(true); }
        let sealed = length(&self.sealed)?.filter(|bytes| *bytes > 0);
        Ok(sealed.is_some() && length(path)? == sealed)
    }

    fn is_old(&self, path: &Path) -> io::Result<bool> {
        self.old.map_or(Ok(false), |old| old.is_at(path))
    }

    /// Two versions of a song can be equally long. Then the date decides, and if that does not help, it is the old one.
    fn is_rather_new(&self, path: &Path) -> io::Result<bool> {
        let (Some(new), Some(old)) = (self.new, self.old) else { return self.is_new(path) };
        Ok(self.is_new(path)? && (!old.is_at(path)? || (has_date(path, new.date)? && !has_date(path, old.date)?)))
    }

    fn waits(&self) -> io::Result<bool> { Ok(there(&self.image)? || there(&self.rejected)?) }

    /// Whether what lies in the file's place still has the date of one of the two versions. Then nobody has written it,
    /// and if it is neither of the two any more, the stick has lost some of it. A player's clock can be wrong, so this
    /// does not ask whether a date is later than another.
    fn has_its_date(&self) -> io::Result<bool> {
        let mut versions = [self.old, self.new].into_iter().flatten();
        versions.try_fold(false, |any, version| Ok(any || has_date(&self.target, version.date)?))
    }

    /// What lies in the file's place, and whether it is exactly what was published there. A version that waits, or that
    /// was set aside, cannot be in its place as well.
    fn found(&self) -> io::Result<(Found, bool)> {
        let Some(bytes) = length(&self.target)? else { return Ok((Found::Nothing, true)) };
        let new = if self.waits()? { None } else { self.new };
        let old = if there(&self.previous)? { None } else { self.old };
        if new.is_some() && if old.is_some() { self.is_rather_new(&self.target)? } else { self.is_new(&self.target)? } {
            return Ok((Found::New, true));
        }
        if old.is_some() && self.is_old(&self.target)? { return Ok((Found::Old, true)); }
        let (found, version) = match (old, new) {
            (Some(old), _) => (Found::Old, old),
            (None, Some(new)) => (Found::New, new),
            (None, None) => return Ok((Found::Foreign, false)),
        };
        let written = if catalog(&self.path) {
            !self.has_its_date()?
        } else {
            // A player adds to what it finds. Only an analysis file becomes shorter, and says so.
            let sealed = length(&self.sealed)?.filter(|bytes| *bytes > 0 && found == Found::New);
            bytes >= version.bytes.min(sealed.unwrap_or(u64::MAX)) || says_its_length(&self.target, bytes)?
        };
        Ok((if written { found } else { Found::Foreign }, false))
    }

    /// Leaves the file under one name wherever a move was cut in half, as if the pull had come just before or just
    /// after it. An empty name is one that the disk check has emptied, unless one of the two versions is empty itself.
    fn tidy(&self) -> io::Result<()> {
        let empty = |version: Option<Version>| version.is_some_and(|version| version.bytes == 0);
        for path in [&self.image, &self.rejected] {
            if !empty(self.new) && length(path)? == Some(0) { remove(path)?; }
        }
        let waits = self.waits()?;
        if !empty(self.old) && length(&self.previous)? == Some(0) {
            // Beside a new version in its place it stands for a lost one, see `stand_in_for_the_lost`.
            let published = self.is_rather_new(&self.target)? || (length(&self.target)?.unwrap_or(0) > 0 && !self.is_old(&self.target)?);
            let stands_in = self.new.is_some() && !waits && published;
            if !stands_in { remove(&self.previous)?; }
        }
        let set_aside = there(&self.previous)?;
        let is_ours = (empty(self.old) && !set_aside) || (empty(self.new) && !waits);
        if !is_ours && length(&self.target)? == Some(0) { remove(&self.target)?; }

        // No check has run. The two names may share one place on the stick, so removing either could lose both.
        let twins = |other: &Path, is_it: &dyn Fn(&Path) -> io::Result<bool>| -> io::Result<bool> {
            Ok(there(other)? && is_it(other)? && is_it(&self.target)? && may_share_a_place(other, &self.target)?)
        };
        if ((self.new.is_none() || waits) && twins(&self.previous, &|path| self.is_old(path))?)
            || ((self.old.is_none() || set_aside)
                && (twins(&self.image, &|path| self.is_new(path))? || twins(&self.rejected, &|path| self.is_new(path))?))
        {
            return Err(io::Error::other(format!(
                "{} has two names on this device, as happens when it is unplugged during a save. Let the system check \
                 the device first (on a Mac: Disk Utility, First Aid), then try again.",
                self.path.display()
            )));
        }

        // The receipt is the one file written over a published one. FAT erases that before it writes the new name.
        let published = self.new.is_some() && !waits && (self.old.is_none() || set_aside);
        if published && self.found()?.0 != Found::New && length(&self.sealed)?.unwrap_or(0) > 0 { copy(&self.sealed, &self.target)?; }
        self.look_for_half_names()
    }

    fn look_for_half_names(&self) -> io::Result<()> {
        let (is_new, is_old) = (|path: &Path| self.is_new(path), |path: &Path| self.is_old(path));
        let lost = || -> io::Result<(bool, bool)> {
            let found = self.found()?.0;
            Ok((self.new.is_some() && found != Found::New && !self.waits()?, self.old.is_some() && found != Found::Old && !there(&self.previous)?))
        };
        let (new, old) = lost()?;
        if new && !long_name_again(&self.image, is_new)? { long_name_again(&self.rejected, is_new)?; }
        if old { long_name_again(&self.previous, is_old)?; }
        let (new, old) = lost()?;
        if new || old { long_name_again(&self.target, |path| Ok((new && is_new(path)?) || (old && is_old(path)?)))?; }
        Ok(())
    }

    fn look(&self) -> io::Result<Left> {
        let ((found, exact), waits) = (self.found()?, self.waits()?);
        let same = |other: &Path| -> io::Result<bool> { Ok(there(other)? && same_file_contents(&self.target, other)?) };
        let changed = match found {
            Found::Nothing => false,
            // Nothing of ours may be there.
            Found::Foreign if (self.old.is_none() || there(&self.previous)?) && (self.new.is_none() || waits) => true,
            Found::New | Found::Old if catalog(&self.path) => !exact,
            _ => {
                let written = (found != Found::Foreign && !exact) || !self.has_its_date()?;
                written && !same(&self.sealed)? && !same(&self.image)?
            }
        };
        Ok(Left {
            found, changed, waits,
            new: found == Found::New || self.is_new(&self.image)? || self.is_new(&self.rejected)?,
            old: found == Found::Old || self.is_old(&self.previous)?,
        })
    }

    /// Makes `wish` lie in the file's place. What was there goes back to where it came from, and what another program
    /// has written goes to `keep`.
    fn put(&self, left: &Left, wish: Found, keep: &Path) -> io::Result<()> {
        if left.found == wish { return Ok(()); }
        match left.found {
            Found::Nothing => {}
            // Half a song is better than none. Half a catalog would stop the next save.
            Found::Foreign if wish == Found::Nothing && !catalog(&self.path) => return Ok(()),
            Found::New if self.moves || !left.changed => shift(&self.target, &self.image)?,
            Found::Old if !left.changed => shift(&self.target, &self.previous)?,
            _ => shift(&self.target, &keep.join(&self.path))?,
        }
        match wish {
            Found::New if self.is_new(&self.image)? => shift(&self.image, &self.target),
            Found::New => shift(&self.rejected, &self.target),
            Found::Old => shift(&self.previous, &self.target),
            Found::Nothing | Found::Foreign => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Library { New, Previous }

/// A stick with a journal on it, and all that is left of its two libraries.
struct Stick<'a> {
    root: &'a Path,
    journal: &'a Path,
    handle: same_file::Handle,
    /// `SQLite` journals that must not be there while a catalog is moved.
    guards: Vec<PathBuf>,
    items: Vec<(Item, Left)>,
}

impl<'a> Stick<'a> {
    /// Tidies up and takes stock. `None` for a journal without the record.
    fn open(root: &'a Path, journal: &'a Path, entries: &[PublicationEntry]) -> io::Result<Option<Self>> {
        let moves = Publication::moves(journal)?;
        clear_the_folders(root, journal, entries, &moves)?;
        let Some(versions) = recorded(journal)? else { return Ok(None) };
        let guards = rollback_journal_guards(journal, entries);
        check_rollback_journal_guards(root, &guards)?;
        // Upstream's replay puts a copy of the previous file where it misses a new one, and then gives up for good.
        let refusal = journal.join(".incomplete");
        let refused = if there(&refusal)? { fs::read(&refusal)? } else { Vec::new() };
        let mut items = Vec::new();
        for path in entries.iter().map(|entry| &entry.path).filter(|path| !is_appledouble(path)) {
            let Some(&(new, old)) = versions.get(path) else { return Ok(None) };
            let from = moves.get(path).map(|from| root.join(from));
            let kept = |folder: &str| journal.join(folder).join(path);
            let item = Item {
                path: path.clone(), new, old, moves: from.is_some(),
                rejected: from.clone().unwrap_or_else(|| kept(".rejected")),
                image: from.unwrap_or_else(|| journal.join(path)),
                previous: kept(".previous"), target: root.join(path), sealed: kept(".sealed"),
            };
            if refused == path.to_string_lossy().as_bytes() && there(&item.previous)? && there(&item.target)?
                && same_file_contents(&item.previous, &item.target)?
            {
                remove(&item.target)?;
            }
            item.tidy()?;
            let left = item.look()?;
            items.push((item, left));
        }
        if there(&refusal)? { remove(&refusal)?; }
        Ok(Some(Self { root, journal, handle: same_file::Handle::from_path(root)?, guards, items }))
    }

    /// The database that a `-wal` or `-shm` file belongs to.
    fn database_of(&self, item: &Item) -> Option<&(Item, Left)> {
        let base = sqlite_companion_of(&item.path)?;
        self.items.iter().find(|(item, _)| item.path == base)
    }

    /// Whether another program has written it. What `SQLite` left beside a database belongs to that.
    fn is_theirs(&self, item: &Item, left: &Left) -> bool {
        left.changed && self.database_of(item).is_none_or(|(_, database)| database.changed)
    }

    /// Whoever only repairs a publication leaves a stick alone that another program has written to. See [`set_aside`].
    fn check_others(&self) -> io::Result<()> {
        match self.items.iter().find(|(_, left)| left.changed) {
            Some((item, _)) => Err(io::Error::other(DeviceChanged { path: item.path.clone() })),
            None => Ok(()),
        }
    }

    /// The files of `library` that are lost. What `SQLite` left beside a database does not count.
    fn lost(&self, library: Library) -> Vec<&Path> {
        self.items.iter().filter(|(item, left)| {
            let is_lost = match library {
                Library::New => item.new.is_some() && !left.new,
                Library::Previous if item.moves => !left.new,
                Library::Previous => item.old.is_some() && !left.old,
            };
            is_lost && !self.is_theirs(item, left) && sqlite_companion_of(&item.path).is_none()
        }).map(|(item, _)| item.path.as_path()).collect()
    }

    /// Where to go from here. A library without one of its songs is still one, without its catalogs it is not.
    fn better_library(&self) -> io::Result<Library> {
        let (new, previous) = (self.lost(Library::New), self.lost(Library::Previous));
        let has_catalogs = |lost: &[&Path]| !lost.iter().any(|path| catalog(path));
        let mut catalogs = self.items.iter().filter(|(item, _)| catalog(&item.path)).peekable();
        let first_save = catalogs.peek().is_some() && catalogs.all(|(item, _)| item.old.is_none());
        let back = if there(&self.journal.join(".rollback"))? {
            has_catalogs(&previous) // Somebody has already found the new one wanting.
        } else if previous.is_empty() && !first_save {
            !new.is_empty()
        } else {
            !has_catalogs(&new) && has_catalogs(&previous)
        };
        Ok(if back { Library::Previous } else { Library::New })
    }

    /// What belongs in a file's place in the library `goal`, or the next best. With `both`, players may be in either
    /// library, so the songs of the other one stay as well.
    fn wish(item: &Item, left: &Left, goal: Library, both: bool) -> Found {
        let (new, old) = (left.new.then_some(Found::New), left.old.then_some(Found::Old));
        match goal {
            Library::New => new.or(old.filter(|_| both || item.new.is_some())),
            Library::Previous if item.moves => None, // Back to where it was.
            Library::Previous => old.or(new.filter(|_| both || item.old.is_some())),
        }.unwrap_or(Found::Nothing)
    }

    /// Puts every file where the library `goal` needs it, as far as there is a whole copy of it.
    fn arrange(&self, goal: Library, keep: &Path) -> io::Result<()> {
        let song_lists = || self.items.iter().filter(|(item, _)| lists_songs(&item.path));
        let theirs = song_lists().any(|(item, left)| self.is_theirs(item, left));
        // A catalog can end up in the other library, because it is another program's or the only one that is left.
        let both = song_lists().any(|(item, left)| {
            let ends = match self.is_theirs(item, left) {
                true if left.waits => Found::Old,
                true => Found::New,
                false => Self::wish(item, left, goal, false),
            };
            ends == if goal == Library::New { Found::Old } else { Found::New }
        });
        let one = |(item, left): &(Item, Left)| -> io::Result<()> {
            if !root_unchanged(self.root, &self.handle)? {
                return Err(io::Error::other("Destination volume changed during recovery"));
            }
            recheck_rollback_journals_at_catalog(self.root, &self.guards, &item.path)?;
            if self.is_theirs(item, left) { return Ok(()); }
            let Some((database, beside)) = self.database_of(item) else {
                let wish = Self::wish(item, left, goal, both);
                // Another program's catalog may list a song that it found in its place. One that no catalog lists only costs space.
                if theirs && wish == Found::Nothing && !item.moves && !catalog(&item.path) { return Ok(()); }
                return item.put(left, wish, keep);
            };
            let of = if self.is_theirs(database, beside) { beside.found } else { Self::wish(database, beside, goal, both) };
            let wish = match of {
                // It belongs to what another program has written there.
                _ if beside.changed && of == beside.found => return Ok(()),
                Found::New if left.new => Found::New,
                Found::Old if left.old => Found::Old,
                _ => Found::Nothing,
            };
            item.put(left, wish, keep)
        };
        match goal {
            Library::New => self.items.iter().try_for_each(one)?,
            Library::Previous => self.items.iter().rev().try_for_each(one)?,
        }
        // Each of the two catalogs lists a moved song somewhere else. The second copy may not fit any more.
        for (item, _) in self.items.iter().filter(|(item, left)| both && item.moves && left.new) {
            let _ = if there(&item.target)? { copy(&item.target, &item.image) } else { copy(&item.image, &item.target) };
        }
        Ok(())
    }

    /// Ends the publication in the library `goal`. If that is not whole, an error says what is missing. The next save
    /// writes it again.
    fn end_in(&self, goal: Library) -> io::Result<()> {
        let hidden = self.items.iter().any(|(item, _)| item.path.starts_with(".PIONEER"));
        let library = self.root.join(if hidden { ".PIONEER" } else { "PIONEER" });
        self.arrange(goal, &library.join(format!("rbxport/recovered-{}/theirs", crate::time::unix_millis())))?;
        Publication::retire(self.root, self.journal)?;
        self.not_complete(goal)
    }

    fn not_complete(&self, library: Library) -> io::Result<()> {
        let (first, more) = match self.lost(library).as_slice() {
            [] => return Ok(()),
            [first] => (first.display(), String::new()),
            [first, more @ ..] => (first.display(), format!(" and {} more", more.len())),
        };
        Err(io::Error::other(format!(
            "The interrupted save lost {first}{more}, so the library on this device is not complete. Save to this device again."
        )))
    }

    /// The replay insists on the previous version of every file that it replaces. An empty file stands in for a lost one.
    fn stand_in_for_the_lost(&self) -> io::Result<()> {
        for (item, left) in &self.items {
            if item.new.is_none() || item.old.is_none() || left.old || left.found == Found::Foreign || there(&item.previous)? { continue; }
            let folder = item.previous.parent().unwrap_or(self.journal);
            create_dir_all(folder)?;
            fs::File::create(&item.previous)?;
            sync_dir(folder)?;
        }
        Ok(())
    }
}

/// Gets a journal ready for the replay. If the new library is not whole any more, there is nothing to replay: then the
/// stick is left with the better of the two, and an error says what was lost. Returns whether it could judge the files,
/// as the journal has a record.
pub(super) fn settle(root: &Path, journal: &Path, entries: &[PublicationEntry]) -> io::Result<bool> {
    // Somebody else is putting the previous library back, see `PendingRecovery::restore_previous`.
    if there(&journal.join(".incomplete"))? && journal.join(".rejected").is_dir() { return Ok(false); }
    let Some(stick) = Stick::open(root, journal, entries)? else { return Ok(false) };
    stick.check_others()?;
    let lost = stick.lost(Library::New);
    if let Some(first) = lost.first() {
        if stick.better_library()? == Library::New { return stick.end_in(Library::New).map(|()| true); }
        write(&journal.join(".rollback"), first.to_string_lossy().as_bytes())?;
        return go_back(root, journal).map(|()| true);
    }
    stick.stand_in_for_the_lost().map(|()| true)
}

/// Puts the previous library back. `.rollback` names the file that made it necessary, if one did, so that whoever gets to
/// the end of it, perhaps after another pull, can say so.
pub(super) fn go_back(root: &Path, journal: &Path) -> io::Result<()> {
    let why = String::from_utf8_lossy(&fs::read(journal.join(".rollback"))?).into_owned();
    let entries: Vec<PublicationEntry> = serde_json::from_slice(&fs::read(journal.join("publication.json"))?)?;
    validate_paths(&entries.iter().map(|entry| entry.path.clone()).collect::<Vec<_>>())?;
    let entries: Vec<_> = entries.into_iter().map(|entry| PublicationEntry { path: publish_as(journal, &entry), exact: true, ..entry }).collect();
    let Some(stick) = Stick::open(root, journal, &entries)? else { return Publication::rollback_at(root, journal) };
    stick.check_others()?;
    if let Some(lost) = stick.lost(Library::Previous).into_iter().find(|path| catalog(path)) {
        stick.end_in(Library::New)?;
        return Err(io::Error::other(format!(
            "The previous library on this device lost {}, so the new one stays. Save to this device again.", lost.display()
        )));
    }
    stick.end_in(Library::Previous)?;
    if matches!(why.as_str(), "" | "1") { return Ok(()); }
    Err(io::Error::other(format!("The interrupted save lost {why}, so the previous library was put back. Save to this device again.")))
}

/// [`Publication::set_aside`] for a journal with a record, `None` without one. The catalog that another program has
/// written shows which library it saw. If it wrote none, the better one it is.
pub(super) fn set_aside(root: &Path, journal: &Path, entries: &[PublicationEntry], keep: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let Some(stick) = Stick::open(root, journal, entries)? else { return Ok(None) };
    let theirs = || stick.items.iter().filter(|(item, left)| stick.is_theirs(item, left));
    let saw_the_new: Vec<bool> = theirs().filter(|(item, _)| lists_songs(&item.path)).map(|(_, left)| !left.waits).collect();
    let goal = match saw_the_new.as_slice() {
        [] => stick.better_library()?,
        saw if saw.contains(&true) => Library::New,
        _ => Library::Previous,
    };
    create_dir_all(keep).map_err(at("create the folder", keep))?;
    copy(&journal.join("publication.json"), &keep.join("publication.json"))?;
    stick.arrange(goal, &keep.join("theirs"))?;
    // Nobody has checked this library, so what tells the songs of the previous one is kept. Its songs would fill the stick.
    for (item, left) in &stick.items {
        let tells = catalog(&item.path) || receipt(&item.path) || stick.is_theirs(item, left);
        if !tells || !item.is_old(&item.previous)? { continue; }
        let to = keep.join("previous").join(&item.path);
        if let Some(folder) = to.parent() { create_dir_all(folder)?; }
        rename(&item.previous, &to).map_err(at("keep", &item.previous))?;
    }
    Publication::retire(root, journal)?;
    stick.not_complete(goal)?;
    let theirs = theirs().map(|(item, _)| item.path.clone()).collect();
    Ok(Some(theirs))
}

/// The versions, if the journal has a record of them. FAT keeps local time, so in another time zone everything on a stick
/// seems to be some quarters of an hour older or younger than it was, the record as well.
fn recorded(journal: &Path) -> io::Result<Option<Versions>> {
    let path = journal.join(RECORD);
    if !there(&path)? { return Ok(None); }
    let Ok(Record { now, mut versions }) = serde_json::from_slice(&fs::read(&path)?) else { return Ok(None) };
    let quarter = 15 * 60;
    let shift = date(&path)?.saturating_sub(now).saturating_add(quarter / 2).div_euclid(quarter) * quarter;
    for version in versions.values_mut().flat_map(|(new, old)| [new, old]).flatten() { version.date = version.date.saturating_add(shift); }
    Ok(Some(versions))
}

/// `None` if there is no file.
fn length(path: &Path) -> io::Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(found) => Ok(found.is_file().then_some(found.len())),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(error),
    }
}

fn there(path: &Path) -> io::Result<bool> { Ok(length(path)?.is_some()) }

fn remove(file: &Path) -> io::Result<()> {
    #[cfg(test)]
    tests::ask(file, None)?;
    in_stored_form(file, |path| fs::remove_file(path))?;
    file.parent().map_or(Ok(()), sync_dir)
}

/// Somebody may have deleted the folder since the publication made it.
fn copy(from: &Path, to: &Path) -> io::Result<u64> {
    if let Some(folder) = to.parent() { create_dir_all(folder)?; }
    super::copy(from, to)
}

/// Moves a file, and sees to it that its new name is on the stick before the old one goes, as far as the driver lets it.
pub(super) fn shift(from: &Path, to: &Path) -> io::Result<()> {
    let (old, new) = (from.parent().unwrap_or(from), to.parent().unwrap_or(to));
    create_dir_all(new)?;
    rename(from, to).map_err(at("move", from))?;
    sync_dirs(&[new, old])
}

/// Whether two whole names may lead to one place on the stick. Apple's driver numbers a file by where it starts [OBS
/// `msdosfs_defileid`, same source]. Elsewhere the time has to do: a move copies it along with the name. What has a
/// place of its own was put there by another program, perhaps the same song.
fn may_share_a_place(one: &Path, other: &Path) -> io::Result<bool> {
    let (first, second) = (one.metadata()?, other.metadata()?);
    #[cfg(target_vendor = "apple")]
    let maybe = std::os::unix::fs::MetadataExt::ino(&first) == std::os::unix::fs::MetadataExt::ino(&second);
    #[cfg(not(target_vendor = "apple"))]
    let maybe = first.modified()? == second.modified()?;
    Ok(maybe && same_file_contents(one, other)?)
}

/// Taking a cue out leaves a shorter analysis file, and its header says how long it is [OBS `rbl-anlz`, `PMAI`].
fn says_its_length(path: &Path, bytes: u64) -> io::Result<bool> {
    let mut head = Vec::new();
    fs::File::open(path)?.take(12).read_to_end(&mut head)?;
    let says = head.get(8..12).and_then(|length| length.try_into().ok()).map(u32::from_be_bytes);
    Ok(head.starts_with(b"PMAI") && says.map(u64::from) == Some(bytes))
}

/// A long name can lie across two sectors of its folder. A pull between erasing the two leaves the file under the
/// short name that FAT keeps for old systems. Gives such a file its long name back.
fn long_name_again(missing: &Path, is_it: impl Fn(&Path) -> io::Result<bool>) -> io::Result<bool> {
    let Some(folder) = missing.parent().filter(|folder| folder.is_dir()) else { return Ok(false) };
    if there(missing)? { return Ok(false); }
    let mut found = None;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if is_short_for(&path, missing) && length(&path)? != Some(0) && is_it(&path)? && found.replace(path).is_some() {
            return Ok(false); // Two of them: no way to tell.
        }
    }
    let Some(short) = found else { return Ok(false) };
    rename(&short, missing)?;
    sync_dir(folder)?;
    Ok(true)
}

/// Whether FAT can have made `short` from `long`: `LONGNA~1.MP3` for `Long name.mp3`. Drivers differ in how many letters
/// they keep, and in what becomes of those that old systems do not know.
fn is_short_for(short: &Path, long: &Path) -> bool {
    use unicode_normalization::UnicodeNormalization;
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().nfc().collect::<String>();
    let (short, long) = (name(short), name(long));
    let (base, kind) = short.rsplit_once('.').unwrap_or((&short, ""));
    let (long_base, long_kind) = long.rsplit_once('.').unwrap_or((&long, ""));
    let Some((start, number)) = base.rsplit_once('~') else { return false };
    let like = |short: &str, long: &str, letters: usize| {
        let mut long = long.chars().filter(|c| !matches!(c, ' ' | '.')).map(|c| c.to_ascii_uppercase());
        short.chars().take(letters).all(|c| long.next().is_some_and(|other| c == other || c == '_' || !c.is_ascii()))
    };
    base.chars().count() <= 8 && !start.is_empty() && !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
        && !short.contains(|c: char| c.is_ascii_lowercase() || c == ' ')
        && like(start, long_base, 2) && kind.chars().count() == long_kind.chars().count().min(3) && like(kind, long_kind, 3)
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

/// Takes away what can keep the app from reading a stick at all, before anything is read. The first save on a stick
/// makes the library's own folders before it has a journal, so an empty file can be left of one. And a player can leave
/// a finished `SQLite` journal beside its catalog.
pub fn clear_the_first_folders(root: &Path) -> io::Result<()> {
    for folder in ["Contents", "PIONEER/rekordbox", "PIONEER/USBANLZ", ".PIONEER/rekordbox", ".PIONEER/USBANLZ"] {
        clear_the_way(root, &root.join(folder))?;
    }
    for folder in ["PIONEER/rekordbox", ".PIONEER/rekordbox"] {
        let Ok(files) = fs::read_dir(root.join(folder)) else { continue };
        for path in files.flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|kind| kind == "db-journal")) {
            if is_finished(&path)? { remove(&path)?; }
        }
    }
    Ok(())
}

/// `SQLite` itself ignores a journal that is empty or starts with a zero. One that somebody is writing just now can look
/// the same for a moment.
fn is_finished(journal: &Path) -> io::Result<bool> {
    let mut first = [1];
    let mut file = fs::File::open(journal)?;
    let written = file.metadata()?.modified()?;
    if written.elapsed().is_ok_and(|age| age < Duration::from_secs(60)) { return Ok(false); }
    Ok(file.read(&mut first)? == 0 || first == [0])
}

/// [`clear_the_way`] for a folder that is about to be made. Only what lies in the library can be left of a save, so an
/// empty file in the way of any other folder stays, on a stick as on a computer.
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

/// What a pull left of earlier saves under names that nobody looks for: the small files that [`write`] was making in the
/// library's own folder, and the folder of a save that has only half of its name left.
pub(super) fn clear_other_leftovers(root: &Path) {
    let inside = |folder: &str| -> Vec<(String, PathBuf)> {
        let entries = fs::read_dir(root.join(folder)).into_iter().flatten().flatten();
        entries.map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path())).collect()
    };
    for (name, path) in inside("PIONEER/rbxport").into_iter().chain(inside(".PIONEER/rbxport")) {
        if name.starts_with(".tmp") && path.is_file() { let _ = remove(&path); }
    }
    for (name, path) in inside("") {
        if !name.strip_prefix("RBXPOR~").is_some_and(|number| number.bytes().all(|c| c.is_ascii_digit())) { continue; }
        if there(&path.join("publication.json")).unwrap_or(false) { let _ = super::remove_tree(&path); }
        if length(&path).is_ok_and(|bytes| bytes == Some(0)) { let _ = remove(&path); }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "half_done_tests.rs"]
pub(super) mod tests;
