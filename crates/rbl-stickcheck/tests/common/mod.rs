//! Songs made on the spot, and a stick exported from them.
#![allow(dead_code)]

use rbl_anlz::{cues::ExportCue, AnlzBuilder, Beat};
use rbl_export::{SourcePlaylist, SourceTrack};
use rbl_stickcheck::{Level, Report};
use std::{f32::consts::TAU, path::{Path, PathBuf}, sync::OnceLock};

/// A sweep, so no two parts of a song are alike.
fn sound(seconds: u32) -> Vec<i16> {
    (0..seconds * 44_100).map(|n| { let t = n as f32 / 44_100.0; ((t * (200.0 + t * 40.0) * TAU).sin() * 12_000.0) as i16 }).collect()
}

pub fn wav(seconds: u32) -> Vec<u8> {
    let sound: Vec<u8> = sound(seconds).into_iter().flat_map(|s| [s, s]).flat_map(i16::to_le_bytes).collect();
    let mut file = b"RIFF".to_vec();
    file.extend(u32::try_from(36 + sound.len()).unwrap().to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(44_100_u32.to_le_bytes());
    file.extend(176_400_u32.to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend(u32::try_from(sound.len()).unwrap().to_le_bytes());
    file.extend(sound);
    file
}

pub fn aiff(seconds: u32) -> Vec<u8> {
    let sound: Vec<u8> = sound(seconds).into_iter().flat_map(|s| [s, s]).flat_map(i16::to_be_bytes).collect();
    let mut file = b"FORM".to_vec();
    file.extend(u32::try_from(46 + sound.len()).unwrap().to_be_bytes());
    file.extend(b"AIFFCOMM\0\0\0\x12\0\x02");
    file.extend((seconds * 44_100).to_be_bytes());
    file.extend(b"\0\x10\x40\x0e\xac\x44\0\0\0\0\0\0SSND");
    file.extend(u32::try_from(8 + sound.len()).unwrap().to_be_bytes());
    file.extend([0; 8]);
    file.extend(sound);
    file
}

/// Constant 128 kbps. `length` writes the information frame encoders put first.
pub fn mp3(seconds: u32, length: bool) -> Vec<u8> {
    use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, MonoPcm};
    let mut builder = Builder::new().unwrap();
    builder.set_num_channels(1).unwrap();
    builder.set_sample_rate(44_100).unwrap();
    builder.set_brate(Bitrate::Kbps128).unwrap();
    builder.set_to_write_vbr_tag(false).unwrap();
    let mut encoder = builder.build().unwrap();
    let mut sounds = Vec::with_capacity(seconds as usize * 20_000 + 20_000);
    encoder.encode_to_vec(MonoPcm(&sound(seconds)), &mut sounds).unwrap();
    encoder.flush_to_vec::<FlushNoGap>(&mut sounds).unwrap();
    if !length {
        return sounds;
    }
    // One frame of 128 kbps, mono, with the number of the frames that follow.
    let mut first = vec![0; 417];
    first[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0xc4]);
    first[21..25].copy_from_slice(b"Info");
    first[28] = 1;
    first[29..33].copy_from_slice(&u32::try_from(sounds.len() * 44_100 / 1152 * 8 / 128_000).unwrap().to_be_bytes());
    first.extend(sounds);
    first
}

pub fn flac() -> Vec<u8> {
    include_bytes!("../../../rbl-audio/tests/fixtures/stereo-96k.flac").to_vec()
}

fn cue(kind: u8, time_ms: u32) -> ExportCue {
    ExportCue { kind, time_ms, ..ExportCue::default() }
}

pub struct Made {
    pub stick: tempfile::TempDir,
    pub songs: tempfile::TempDir,
}

/// The cues every song on the test stick has: two memory cues, A, C, D and P.
pub fn cues() -> Vec<ExportCue> {
    vec![cue(0, 500), cue(0, 1500), cue(1, 100), cue(3, 900), cue(5, 1200), cue(17, 2500)]
}

/// Exports songs of about three seconds with grids, cues and one playlist.
pub fn stick(songs: &[(&str, Vec<u8>)]) -> Made {
    stick_with(songs, &cues())
}

pub fn stick_with(songs: &[(&str, Vec<u8>)], cues: &[ExportCue]) -> Made {
    let made = Made { stick: tempfile::tempdir().unwrap(), songs: tempfile::tempdir().unwrap() };
    let tracks = tracks(made.songs.path(), songs, cues);
    let report = rbl_export::export(made.stick.path(), &tracks, &[playlist(&tracks)]).unwrap();
    assert!(report.verified);
    made
}

/// One playlist with every song.
pub fn playlist(tracks: &[SourceTrack]) -> SourcePlaylist {
    SourcePlaylist { id: 1, name: "Tonight".into(), track_indices: (0..tracks.len()).collect(), ..SourcePlaylist::default() }
}

/// Writes the songs into `folder` and lists them as a library does.
pub fn tracks(folder: &Path, songs: &[(&str, Vec<u8>)], cues: &[ExportCue]) -> Vec<SourceTrack> {
    let grid: Vec<_> = (0..6_u16).map(|n| Beat { beat_number: n % 4 + 1, tempo_x100: 12_000, time_ms: u32::from(n) * 500 }).collect();
    (1..).zip(songs).map(|(id, (name, bytes))| {
        let source_path = folder.join(name);
        std::fs::write(&source_path, bytes).unwrap();
        SourceTrack {
            id,
            source_path,
            title: name.rsplit_once('.').unwrap().0.into(),
            artist: "Artist".into(),
            album: "Album".into(),
            bpm_x100: 12_000,
            duration_sec: 3,
            sample_rate: if name.ends_with("flac") { 96_000 } else { 44_100 },
            file_size: bytes.len() as u64,
            cues: Some(cues.to_vec()),
            analysis: vec![
                ("DAT".into(), AnlzBuilder::new().path("/x").beat_grid(&grid).finish()),
                ("EXT".into(), AnlzBuilder::new().path("/x").finish()),
            ],
            ..SourceTrack::default()
        }
    }).collect()
}

pub fn three_songs() -> Made {
    static SONGS: OnceLock<[(&str, Vec<u8>); 3]> = OnceLock::new();
    stick(SONGS.get_or_init(|| [("one.wav", wav(3)), ("two.mp3", mp3(3, true)), ("three.aiff", aiff(3))]))
}

/// What was found, without the lines about the disk the tests run on.
pub fn codes(report: &Report, from: Level) -> Vec<&'static str> {
    let mut codes: Vec<_> = report.problems.iter().filter(|p| p.level >= from && !matches!(p.code, "not-fat32" | "format-unknown" | "full")).map(|p| p.code).collect();
    codes.sort_unstable();
    codes.dedup();
    codes
}

pub fn find(root: &Path, ending: &str) -> PathBuf {
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else if entry.path().to_string_lossy().ends_with(ending) {
                return entry.path();
            }
        }
    }
    panic!("no {ending}");
}

/// Changes one byte in the middle of a file.
pub fn flip(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x10;
    std::fs::write(path, bytes).unwrap();
}

pub fn cut(path: &Path, keep: usize) {
    let bytes = std::fs::read(path).unwrap();
    std::fs::write(path, &bytes[..keep]).unwrap();
}
