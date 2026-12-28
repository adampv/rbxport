//! Which players play which files.
//!
//! The numbers are the ones the user manuals print, as collected at
//! <https://github.com/joeselway/Pioneer-DJ-File-Formats>. They are not
//! measured. Every player below plays MP3, and AAC up to 48 kHz. Players newer
//! than the table are taken to play at least what the newest one here does.

use crate::{Facts, Kind};

/// The highest sample rate a player takes for each uncompressed or lossless
/// format, all at up to 24 bits and two channels. 0 when it does not play it.
#[derive(Debug, Clone, Copy)]
pub struct Player {
    pub name: &'static str,
    /// WAV and AIFF.
    pub pcm: u32,
    pub flac: u32,
    /// Apple Lossless.
    pub alac: u32,
}

const fn player(name: &'static str, pcm: u32, flac: u32, alac: u32) -> Player {
    Player { name, pcm, flac, alac }
}

/// Newest and best first.
pub const PLAYERS: &[Player] = &[
    player("CDJ-3000", 96_000, 96_000, 96_000),
    player("CDJ-2000NXS2", 96_000, 96_000, 96_000),
    player("OPUS-QUAD", 96_000, 96_000, 96_000),
    player("XDJ-1000MK2", 48_000, 48_000, 48_000),
    player("XDJ-XZ", 48_000, 48_000, 0),
    player("XDJ-RX3", 48_000, 48_000, 0),
    player("CDJ-2000NXS", 48_000, 0, 0),
    player("CDJ-900NXS", 48_000, 0, 0),
    player("CDJ-2000", 48_000, 0, 0),
    player("XDJ-1000", 48_000, 0, 0),
    player("XDJ-700", 48_000, 0, 0),
    player("XDJ-RX2", 48_000, 0, 0),
];

/// Where a file plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Playable {
    Everywhere,
    /// These players refuse it.
    NotOn(Vec<&'static str>),
    /// No player here plays it, and why.
    Nowhere(String),
}

/// Judges a file by its format alone.
#[must_use]
pub fn judge(facts: &Facts) -> Playable {
    if matches!(facts.kind, Kind::Ogg | Kind::Unknown | Kind::WebPage) {
        return Playable::Nowhere(format!("No player plays {}.", facts.kind.name()));
    }
    if facts.compressed {
        return Playable::Nowhere(format!("The sound in this {} is compressed, which no player takes.", facts.kind.name()));
    }
    if facts.float {
        return Playable::Nowhere("It is 32-bit floating point, which no player takes.".into());
    }
    if facts.bits > 24 {
        return Playable::Nowhere(format!("It is {}-bit. Players take 16 and 24.", facts.bits));
    }
    if facts.channels > 2 {
        return Playable::Nowhere(format!("It has {} channels. Players take two.", facts.channels));
    }
    let limit = |player: &Player| match facts.kind {
        Kind::Wav | Kind::Aiff => player.pcm,
        Kind::Flac => player.flac,
        Kind::Alac => player.alac,
        _ => 48_000,
    };
    let refused: Vec<_> = PLAYERS.iter().filter(|player| facts.rate > limit(player)).map(|player| player.name).collect();
    if refused.is_empty() {
        Playable::Everywhere
    } else if refused.len() == PLAYERS.len() {
        Playable::Nowhere(format!("Its sample rate of {} Hz is above what players take.", facts.rate))
    } else {
        Playable::NotOn(refused)
    }
}

/// What to do about a song that not every player takes.
#[must_use]
pub fn advice(facts: &Facts) -> &'static str {
    if converts(facts) {
        "The export's setting \"Maximum CDJ compatibility\" converts it."
    } else {
        "No setting converts it: save it with 16 or 24 bits, 44.1 or 48 kHz and two channels first."
    }
}

/// Whether the export's setting "Maximum CDJ compatibility" makes another file of it that every player takes. It
/// copies a WAV of 16 or 24 bits as it is, whatever its sample rate, and opens neither Ogg nor more than two channels
/// [OBS `rbl_audio::compatibility::inspect`].
fn converts(facts: &Facts) -> bool {
    match facts.kind {
        Kind::Ogg | Kind::Unknown | Kind::WebPage => false,
        Kind::Wav if !facts.float && !facts.compressed && facts.bits <= 24 => false,
        _ => facts.channels <= 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(kind: Kind, rate: u32, bits: u32) -> Facts {
        Facts { kind, rate, bits, channels: 2, ..Facts::default() }
    }

    #[test]
    fn each_format_is_judged_by_the_player_table() {
        assert_eq!(judge(&facts(Kind::Mp3, 44_100, 0)), Playable::Everywhere);
        assert_eq!(judge(&facts(Kind::Wav, 48_000, 24)), Playable::Everywhere);
        assert!(matches!(judge(&facts(Kind::Flac, 44_100, 16)), Playable::NotOn(names) if names.contains(&"CDJ-2000NXS") && !names.contains(&"CDJ-3000")));
        assert!(matches!(judge(&facts(Kind::Wav, 96_000, 24)), Playable::NotOn(names) if names.contains(&"XDJ-1000MK2") && !names.contains(&"CDJ-2000NXS2")));
        assert!(matches!(judge(&facts(Kind::Wav, 192_000, 24)), Playable::Nowhere(_)));
        assert!(matches!(judge(&facts(Kind::Wav, 44_100, 32)), Playable::Nowhere(_)));
        assert!(matches!(judge(&Facts { float: true, ..facts(Kind::Wav, 44_100, 32) }), Playable::Nowhere(_)));
        assert!(matches!(judge(&facts(Kind::Ogg, 44_100, 0)), Playable::Nowhere(_)));
        assert!(matches!(judge(&Facts { compressed: true, ..facts(Kind::Wav, 44_100, 4) }), Playable::Nowhere(_)));
    }

    #[test]
    fn the_setting_is_only_promised_where_it_helps() {
        assert!(converts(&facts(Kind::Flac, 96_000, 24)) && converts(&facts(Kind::Aiff, 96_000, 24)) && converts(&facts(Kind::Alac, 44_100, 16)));
        assert!(converts(&facts(Kind::Wav, 44_100, 32)) && converts(&Facts { compressed: true, ..facts(Kind::Wav, 44_100, 4) }));
        assert!(!converts(&facts(Kind::Wav, 96_000, 24)) && !converts(&facts(Kind::Wav, 192_000, 16)) && !converts(&facts(Kind::Ogg, 44_100, 0)));
        assert!(!converts(&Facts { channels: 6, ..facts(Kind::Aiff, 48_000, 24) }));
    }
}
