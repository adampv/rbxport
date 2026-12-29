//! Files that come into the app or leave it through Apple's dialogs, which work with copies.
//!
//! Songs that were picked one by one arrive in a folder that iPadOS empties, so they move into the app's own music folder.
//! That folder also shows in Files. A file that the app makes for the person is written into a folder of its own first,
//! and Apple's dialog then asks where to keep it.
use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// How deep the app's folder is searched for a song that is already there.
const DEPTH: usize = 8;
/// The folder for files on their way out, inside the one for temporary files.
const OUT: &str = "rbxport-out";
/// The longest file name that every drive takes, less some room for iPadOS to add a number.
const LONGEST_NAME: usize = 200;

/// Moves a copy into `documents/Music` and says where the song is now. A song that is anywhere in `documents` already,
/// with the same name and the same content, is not kept twice.
pub fn keep(copy: &Path, documents: &Path) -> io::Result<PathBuf> {
    let name = copy.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    if let Some(found) = twin(copy, name, copy.metadata()?.len(), documents, DEPTH) {
        // iPadOS clears it away otherwise.
        let _ = std::fs::remove_file(copy);
        return Ok(found);
    }
    let folder = documents.join("Music");
    std::fs::create_dir_all(&folder)?;
    let kept = free_name(&folder, Path::new(name));
    if std::fs::rename(copy, &kept).is_err() {
        // Not on the same drive.
        std::fs::copy(copy, &kept).inspect_err(|_| { let _ = std::fs::remove_file(&kept); })?;
        let _ = std::fs::remove_file(copy);
    }
    Ok(kept)
}

/// Which of these songs a player would trip over, and why. iPadOS makes the copies that the app gets, and one that was cut
/// short looks like any other.
pub fn faults(songs: &[PathBuf]) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let look = || {
        let mut found = Vec::new();
        while let Some((at, song)) = { let at = next.fetch_add(1, Relaxed); songs.get(at).map(|song| (at, song)) } {
            let name = song.file_name().unwrap_or_default().to_string_lossy();
            found.extend(fault(song).map(|why| (at, format!("{name}: {why}"))));
        }
        found
    };
    let mut found: Vec<_> = std::thread::scope(|all| {
        let workers: Vec<_> = (0..4).map(|_| all.spawn(look)).collect();
        workers.into_iter().filter_map(|worker| worker.join().ok()).flatten().collect()
    });
    found.sort_unstable();
    found.into_iter().map(|(_, text)| text).collect()
}

fn fault(song: &Path) -> Option<String> {
    // The others say in their headers how long they are. Of a FLAC, only its sound tells how much is there.
    let decode = song.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("flac"));
    let options = rbl_stickcheck::Options { from_drive: false, decode, ..Default::default() };
    let checked = rbl_stickcheck::check_song(song, &options).ok()?;
    checked.faults.into_iter().find(|fault| fault.level == rbl_stickcheck::Level::Error).map(|fault| fault.text)
}

fn twin(copy: &Path, name: &OsStr, size: u64, folder: &Path, depth: usize) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        // What the person deletes in Files lies in `.Trash` for a while, and is gone for good later.
        if entry.file_name().to_string_lossy().starts_with('.') { continue; }
        if kind.is_dir() { folders.push(entry.path()); }
        else if kind.is_file() && entry.file_name() == name && entry.metadata().is_ok_and(|found| found.len() == size)
            && same_content(copy, &entry.path()).unwrap_or(false) { return Some(entry.path()); }
    }
    if depth == 0 { return None; }
    folders.iter().find_map(|folder| twin(copy, name, size, folder, depth - 1))
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let (mut left, mut right) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let read = a.read(&mut left)?;
        if read == 0 { return Ok(b.read(&mut right)? == 0); }
        if b.read_exact(&mut right[..read]).is_err() || left[..read] != right[..read] { return Ok(false); }
    }
}

/// `Song.mp3`, or `Song 2.mp3` when that name is taken by another song.
fn free_name(folder: &Path, name: &Path) -> PathBuf {
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let ending = name.extension().map(|ending| format!(".{}", ending.to_string_lossy())).unwrap_or_default();
    let (mut path, mut number) = (folder.join(name), 2);
    while path.symlink_metadata().is_ok() {
        path = folder.join(format!("{stem} {number}{ending}"));
        number += 1;
    }
    path
}

/// Where the app writes a file that Apple's dialog will hand over. The folder is new, so the name is always free.
pub fn new_file(temporary: &Path, name: &str) -> io::Result<PathBuf> {
    let folder = temporary.join(OUT).join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join(file_name(name)))
}

/// Whether this is a file that came from [`new_file`]. Nothing else is ever handed over, and nothing else deleted.
pub fn is_ours(temporary: &Path, file: &Path) -> bool {
    file.strip_prefix(temporary.join(OUT)).is_ok_and(|rest| {
        let parts: Vec<_> = rest.components().collect();
        parts.len() == 2 && parts.iter().all(|part| matches!(part, std::path::Component::Normal(_)))
    })
}

/// Removes a file that was handed over, with its folder.
pub fn forget(temporary: &Path, file: &Path) {
    if let Some(folder) = file.parent().filter(|_| is_ours(temporary, file)) { let _ = std::fs::remove_dir_all(folder); }
}

/// Removes what an earlier run of the app left.
pub fn forget_all(temporary: &Path) { let _ = std::fs::remove_dir_all(temporary.join(OUT)); }

/// A playlist can be called "House/Techno", and a file cannot.
fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|letter| if letter.is_control() || matches!(letter, '/' | '\\' | ':') { '-' } else { letter }).collect();
    let clean = clean.trim().trim_start_matches('.');
    let (stem, ending) = clean.rsplit_once('.').map_or((clean, String::new()), |(stem, ending)| (stem, format!(".{ending}")));
    let mut end = stem.len().min(LONGEST_NAME.saturating_sub(ending.len()));
    while !stem.is_char_boundary(end) { end -= 1; }
    let stem = stem[..end].trim_end();
    format!("{}{ending}", if stem.is_empty() { "rbxport" } else { stem })
}
