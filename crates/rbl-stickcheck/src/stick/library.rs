//! Both player libraries and the export's own record, read from the stick into
//! a private folder and parsed there.

use crate::{read::Reader, Level, Options, Report};
use rbl_export::{snapshot, Manifest};
use rbl_pdb::{PageType, Pdb};
use std::{collections::{BTreeMap, BTreeSet}, io, path::Path};

/// One song as the library lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Listed {
    pub id: u32,
    pub title: String,
    pub path: String,
    pub file_name: String,
    pub analysis: String,
    pub size: u64,
    pub rate: u32,
    pub seconds: u32,
    pub kbps: u32,
}

pub(super) struct Library {
    pub songs: Vec<Listed>,
    pub playlists: usize,
    pub playlist_entries: usize,
    pub record: Option<Manifest>,
    pub cues: BTreeMap<u32, Vec<(i64, i64)>>,
}

/// `None` when there is no library a song could be looked up in.
pub(super) fn read(root: &Path, options: &Options<'_>, reader: &mut Reader, report: &mut Report) -> Option<Library> {
    let name = match rbl_export::export_root_name(root) {
        Ok(name) => name,
        Err(error) => {
            report.add(Level::Error, "two-libraries", "", error.to_string());
            return None;
        }
    };
    let copy = match copy(root, name, reader, report) {
        Ok(copy) => copy,
        Err(error) => {
            report.add(Level::Error, "unreadable-library", format!("{name}/rekordbox"), format!("The library cannot be read from the stick: {error}."));
            return None;
        }
    };
    let record = Manifest::load(copy.path());
    match &record {
        Some(record) => receipts(root, record, options, reader, report),
        // Not a warning: a song with a damaged middle can still decode to its end.
        None => report.add(Level::Error, "no-record", rbl_export::manifest::MANIFEST_PATH, "RBXport's record of the export is missing or damaged. Without it nobody can tell whether the songs are still what was copied. Sync to this stick again."),
    }
    let mut library = Library { songs: Vec::new(), playlists: 0, playlist_entries: 0, record, cues: BTreeMap::new() };
    let classic = classic(copy.path(), name, report);
    let one = one(copy.path(), name, report, &mut library.cues);
    agree(classic.as_deref(), one.as_deref(), report);
    match rbl_export::verify_databases(copy.path()) {
        Ok(verified) => {
            library.playlists = verified.playlists;
            library.playlist_entries = verified.playlist_entries;
            for error in verified.errors {
                report.add(Level::Error, "libraries-disagree", format!("{name}/rekordbox"), format!("{error}."));
            }
        }
        Err(error) => report.add(Level::Error, "damaged-library", format!("{name}/rekordbox"), format!("The libraries cannot be read together: {error}.")),
    }
    if let Ok(read) = snapshot::Snapshot::read(copy.path()) {
        playlists(name, &read, report);
    }
    // Songs either of them lists: a damaged library may have lost some.
    if classic.is_none() && one.is_none() {
        return None;
    }
    library.songs = classic.unwrap_or_default();
    let listed: BTreeSet<_> = library.songs.iter().map(|song| song.path.clone()).collect();
    library.songs.extend(one.into_iter().flatten().filter(|song| !listed.contains(&song.path)));
    Some(library)
}

