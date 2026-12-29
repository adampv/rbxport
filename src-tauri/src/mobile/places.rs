//! The sticks, drives and folders that the person has opened to the app.
//!
//! iPadOS shows an app nothing outside its own folder until the person picks it in Apple's dialog. A pick comes with a
//! permission, which ends with the app, and with a "bookmark", from which iPadOS can find the same place again. This
//! file keeps both, so a stick has to be picked once and not every time.
//!
//! Apple does not promise that a bookmark still works after a drive was unplugged (`docs/ipad/stick-safety.md`). So a
//! place that is gone is looked for where it was, then through its bookmark, and else it waits to be picked again.
//!
//! All questions to iPadOS go through [`System`], so these rules are tested on any computer (`tests/ipad_places.rs`).
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use rbl_devices::Device;
use serde::{Deserialize, Serialize};

/// How long a place that is gone is left alone before its bookmark is tried again.
const PAUSE: Duration = Duration::from_secs(8);
/// iPadOS has room for only so many permissions, and Apple does not say for how many. A folder counts once, with all that
/// is in it.
const MOST_DRIVES: usize = 20;
const MOST_FOLDERS: usize = 100;
/// The folder in which iPadOS shows sticks and other drives, one folder with a long number for each.
pub const SERVICE: &str = "com.apple.filesystems.userfsd";

/// What this file asks of iPadOS.
pub trait System: Send + Sync {
    /// A permission. It ends when it is dropped.
    type Access: Send;
    /// Finds the place a bookmark stands for, and gets the permission to use it.
    fn find(&self, bookmark: &[u8]) -> Option<Pick<Self::Access>>;
    /// Whether the app can look into this folder now.
    fn opens(&self, folder: &Path) -> bool;
    /// The drive that holds this folder.
    fn drive(&self, folder: &Path) -> Option<Drive>;
}

/// A place as iPadOS hands it out.
pub struct Pick<A> {
    pub path: PathBuf,
    /// The name that Files shows, if iPadOS says it.
    pub name: Option<String>,
    /// A new bookmark. `None` when the one that led here is still good.
    pub bookmark: Option<Vec<u8>>,
    pub access: A,
}

/// What iPadOS says about a drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// The folder it starts at.
    pub root: PathBuf,
    /// `msdos` for FAT, `exfat`, `apfs`... Nobody has said yet what iPadOS calls them, so another name is no reason to
    /// refuse a stick. It cannot write on a format that it does not know itself.
    pub format: String,
    /// The space is counted in pieces of this size.
    pub piece: u64,
    pub pieces: u64,
    pub free_pieces: u64,
    pub read_only: bool,
    /// Plugged in, and not somewhere in the network.
    pub local: bool,
    /// The app itself lives on it, so it is the iPad's own storage.
    pub inside: bool,
}

/// What stays the same about a stick for as long as it is not formatted again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Medium {
    format: String,
    bytes: u64,
}

impl Drive {
    fn medium(&self) -> Medium { Medium { format: self.format.clone(), bytes: self.bytes() } }

    fn bytes(&self) -> u64 { self.pieces.saturating_mul(self.piece) }

    /// The format's name on a box. Only a FAT32 drive has this many pieces, by Microsoft's definition of FAT.
    pub fn format_name(&self) -> String {
        match self.format.to_ascii_lowercase().as_str() {
            "msdos" if self.pieces >= 65_525 => "FAT32".into(),
            "msdos" => "FAT".into(),
            "exfat" => "exFAT".into(),
            "hfs" => "HFS+".into(),
            "apfs" => "APFS".into(),
            _ => self.format.clone(),
        }
    }
}

/// Why this is not a drive to write on, in words for a person.
pub fn refusal(picked: &Path, drive: Option<&Drive>) -> Option<String> {
    let Some(drive) = drive else {
        return Some("iPadOS does not say what this is. Is the stick still plugged in? Pull it out, plug it in again, and choose it once more.".into());
    };
    if drive.inside {
        return Some("That is a folder on this iPad, not a stick. In Apple's window, tap the name of the stick in the list on the left. Then tap Open.".into());
    }
    if !starts_at(picked, drive) {
        return Some("That is a folder, not a whole stick. In Apple's window, tap the name of the stick in the list on the left. Then tap Open, without going into a folder.".into());
    }
    if !drive.local && !of_service(picked) {
        return Some("That is a drive in the network. A stick for a player has to be plugged into the iPad.".into());
    }
    if drive.read_only {
        return Some(format!("iPadOS can read this drive but not write on it. Its format is {}. Players take FAT32 and exFAT.", drive.format_name()));
    }
    None
}

/// Whether the drive starts at this folder. The second way is for the case that iPadOS calls the start of the drive
/// something else than the dialog does.
fn starts_at(folder: &Path, drive: &Drive) -> bool { plain(folder) == plain(&drive.root) || of_service(folder) }

/// Every folder of this service is one drive that is plugged in.
fn of_service(folder: &Path) -> bool { folder.parent().and_then(Path::file_name).is_some_and(|service| service == SERVICE) }

