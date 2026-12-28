//! What a stick that was pulled out during a save, or taken out of a player too early, does to the saves after it (see
//! `docs/ipad/stick-safety.md`). The repair itself is tested in `rbl-core`, `durable/half_done_tests.rs`.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use rbl_core::durable::Publication;
use rbl_export::{ExportReport, SourceTrack};
use std::{fs, path::{Path, PathBuf}, time::{Duration, SystemTime}};

const JOURNAL: &str = ".rbxport-publication";
const CATALOG: &str = "PIONEER/rekordbox/export.pdb";

/// Songs, each by an artist and on an album of its own.
struct Music(tempfile::TempDir);

/// 4096 bytes that every player can play.
fn short_song(n: u32) -> Vec<u8> {
    let number = u32::to_le_bytes;
    let mut song = [
        &b"RIFF"[..], &number(4088), b"WAVEfmt ", &number(16), &[1, 0, 2, 0], &number(44_100), &number(176_400), &[4, 0, 16, 0],
        b"data", &number(4052),
    ].concat();
    song.resize(4096, u8::try_from(n % 250).unwrap());
    song
}

impl Music {
    fn new() -> Self { Self(tempfile::tempdir().unwrap()) }

    fn songs(&self, songs: u32) -> Vec<SourceTrack> {
        (1..=songs).map(|n| {
            let source_path = self.0.path().join(format!("{n}.wav"));
            if !source_path.exists() { fs::write(&source_path, short_song(n)).unwrap(); }
            SourceTrack {
                source_path,
                title: format!("Song {n}"), artist: format!("Artist {n}"), album: format!("Album {n}"),
                analysis: vec![("DAT".into(), rbl_anlz::AnlzBuilder::new().path("/x.mp3").finish())],
                ..Default::default()
            }
        }).collect()
    }

    /// Saves the first `songs` songs to the stick.
    fn save(&self, stick: &Path, songs: u32) -> rbl_export::Result<ExportReport> {
        rbl_export::export(stick, &self.songs(songs), &[])
    }
}

fn assert_whole(stick: &Path, songs: u32, about: &str) {
    let found = rbl_export::verify(stick).unwrap();
    assert!(found.is_ok() && found.tracks == songs as usize, "{about}: {}", rbl_export::verification_failure(&found));
}

fn put(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Dates a file `minutes` from now.
fn date(file: &Path, minutes: i64) {
    let apart = Duration::from_secs(minutes.unsigned_abs() * 60);
    let now = SystemTime::now();
    let then = if minutes < 0 { now - apart } else { now + apart };
    fs::File::options().write(true).open(file).unwrap().set_modified(then).unwrap();
}

/// The first save on an empty stick makes the library's folders. A stick pulled out while one of them is made has an
/// empty file of that name instead, once iPadOS or macOS has checked it.
fn stick_cut_at(cut: &str) -> tempfile::TempDir {
    let stick = common::stick();
    for folder in ["Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/rekordbox"] {
        if folder == cut {
            fs::write(stick.path().join(cut), "").unwrap();
            return stick;
        }
        fs::create_dir(stick.path().join(folder)).unwrap();
    }
    unreachable!("{cut}")
}

#[test]
fn a_stick_whose_first_folders_were_cut_can_be_saved_to() {
    for cut in ["Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/rekordbox"] {
        let stick = stick_cut_at(cut);
        Music::new().save(stick.path(), 1).unwrap_or_else(|error| panic!("{cut} cut: {error}"));
        assert_whole(stick.path(), 1, cut);

        let stick = stick_cut_at(cut);
        assert!(rbl_export::create_library(stick.path(), None, &[], None).unwrap_or_else(|error| panic!("{cut} cut, no songs: {error}")));
        assert_whole(stick.path(), 0, cut);
    }
}

/// Anything with contents is somebody's file.
#[test]
fn a_file_with_contents_where_a_folder_belongs_is_left_alone() {
    let stick = common::stick();
    put(stick.path(), "PIONEER", "mine");
    assert!(Music::new().save(stick.path(), 1).is_err());
    assert!(rbl_export::create_library(stick.path(), None, &[], None).is_err());
    assert_eq!(fs::read_to_string(stick.path().join("PIONEER")).unwrap(), "mine");
}

#[test]
fn the_next_save_brings_back_a_lost_song() {
    let (stick, music) = (common::stick(), Music::new());
    music.save(stick.path(), 3).unwrap();
    let lost = stick.path().join("Contents/Artist 2/Album 2/2.wav");
    fs::remove_file(&lost).unwrap();
    assert!(!rbl_export::verify(stick.path()).unwrap().is_ok());

    let report = music.save(stick.path(), 3).unwrap();
    assert_eq!((report.reused, report.bytes_copied), (2, 4096));
    assert_whole(stick.path(), 3, "after the next save");
    assert_eq!(fs::metadata(lost).unwrap().len(), 4096);
}

/// All folders below `at`, relative to `root`.
fn folders(root: &Path, at: &Path) -> Vec<PathBuf> {
    let below = fs::read_dir(at).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir());
    below.flat_map(|path| [vec![path.strip_prefix(root).unwrap().to_owned()], folders(root, &path)].concat()).collect()
}