/// Copies what the parsers read. Whole files, straight from the drive.
fn copy(root: &Path, name: &str, reader: &mut Reader, report: &mut Report) -> io::Result<tempfile::TempDir> {
    let copy = tempfile::tempdir()?;
    for folder in [format!("{name}/rekordbox"), "PIONEER/rbxport".to_owned()] {
        let entries = match std::fs::read_dir(root.join(&folder)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        std::fs::create_dir_all(copy.path().join(&folder))?;
        for entry in entries {
            let entry = entry?;
            let file = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if !entry.metadata()?.is_file() || entry.file_name().to_string_lossy().starts_with("._") {
                continue;
            }
            match reader.read(&entry.path()) {
                Ok(bytes) => std::fs::write(copy.path().join(&file), bytes)?,
                Err(error) => report.add(Level::Error, "unreadable", file, format!("The stick does not give this file back: {error}.")),
            }
        }
    }
    for library in ["export.pdb", "exportLibrary.db"] {
        let file = format!("{name}/rekordbox/{library}");
        if !copy.path().join(&file).is_file() {
            report.add(Level::Error, "missing-library", file, "This library is missing. Older players read export.pdb, the newest read exportLibrary.db; a stick needs both.");
        }
    }
    if let Err(error) = rbl_export::catalogs::require_no_catalog_rollback_journal(&copy.path().join(name).join("rekordbox")) {
        report.add(Level::Error, "unfinished-library", format!("{name}/rekordbox"), error.to_string());
    }
    Ok(copy)
}

/// Compares each library file with the checksum the export recorded when it
/// had finished.
fn receipts(root: &Path, record: &Manifest, options: &Options<'_>, reader: &mut Reader, report: &mut Report) {
    let Some(generation) = &record.generation else {
        report.add(Level::Warning, "no-receipts", rbl_export::manifest::MANIFEST_PATH, "The export's record is incomplete, so the library files cannot be compared with what was written.");
        return;
    };
    for (file, expected) in &generation.databases {
        // SQLite makes this one again whenever it likes.
        if file.ends_with("-shm") {
            continue;
        }
        let now = match reader.read(&root.join(file)) {
            // An empty write-ahead log is the same as none.
            Ok(bytes) if bytes.is_empty() && file.ends_with("-wal") => None,
            Ok(bytes) => Some(blake3::hash(&bytes).to_hex().to_string()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            // Reported when the file was copied.
            Err(_) => continue,
        };
        if now == *expected {
            continue;
        }
        let library = file.contains("/rekordbox/");
        match (library, options.used_since_export) {
            (true, false) => report.add(Level::Error, "changed-library", file.clone(), "This library file is not the one the export wrote. If the stick was in a player since, that is normal: check it again as a used stick. Otherwise it is damaged: sync again."),
            (true, true) => report.add(Level::Note, "changed-library", file.clone(), "A player has written to this library since the export."),
            (false, _) => report.add(Level::Note, "changed-settings", file.clone(), "This settings file has changed since the export."),
        }
    }
}

/// `export.pdb`, which players up to the CDJ-3000 read.
fn classic(copy: &Path, name: &str, report: &mut Report) -> Option<Vec<Listed>> {
    let file = format!("{name}/rekordbox/export.pdb");
    let bytes = std::fs::read(copy.join(&file)).ok()?;
    let pdb = match Pdb::parse(&bytes) {
        Ok(pdb) => pdb,
        Err(error) => {
            report.add(Level::Error, "damaged-library", file, format!("This library cannot be opened: {error}."));
            return None;
        }
    };
    let rows = pdb.table(PageType::Tracks).map(|table| pdb.track_rows(table)).unwrap_or_default();
    let promised = pdb.property().map(|property| property.contents);
    if let Some(promised) = promised.filter(|promised| usize::try_from(*promised).ok() != Some(rows.len())) {
        report.add(Level::Error, "damaged-library", file, format!("This library says it lists {promised} songs, but {} can be read from it.", rows.len()));
    }
    Some(rows.into_iter().map(|row| Listed {
        id: row.id,
        title: row.title,
        path: row.file_path,
        file_name: row.filename,
        analysis: row.analyze_path,
        size: u64::from(row.file_size),
        rate: row.sample_rate,
        seconds: u32::from(row.duration_sec),
        kbps: row.bitrate,
    }).collect())
}

/// `exportLibrary.db`, which the newest players read.
fn one(copy: &Path, name: &str, report: &mut Report, cues: &mut BTreeMap<u32, Vec<(i64, i64)>>) -> Option<Vec<Listed>> {
    let file = format!("{name}/rekordbox/exportLibrary.db");
    if !copy.join(&file).is_file() {
        return None;
    }
    let mut read = || -> Result<Vec<Listed>, String> {
        let database = snapshot::open_catalog_copy(&copy.join(&file)).map_err(|error| error.to_string())?;
        let connection = database.database().connection();
        let sound: String = connection.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0)).map_err(|error| error.to_string())?;
        if sound != "ok" {
            return Err(sound);
        }
        let mut query = connection.prepare(
            "SELECT content_id, COALESCE(title,''), COALESCE(path,''), COALESCE(fileName,''), COALESCE(analysisDataFilePath,''), \
             COALESCE(fileSize,0), COALESCE(samplingRate,0), COALESCE(length,0), COALESCE(bitrate,0) FROM content ORDER BY content_id",
        ).map_err(|error| error.to_string())?;
        let rows = query.query_map([], |row| Ok(Listed {
            id: row.get(0)?,
            title: row.get(1)?,
            path: row.get(2)?,
            file_name: row.get(3)?,
            analysis: row.get(4)?,
            size: row.get::<_, i64>(5)?.unsigned_abs(),
            rate: row.get(6)?,
            seconds: row.get(7)?,
            kbps: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        let songs = rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
        let mut query = connection.prepare("SELECT content_id, COALESCE(kind,0), COALESCE(inUsec,0) / 1000 FROM cue ORDER BY content_id, kind, inUsec").map_err(|error| error.to_string())?;
        let rows = query.query_map([], |row| Ok((row.get::<_, u32>(0)?, (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)))).map_err(|error| error.to_string())?;
        for row in rows {
            let (song, cue) = row.map_err(|error| error.to_string())?;
            cues.entry(song).or_default().push(cue);
        }
        Ok(songs)
    };
    match read() {
        Ok(songs) => Some(songs),
        Err(error) => {
            report.add(Level::Error, "damaged-library", file, format!("This library cannot be read: {error}."));
            None
        }
    }
}

/// The facts [`rbl_export::verify_databases`] does not compare.
fn agree(classic: Option<&[Listed]>, one: Option<&[Listed]>, report: &mut Report) {
    let (Some(classic), Some(one)) = (classic, one) else { return };
    let one: BTreeMap<_, _> = one.iter().map(|song| (song.id, song)).collect();
    for song in classic {
        let Some(other) = one.get(&song.id).filter(|other| **other != song) else { continue };
        let differ: Vec<_> = [
            ("title", song.title != other.title), ("path", song.path != other.path), ("file name", song.file_name != other.file_name),
            ("analysis", song.analysis != other.analysis), ("size", song.size != other.size), ("sample rate", song.rate != other.rate),
            ("length", song.seconds != other.seconds), ("bit rate", song.kbps != other.kbps),
        ].into_iter().filter(|(_, differs)| *differs).map(|(what, _)| what).collect();
        report.add(Level::Error, "libraries-disagree", song.path.trim_start_matches('/'), format!("The two libraries on the stick give a different {}.", differ.join(" and ")));
    }
}

/// Every playlist entry names a song that is listed.
fn playlists(name: &str, read: &snapshot::Snapshot, report: &mut Report) {
    for (file, library) in [("export.pdb", &read.legacy), ("exportLibrary.db", &read.one)] {
        let Some(library) = library else { continue };
        let ids: BTreeSet<_> = library.tracks.iter().map(|track| track.id).collect();
        for playlist in &library.playlists {
            let lost = playlist.tracks.iter().filter(|id| !ids.contains(id)).count();
            if lost > 0 {
                report.add(Level::Error, "damaged-playlist", format!("{name}/rekordbox/{file}"), format!("{lost} entries of the playlist {} name songs that are not in this library.", playlist.name));
            }
        }
    }
}
