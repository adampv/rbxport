//! The names the stick itself holds, compared with the ones in the library.

use crate::{names, Level, Report};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

/// Every file below `Contents`, by its path as the stick spells it.
pub(crate) struct NamesOnStick {
    exact: BTreeMap<String, (PathBuf, u64)>,
    by_key: BTreeMap<String, String>,
}

impl NamesOnStick {
    pub fn read(root: &Path, report: &mut Report) -> Self {
        let mut this = Self { exact: BTreeMap::new(), by_key: BTreeMap::new() };
        let mut hidden = 0_usize;
        let mut folders = vec![(root.join("Contents"), "/Contents".to_owned())];
        while let Some((folder, relative)) = folders.pop() {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    report.add(Level::Error, "unreadable", relative.trim_start_matches('/'), format!("The stick does not give this folder back: {error}."));
                    continue;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        report.add(Level::Error, "unreadable", relative.trim_start_matches('/'), format!("The stick does not list this folder to the end: {error}."));
                        break;
                    }
                };
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    report.add(Level::Error, "unreadable-name", relative.trim_start_matches('/'), format!("A name in this folder is not valid text: {}.", name.display()));
                    continue;
                };
                // Where macOS keeps what FAT32 has no room for. Players skip them.
                if name.starts_with("._") {
                    hidden += 1;
                    continue;
                }
                let path = format!("{relative}/{name}");
                match entry.metadata() {
                    Ok(meta) if meta.is_dir() => folders.push((entry.path(), path)),
                    Ok(meta) => {
                        this.by_key.insert(names::key(&path), path.clone());
                        this.exact.insert(path, (entry.path(), meta.len()));
                    }
                    Err(error) => report.add(Level::Error, "unreadable", path.trim_start_matches('/'), format!("The stick does not give this file back: {error}.")),
                }
            }
        }
        if hidden > 0 {
            report.add(Level::Note, "hidden-files", "", format!("{hidden} hidden \"._\" files lie next to the songs. A Mac makes them when files are copied by hand; players skip them."));
        }
        this
    }

    /// Where the library's `path` is on the stick, and whether it is spelled
    /// the same there.
    pub fn find(&self, path: &str, report: &mut Report) -> Option<PathBuf> {
        let file = path.trim_start_matches('/');
        for name in file.split('/') {
            for fault in names::fat_faults(name) {
                report.add(Level::Error, "bad-name", file, format!("The library names it with {fault}, which a FAT32 stick cannot hold."));
            }
        }
        if let Some((found, _)) = self.exact.get(path) {
            return Some(found.clone());
        }
        let other = self.by_key.get(&names::key(path))?;
        // Apple's systems list composed names of a FAT stick in their
        // decomposed form, so there the difference says nothing.
        if !(cfg!(target_vendor = "apple") && names::composed(other) == names::composed(path)) {
            report.add(Level::Warning, "spelled-differently", file, format!("The stick spells it {other}. A player may not find it."));
        }
        self.exact.get(other).map(|(found, _)| found.clone())
    }

    /// Files with the ending of a song, with their sizes.
    pub fn songs(&self) -> impl Iterator<Item = (&str, u64)> {
        self.exact.iter().filter(|(path, _)| crate::folder::is_song(path)).map(|(path, (_, size))| (path.as_str(), *size))
    }
}
