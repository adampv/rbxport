//! iPadOS gives the app's folder another path with every update of the app. Song paths in the library take care of that
//! themselves (`rbl_db::app_folder`). But the engine also notes full paths in small files: where backups go, where the
//! songs of another computer lie, which library is open, what an unfinished edit was about. This puts the new path into
//! them, before the engine reads them.
use std::io::Result;
use std::path::{Path, PathBuf};

/// Holds the path from last time.
const NOTE: &str = "app-folder.txt";

/// `state` is the engine's own folder for such files, and `others` are the ones elsewhere.
pub fn follow(home: &Path, state: &Path, others: &[PathBuf]) -> Result<()> {
    let (note, now) = (state.join(NOTE), format!("{}/", home.display()));
    let before = std::fs::read_to_string(&note).unwrap_or_default();
    if before == now { return Ok(()); }
    if !before.is_empty() {
        let mut files = others.to_vec();
        settings_in(state, 2, &mut files);
        for file in files { swap(&file, &before, &now)?; }
    }
    // Comes last. A start that is cut off before this does it all again.
    rbl_core::durable::create_dir_all(state)?;
    rbl_core::durable::write(&note, now.as_bytes())
}

/// The notes of unfinished edits lie two folders deep.
fn settings_in(folder: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 { settings_in(&path, depth - 1, found); }
        } else if path.extension().is_some_and(|ending| ending == "json") {
            found.push(path);
        }
    }
}

fn swap(file: &Path, before: &str, now: &str) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(()) };
    if !text.contains(before) { return Ok(()); }
    rbl_core::durable::write(file, text.replace(before, now).as_bytes())
}
