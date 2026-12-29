//! The test that a person runs on an iPad, run here on an ordinary folder that plays the stick.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

#[path = "../src/mobile/trial.rs"]
mod trial;

use rbl_devices::Device;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use trial::{checked, ended_asleep, Trial};

const SOON: Duration = Duration::from_millis(300);

fn stick() -> (tempfile::TempDir, PathBuf) {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("MY STICK");
    fs::create_dir_all(root.join("Contents/Somebody")).unwrap();
    fs::write(root.join("Contents/Somebody/Song.mp3"), b"music").unwrap();
    (place, root)
}

fn drive(root: &Path) -> Vec<Device> {
    let device = Device { name: "MY STICK".into(), mount_point: root.to_owned(), total_bytes: 2, free_bytes: 1, file_system: "FAT32".into(), removable: true, volume_id: String::new() };
    if root.is_dir() { vec![device] } else { Vec::new() }
}

fn files(root: &Path) -> Vec<String> {
    let mut list: Vec<_> = walkdir(root).into_iter().map(|path| path.strip_prefix(root).unwrap().to_string_lossy().into_owned()).collect();
    list.sort();
    list
}

fn walkdir(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).unwrap().flat_map(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() { walkdir(&path) } else { vec![path] }
    }).collect()
}

#[test]
fn a_whole_test_leaves_the_stick_as_it_was() {
    let (place, root) = stick();
    // An earlier test was cut off, and the person has a folder with nearly the same name.
    fs::create_dir(root.join("rbxport-test-old")).unwrap();
    fs::write(root.join("rbxport-test-old/probe.bin"), vec![7; 4096]).unwrap();
    fs::create_dir(root.join("rbxport-test-mine")).unwrap();
    fs::write(root.join("rbxport-test-mine/notes.txt"), b"mine").unwrap();
    fs::create_dir(root.join("rbxport-test-empty")).unwrap();
    let before = ["Contents/Somebody/Song.mp3", "rbxport-test-mine/notes.txt"];

    let mut trial = Trial::begin(&root).unwrap();
    assert!(!root.join("rbxport-test-old").exists() && !root.join("rbxport-test-empty").exists());
    let none = || (0, 0);
    let answers = [trial.look(none), trial.write(), trial.many(40), trial.big(place.path(), 3), trial.database(none)];
    let text = answers.iter().flat_map(|answer| &answer.lines).cloned().collect::<Vec<_>>().join("\n");
    assert!(answers.iter().all(|answer| answer.good), "{text}");
    assert!(!text.contains("FAILED"));
    assert!(text.contains("120 small files in one go: ok, flushed one by one"), "{text}");
    let end = trial.end();
    assert!(end.good, "{:?}", end.lines);
    assert_eq!(files(&root), before);
    assert_eq!(files(place.path()).len(), 2, "something was left in the app");
}

#[test]
fn a_pulled_stick_is_told_from_one_that_is_there() {
    let (place, root) = stick();
    let mut trial = Trial::begin(&root).unwrap();
    assert!(trial.write().good && trial.big(place.path(), 2).good);
    let here = || drive(&root);
    let still = trial.gone(SOON, here);
    assert!(!still.good && still.lines[0].contains("was it pulled out?"), "{:?}", still.lines);

    let away = place.path().join("away");
    fs::rename(&root, &away).unwrap();
    let gone = trial.gone(SOON, here);
    assert!(gone.good, "{:?}", gone.lines);
    assert!(gone.lines.iter().filter(|line| line.contains("os error 2")).count() >= 4, "{:?}", gone.lines);
    assert!(!trial.back(SOON, here).good);

    // Its folder stays behind on the iPad, and the app's list is fooled by it.
    fs::create_dir(&root).unwrap();
    let left = trial.gone(SOON, here);
    assert!(!left.good && left.lines.iter().any(|line| line.contains("CAN BE WRITTEN")) && left.lines.iter().any(|line| line.contains("STILL SHOWS IT")), "{:?}", left.lines);
    assert_eq!(files(&root), Vec::<String>::new());

    // Plugged in again at another place, while another stick is in as well.
    let other = place.path().join("MY STICK 1");
    fs::rename(&away, &other).unwrap();
    let back = trial.back(SOON, || [drive(&root), drive(&other)].concat());
    assert!(back.good && back.lines[0].contains("at another place"), "{:?}", back.lines);
    assert!(back.lines.iter().any(|line| line.starts_with("2 MB from before the pull, read from the stick itself: ok")), "{:?}", back.lines);
    assert!(trial.end().good);
    assert_eq!(files(&other), ["Contents/Somebody/Song.mp3"]);
}