/// A save makes the folders of everything that is new before the swap. One that was cut then is an empty file.
#[test]
fn a_cut_folder_does_not_stop_the_next_save() {
    let (whole, stick, music) = (common::stick(), common::stick(), Music::new());
    music.save(stick.path(), 1).unwrap();
    music.save(whole.path(), 1).unwrap();
    // One song by another artist, one that has to be converted, covers, and the list for the XDJ-R1.
    let cache = rbl_export::cache::PreparationCache::new(music.0.path().join("cache"));
    let options = rbl_export::ExportOptions {
        compatibility: Some(rbl_export::CompatibilityFormat::Mp3), cache: Some(&cache), xdj_r1_support: true, ..Default::default()
    };
    let mut songs = music.songs(3);
    songs[0].artist = "Another Artist".into();
    songs[2].source_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rbl-audio/tests/fixtures/stereo-96k.flac");
    for (n, song) in songs.iter_mut().enumerate() {
        let cover = music.0.path().join(format!("{n}.jpg"));
        image::RgbImage::from_pixel(8, 8, image::Rgb([u8::try_from(80 * n).unwrap(); 3])).save(&cover).unwrap();
        song.artwork = Some(cover);
    }
    let save = |stick: &Path| rbl_export::export_with_options(stick, &songs, &[], &[], &options, &mut |_| {});
    save(whole.path()).unwrap();

    let new: Vec<_> = folders(whole.path(), whole.path()).into_iter().filter(|folder| !stick.path().join(folder).exists()).collect();
    for folder in ["Contents/Another Artist/Album 1", "Contents/Artist 3/Album 3", "PIONEER/Artwork/00001", "PIONEER/DBH"] {
        assert!(new.contains(&folder.into()), "{folder} is not one of {new:?}");
    }
    let mut stuck = Vec::new();
    for cut in new {
        let stick = common::stick();
        music.save(stick.path(), 1).unwrap();
        fs::create_dir_all(stick.path().join(&cut).parent().unwrap()).unwrap();
        fs::write(stick.path().join(&cut), "").unwrap();
        let about = format!("{} cut", cut.display());
        if let Err(error) = rbl_export::plan::preview(stick.path(), &songs, &[], &[], &options) { stuck.push(format!("{about}, estimate: {error}")); }
        match save(stick.path()) {
            Ok(report) if report.tracks == 3 && report.failed.is_empty() && report.skipped.is_empty() => assert_whole(stick.path(), 3, &about),
            Ok(report) => stuck.push(format!("{about}: {:?} {:?}", report.failed, report.skipped)),
            Err(error) => stuck.push(format!("{about}: {error}")),
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

/// Newer players keep their database with `SQLite`, whose journal stays behind when they lose the stick.
#[test]
fn a_players_journal_stops_a_save_only_while_it_holds_something() {
    let (stick, music) = (common::stick(), Music::new());
    music.save(stick.path(), 1).unwrap();
    let journal = stick.path().join("PIONEER/rekordbox/exportLibrary.db-journal");
    for finished in [&[][..], &[0; 512]] {
        fs::write(&journal, finished).unwrap();
        date(&journal, -90);
        music.save(stick.path(), 2).unwrap();
        assert!(!journal.exists());
        assert_whole(stick.path(), 2, "beside a finished journal");
    }
    fs::write(&journal, [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]).unwrap();
    date(&journal, -90);
    let error = music.save(stick.path(), 1).unwrap_err().to_string();
    assert!(error.contains("rollback journal (exportLibrary.db-journal)"), "{error}");
    fs::remove_file(&journal).unwrap();
    assert_whole(stick.path(), 2, "after a refused save");
}

#[test]
fn a_stick_that_a_player_wrote_to_can_be_saved_to_even_if_songs_were_moved() {
    let stick = common::stick();
    let root = stick.path();
    put(root, CATALOG, "the previous catalog");
    put(root, "Contents/Z/Moves.mp3", "a song");
    let save = Publication::new(root, JOURNAL).unwrap();
    save.stage_move("Contents/Z/Moves.mp3".as_ref(), "Contents/A/Moves.mp3".as_ref()).unwrap();
    put(save.stage(), CATALOG, "the new catalog");
    save.commit_retained(&["Contents/A/Moves.mp3".into(), CATALOG.into()]).unwrap();
    drop(save); // Pulled out before the last check. Then a player whose clock is wrong adds something.
    put(root, CATALOG, "the new catalog, and what a player added");
    date(&root.join(CATALOG), -100_007);

    rbl_export::recover(root).unwrap();
    assert!(!rbl_export::recovery_pending(root));
    assert_eq!(fs::read_to_string(root.join(CATALOG)).unwrap(), "the new catalog, and what a player added");
    assert_eq!(fs::read_to_string(root.join("Contents/A/Moves.mp3")).unwrap(), "a song");
}

/// A swap that takes songs off keeps them until its end, in folders of their own. On a full stick it would stop halfway.
#[test]
fn the_space_estimate_counts_the_folders_of_what_is_taken_off() {
    const SONGS: u32 = 150;
    let (stick, music) = (common::stick(), Music::new());
    music.save(stick.path(), SONGS).unwrap();
    let plan = rbl_export::plan::preview(stick.path(), &music.songs(1), &[], &[], &rbl_export::ExportOptions::default()).unwrap();
    assert_eq!(plan.estimate.tracks_removed, SONGS as usize - 1);
    // The artist's, the album's and the waveform's.
    let folders = u64::from(SONGS - 1) * 3;
    assert!(plan.peak_bytes > folders * rbl_export::plan::allocation_unit(stick.path()), "{}", plan.peak_bytes);
}
