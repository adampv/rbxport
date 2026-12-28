//! The first save on an empty stick makes the library's folders. A stick pulled out while one of them is made has an
//! empty file of that name instead, once iPadOS or macOS has checked it (see `docs/ipad/stick-safety.md`).
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;

/// A stick with the folders that came before `cut`, and an empty file for `cut`.
fn stick_cut_at(cut: &str) -> tempfile::TempDir {
    let stick = common::stick();
    for folder in ["Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/rekordbox"] {
        if folder == cut {
            std::fs::write(stick.path().join(cut), "").unwrap();
            return stick;
        }
        std::fs::create_dir(stick.path().join(folder)).unwrap();
    }
    unreachable!("{cut}")
}

fn save(stick: &Path) -> rbl_export::Result<rbl_export::ExportReport> {
    let music = tempfile::tempdir().unwrap();
    let song = music.path().join("song.mp3");
    std::fs::write(&song, [7; 4096]).unwrap();
    let track = rbl_export::SourceTrack {
        source_path: song,
        title: "Song".into(),
        analysis: vec![("DAT".into(), rbl_anlz::AnlzBuilder::new().path("/x.mp3").finish())],
        ..Default::default()
    };
    rbl_export::export(stick, &[track], &[])
}

#[test]
fn a_stick_whose_first_folders_were_cut_can_be_saved_to() {
    for cut in ["Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/rekordbox"] {
        let stick = stick_cut_at(cut);
        save(stick.path()).unwrap_or_else(|error| panic!("{cut} cut: {error}"));
        let found = rbl_export::verify(stick.path()).unwrap();
        assert!(found.is_ok() && found.tracks == 1, "{cut} cut: {}", rbl_export::verification_failure(&found));

        let stick = stick_cut_at(cut);
        assert!(rbl_export::create_library(stick.path(), None, &[], None).unwrap_or_else(|error| panic!("{cut} cut, no songs: {error}")));
        assert!(rbl_export::verify(stick.path()).unwrap().is_ok(), "{cut} cut, no songs");
    }
}

/// Anything with contents is somebody's file.
#[test]
fn a_file_with_contents_where_a_folder_belongs_is_left_alone() {
    let stick = common::stick();
    std::fs::write(stick.path().join("PIONEER"), "mine").unwrap();
    assert!(save(stick.path()).is_err());
    assert!(rbl_export::create_library(stick.path(), None, &[], None).is_err());
    assert_eq!(std::fs::read_to_string(stick.path().join("PIONEER")).unwrap(), "mine");
}
