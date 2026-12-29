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
/// iPadOS limits how many permissions an app can hold at a time.
const MOST: usize = 20;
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
    /// `msdos` for FAT, `exfat`, `apfs`...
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
    if !drive.local {
        return Some("That is a drive in the network. A stick for a player has to be plugged into the iPad.".into());
    }
    if !matches!(drive.format.to_ascii_lowercase().as_str(), "msdos" | "exfat" | "hfs" | "apfs") {
        return Some(format!("The app does not know this format: \u{201c}{}\u{201d}. It writes only on formats it knows, so that nothing on the stick can break.", drive.format));
    }
    if drive.read_only {
        return Some(format!("iPadOS can read this drive but not write on it. Its format is {}. Players take FAT32 and exFAT.", drive.format_name()));
    }
    None
}

/// Whether the drive starts at this folder. The second way is for the case that iPadOS calls the start of the drive
/// something else than the dialog does: every folder of this service is one drive.
fn starts_at(folder: &Path, drive: &Drive) -> bool {
    plain(folder) == plain(&drive.root) || folder.parent().and_then(Path::file_name).is_some_and(|service| service == SERVICE)
}

/// `/var` is a second name of `/private/var`, and iPadOS uses both.
fn plain(path: &Path) -> PathBuf {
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
        self.list().iter().any(|place| place.kept.medium.is_none())
    }

    /// Asks for all permissions again, once at the start of the app. Folders come first: they hold songs.
    pub fn reopen(&self) {
        let now = Instant::now();
        let mut bookmarks: Vec<_> = self.list().iter_mut().map(|place| {
            place.tried = Some(now);
            (place.kept.medium.is_some(), place.kept.bookmark.clone())
        }).collect();
        bookmarks.sort_by_key(|(drive, _)| *drive);
        for (_, bookmark) in bookmarks { self.follow(&bookmark); }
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
        let mut list = self.list();
        // The old permission ends only after the new one has begun, so nothing that is being read is cut off.
        let old = take_out(&mut list, |place| place.kept.path == path);
        list.push(Place { kept, access: Some(pick.access), here: true, resting: false, tried: None });
        while list.len() > MOST {
            // A folder of songs goes last.
            let gone = list.iter().position(|place| !place.here && place.kept.medium.is_some()).or_else(|| list.iter().position(|place| !place.here));
            list.remove(gone.unwrap_or(0));
        }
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
        let lost = {
            let mut list = self.list();
            for place in list.iter_mut() {
                place.here = place.access.is_some() && self.is_here(&place.kept);
                place.resting &= place.here;
            }
            // One at a time, and not often: iPadOS can take a moment for it, and the answer for a stick at home is no.
            list.iter_mut()
                .filter(|place| !place.here && place.tried.is_none_or(|tried| now.saturating_duration_since(tried) >= PAUSE))
                .min_by_key(|place| place.tried)
                .map(|place| { place.tried = Some(now); place.kept.bookmark.clone() })
        };
        if let Some(bookmark) = lost { self.follow(&bookmark); }
        self.list().iter().filter(|place| place.here && !place.resting && place.kept.medium.is_some()).filter_map(|place| {
            let facts = self.system.drive(&place.kept.path)?;
            Some(Device {
                name: if place.kept.name.is_empty() { "USB drive".into() } else { place.kept.name.clone() },
                mount_point: place.kept.path.clone(),
                total_bytes: facts.bytes(),
                free_bytes: facts.free_pieces.saturating_mul(facts.piece),
                file_system: facts.format_name(),
                removable: true,
                volume_id: rbl_devices::volume_id(&place.kept.path),
            })
        }).collect()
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
        let mut list = self.list();
        // Picked again or pushed out of the list in the meantime.
        let Some(place) = list.iter_mut().find(|place| place.kept.bookmark == bookmark) else { return };
        let before = place.kept.clone();
        place.kept.path = pick.path;
        if let Some(name) = pick.name.filter(|name| !name.is_empty()) { place.kept.name = name; }
        if let Some(fresh) = pick.bookmark { place.kept.bookmark = base64::engine::general_purpose::STANDARD.encode(fresh); }
        place.here = self.is_here(&place.kept);
        let old = place.access.replace(pick.access);
        let now = place.kept.clone();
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