#[test]
fn a_file_that_did_not_survive_the_pull_is_noticed() {
    let (place, root) = stick();
    let mut trial = Trial::begin(&root).unwrap();
    assert!(trial.write().good && trial.big(place.path(), 2).good);
    let ours = ours(&root).join("files");
    fs::write(ours.join("one.bin"), b"cut").unwrap();
    let song = fs::OpenOptions::new().write(true).open(ours.join("song.bin")).unwrap();
    song.set_len(1_500_000).unwrap();
    let back = trial.back(SOON, || drive(&root));
    for file in ["a file from before the pull: FAILED", "2 MB from before the pull, read from the stick itself: FAILED"] {
        assert!(!back.good && back.lines.iter().any(|line| line.starts_with(file)), "{:?}", back.lines);
    }
}

#[test]
fn a_folder_that_has_to_stay_is_named_and_the_next_test_deletes_it() {
    let (place, root) = stick();
    let trial = Trial::begin(&root).unwrap();
    assert!(trial.write().good);
    // The stick is out, and its empty folder is left on the iPad.
    let away = place.path().join("away");
    fs::rename(&root, &away).unwrap();
    fs::create_dir(&root).unwrap();
    let end = trial.end();
    assert!(!end.good && end.lines.iter().any(|line| line.contains("still on it")), "{:?}", end.lines);
    assert_eq!(files(&root), Vec::<String>::new());
    fs::remove_dir(&root).unwrap();
    fs::rename(&away, &root).unwrap();
    assert!(files(&root).len() > 3);
    assert!(Trial::begin(&root).unwrap().end().good);
    assert_eq!(files(&root), ["Contents/Somebody/Song.mp3"]);
}

/// The folder of the test.
fn ours(root: &Path) -> PathBuf {
    fs::read_dir(root).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.join("probe.bin").exists()).unwrap()
}

#[test]
fn a_night_with_a_reserved_stick() {
    let (place, root) = stick();
    let note = place.path().join("asleep.json");
    assert_eq!(ended_asleep(&note, 1), None);
    let mut trial = Trial::begin(&root).unwrap();
    trial.sleep(&note, 1).unwrap();
    assert!(trial.sleep(&note, 1).is_err(), "reserved twice");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(ended_asleep(&note, 1), None, "this app has not ended");
    let awake = trial.awake(&note);
    assert!(awake.good && awake.lines[0].contains("1 s passed, and it ran for 1 s"), "{:?}", awake.lines);
    assert!(!note.exists());
    assert!(!trial.awake(&note).good);

    trial.sleep(&note, 1).unwrap();
    drop(trial);
    // The next run of the app has another number.
    assert!(ended_asleep(&note, 2).unwrap().contains("THE APP HAS ENDED"));
    assert_eq!(ended_asleep(&note, 2), None);
}

#[test]
fn the_report_names_no_stick_and_no_song() {
    let (place, root) = stick();
    // A folder that can be read, and in which nobody can make another one.
    #[cfg(target_os = "linux")]
    assert!(Trial::begin(Path::new("/proc")).err().unwrap().contains("at path \"<stick>/rbxport-test-"));
    let mut trial = Trial::begin(&root).unwrap();
    let ours = ours(&root).join("files");
    for in_the_way in ["one.bin", "free.bin", "test.db", "song.bin"] { fs::create_dir(ours.join(in_the_way)).unwrap(); }
    fs::create_dir_all(ours.join("group/.rbxport-write.lock")).unwrap();
    let broken = [trial.write(), trial.many(1), trial.big(place.path(), 1), trial.database(|| (0, 0))];
    assert!(broken.iter().all(|answer| !answer.good));
    let mut lines: Vec<_> = broken.iter().flat_map(|answer| answer.lines.clone()).collect();
    assert!(lines.iter().filter(|line| line.contains("FAILED")).count() >= 6, "{lines:?}");
    // The system's number, and no path, in the text of our own errors.
    assert!(lines.iter().any(|line| line.contains("<stick>") && line.contains("os error 21")), "{lines:?}");
    fs::remove_dir_all(&root).unwrap();
    for gone in [trial.write(), trial.many(1), trial.big(place.path(), 1), trial.database(|| (0, 0)), trial.look(|| (0, 0))] {
        assert!(!gone.good, "{:?}", gone.lines);
        lines.extend(gone.lines);
    }
    assert!(!root.exists(), "a stick that is gone came back as an ordinary folder");
    let mut report = rbl_stickcheck::Report { songs: 2, ..Default::default() };
    for file in ["Contents/Somebody/Song.mp3", "Contents/Somebody/Other.mp3"] {
        report.problems.push(rbl_stickcheck::Problem { level: rbl_stickcheck::Level::Error, code: "song-cut", file: file.into(), text: format!("{file} ends too early") });
    }
    let judged = checked(&report);
    assert!(!judged.good);
    assert!(judged.lines.contains(&"Error: song-cut, 2 times".to_owned()), "{:?}", judged.lines);
    lines.extend(judged.lines);
    for secret in ["MY STICK", "Somebody", "Song.mp3"] { assert!(!lines.iter().any(|line| line.contains(secret)), "{secret} in {lines:#?}"); }
}
