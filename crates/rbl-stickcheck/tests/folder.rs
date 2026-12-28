//! A folder of songs, some of them broken.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{aiff, codes, flac, mp3, wav};
use rbl_stickcheck::{check_songs, Level, Options, Verdict};

fn check_with(options: &Options<'_>, files: &[(&str, Vec<u8>)]) -> rbl_stickcheck::Report {
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let path = folder.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    check_songs(folder.path(), options, &mut |_| true)
}

fn check(files: &[(&str, Vec<u8>)]) -> rbl_stickcheck::Report {
    check_with(&Options::default(), files)
}

/// Every song here counts as too long to hold in memory.
const LONG: u64 = 4096;

/// The most serious problem of a single song, whether it is held in memory or not.
fn worst(name: &str, bytes: Vec<u8>) -> Vec<&'static str> {
    let found = codes(&check(&[(name, bytes.clone())]), Level::Warning);
    if bytes.len() as u64 > LONG {
        let long = check_with(&Options { hold: LONG, ..Options::default() }, &[(name, bytes)]);
        assert_eq!(codes(&long, Level::Warning), found, "{name} as a long one: {:#?}", long.problems);
    }
    found
}

#[test]
fn whole_songs_of_every_format_pass() {
    let alac = include_bytes!("../../rbl-audio/tests/fixtures/clicks-22k-alac.m4a").to_vec();
    let aac = include_bytes!("../../rbl-audio/tests/fixtures/clicks-22k-aac-priming.m4a").to_vec();
    let songs = [
        ("a.wav", wav(3)), ("b.aiff", aiff(3)), ("c.mp3", mp3(3, true)), ("d.mp3", mp3(3, false)), ("in/e.flac", flac()), ("in/f.m4a", aac), ("in/g.m4a", alac), ("cover.jpg", vec![1; 900]),
    ];
    let held = check(&songs);
    for hold in [Options::default().hold, LONG] {
        let report = check_with(&Options { hold, ..Options::default() }, &songs);
        assert_eq!(codes(&report, Level::Warning), Vec::<&str>::new(), "{:#?}", report.problems);
        assert_eq!((report.songs, report.songs_decoded, report.formats.len()), (7, 7, 6));
        assert_eq!((&report.problems, report.music_seconds, report.bytes), (&held.problems, held.music_seconds, held.bytes));
    }
}

/// The one a check that only compares checksums would call whole.
#[test]
fn a_long_recording_is_judged_by_its_header_even_if_it_is_not_decoded() {
    let mut recording = wav(6);
    recording[24..28].copy_from_slice(&96_000_u32.to_le_bytes());
    let options = Options { hold: LONG, decode: false, ..Options::default() };
    let whole = check_with(&options, &[("set.wav", recording.clone())]);
    assert_eq!((codes(&whole, Level::Note), whole.songs_decoded), (vec!["not-on-every-player"], 0));
    assert!(whole.problems[0].text.contains("No setting converts it"), "{:?}", whole.problems);
    recording.truncate(recording.len() / 2);
    assert_eq!(codes(&check_with(&options, &[("set.wav", recording)]), Level::Warning), ["cut-off"]);
}

