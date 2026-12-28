//! One song: what it is, how much of it is there, and whether it decodes.

mod containers;
mod mp3;

use crate::{clock, size, Level};
use serde::Serialize;
use std::{fs::File, io::{self, Cursor, Read, Seek, SeekFrom}, path::Path};
use symphonia::core::{
    codecs::{DecoderOptions, CODEC_TYPE_ALAC, CODEC_TYPE_NULL},
    errors::Error as DecodeError,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
};

/// What a file really is, by its contents and not its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Unknown,
    Mp3,
    Aac,
    Alac,
    Flac,
    Wav,
    Aiff,
    Ogg,
    WebPage,
}

impl Kind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "an unknown kind of file",
            Self::Mp3 => "MP3",
            Self::Aac => "AAC",
            Self::Alac => "Apple Lossless",
            Self::Flac => "FLAC",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::Ogg => "Ogg",
            Self::WebPage => "a web page",
        }
    }

    /// The endings a file of this kind may have, the usual one first.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Unknown | Self::WebPage => &[],
            Self::Mp3 => &["mp3"],
            Self::Aac => &["m4a", "aac", "mp4", "m4b"],
            Self::Alac => &["m4a", "mp4"],
            Self::Flac => &["flac"],
            Self::Wav => &["wav", "wave"],
            Self::Aiff => &["aiff", "aif", "aifc"],
            Self::Ogg => &["ogg", "opus", "oga"],
        }
    }
}

/// What a song's own headers and its sound say about it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools, reason = "independent facts a header states, not a state")]
pub struct Facts {
    pub kind: Kind,
    pub rate: u32,
    /// Bits per sample; 0 for MP3 and AAC, which have none.
    pub bits: u32,
    pub channels: u32,
    pub kbps: u32,
    /// 32-bit floating point samples.
    pub float: bool,
    /// A WAV or AIFF that holds compressed sound.
    pub compressed: bool,
    /// A WAV header of the "extensible" kind.
    pub extensible: bool,
    /// The header has no length, as when a tool wrote it before it knew.
    pub length_missing: bool,
    /// How long the file says the song is.
    pub promised_ms: Option<u64>,
    /// How much of it is there.
    pub found_ms: Option<u64>,
}

/// Something wrong with one song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub level: Level,
    pub code: &'static str,
    pub text: String,
}

/// The result of looking at one song.
#[derive(Debug, Clone, Default)]
pub struct Song {
    pub facts: Facts,
    pub faults: Vec<Fault>,
    pub decoded: bool,
}

impl Song {
    fn fault(&mut self, level: Level, code: &'static str, text: impl Into<String>) {
        self.faults.push(Fault { level, code, text: text.into() });
    }

    /// A song that is cut off fails its checksum too, and a hole makes it
    /// shorter: keep the finding that says why.
    fn one_cause(&mut self) {
        let has = |code: &str| self.faults.iter().any(|fault| fault.code == code && fault.level == Level::Error);
        let implied: &[&str] = if has("junk") {
            &["cut-off", "ends-early", "damaged", "silent"]
        } else if has("cut-off") {
            &["damaged", "silent"]
        } else if has("damaged") {
            &["ends-early"]
        } else {
            &[]
        };
        self.faults.retain(|fault| !implied.contains(&fault.code));
    }
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn ms(frames: u64, rate: u32) -> u64 {
    frames.saturating_mul(1000) / u64::from(rate.max(1))
}

fn walk(mut bytes: &[u8]) -> Option<mp3::Walk> {
    let end = mp3::end_of_sound(bytes);
    mp3::walk(&mut bytes, end)
}

/// Names the format from the first bytes, past any ID3 tag.
fn sniff(bytes: &[u8]) -> Kind {
    let start = mp3::id3_len(bytes, 0);
    let body = bytes.get(start..).unwrap_or_default();
    let four = body.get(..4).unwrap_or_default();
    match four {
        b"fLaC" => return Kind::Flac,
        b"RIFF" | b"RF64" | b"BW64" if body.get(8..12) == Some(b"WAVE") => return Kind::Wav,
        b"FORM" if matches!(body.get(8..12), Some(b"AIFF" | b"AIFC")) => return Kind::Aiff,
        b"OggS" => return Kind::Ogg,
        _ if body.get(4..8) == Some(b"ftyp") => return Kind::Aac,
        // Raw AAC frames: twelve sync bits and layer 0.
        [0xff, second, ..] if second & 0xf6 == 0xf0 => return Kind::Aac,
        _ => {}
    }
    let text = String::from_utf8_lossy(body.get(..body.len().min(512)).unwrap_or_default()).trim_start().to_ascii_lowercase();
    if text.starts_with("<!doctype") || text.starts_with("<html") || text.starts_with("<?xml") {
        return Kind::WebPage;
    }
    if walk(bytes).is_some() { Kind::Mp3 } else { Kind::Unknown }
}

/// A song too long to hold in memory: its file, and the part of it that is held.
pub(crate) struct Long {
    file: File,
    length: u64,
    part: u64,
    from: u64,
    held: Vec<u8>,
    failed: Option<io::Error>,
}

impl Long {
    /// Holds at most `part` bytes at a time. That has to reach past the tags at the start, which may include a picture.
    pub fn open(path: &Path, part: u64) -> io::Result<Self> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut long = Self { file, length, part, from: 0, held: Vec::new(), failed: None };
        long.hold(0)?;
        Ok(long)
    }

