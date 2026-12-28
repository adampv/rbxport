//! A good stick passes, and every way of damaging one is found.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{codes, cues, cut, find, flip, stick, stick_with, three_songs, wav};
use rbl_stickcheck::{check_stick, Level, Options, Report, Verdict};
use std::{collections::BTreeMap, path::{Path, PathBuf}, time::SystemTime};

fn check(root: &Path) -> Report {
    check_stick(root, &Options::default(), &mut |_| true)
}

fn tree(root: &Path) -> BTreeMap<PathBuf, (Option<SystemTime>, Vec<u8>)> {
    let (mut files, mut folders) = (BTreeMap::new(), vec![root.to_owned()]);
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            let changed = path.metadata().unwrap().modified().ok();
            if path.is_dir() {
                folders.push(path.clone());
                files.insert(path, (changed, Vec::new()));
            } else {
                let bytes = std::fs::read(&path).unwrap();
                files.insert(path, (changed, bytes));
            }
        }
    }
    files
}

#[test]
fn a_good_stick_is_ready_and_nothing_is_written_to_it() {
    let made = three_songs();
    let before = tree(made.stick.path());
    let find_source = |source: &str| Some(PathBuf::from(source));
    let mut steps = Vec::new();
    let report = check_stick(made.stick.path(), &Options { find_source: Some(&find_source), ..Options::default() }, &mut |now| {
        steps.push((now.done, now.total, now.bytes_done, now.bytes_total));
        true
    });
    assert_eq!(codes(&report, Level::Note), Vec::<&str>::new(), "{:?}", report.problems);
    assert_eq!((report.songs, report.playlists, report.playlist_entries), (3, 1, 3));
    assert_eq!((report.songs_as_exported, report.songs_like_original, report.songs_decoded), (3, 3, 3));
    assert_eq!(steps.len(), 3);
    assert_eq!(steps.last().map(|step| (step.0 == step.1, step.2 == step.3)), Some((true, true)));
    assert!(before == tree(made.stick.path()), "the check changed the stick");
}

#[test]
fn every_kind_of_damage_is_found() {
    type Damage = fn(&Path);
    let cases: [(&str, Damage, &[&str]); 17] = [
        // A WAV has no checksum of its own: only the export's record shows this.
        ("one byte of a song", |root| flip(&find(root, "one.wav")), &["changed-song"]),
        ("a song cut short", |root| cut(&find(root, "two.mp3"), 20_000), &["changed-song", "cut-off", "wrong-size"]),
        ("a song emptied", |root| cut(&find(root, "three.aiff"), 0), &["changed-song", "empty", "wrong-size"]),
        ("a song lost", |root| std::fs::remove_file(find(root, "one.wav")).unwrap(), &["missing-song"]),
        ("a song renamed", |root| { let song = find(root, "one.wav"); std::fs::rename(&song, song.with_file_name("won.wav")).unwrap(); }, &["missing-song"]),
        ("an analysis file lost", |root| std::fs::remove_file(find(root, "ANLZ0000.EXT")).unwrap(), &["missing-analysis"]),
        ("one byte of an analysis file", |root| flip(&find(root, "ANLZ0000.DAT")), &["changed-analysis"]),
        ("a folder of analysis files swapped", |root| {
            let first = find(root, "ANLZ0000.DAT");
            let other = std::fs::read_dir(first.parent().unwrap().parent().unwrap()).unwrap().map(|e| e.unwrap().path().join("ANLZ0000.DAT")).find(|p| *p != first);
            // Songs hash to different folders; look in all of them.
            let other = other.unwrap_or_else(|| {
                let all = root.join("PIONEER/USBANLZ");
                std::fs::read_dir(all).unwrap().map(|e| find(&e.unwrap().path(), "ANLZ0000.DAT")).find(|p| *p != first).unwrap()
            });
            std::fs::copy(first, other).unwrap();
        }, &["changed-analysis", "wrong-analysis"]),
        ("a lost Device Library", |root| std::fs::remove_file(find(root, "export.pdb")).unwrap(), &["changed-library", "libraries-disagree", "missing-library"]),
        ("a cut Device Library", |root| cut(&find(root, "export.pdb"), 5000), &["changed-library", "libraries-disagree"]),
        ("a damaged OneLibrary", |root| flip(&find(root, "exportLibrary.db")), &["changed-library", "damaged-library"]),
        ("a wrong path in the Device Library", |root| {
            let library = find(root, "export.pdb");
            let mut bytes = std::fs::read(&library).unwrap();
            let at = bytes.windows(7).rposition(|part| part == b"one.wav").unwrap();
            let path = bytes.windows(8).position(|part| part == b"/one.wav").unwrap();
            assert!(path < at || path + 1 == at);
            bytes[path + 1] = b'0';
            std::fs::write(library, bytes).unwrap();
        }, &["changed-library", "libraries-disagree", "missing-song", "wrong-analysis"]),
        ("a lost record", |root| std::fs::remove_file(find(root, "manifest.json")).unwrap(), &["no-record"]),
        ("an emptied record", |root| cut(&find(root, "manifest.json"), 0), &["no-record"]),
        ("an export that stopped half way", |root| std::fs::create_dir(root.join(".rbxport-publication")).unwrap(), &["unfinished-export"]),
        ("an export that stopped while it copied", |root| std::fs::create_dir(root.join(".rbxport-staging-1a2b")).unwrap(), &["stopped-export"]),
        ("both kinds of library folder", |root| {
            std::fs::create_dir_all(root.join(".PIONEER/rekordbox")).unwrap();
            std::fs::copy(find(root, "export.pdb"), root.join(".PIONEER/rekordbox/export.pdb")).unwrap();
        }, &["two-libraries"]),
    ];
    for (what, damage, expected) in cases {
        let made = three_songs();
        damage(made.stick.path());
        let before = tree(made.stick.path());
        let report = check(made.stick.path());
        assert_eq!(codes(&report, Level::Error), expected, "{what}: {:#?}", report.problems);
        assert_eq!(report.verdict(), Verdict::NotReady, "{what}");
        let long = check_stick(made.stick.path(), &Options { hold: 4096, ..Options::default() }, &mut |_| true);
        assert_eq!(codes(&long, Level::Error), expected, "{what}, as long songs: {:#?}", long.problems);
        assert_eq!(report.songs, match what { "both kinds of library folder" => 0, "a wrong path in the Device Library" => 4, _ => 3 }, "{what}");
        assert!(before == tree(made.stick.path()), "{what}: the check changed the stick");
    }
}