#[test]
fn broken_songs_are_told_apart() {
    // Not exactly half, which may end between two frames.
    let half = |mut bytes: Vec<u8>| { bytes.truncate(bytes.len() / 2 - 100); bytes };
    let hole = |mut bytes: Vec<u8>, size: usize| { let at = bytes.len() / 2; bytes[at..at + size].fill(0); bytes };
    assert_eq!(worst("a.mp3", Vec::new()), ["empty"]);
    assert_eq!(worst("a.mp3", vec![0; 5000]), ["not-music"]);
    assert_eq!(worst("a.mp3", half(mp3(4, true))), ["cut-off"]);
    assert_eq!(worst("a.mp3", half(mp3(4, false))), ["maybe-cut-off"]);
    assert_eq!(worst("a.wav", half(wav(4))), ["cut-off"]);
    assert_eq!(worst("a.aiff", half(aiff(4))), ["cut-off"]);
    // This one is so short that less than a second is missing.
    assert_eq!(worst("a.flac", half(flac())), ["damaged"]);
    assert_eq!(worst("a.flac", hole(flac(), 400)), ["damaged"]);
    assert_eq!(worst("a.mp3", hole(mp3(6, true), 20_000)), ["junk"]);
    assert_eq!(worst("a.mp3", hole(mp3(6, false), 20_000)), ["junk"]);
    assert_eq!(worst("a.wav", mp3(3, true)), ["wrong-extension"]);
    assert_eq!(worst("a.mp3", wav(3)), ["wrong-extension"]);
    let m4a = include_bytes!("../../rbl-audio/tests/fixtures/clicks-22k-aac-priming.m4a").to_vec();
    assert_eq!(worst("a.m4a", half(m4a)), ["cut-off"]);
}

#[test]
fn a_tag_behind_the_sound_is_not_damage() {
    let mut tagged = mp3(3, true);
    tagged.extend(b"APETAGEX\xd0\x07\0\0\x20\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    tagged.extend([b'x'; 32]);
    assert_eq!(worst("a.mp3", { let mut song = mp3(3, true); song.extend(b"TAG"); song.extend([b' '; 125]); song }), Vec::<&str>::new());
    // Joined files have a second tag in the middle.
    let mut joined = mp3(3, false);
    joined.extend(b"ID3\x03\0\0\0\0\0\x0a..........");
    joined.extend(mp3(3, false));
    assert_eq!(worst("a.mp3", joined), Vec::<&str>::new());
}

#[test]
fn leftovers_twins_and_names_are_mentioned() {
    let report = check(&[
        ("song.wav___tmp", wav(1)), ("song.mp3.crdownload", mp3(1, false)), ("x/Song.wav", wav(1)), ("y/Copy.wav", wav(1)),
        ("name: with? things.wav", wav(2)), ("._hidden.wav", vec![1; 9]),
    ]);
    assert_eq!(report.verdict(), Verdict::ReadyWithWarnings);
    assert_eq!(codes(&report, Level::Warning), ["leftover"]);
    assert_eq!(report.problems.iter().filter(|p| p.code == "leftover").count(), 2);
    assert_eq!(codes(&report, Level::Note), ["leftover", "name-changes", "same-song"]);
}

/// Holes, cuts and noise in every format: always an answer, and never a crash
/// or a check that does not come back.
#[test]
fn any_damage_gets_an_answer() {
    let m4a = include_bytes!("../../rbl-audio/tests/fixtures/clicks-22k-alac.m4a").to_vec();
    let mut random = 7_u64;
    let mut next = |below: usize| { random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (random >> 33) as usize % below };
    for (extension, good) in [("mp3", mp3(1, true)), ("wav", wav(1)), ("aiff", aiff(1)), ("flac", flac()), ("m4a", m4a)] {
        for round in 0..40 {
            let mut bytes = good.clone();
            // Headers matter most, so half of the damage is done there.
            let reach = if round % 2 == 0 { bytes.len().min(200) } else { bytes.len() };
            for _ in 0..=next(6) { let at = next(reach); bytes[at] = next(256) as u8; }
            if round % 5 == 0 { bytes.truncate(next(good.len())); }
            let song = rbl_stickcheck::inspect(bytes.clone(), extension, true);
            assert!(song.faults.iter().all(|fault| !fault.text.is_empty()));
            let song = [(format!("a.{extension}"), bytes)];
            let song = song.each_ref().map(|(name, bytes)| (name.as_str(), bytes.clone()));
            let long = check_with(&Options { hold: LONG, ..Options::default() }, &song);
            // An MP3 is walked in pieces, and must come out the same.
            if extension == "mp3" { assert_eq!(long.problems, check(&song).problems); }
            assert_eq!(long.songs, 1);
        }
    }
}