    fn hold(&mut self, from: u64) -> io::Result<()> {
        self.held.clear();
        self.from = from;
        self.file.seek(SeekFrom::Start(from))?;
        (&mut self.file).take(self.part).read_to_end(&mut self.held)?;
        Ok(())
    }

    /// Walks the frames of an MP3 from its first to its last.
    fn walk(&mut self) -> io::Result<Option<mp3::Walk>> {
        self.hold(self.length.saturating_sub(self.part))?;
        let tags = self.held.len() - mp3::end_of_sound(&self.held);
        let end = usize::try_from(self.length).map_err(io::Error::other)? - tags;
        let walk = mp3::walk(self, end);
        self.failed.take().map_or(Ok(walk), Err)
    }
}

impl mp3::Bytes for Long {
    fn at(&mut self, at: usize, count: usize) -> &[u8] {
        let at = at as u64;
        let ends = self.from + self.held.len() as u64;
        let there = at >= self.from && (at + count as u64 <= ends || ends == self.length);
        if !there && self.failed.is_none() {
            self.failed = self.hold(at).err();
        }
        let skip = at.checked_sub(self.from).and_then(|skip| usize::try_from(skip).ok());
        skip.and_then(|skip| self.held.get(skip..)).unwrap_or_default()
    }
}

/// Looks at a whole song in memory. `extension` is the one its name has, and
/// `decode` asks for every frame of sound to be decoded.
#[must_use]
pub fn inspect(bytes: Vec<u8>, extension: &str, decode: bool) -> Song {
    guarded(|| look(bytes, None, extension, decode))
}

/// The same for one that is read from its file, piece by piece.
pub(crate) fn inspect_long(mut long: Long, extension: &str, decode: bool) -> Song {
    guarded(|| look(std::mem::take(&mut long.held), Some(long), extension, decode))
}

/// A damaged file may trip a decoder. That is an answer about this song, not
/// a reason to stop looking at the others.
fn guarded(look: impl FnOnce() -> Song) -> Song {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(look)).unwrap_or_else(|_| {
        let mut song = Song::default();
        song.fault(Level::Error, "damaged", "Damaged: the decoder gave up on it.");
        song
    })
}

