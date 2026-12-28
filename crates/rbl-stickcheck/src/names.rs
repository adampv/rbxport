//! What a FAT32 stick can call a file.

use unicode_normalization::UnicodeNormalization;

/// Something in a name that FAT32 or a player cannot hold as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFault {
    /// One of `\ : * ? " < > |` or a control character.
    Character(char),
    /// Windows and FAT drop a dot or a space at the end of a name.
    TrailingDotOrSpace,
    /// `CON`, `NUL`, `COM1` and the like, with or without an extension.
    Reserved,
    /// More than 255 UTF-16 units.
    TooLong,
    /// An accent stored as a separate character, as macOS often has it. A
    /// player compares names unit by unit, so the library must hold the same
    /// form as the stick.
    SeparateAccents,
}

impl std::fmt::Display for NameFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Character(c) if c.is_control() => f.write_str("a control character"),
            Self::Character(c) => write!(f, "the character {c}"),
            Self::TrailingDotOrSpace => f.write_str("a dot or a space at the end"),
            Self::Reserved => f.write_str("a name Windows keeps for itself"),
            Self::TooLong => f.write_str("more than 255 characters"),
            Self::SeparateAccents => f.write_str("accents stored as separate characters"),
        }
    }
}

/// What is wrong with one file or folder name (not a path) on a FAT32 stick.
#[must_use]
pub fn fat_faults(name: &str) -> Vec<NameFault> {
    let mut faults: Vec<NameFault> = Vec::new();
    for c in name.chars() {
        if (matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
            && !faults.contains(&NameFault::Character(c))
        {
            faults.push(NameFault::Character(c));
        }
    }
    if name.ends_with(['.', ' ']) {
        faults.push(NameFault::TrailingDotOrSpace);
    }
    if reserved(name.split('.').next().unwrap_or(name)) {
        faults.push(NameFault::Reserved);
    }
    if name.encode_utf16().count() > 255 {
        faults.push(NameFault::TooLong);
    }
    if composed(name) != name {
        faults.push(NameFault::SeparateAccents);
    }
    faults
}

fn reserved(stem: &str) -> bool {
    let stem = stem.trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            stem.strip_prefix(port).is_some_and(|number| matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
        })
}

/// The composed (NFC) form, which is what the player libraries hold.
pub(crate) fn composed(name: &str) -> String {
    name.nfc().collect()
}

/// Equal for two names a FAT32 stick cannot tell apart.
pub(crate) fn key(path: &str) -> String {
    composed(path).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_stick_cannot_hold_are_found() {
        assert_eq!(fat_faults("Ébano — Tiësto.mp3"), []);
        assert_eq!(fat_faults("1:30 what?.mp3"), [NameFault::Character(':'), NameFault::Character('?')]);
        assert_eq!(fat_faults("dot."), [NameFault::TrailingDotOrSpace]);
        assert_eq!(fat_faults("con.mp3"), [NameFault::Reserved]);
        assert_eq!(fat_faults("COM10.mp3"), []);
        assert_eq!(fat_faults("Cafe\u{301}.mp3"), [NameFault::SeparateAccents]);
        assert_eq!(fat_faults(&"x".repeat(256)), [NameFault::TooLong]);
        assert_eq!(key("Cafe\u{301}"), key("CAFÉ"));
    }
}
