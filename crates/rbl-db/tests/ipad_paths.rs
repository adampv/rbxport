//! Song paths in an app folder whose own path changes with every app update.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use rbl_db::app_folder;
use rbl_db::fixture::{self, track_id, Shape};
use rbl_db::path_map::{PathRule, PathRules};
use rbl_db::write::mapped_paths::plan;
use rbl_db::write::Writer;
use rusqlite::params;
use std::path::Path;

fn write_wav(path: &std::path::Path, seconds: u32) {
    let rate = 44_100_u32;
    let samples = rate * seconds;
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    std::fs::write(path, out).unwrap();
}

fn folder_of(w: &Writer, id: &str) -> String {
    w.library().connection().query_row("SELECT FolderPath FROM djmdContent WHERE ID = ?1", [id], |r| r.get(0)).unwrap()
}

fn local_of(w: &Writer, id: &str) -> String {
    w.library().track_paths().resolve(&w.library().stored_path(id).unwrap().unwrap())
}

fn with_slash(p: &Path) -> String { format!("{}/", p.display()) }

/// Import a song, bring over one with a Mac path, then "update the app": the folder gets a new path.
fn run(stand_in: bool) -> (bool, bool, usize, usize) {
    let root = tempfile::tempdir().unwrap();
    let (old, new) = (root.path().join("AAAA-1111"), root.path().join("BBBB-2222"));
    std::fs::create_dir_all(old.join("Documents/Music")).unwrap();
    std::fs::create_dir_all(old.join("Library")).unwrap();
    app_folder::set(stand_in.then(|| with_slash(&old)));
    let mut location = fixture::build(&old.join("Library"), Shape { tracks: 4, ..Shape::default() }).unwrap();
    let mut w = Writer::open(location.clone(), old.join("backups")).unwrap();

    // 1. A song imported on the iPad.
    let song = old.join("Documents/Music/Imported.wav");
    write_wav(&song, 2);
    let imported = w.import_file(&song).unwrap();
    // 2. A song from the computer's library, pointed at the iPad's music folder once.
    write_wav(&old.join("Documents/Music/FromMac.wav"), 2);
    let brought = track_id(0);
    w.library().connection().execute("UPDATE djmdContent SET FolderPath = '/Users/me/Music/FromMac.wav' WHERE ID = ?1", params![brought]).unwrap();
    let rules = PathRules::new(&[PathRule { source: "/Users/me/Music".into(), target: old.join("Documents/Music").display().to_string() }]).unwrap();
    let planned = plan(w.library(), &rules, |p| p.is_file()).unwrap();
    assert_eq!(planned.changes.len(), 1);
    w.write_mapped_paths(&planned.changes).unwrap();
    for id in [&imported, &brought] {
        assert_eq!(folder_of(&w, id).starts_with(app_folder::STAND_IN), stand_in);
    }
    assert!(Path::new(&local_of(&w, &imported)).is_file() && Path::new(&local_of(&w, &brought)).is_file());

    // The app update.
    drop(w);
    std::fs::rename(&old, &new).unwrap();
    app_folder::set(stand_in.then(|| with_slash(&new)));
    let moved = |p: &Path| new.join(p.strip_prefix(&old).unwrap());
    location.master_db = moved(&location.master_db);
    location.share_root = moved(&location.share_root);
    let mut w = Writer::open(location, new.join("backups")).unwrap();
    let found = (Path::new(&local_of(&w, &imported)).is_file(), Path::new(&local_of(&w, &brought)).is_file());
    let count = |w: &Writer| w.library().connection().query_row("SELECT COUNT(*) FROM djmdContent WHERE rb_local_deleted = 0", [], |r| r.get::<_, i64>(0)).unwrap() as usize;
    let before = count(&w);
    // 3. Adding the same song again must find it, not add a second copy.
    if let Err(e) = w.import_file(&new.join("Documents/Music/Imported.wav")) {
        assert!(e.to_string().contains("already in the library"), "{e}");
    }
    let after = count(&w);
    app_folder::set(None);
    (found.0, found.1, before, after)
}

#[test]
fn songs_survive_an_app_update_only_with_the_stand_in() {
    let without = run(false);
    let with = run(true);
    // The problem: both songs are lost, and adding one again makes a second copy.
    assert_eq!((without.0, without.1), (false, false));
    assert_eq!(without.3, without.2 + 1);
    // The fix: both are found, and nothing doubles.
    assert_eq!((with.0, with.1), (true, true));
    assert_eq!(with.3, with.2);
}