/// `bytes` is the whole song, or the start of a `long` one.
fn look(bytes: Vec<u8>, mut long: Option<Long>, extension: &str, decode: bool) -> Song {
    let mut song = Song::default();
    if bytes.is_empty() {
        song.fault(Level::Error, "empty", "Empty: the file is 0 bytes long, there is no music in it.");
        return song;
    }
    let length = long.as_ref().map_or(bytes.len() as u64, |long| long.length);
    let mut cut_in_a_frame = false;
    let kind = sniff(&bytes);
    let extension = extension.to_ascii_lowercase();
    match kind {
        Kind::Unknown | Kind::WebPage => {
            song.facts.kind = kind;
            let what = if kind == Kind::WebPage {
                "it is a web page, as when a download needed a login".to_owned()
            } else if long.is_none() && bytes.iter().all(|byte| *byte == 0) {
                "it is all zeros".to_owned()
            } else {
                "no player can make sound of it".to_owned()
            };
            song.fault(Level::Error, "not-music", format!("Not a song: {} long and {what}.", size(length)));
            return song;
        }
        Kind::Mp3 => {
            match long.as_mut().map_or_else(|| Ok(walk(&bytes)), Long::walk) {
                Ok(Some(walk)) => {
                    walk_faults(&mut song, &walk);
                    cut_in_a_frame = walk.ends_in_a_frame;
                }
                Ok(None) => song.facts.kind = kind,
                Err(error) => {
                    song.facts.kind = kind;
                    song.fault(Level::Error, "unreadable", format!("It cannot be read: {error}."));
                }
            }
        }
        Kind::Wav => song.facts = containers::wav(&bytes, length),
        Kind::Aiff => song.facts = containers::aiff(&bytes, length),
        Kind::Flac => song.facts = containers::flac(&bytes, mp3::id3_len(&bytes, 0), length),
        // The index of a long one may be at its end, where the decoder looks for it.
        Kind::Aac if long.is_none() && bytes.get(4..8) == Some(b"ftyp") => {
            let (facts, broken) = containers::mp4(&bytes);
            song.facts = facts;
            if let Some(broken) = broken {
                song.fault(Level::Error, "cut-off", broken);
            }
        }
        Kind::Aac | Kind::Alac | Kind::Ogg => song.facts.kind = kind,
    }
    let kind = song.facts.kind;
    if !kind.extensions().contains(&extension.as_str()) {
        let right = kind.extensions().first().copied().unwrap_or_default();
        song.fault(Level::Error, "wrong-extension", format!("Named .{extension} but it is {}. Players go by the name; it should end in .{right}.", kind.name()));
    }
    if song.facts.length_missing {
        song.fault(Level::Warning, "no-length", "Its header does not say how long it is, so a player may refuse it or show 0:00.");
    }
    if song.facts.extensible {
        song.fault(Level::Warning, "wav-extensible", "A WAV with an \"extensible\" header. Several players are reported to refuse these as an unsupported format (E-8305).");
    }
    let broken = song.faults.iter().any(|fault| fault.code == "cut-off");
    // Ogg is left alone: no player takes it, and that is already reported.
    if kind != Kind::Ogg && !broken && (decode || matches!(kind, Kind::Aac | Kind::Alac)) {
        let source: io::Result<Box<dyn MediaSource>> = match long {
            Some(mut long) => long.file.rewind().map(|()| Box::new(long.file) as _),
            None => Ok(Box::new(Cursor::new(bytes))),
        };
        match source {
            Ok(source) => decode_faults(&mut song, source, &extension, decode),
            Err(error) => song.fault(Level::Error, "unreadable", format!("It cannot be read: {error}.")),
        }
    }
    length_fault(&mut song, cut_in_a_frame);
    song.one_cause();
    song
}

fn walk_faults(song: &mut Song, walk: &mp3::Walk) {
    song.facts = Facts {
        kind: Kind::Mp3,
        rate: walk.rate,
        channels: walk.channels,
        kbps: walk.kbps,
        promised_ms: walk.promised_ms,
        found_ms: Some(walk.found_ms),
        ..Facts::default()
    };
    if walk.junk_bytes > 0 {
        // At 320 kbps, 16 KB is less than half a second.
        let level = if walk.junk_bytes >= 16_384 { Level::Error } else { Level::Warning };
        let at = clock(walk.first_junk_ms.unwrap_or(0));
        song.fault(level, "junk", format!("Damaged at {at}: {} there are not music. The sound will jump or stop.", size(walk.junk_bytes)));
    }
}

/// Compares the length found with the length the file promises.
fn length_fault(song: &mut Song, cut_in_a_frame: bool) {
    let Some(found) = song.facts.found_ms else { return };
    let Some(promised) = song.facts.promised_ms else {
        if cut_in_a_frame {
            song.fault(Level::Warning, "maybe-cut-off", format!("It stops in the middle of a frame at {}, so it may be cut off. The file does not say how long it should be: listen to the end.", clock(found)));
        }
        return;
    };
    let missing = promised.saturating_sub(found);
    if missing >= 1000 {
        song.fault(Level::Error, "cut-off", format!("Cut off: only {} of {} is there.", clock(found), clock(promised)));
    } else if missing >= 200 {
        song.fault(Level::Warning, "ends-early", format!("The last {missing} milliseconds are missing."));
    } else if found > promised + 2000 {
        song.fault(Level::Warning, "wrong-length", format!("It says it is {} long but holds {}. A player may stop early.", clock(promised), clock(found)));
    }
}

/// What decoding a song came to.
#[derive(Default)]
struct Decoded {
    frames: u64,
    packets: u64,
    bad: u64,
    /// The checksum inside a FLAC did not match its sound.
    false_sum: bool,
    stopped: Option<String>,
}

