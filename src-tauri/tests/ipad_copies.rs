//! Files that come into the iPad app or leave it through Apple's dialogs.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

#[path = "../src/mobile/copies.rs"]
mod copies;

use std::path::{Path, PathBuf};

#[test]
fn picked_songs_go_into_the_music_folder_once_and_never_over_another_song() {
    let place = tempfile::tempdir().unwrap();
    let (inbox, documents) = (place.path().join("Inbox"), place.path().join("Documents"));
    for folder in [&inbox, &documents] { std::fs::create_dir(folder).unwrap(); }
    let pick = |name: &str, content: &[u8]| -> PathBuf {
        let copy = inbox.join(name);
        std::fs::write(&copy, content).unwrap();
        let kept = copies::keep(&copy, &documents).unwrap();
        assert!(!copy.exists(), "{name} was left in the inbox");
        assert_eq!(std::fs::read(&kept).unwrap(), content);
        kept.strip_prefix(&documents).unwrap().to_owned()
    };
    let long = vec![7; 3 << 20];
    assert_eq!(pick("Song.mp3", b"one"), Path::new("Music/Song.mp3"));
    assert_eq!(pick("Song.mp3", b"one"), Path::new("Music/Song.mp3"));
    // The same name and size, but another song.
    assert_eq!(pick("Song.mp3", b"two"), Path::new("Music/Song 2.mp3"));
    assert_eq!(pick("Song.mp3", b"three"), Path::new("Music/Song 3.mp3"));
    assert_eq!(pick("No ending", b"x"), Path::new("Music/No ending"));
    assert_eq!(pick("No ending", b"y"), Path::new("Music/No ending 2"));
    assert_eq!(pick("Long.wav", &long), Path::new("Music/Long.wav"));
    assert_eq!(pick("Long.wav", &long), Path::new("Music/Long.wav"));
    let mut other = long.clone();
    *other.last_mut().unwrap() = 8;
    assert_eq!(pick("Long.wav", &other), Path::new("Music/Long 2.wav"));
    // A song that the person had put into a folder of the app.
    std::fs::create_dir_all(documents.join("House/Deep")).unwrap();
    std::fs::write(documents.join("House/Deep/Track.wav"), b"deep").unwrap();
    assert_eq!(pick("Track.wav", b"deep"), Path::new("House/Deep/Track.wav"));
    // One that the person has deleted in Files. It will be gone for good in some weeks.
    std::fs::create_dir(documents.join(".Trash")).unwrap();
    std::fs::write(documents.join(".Trash/Old.mp3"), b"old").unwrap();
    assert_eq!(pick("Old.mp3", b"old"), Path::new("Music/Old.mp3"));
    assert!(copies::keep(&inbox.join("gone.mp3"), &documents).is_err());
}

#[test]
fn a_song_that_was_cut_short_is_noticed() {
    let place = tempfile::tempdir().unwrap();
    // Three seconds.
    let wav = [&b"RIFF"[..], &(36 + 264_600_u32).to_le_bytes(), b"WAVEfmt ", &16_u32.to_le_bytes(), &[1, 0, 1, 0], &44_100_u32.to_le_bytes(), &88_200_u32.to_le_bytes(),
        &[2, 0, 16, 0], b"data", &264_600_u32.to_le_bytes(), &[1; 264_600]].concat();
    let flac = include_bytes!("../../crates/rbl-audio/tests/fixtures/stereo-96k.flac");
    let songs = [("whole.wav", &wav[..]), ("cut.wav", &wav[..100_000]), ("empty.mp3", b""), ("whole.FLAC", flac), ("cut.flac", &flac[..flac.len() * 2 / 3])].map(|(name, song)| {
        let path = place.path().join(name);
        std::fs::write(&path, song).unwrap();
        path
    });
    let mut faults = copies::faults(&[&songs[..], &[place.path().join("nowhere.mp3")]].concat()).into_iter();
    assert!(faults.next().unwrap().starts_with("cut.wav: Cut off: only 0:01 of 0:03"));
    assert!(faults.next().unwrap().starts_with("empty.mp3: Empty"));
    assert!(faults.next().unwrap().starts_with("cut.flac: "));
    assert_eq!(faults.next(), None);
    assert_eq!(copies::faults(&[]), Vec::<String>::new());
}

#[test]
fn a_file_on_its_way_out_has_a_folder_of_its_own_and_a_name_that_every_drive_takes() {
    let place = tempfile::tempdir().unwrap();
    let new = |name: &str| copies::new_file(place.path(), name).unwrap();
    let name = |name: &str| new(name).file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(name("rekordbox.xml"), "rekordbox.xml");
    assert_eq!(name("House/Techno: a\\b.m3u8"), "House-Techno- a-b.m3u8");
    assert_eq!(name("..//.m3u8"), "--.m3u8");
    assert_eq!(name(" .m3u8"), "m3u8");
    assert_eq!(name(""), "rbxport");
    assert_eq!(name("No ending"), "No ending");
    let long = name(&format!("{}.wav", "\u{e4}".repeat(300)));
    assert!(long.len() <= 200 && long.ends_with("\u{e4}.wav"), "{long}");

    let (first, second) = (new("a.xml"), new("a.xml"));
    assert_ne!(first, second);
    std::fs::write(&first, b"1").unwrap();
    std::fs::write(&second, b"2").unwrap();
    assert!(copies::is_ours(place.path(), &first));
    let folder = first.parent().unwrap();
    for other in [folder.to_owned(), folder.join("../../x"), folder.join("deep/x"), place.path().join("x"), "/etc/hosts".into(), "".into()] {
        assert!(!copies::is_ours(place.path(), &other), "{}", other.display());
        copies::forget(place.path(), &other);
    }
    assert!(first.exists() && second.exists());
    copies::forget(place.path(), &first);
    assert!(!folder.exists() && second.exists());
    copies::forget_all(place.path());
    assert!(!second.exists() && place.path().exists());
    copies::forget_all(place.path());
}
