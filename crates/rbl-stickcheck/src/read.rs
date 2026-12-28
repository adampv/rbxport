//! Reading files from the drive itself, and the checksum the export records.

use crate::{song::{self, Long, Song}, Options};
use std::{fs::File, io::{self, Read}, path::{Path, PathBuf}, time::{Duration, Instant}};

/// Reads whole files and counts what that cost.
pub(crate) struct Reader {
    from_drive: bool,
    hold: u64,
    pub bytes: u64,
    pub waited: Duration,
}

/// A song that was read to its end.
pub(crate) enum Sound {
    Whole(Vec<u8>),
    /// Too long to hold. `part` is how much of it may be in memory at once.
    Long { path: PathBuf, part: u64, size: u64, sum: u64 },
}

impl Sound {
    pub fn size(&self) -> u64 {
        match self {
            Self::Whole(bytes) => bytes.len() as u64,
            Self::Long { size, .. } => *size,
        }
    }

    pub fn sum(&self) -> u64 {
        match self {
            Self::Whole(bytes) => export_hash(bytes),
            Self::Long { sum, .. } => *sum,
        }
    }

    /// Looks at the song itself. A long one is read once more for that.
    pub fn inspect(self, extension: &str, decode: bool) -> io::Result<Song> {
        match self {
            Self::Whole(bytes) => Ok(song::inspect(bytes, extension, decode)),
            Self::Long { path, part, .. } => Long::open(&path, part).map(|long| song::inspect_long(long, extension, decode)),
        }
    }
}

impl Reader {
    pub fn new(options: &Options<'_>) -> Self {
        Self { from_drive: options.from_drive, hold: options.hold, bytes: 0, waited: Duration::ZERO }
    }

    /// Reads a song, and keeps it when it is not too long.
    pub fn song(&mut self, path: &Path) -> io::Result<Sound> {
        let size = path.metadata()?.len();
        if size <= self.hold {
            return self.read(path).map(Sound::Whole);
        }
        let started = Instant::now();
        let file = File::open(path)?;
        if self.from_drive {
            past_memory(&file);
        }
        let (read, sum) = sum_of(file)?;
        if read != size {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, format!("only {read} of its {size} bytes can be read")));
        }
        self.bytes += size;
        self.waited += started.elapsed();
        Ok(Sound::Long { path: path.to_owned(), part: self.hold.clamp(1 << 10, 16 << 20), size, sum })
    }

    pub fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        /// Whole blocks of the drive, at offsets the system can read directly.
        const STEP: usize = 1 << 20;
        let started = Instant::now();
        let mut file = File::open(path)?;
        if self.from_drive {
            past_memory(&file);
        }
        let expected = file.metadata()?.len();
        let expected_len = usize::try_from(expected).map_err(io::Error::other)?;
        let mut bytes = vec![0_u8; expected_len];
        let mut at = 0;
        while at < expected_len {
            let end = expected_len.min(at + STEP);
            let read = match bytes.get_mut(at..end).map(|part| file.read(part)) {
                Some(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Some(read) => read?,
                None => 0,
            };
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("only {at} of its {expected} bytes can be read"),
                ));
            }
            at += read;
        }
        self.bytes += expected;
        self.waited += started.elapsed();
        Ok(bytes)
    }
}

/// `F_NOCACHE`: later reads through this handle do not fill the system's file
/// cache. Data an earlier write or read left there is still answered from it
/// (`cluster_read_direct` in Apple's `vfs_cluster.c`: "First look for pages
/// already in the cache"), which is why [`crate::Options::from_drive`] is a
/// request and not a proof.
#[cfg(target_vendor = "apple")]
fn past_memory(file: &File) {
    let _ = rustix::fs::fcntl_nocache(file, true);
}

/// Linux drops the pages of a file it has already written out.
#[cfg(all(unix, not(target_vendor = "apple")))]
fn past_memory(file: &File) {
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
}

#[cfg(not(unix))]
fn past_memory(_file: &File) {}

const START: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0100_0000_01b3;

/// The checksum an export records for each song (`audio_hash`) and analysis
/// file (`analysis_hashes`) in the stick's manifest: 64-bit FNV-1a.
#[must_use]
pub fn export_hash(bytes: &[u8]) -> u64 {
    more(START, bytes)
}

fn more(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(PRIME))
}

/// The same checksum of a file on this computer, read in pieces.
pub(crate) fn export_hash_of(path: &Path) -> io::Result<u64> {
    sum_of(File::open(path)?).map(|(_, sum)| sum)
}

/// Length and checksum of everything in `file`.
fn sum_of(mut file: File) -> io::Result<(u64, u64)> {
    let mut buffer = vec![0_u8; 1 << 20];
    let (mut size, mut sum) = (0, START);
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok((size, sum)),
            Ok(read) => {
                size += read as u64;
                sum = more(sum, buffer.get(..read).unwrap_or_default());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_checksum_is_fnv_1a_whole_or_in_pieces() {
        // Published test values of 64-bit FNV-1a.
        assert_eq!(export_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(export_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(export_hash(b"foobar"), 0x8594_4171_f739_67e8);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| n.to_le_bytes()[0]).collect();
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(export_hash_of(&path).unwrap(), export_hash(&bytes));
        let mut reader = Reader::new(&Options::default());
        assert_eq!(reader.read(&path).unwrap(), bytes);
        assert_eq!(reader.bytes, 3_000_000);
    }
}