fn decode_faults(song: &mut Song, source: Box<dyn MediaSource>, extension: &str, all: bool) {
    let kind = song.facts.kind;
    match run(song, source, extension, all) {
        Err(error) => {
            // Without it nothing says where the sound is.
            let index = if matches!(kind, Kind::Aac | Kind::Alac) { " Its index may be missing, as in a download that was cut off." } else { "" };
            song.fault(Level::Error, "unreadable", format!("It cannot be opened: {error}.{index}"));
        }
        Ok(decoded) if all => {
            song.decoded = true;
            if song.facts.rate > 0 && song.facts.found_ms.is_none() && !song.facts.compressed {
                song.facts.found_ms = Some(ms(decoded.frames, song.facts.rate));
            }
            if decoded.frames == 0 {
                song.fault(Level::Error, "silent", "There is no sound in it that can be decoded.");
            } else if let Some(stopped) = decoded.stopped {
                song.fault(Level::Error, "damaged", format!("Damaged: decoding stops at {}: {stopped}.", clock(ms(decoded.frames, song.facts.rate))));
            } else if decoded.false_sum {
                song.fault(Level::Error, "damaged", "Damaged: the checksum inside the file does not match its sound.");
            } else if decoded.bad > 0 && kind != Kind::Mp3 {
                song.fault(Level::Error, "damaged", format!("Damaged: {} of {} parts cannot be decoded.", decoded.bad, decoded.packets));
            // The first frames of an MP3 cut from a longer one lean on frames
            // that are gone, which nobody hears.
            } else if decoded.bad > 4 {
                let level = if decoded.bad * 100 > decoded.packets { Level::Error } else { Level::Warning };
                song.fault(level, "damaged", format!("Damaged: {} of {} parts cannot be decoded. The sound will click or drop out.", decoded.bad, decoded.packets));
            }
        }
        Ok(_) => {}
    }
}

/// Opens the song, fills in the facts its headers left open, and decodes it
/// when `all` is set.
fn run(song: &mut Song, source: Box<dyn MediaSource>, extension: &str, all: bool) -> Result<Decoded, String> {
    let stream = MediaSourceStream::new(source, symphonia::core::io::MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    hint.with_extension(song.facts.kind.extensions().first().copied().unwrap_or(extension));
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|error| error.to_string())?
        .format;
    let track = format.tracks().iter().find(|track| track.codec_params.codec != CODEC_TYPE_NULL).ok_or("there is no sound in it")?;
    let (id, codec) = (track.id, track.codec_params.clone());
    if song.facts.rate == 0 {
        song.facts.rate = codec.sample_rate.unwrap_or(0);
    }
    if song.facts.channels == 0 {
        song.facts.channels = codec.channels.map_or(0, |channels| u32::try_from(channels.count()).unwrap_or(0));
    }
    if song.facts.kind == Kind::Aac && codec.codec == CODEC_TYPE_ALAC {
        song.facts.kind = Kind::Alac;
    }
    if song.facts.kind == Kind::Alac && song.facts.bits == 0 {
        song.facts.bits = codec.bits_per_sample.or(codec.bits_per_coded_sample).unwrap_or(0);
    }
    if song.facts.promised_ms.is_none() && song.facts.kind != Kind::Mp3 && song.facts.rate > 0 {
        song.facts.promised_ms = codec.n_frames.map(|frames| ms(frames, song.facts.rate));
    }
    let mut decoded = Decoded::default();
    if !all {
        return Ok(decoded);
    }
    let mut engine = symphonia::default::get_codecs().make(&codec, &DecoderOptions { verify: true }).map_err(|error| error.to_string())?;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) if packet.track_id() == id => packet,
            Ok(_) => continue,
            Err(DecodeError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(DecodeError::ResetRequired) => break,
            Err(error) => {
                decoded.stopped = Some(error.to_string());
                break;
            }
        };
        decoded.packets += 1;
        match engine.decode(&packet) {
            Ok(sound) => {
                decoded.frames += sound.frames() as u64;
                if song.facts.channels == 0 {
                    song.facts.channels = u32::try_from(sound.spec().channels.count()).unwrap_or(0);
                }
            }
            Err(DecodeError::DecodeError(_) | DecodeError::IoError(_)) => decoded.bad += 1,
            Err(error) => {
                decoded.stopped = Some(error.to_string());
                break;
            }
        }
    }
    decoded.false_sum = engine.finalize().verify_ok == Some(false);
    Ok(decoded)
}
