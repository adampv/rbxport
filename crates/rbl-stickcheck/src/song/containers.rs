//! Headers of WAV, AIFF, FLAC and MP4 files: what they promise and whether the
//! file is long enough to keep it.

use super::{be16, be32, ms, Facts, Kind};

fn le16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Length of `sound` bytes of uncompressed audio.
fn pcm_ms(sound: u64, rate: u32, channels: u32, bits: u32) -> Option<u64> {
    let frame = u64::from(channels) * u64::from(bits.div_ceil(8));
    (frame > 0 && rate > 0).then(|| ms(sound / frame, rate))
}

/// Reads up to the start of the sound, and how much of it is there. `length` is that of the file, of which `bytes`
/// may only be the start. So it is in the two below.
pub(super) fn wav(bytes: &[u8], length: u64) -> Facts {
    let mut facts = Facts { kind: Kind::Wav, ..Facts::default() };
    let long = !bytes.starts_with(b"RIFF");
    let (mut at, mut long_size) = (12_usize, None);
    while let (Some(id), Some(size)) = (bytes.get(at..at + 4), le32(bytes, at + 4)) {
        let body = at + 8;
        match id {
            b"ds64" => long_size = le32(bytes, body + 8).zip(le32(bytes, body + 12)).map(|(low, high)| u64::from(high) << 32 | u64::from(low)),
            b"fmt " => {
                let mut tag = le16(bytes, body).unwrap_or(0);
                facts.extensible = tag == 0xfffe;
                if facts.extensible {
                    tag = le16(bytes, body + 24).unwrap_or(0);
                }
                facts.float = tag == 3;
                facts.compressed = !matches!(tag, 1 | 3);
                facts.channels = le16(bytes, body + 2).unwrap_or(0);
                facts.rate = le32(bytes, body + 4).unwrap_or(0);
                facts.bits = le16(bytes, body + 14).unwrap_or(0);
            }
            b"data" => {
                let there = length.saturating_sub(body as u64);
                let promised = if long && size == u32::MAX { long_size.unwrap_or(0) } else { u64::from(size) };
                facts.length_missing = promised == 0 || (!long && size == u32::MAX);
                let promised = if facts.length_missing { there } else { promised };
                if !facts.compressed {
                    facts.promised_ms = pcm_ms(promised, facts.rate, facts.channels, facts.bits);
                    facts.found_ms = pcm_ms(promised.min(there), facts.rate, facts.channels, facts.bits);
                }
                break;
            }
            _ => {}
        }
        // Chunks start at even offsets.
        at = body + usize::try_from(size).unwrap_or(usize::MAX - body - 1).saturating_add(1) / 2 * 2;
    }
    facts.kbps = pcm_kbps(&facts);
    facts
}

fn pcm_kbps(facts: &Facts) -> u32 {
    u32::try_from(u64::from(facts.rate) * u64::from(facts.bits) * u64::from(facts.channels) / 1000).unwrap_or(0)
}

/// The 80-bit number AIFF stores its sample rate in.
fn extended(bytes: &[u8], at: usize) -> Option<u32> {
    let exponent = u32::from(be16(bytes, at)? & 0x7fff);
    let mantissa = u64::from(be32(bytes, at + 2)?) << 32 | u64::from(be32(bytes, at + 6)?);
    let shift = 63_u32.checked_sub(exponent.checked_sub(16_383)?)?;
    u32::try_from(mantissa.checked_shr(shift)?).ok()
}

