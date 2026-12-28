//! Walks the frames of an MP3 without decoding it, and compares them with
//! what the file says it holds.

use super::{be16, be32};

/// What the frames of an MP3 add up to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Walk {
    pub rate: u32,
    pub channels: u32,
    /// Average bit rate.
    pub kbps: u32,
    pub found_ms: u64,
    /// From the encoder's information frame, when there is one.
    pub promised_ms: Option<u64>,
    /// Bytes between frames that belong to neither a frame nor a tag.
    pub junk_bytes: u64,
    pub first_junk_ms: Option<u64>,
    /// The file stops inside a frame.
    pub ends_in_a_frame: bool,
}

#[derive(Clone, Copy)]
struct Frame {
    version: u8,
    rate: u32,
    channels: u32,
    samples: u64,
    bytes: usize,
}

impl Frame {
    /// Reads the four header bytes of a Layer III frame.
    fn at(bytes: &[u8], at: usize) -> Option<Self> {
        const NEW: [usize; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
        const LOW: [usize; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let head: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        if head[0] != 0xff || head[1] & 0xe0 != 0xe0 || (head[1] >> 1) & 3 != 1 {
            return None;
        }
        // 3 is MPEG-1, 2 is MPEG-2 and 0 is MPEG-2.5.
        let version = (head[1] >> 3) & 3;
        let halvings = match version { 3 => 0, 2 => 1, 0 => 2, _ => return None };
        let rate = [44_100, 48_000, 32_000].get(usize::from((head[2] >> 2) & 3))? >> halvings;
        let kbps = *if version == 3 { &NEW } else { &LOW }.get(usize::from(head[2] >> 4)).filter(|kbps| **kbps > 0)?;
        let samples = if version == 3 { 1152 } else { 576 };
        let padding = usize::from((head[2] >> 1) & 1);
        let bytes = samples / 8 * 1000 * kbps / usize::try_from(rate).ok()? + padding;
        Some(Self { version, rate, channels: if head[3] >> 6 == 3 { 1 } else { 2 }, samples: samples as u64, bytes })
    }

    fn continues(self, other: Self) -> bool {
        self.version == other.version && self.rate == other.rate
    }
}

/// The first frame at or after `from` that another frame, or the end, follows.
fn next_frame(song: &mut impl Bytes, from: usize, end: usize, like: Option<Frame>) -> Option<usize> {
    /// Longer than any frame and the header of the next one.
    const TWO: usize = 4096;
    let mut start = from;
    while start + 4 < end {
        let held = song.at(start, TWO);
        // The last ones are looked at together with what comes after them.
        let last = (held.len().saturating_sub(TWO) + 1).min(end - 4 - start);
        let found = (0..last).find(|&at| {
            held.get(at) == Some(&0xff)
                && Frame::at(held, at).is_some_and(|frame| {
                    like.is_none_or(|like| like.continues(frame))
                        && (start + at + frame.bytes == end || Frame::at(held, at + frame.bytes).is_some_and(|next| frame.continues(next)))
                })
        });
        if let Some(found) = found {
            return Some(start + found);
        }
        start += last;
    }
    None
}

/// The length of the `ID3v2` tag at `at`, 0 when there is none.
pub(super) fn id3_len(bytes: &[u8], at: usize) -> usize {
    let Some(head) = bytes.get(at..at + 10).filter(|head| head.starts_with(b"ID3")) else { return 0 };
    let size = head.iter().skip(6).fold(0_usize, |size, byte| size << 7 | usize::from(byte & 0x7f));
    let footer = if head.get(5).is_some_and(|flags| flags & 0x10 != 0) { 10 } else { 0 };
    10 + size + footer
}

/// Where the sound ends and the tags at the end of the file begin.
pub(super) fn end_of_sound(bytes: &[u8]) -> usize {
    let mut end = bytes.len();
    loop {
        let before = end;
        if end >= 128 && bytes.get(end - 128..end - 125) == Some(b"TAG") {
            end -= 128;
        }
        if end >= 32 && bytes.get(end - 32..end - 24) == Some(b"APETAGEX") {
            let size = bytes.get(end - 20..end - 16).and_then(|size| size.try_into().ok()).map_or(0, u32::from_le_bytes) as usize;
            let header = if bytes.get(end - 9).is_some_and(|flags| flags & 0x80 != 0) { 32 } else { 0 };
            end = end.saturating_sub((size + header).max(32));
        }
        if end >= 9 && bytes.get(end - 9..end) == Some(b"LYRICS200") {
            let size: usize = bytes.get(end.saturating_sub(15)..end - 9).and_then(|size| std::str::from_utf8(size).ok()).and_then(|size| size.parse().ok()).unwrap_or(0);
            end = end.saturating_sub(size + 15);
        }
        if end == before {
            return end;
        }
    }
}

/// The number of frames an encoder's information frame promises, 0 when it
/// does not say. `None` when the frame at `at` is not an information frame.
fn information(bytes: &[u8], at: usize, frame: Frame) -> Option<u32> {
    let side = match (frame.version == 3, frame.channels) { (true, 1) | (false, 2) => 17, (true, _) => 32, (false, _) => 9 };
    let tag = at + 4 + side;
    if matches!(bytes.get(tag..tag + 4), Some(b"Xing" | b"Info")) {
        let has_frames = be32(bytes, tag + 4)? & 1 != 0;
        return if has_frames { be32(bytes, tag + 8) } else { Some(0) };
    }
    let tag = at + 36;
    if bytes.get(tag..tag + 4) == Some(b"VBRI") && be16(bytes, tag + 4) == Some(1) {
        return be32(bytes, tag + 14);
    }
    None
}

/// Where a walk gets its bytes from.
pub(super) trait Bytes {
    /// What is held from `at` on: at least `count` bytes, or all there are.
    fn at(&mut self, at: usize, count: usize) -> &[u8];
}

impl Bytes for &[u8] {
    fn at(&mut self, at: usize, _count: usize) -> &[u8] {
        self.get(at..).unwrap_or_default()
    }
}

/// `None` when there is not a single pair of frames before `end`, where the sound ends.
pub(super) fn walk(song: &mut impl Bytes, end: usize) -> Option<Walk> {
    let mut start = 0;
    while let len @ 1.. = id3_len(song.at(start, 10), 0) {
        start += len;
    }
    let mut at = next_frame(song, start, end, None)?;
    let first = Frame::at(song.at(at, 4), 0)?;
    let time = |samples: u64| samples * 1000 / u64::from(first.rate);
    let mut walk = Walk { rate: first.rate, channels: first.channels, ..Walk::default() };
    if let Some(frames) = information(song.at(at, 64), 0, first) {
        walk.promised_ms = (frames > 0).then(|| time(u64::from(frames) * first.samples));
        at += first.bytes;
    }
    let (mut samples, mut sound) = (0_u64, 0_u64);
    while at < end {
        match Frame::at(song.at(at, 4), 0).filter(|frame| first.continues(*frame)) {
            Some(frame) if at + frame.bytes > end => {
                walk.ends_in_a_frame = true;
                break;
            }
            Some(frame) => {
                samples += frame.samples;
                sound += frame.bytes as u64;
                at += frame.bytes;
            }
            None => {
                let tag = id3_len(song.at(at, 10), 0);
                let next = next_frame(song, at + tag, end, Some(first));
                let resumes = next.unwrap_or(end);
                // A tag in the middle is where two files were joined. Zeros up
                // to the very end are padding, unless there is a lot of them.
                let gap = resumes.saturating_sub(at + tag) as u64;
                let padding = next.is_none() && gap < 65_536;
                if gap > 0 && !padding {
                    walk.junk_bytes += gap;
                    walk.first_junk_ms.get_or_insert(time(samples));
                }
                at = resumes;
            }
        }
    }
    walk.found_ms = time(samples);
    walk.kbps = (sound * 8).checked_div(walk.found_ms).and_then(|kbps| u32::try_from(kbps).ok()).unwrap_or(0);
    Some(walk)
}