/// `/var` is a second name of `/private/var`, and iPadOS uses both.
pub(super) fn plain(path: &Path) -> PathBuf {
    path.strip_prefix("/private").map_or_else(|_| path.to_owned(), |rest| Path::new("/").join(rest))
}

/// What is kept in the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    path: PathBuf,
    name: String,
    /// In base64.
    bookmark: String,
    /// For a whole drive, which is listed as one. Nothing for a folder of songs.
    medium: Option<Medium>,
}

struct Place<A> {
    kept: Kept,
    access: Option<A>,
    here: bool,
    /// The app has let go of it, so that the person can pull it out.
    resting: bool,
    /// When its bookmark was tried.
    tried: Option<Instant>,
}

impl<A> Place<A> {
    fn is_drive(&self) -> bool { self.kept.medium.is_some() }
}

pub struct Places<S: System> {
    system: S,
    /// The app's own folder. It needs no permission.
    home: PathBuf,
    file: PathBuf,
    list: Mutex<Vec<Place<S::Access>>>,
}

impl<S: System> Places<S> {
    /// Reads what was kept. Nothing is opened yet, see [`Self::reopen`].
    pub fn new(system: S, home: PathBuf, file: PathBuf) -> Self {
        let kept: Vec<Kept> = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let list = kept.into_iter().map(|kept| Place { kept, access: None, here: false, resting: false, tried: None }).collect();
        Self { system, home, file, list: Mutex::new(list) }
    }

    fn list(&self) -> MutexGuard<'_, Vec<Place<S::Access>>> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether any folder of songs is kept. The library should wait for those.
    pub fn has_folders(&self) -> bool {
        self.list().iter().any(|place| !place.is_drive())
    }

    /// Asks for all permissions again, once at the start of the app.
    pub fn reopen(&self) {
        let now = Instant::now();
        let (drives, folders): (Vec<_>, Vec<_>) = self.list().iter_mut().map(|place| {
            place.tried = Some(now);
            (place.is_drive(), place.kept.bookmark.clone())
        }).partition(|(drive, _)| *drive);
        // A folder can be on a server that is gone, and that takes long to find out. The drives do not wait for it.
        std::thread::scope(|scope| for bookmarks in [drives, folders] {
            scope.spawn(move || for (_, bookmark) in bookmarks { self.follow(&bookmark); });
        });
    }

    /// Takes in what the person picked, and says under which path the app can use it. With `drive`, only a stick or
    /// another whole drive will do; an answer for the person comes back otherwise.
    pub fn take(&self, pick: Pick<S::Access>, drive: bool) -> Result<PathBuf, String> {
        // The app can always open its own folder, and iPadOS moves it with every update. A path of that folder has to
        // start as the app itself writes it, because songs are found again by it.
        let own = self.own(&pick.path);
        let facts = self.system.drive(&pick.path);
        let refused = refusal(&pick.path, facts.as_ref());
        if drive { if let Some(text) = refused { return Err(text); } }
        if let Some(own) = own { return Ok(own); }
        if !self.system.opens(&pick.path) { return Err("iPadOS does not let the app open this folder.".into()); }
        let path = pick.path.clone();
        let kept = Kept {
            path: pick.path, name: pick.name.unwrap_or_default(),
            bookmark: base64::engine::general_purpose::STANDARD.encode(pick.bookmark.unwrap_or_default()),
            // A drive picked as a folder of songs is a drive all the same.
            medium: facts.filter(|_| refused.is_none()).map(|facts| facts.medium()),
        };
        let folder = kept.medium.is_none();
        let mut list = self.list();
        // The old permission ends only after the new one has begun, so nothing that is being read is cut off. A folder also
        // stands for the ones in it.
        let inside = |place: &Place<S::Access>| folder && !place.is_drive() && plain(&place.kept.path).starts_with(plain(&path));
        let mut old = take_out(&mut list, |place| place.kept.path == path || inside(place));
        if list.iter().filter(|place| place.is_drive() != folder).count() >= if folder { MOST_FOLDERS } else { MOST_DRIVES } {
            // One that is away makes room. One that is there stays: a song in it may be playing, or on its way to a stick.
            let Some(away) = list.iter().position(|place| place.is_drive() != folder && !place.here) else {
                return Err("The app cannot keep more places than it has now. Choose the folder that all your folders of songs are in: it counts as one.".into());
            };
            old.push(list.remove(away));
        }
        list.push(Place { kept, access: Some(pick.access), here: true, resting: false, tried: None });
        self.keep(&list);
        drop(list);
        drop(old);
        Ok(path)
    }

    /// The path of something in the app's own folder, as the app writes it.
    pub fn own(&self, path: &Path) -> Option<PathBuf> {
        plain(path).strip_prefix(plain(&self.home)).ok().map(|rest| self.home.join(rest))
    }

    /// The drives that are plugged in now.
    pub fn drives(&self) -> Vec<Device> { self.drives_at(Instant::now()) }