pub(super) fn aiff(bytes: &[u8], length: u64) -> Facts {
    let mut facts = Facts { kind: Kind::Aiff, ..Facts::default() };
    let (mut at, mut frames, mut there) = (12_usize, 0_u64, None);
    while let (Some(id), Some(size)) = (bytes.get(at..at + 4), be32(bytes, at + 4)) {
        let body = at + 8;
        match id {
            b"COMM" => {
                facts.channels = be16(bytes, body).map_or(0, u32::from);
                frames = be32(bytes, body + 2).map_or(0, u64::from);
                facts.bits = be16(bytes, body + 6).map_or(0, u32::from);
                facts.rate = extended(bytes, body + 8).unwrap_or(0);
                if bytes.get(8..12) == Some(b"AIFC") {
                    match bytes.get(body + 18..body + 22) {
                        Some(b"NONE" | b"sowt" | b"twos" | b"raw ") => {}
                        Some(b"fl32" | b"FL32" | b"fl64" | b"FL64") => facts.float = true,
                        _ => facts.compressed = true,
                    }
                }
            }
            b"SSND" => {
                let skip = be32(bytes, body).map_or(0, |offset| 8 + offset as usize);
                there = Some(length.saturating_sub((body + skip) as u64).min(u64::from(size).saturating_sub(skip as u64)));
            }
            _ => {}
        }
        at = body + usize::try_from(size).unwrap_or(usize::MAX - body - 1).saturating_add(1) / 2 * 2;
    }
    if !facts.compressed && facts.rate > 0 {
        facts.length_missing = frames == 0;
        facts.promised_ms = (frames > 0).then(|| ms(frames, facts.rate));
        facts.found_ms = pcm_ms(there.unwrap_or(0), facts.rate, facts.channels, facts.bits);
        if let (Some(promised), Some(found)) = (facts.promised_ms, facts.found_ms) {
            facts.found_ms = Some(found.min(promised));
        }
    }
    facts.kbps = pcm_kbps(&facts);
    facts
}

/// `start` is where `fLaC` stands, after any ID3 tag.
pub(super) fn flac(bytes: &[u8], start: usize, length: u64) -> Facts {
    let mut facts = Facts { kind: Kind::Flac, ..Facts::default() };
    let info = start + 8;
    if let (Some(high), Some(low)) = (be32(bytes, info + 10), be32(bytes, info + 14)) {
        facts.rate = high >> 12;
        facts.channels = (high >> 9 & 7) + 1;
        facts.bits = (high >> 4 & 31) + 1;
        let samples = u64::from(high & 15) << 32 | u64::from(low);
        facts.promised_ms = (samples > 0 && facts.rate > 0).then(|| ms(samples, facts.rate));
        facts.length_missing = samples == 0;
    }
    if let Some(promised) = facts.promised_ms.filter(|promised| *promised > 0) {
        facts.kbps = u32::try_from(length * 8 / promised).unwrap_or(0);
    }
    facts
}

/// The boxes at the top of an MP4 file. The second value is what keeps it from
/// opening, if anything does.
pub(super) fn mp4(bytes: &[u8]) -> (Facts, Option<String>) {
    let mut facts = Facts { kind: Kind::Aac, ..Facts::default() };
    let (mut at, mut index, mut beyond) = (0_usize, None, 0_u64);
    while let (Some(size), Some(kind)) = (be32(bytes, at), bytes.get(at + 4..at + 8)) {
        let size = match size {
            0 => (bytes.len() - at) as u64,
            1 => be32(bytes, at + 8).zip(be32(bytes, at + 12)).map_or(0, |(high, low)| u64::from(high) << 32 | u64::from(low)),
            size => u64::from(size),
        };
        let left = (bytes.len() - at) as u64;
        if size < 8 {
            break;
        }
        beyond = size.saturating_sub(left);
        let end = at + usize::try_from(size.min(left)).unwrap_or(bytes.len() - at);
        if kind == b"moov" {
            index = bytes.get(at..end);
        }
        at = end;
    }
    let Some(index) = index else {
        return (facts, Some("The index a player needs to open it is missing, as in a download that was cut off.".into()));
    };
    if index.windows(4).position(|part| part == b"stsd").and_then(|at| index.get(at + 16..at + 20)) == Some(b"alac") {
        facts.kind = Kind::Alac;
    }
    let cut = (beyond > 0).then(|| format!("Cut off: {} of it are missing at the end.", crate::size(beyond)));
    (facts, cut)
}