#[test]
fn a_broken_original_is_found_although_it_was_copied_faithfully() {
    let half = wav(3)[..200_000].to_vec();
    let made = stick(&[("good.wav", wav(3)), ("empty.mp3", Vec::new()), ("half.wav", half), ("page.mp3", b"<!DOCTYPE html><html>Please sign in".repeat(90).to_vec())]);
    let report = check(made.stick.path());
    assert_eq!(report.songs_as_exported, 4);
    assert_eq!(codes(&report, Level::Error), ["cut-off", "empty", "not-music"], "{:#?}", report.problems);
}

#[test]
fn a_stick_a_player_has_used_is_not_called_damaged() {
    let made = three_songs();
    // A player writes its history into free space of the library.
    let library = find(made.stick.path(), "export.pdb");
    let mut bytes = std::fs::read(&library).unwrap();
    let free = bytes.windows(200).rposition(|part| part.iter().all(|byte| *byte == 0)).unwrap();
    bytes[free + 100] = 1;
    std::fs::write(library, bytes).unwrap();
    assert_eq!(codes(&check(made.stick.path()), Level::Error), ["changed-library"]);
    let used = check_stick(made.stick.path(), &Options { used_since_export: true, ..Options::default() }, &mut |_| true);
    assert_eq!(codes(&used, Level::Warning), Vec::<&str>::new(), "{:#?}", used.problems);
    assert_eq!(codes(&used, Level::Note), ["changed-library"]);
}

#[test]
fn a_cue_behind_the_end_and_files_nobody_lists_are_mentioned() {
    let mut late = cues();
    late[0].time_ms = 60_000;
    let made = stick_with(&[("one.wav", wav(3))], &late);
    let folder = find(made.stick.path(), "one.wav").parent().unwrap().to_owned();
    std::fs::write(folder.join("extra.wav"), wav(1)).unwrap();
    std::fs::write(folder.join("._one.wav"), b"hidden").unwrap();
    let report = check(made.stick.path());
    assert_eq!(codes(&report, Level::Warning), ["cue-after-end"], "{:#?}", report.problems);
    assert_eq!(codes(&report, Level::Note), ["cue-after-end", "hidden-files", "not-in-library"]);
}

#[test]
fn stopping_gives_no_verdict_about_the_stick() {
    let made = three_songs();
    let report = check_stick(made.stick.path(), &Options::default(), &mut |_| false);
    assert!(report.cancelled);
    assert_eq!(report.verdict(), Verdict::Unfinished);
    let nothing = tempfile::tempdir().unwrap();
    assert_eq!(check(nothing.path()).verdict(), Verdict::NotReady);
    assert_eq!(codes(&check(&nothing.path().join("gone")), Level::Error), ["no-stick"]);
}