    /// [`Self::drives`], at a time that a test can choose.
    pub fn drives_at(&self, now: Instant) -> Vec<Device> {
        self.look(now, true);
        let there: Vec<_> = self.list().iter().filter(|place| place.here && !place.resting && place.is_drive()).map(|place| place.kept.clone()).collect();
        there.into_iter().filter_map(|kept| {
            let facts = self.system.drive(&kept.path)?;
            Some(Device {
                name: if kept.name.is_empty() { "USB drive".into() } else { kept.name },
                total_bytes: facts.bytes(),
                free_bytes: facts.free_pieces.saturating_mul(facts.piece),
                file_system: facts.format_name(),
                removable: true,
                volume_id: rbl_devices::volume_id(&kept.path),
                mount_point: kept.path,
            })
        }).collect()
    }

    /// Finds folders of songs again that were away. Not a part of [`Self::drives`], because a server that is gone may
    /// answer after a minute, and no stick should wait for that.
    pub fn folders_at(&self, now: Instant) { self.look(now, false); }

    /// Sees which drives, or which folders, are still there, and looks for one that is not.
    fn look(&self, now: Instant, drives: bool) {
        // The list is free while iPadOS answers.
        let asked: Vec<_> = self.list().iter().filter(|place| place.is_drive() == drives && place.access.is_some()).map(|place| place.kept.clone()).collect();
        let answers: Vec<_> = asked.into_iter().map(|kept| (self.is_here(&kept), kept)).collect();
        let lost = {
            let mut list = self.list();
            for place in list.iter_mut() {
                // One that was picked again in the meantime is another one.
                let Some((here, _)) = answers.iter().find(|(_, kept)| *kept == place.kept) else { continue };
                place.here = *here;
                place.resting &= here;
            }
            // One at a time, and not often: iPadOS can take a moment for it, and the answer for a stick at home is no.
            list.iter_mut()
                .filter(|place| place.is_drive() == drives && !place.here && place.tried.is_none_or(|tried| now.saturating_duration_since(tried) >= PAUSE))
                .min_by_key(|place| place.tried)
                .map(|place| { place.tried = Some(now); place.kept.bookmark.clone() })
        };
        if let Some(bookmark) = lost { self.follow(&bookmark); }
    }

    /// Does not list a drive any more, until it was away or is picked again.
    pub fn let_go(&self, root: &Path) {
        for place in self.list().iter_mut().filter(|place| place.kept.path == root) { place.resting = true; }
    }

    /// A stick that was pulled out may leave its folder behind, empty and on the iPad. A set written there would be lost, so
    /// the drive behind the folder has to be the one that was picked.
    fn is_here(&self, kept: &Kept) -> bool {
        self.system.opens(&kept.path) && kept.medium.as_ref().is_none_or(|medium| {
            self.system.drive(&kept.path).is_some_and(|drive| drive.medium() == *medium && refusal(&kept.path, Some(&drive)).is_none())
        })
    }

    /// Goes where a bookmark leads. The list is free meanwhile, because this can take a moment.
    fn follow(&self, bookmark: &str) {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(bookmark) else { return };
        if bytes.is_empty() { return; }
        let Some(pick) = self.system.find(&bytes) else { return };
        let known = |list: &[Place<S::Access>]| list.iter().position(|place| place.kept.bookmark == bookmark);
        let Some(before) = ({ let list = self.list(); known(&list).map(|at| list[at].kept.clone()) }) else { return };
        let mut now = Kept { path: pick.path, ..before.clone() };
        if let Some(name) = pick.name.filter(|name| !name.is_empty()) { now.name = name; }
        if let Some(fresh) = pick.bookmark { now.bookmark = base64::engine::general_purpose::STANDARD.encode(fresh); }
        let here = self.is_here(&now);
        let mut list = self.list();
        // Picked again or pushed out of the list in the meantime.
        let Some(at) = known(&list) else { return };
        let place = &mut list[at];
        place.kept = now.clone();
        place.here = here;
        let old = place.access.replace(pick.access);
        // Two bookmarks can lead to one place, when a drive was picked again under another path.
        let twins = take_out(&mut list, |place| place.kept.path == now.path && place.kept.bookmark != now.bookmark);
        if before != now || !twins.is_empty() { self.keep(&list); }
        drop(list);
        drop((old, twins));
    }

    fn keep(&self, list: &[Place<S::Access>]) {
        let kept: Vec<_> = list.iter().map(|place| &place.kept).collect();
        let saved = serde_json::to_vec_pretty(&kept).map_err(std::io::Error::other).and_then(|text| {
            if let Some(folder) = self.file.parent() { std::fs::create_dir_all(folder)?; }
            rbl_core::durable::write(&self.file, &text)
        });
        // The places stay open until the app ends, and are picked again after that.
        if let Err(error) = saved { tracing::warn!(%error, "could not remember the chosen drives and folders"); }
    }
}

fn take_out<A>(list: &mut Vec<Place<A>>, which: impl Fn(&Place<A>) -> bool) -> Vec<Place<A>> {
    let (out, stay) = std::mem::take(list).into_iter().partition(which);
    *list = stay;
    out
}
