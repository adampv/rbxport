//! Files that come into the app or leave it through Apple's dialogs, which work with copies.
//!
//! Songs that were picked one by one arrive in a folder that iPadOS empties, so they move into the app's own music folder.
//! That folder also shows in Files. A file that the app makes for the person is written into a folder of its own first,
//! and Apple's dialog then asks where to keep it.
use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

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

fn twin(copy: &Path, name: &OsStr, size: u64, folder: &Path, depth: usize) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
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
