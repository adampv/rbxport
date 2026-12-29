//! Questions about iPadOS and sticks that no document answers, asked on the iPad itself. The page shows them as "Test
//! This iPad" (`src/ipad/trial.ts`). Every answer is a line of text for a report that a person can pass on, so no line
//! holds the name of a stick or a song.
//!
//! What the test writes on a stick goes into one new folder, which it deletes at the end. It opens nothing else there.
//! All of it runs on any computer, too (`tests/ipad_trial.rs`).
#![allow(clippy::cast_precision_loss, reason = "speeds for a person to read")]
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fs2::FileExt;
use rbl_core::durable;
use rbl_devices::Device;
use serde::{Deserialize, Serialize};

const FOLDER: &str = "rbxport-test-";
/// Written first and deleted last. The stick is known by it, and a later test knows a folder that was left behind.
const PROBE: &str = "probe.bin";
const PROBE_LENGTH: usize = 4096;
/// All other files of the test are in here, beside the probe.
const FILES: &str = "files";
/// Stands for a long song.
const SONG: &str = "song.bin";

/// What one step found out.
#[derive(Debug, Serialize)]
pub struct Answer {
    /// Whether all went as the app needs it.
    pub good: bool,
    pub lines: Vec<String>,
    /// The number of this run of the app. When the page starts again and this is the same, iPadOS closed only the page.
    pub run: u32,
}

impl Answer {
    pub fn new() -> Self { Self { good: true, lines: Vec::new(), run: std::process::id() } }

    pub fn say(&mut self, line: impl Into<String>) { self.lines.push(line.into()); }

    /// Does one thing and notes how it went. `root` is taken out of an error's text.
    fn check(&mut self, root: &Path, name: &str, work: impl FnOnce() -> io::Result<String>) {
        let start = Instant::now();
        let answer = work();
        let took = start.elapsed().as_millis();
        self.good &= answer.is_ok();
        self.say(match answer {
            Ok(text) if text.is_empty() => format!("{name}: ok ({took} ms)"),
            Ok(text) => format!("{name}: ok, {text} ({took} ms)"),
            Err(error) => format!("{name}: FAILED, {} ({took} ms)", explain(&error, root)),
        });
    }
}

/// The text holds the system's own number, which tells two refusals apart, but not the path of the stick.
fn explain(error: &io::Error, root: &Path) -> String { error.to_string().replace(&*root.to_string_lossy(), "<stick>") }

fn told<T>(answer: io::Result<T>, root: &Path, good: impl FnOnce(T) -> String) -> String {
    answer.map_or_else(|error| explain(&error, root), good)
}

fn wrong(text: impl Into<String>) -> io::Error { io::Error::other(text.into()) }

fn speed(megabytes: usize, start: Instant) -> String { format!("{:.0} MB per second", megabytes as f64 / start.elapsed().as_secs_f64().max(0.001)) }

/// Deletes a folder of the test. Where this is cut off, the probe is still there, and a later test goes on with it.
fn clear(folder: &Path) -> io::Result<()> {
    durable::remove_tree(&folder.join(FILES))?;
    durable::remove_tree(folder)
}

/// Bytes that no drive can make smaller, always the same for one seed.
fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut bytes = Vec::with_capacity(length + 8);
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    bytes
}

fn seconds(time: SystemTime) -> u64 { time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

/// Kept outside the stick while the app holds a file on it, to notice when iPadOS has ended the app.
#[derive(Serialize, Deserialize)]
struct Asleep { run: u32, since: u64 }

/// What is held while the person leaves the app for a while.
struct Night { _lock: File, since: SystemTime, beats: Arc<AtomicU32>, morning: Arc<AtomicBool> }

impl Drop for Night {
    fn drop(&mut self) { self.morning.store(true, Relaxed); }
}

pub struct Trial {
    root: PathBuf,
    folder: String,
    probe: Vec<u8>,
    same: durable::VolumeIdentity,
    /// The length of [`SONG`] in megabytes, once it is written.
    song: usize,
    night: Option<Night>,
}

impl Trial {
    /// Makes the test's own folder on the stick, and deletes one that an earlier test had to leave behind.
    pub fn begin(root: &Path) -> Result<Self, String> { Self::make(root).map_err(|error| explain(&error, root)) }

    fn make(root: &Path) -> io::Result<Self> {
        let same = durable::VolumeIdentity::capture(root)?;
        let old: Vec<_> = fs::read_dir(root)?.filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with(FOLDER)).map(|entry| entry.path()).collect();
        for old in old {
            let ours = fs::metadata(old.join(PROBE)).is_ok_and(|probe| probe.len() == PROBE_LENGTH as u64);
            if ours || fs::read_dir(&old).is_ok_and(|mut list| list.next().is_none()) { clear(&old)?; }
        }
        let made = tempfile::Builder::new().prefix(FOLDER).tempdir_in(root)?;
        fs::create_dir(made.path().join(FILES))?;
        let folder = made.path().file_name().unwrap_or_default().to_string_lossy().into_owned();
        let probe = noise(uuid::Uuid::new_v4().as_u64_pair().0, PROBE_LENGTH);
        durable::write(&made.path().join(PROBE), &probe)?;
        durable::sync_dir(root)?;
        let _ = made.keep();
        Ok(Self { root: root.to_owned(), folder, probe, same, song: 0, night: None })
    }

    fn place(&self, name: &str) -> PathBuf { self.root.join(&self.folder).join(if name == PROBE { "" } else { FILES }).join(name) }

    /// Asked before anything is written: a stick that went away must not come back as an ordinary folder on the iPad.
    fn is_here(&self, answer: &mut Answer) -> bool {
        let there = fs::read(self.place(PROBE)).and_then(|probe| same(&probe, &self.probe));
        if let Err(error) = &there {
            answer.good = false;
            answer.say(format!("the stick is gone: {}", explain(error, &self.root)));
        }
        there.is_ok()
    }

    /// Deletes the folder. Nothing but the folder that [`Self::begin`] made can go: its name is not asked of anybody.
    pub fn end(mut self) -> Answer {
        self.night = None;
        let mut answer = Answer::new();
        if !self.is_here(&mut answer) {
            answer.say("the test's folder is still on it, and the next test on the same stick deletes it");
            return answer;
        }
        answer.check(&self.root, "delete the test's folder", || {
            clear(&self.root.join(&self.folder))?;
            durable::sync_dir(&self.root)?;
            durable::settle(&self.root);
            Ok(String::new())
        });
        answer
    }

    /// What the system says about the place, and what it keeps to itself.
    pub fn look(&self, second_ways: impl Fn() -> (u32, u32)) -> Answer {
        let mut answer = Answer::new();
        let hidden: Vec<_> = self.root.ancestors().skip(1).filter_map(|above| fs::symlink_metadata(above).err()).collect();
        answer.say(match hidden.first() {
            None => "folders above the stick: all can be asked about".into(),
            Some(error) => format!("folders above the stick: {} of {} hidden, {}", hidden.len(), self.root.ancestors().count() - 1, explain(error, &self.root)),
        });
        let above: Vec<_> = self.root.parent().into_iter().flat_map(Path::components).map(|part| part.as_os_str().to_string_lossy()).collect();
        answer.say(format!("it is in: /{}", above.join("/").trim_start_matches('/')));
        let before = second_ways();
        answer.check(&self.root, "full path of a file", || {
            let full = fs::canonicalize(self.place(PROBE))?;
            Ok(if full.starts_with(&self.root) { String::new() } else { "but it starts in another way".into() })
        });
        if second_ways() != before { answer.say("full path: the system refused it, and the second way helped"); }
        answer.say(format!("format, as the writer sees it: {:?}", rbl_core::file_system::of(&self.root)));
        answer
    }

    /// Everything that an export does with files, once.
    pub fn write(&self) -> Answer {
        let mut answer = Answer::new();
        if !self.is_here(&mut answer) { return answer; }
        let root = &self.root;
        let (deep, file) = (self.place("PIONEER/USBANLZ/P001/0002F3C1"), self.place("one.bin"));
        answer.check(root, "make folders", || durable::create_dir_all(&deep).map(|()| String::new()));
        answer.check(root, "write a file and read it back", || {
            durable::write(&file, &noise(1, 70_000))?;
            same(&fs::read(&file)?, &noise(1, 70_000))
        });
        answer.check(root, "replace a file", || {
            let staged = self.place("staged.bin");
            fs::write(&staged, noise(2, 50_000))?;
            durable::replace(&staged, &file)?;
            if staged.exists() { return Err(wrong("the old name is still there")); }
            same(&fs::read(&file)?, &noise(2, 50_000))
        });
        answer.check(root, "take only a free name", || {
            let fresh = |seed| -> io::Result<_> {
                let mut fresh = tempfile::NamedTempFile::new_in(self.place(""))?;
                fresh.write_all(&noise(seed, 100))?;
                Ok(fresh.into_temp_path())
            };
            let free = self.place("free.bin");
            durable::persist_new(fresh(3)?, &free)?;
            match durable::persist_new(fresh(4)?, &free) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => same(&fs::read(&free)?, &noise(3, 100)),
                Err(error) => Err(error),
                Ok(()) => Err(wrong("a file that was there got replaced")),
            }
        });
        answer.check(root, "rename a folder", || durable::rename(&self.place("PIONEER"), &self.place("PIONEER2")).map(|()| String::new()));
        answer.check(root, "names with accents and Japanese", || {
            let name = "Beyonc\u{e9} \u{2013} D\u{e9}j\u{e0} Vu \u{65e5}\u{672c} (Extended Mix).mp3";
            fs::write(self.place(name), b"x")?;
            let listed: Vec<_> = fs::read_dir(self.place(""))?.filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned())).collect();
            if listed.iter().any(|other| other == name) { return Ok("kept as written".into()); }
            if self.place(name).is_file() { Ok("listed in another spelling, and found by the first one".into()) } else { Err(wrong("not found again")) }
        });
        answer.check(root, "a name of 240 letters", || {
            let name = format!("{}.mp3", "n".repeat(236));
            fs::write(self.place(&name), b"x")?;
            fs::remove_file(self.place(&name)).map(|()| String::new())
        });
        for (name, path) in [("a file", self.place("one.bin")), ("a folder", self.place(""))] {
            // An answer of its own: the writer has a second way for a "no".
            let full = File::open(&path).and_then(|file| file.sync_all());
            answer.say(format!("flush {name} down to the drive's own memory: {}", told(full, root, |()| "yes".into())));
        }
        answer.say(format!("sync the whole drive, so that it is not marked as in use: {}", told(durable::sync_drive(root), root, |()| "yes".into())));
        answer.check(root, "delete a folder with what is in it", || {
            durable::remove_tree(&self.place("PIONEER2"))?;
            if self.place("PIONEER2").exists() { Err(wrong("it is still there")) } else { Ok(String::new()) }
        });
        answer.check(root, "reserve the stick for one writer", || self.reserve());
        answer.check(root, "the stick stays the same one while it is written", || self.same.check(&self.root).map(|()| String::new()));
        let extra = fs::read_dir(self.place("")).map(|list| list.filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with("._")).count());
        answer.say(format!("extra files that iPadOS put next to ours: {}", told(extra, root, |count| count.to_string())));
        answer
    }

    /// A lock that a second writer can get as well would be worse than none.
    fn reserve(&self) -> io::Result<String> {
        let open = || OpenOptions::new().read(true).write(true).create(true).truncate(false).open(self.place("lock"));
        let first = open()?;
        FileExt::try_lock_exclusive(&first)?;
        let second = open()?;
        if FileExt::try_lock_exclusive(&second).is_ok() { return Err(wrong("a second writer got it, too")); }
        FileExt::unlock(&first)?;
        FileExt::try_lock_exclusive(&second)?;
        FileExt::unlock(&second).map(|()| "a second writer has to wait".into())
    }

    /// The small files that go with every song, in the same way as an export writes them, and one by one.
    pub fn many(&self, songs: usize) -> Answer {
        let mut answer = Answer::new();
        if !self.is_here(&mut answer) { return answer; }
        answer.check(&self.root, &format!("{} small files in one go", songs * 3), || {
            let group = self.place("group");
            let export = durable::Publication::new(&group, ".rbxport-test")?;
            let mut paths = Vec::new();
            for song in 0..songs {
                for ending in ["DAT", "EXT", "2EX"] {
                    let path = PathBuf::from(format!("P{:03}/{song:08X}/ANLZ0000.{ending}", song % 16));
                    let staged = export.stage().join(&path);
                    fs::create_dir_all(staged.parent().unwrap_or(&group))?;
                    fs::write(staged, noise(song as u64 + 5, 4000 + song * 7))?;
                    paths.push(path);
                }
            }
            let together = export.commit_retained_staged_with_absent(&paths, &BTreeSet::new())?;
            export.finalize()?;
            for (at, path) in paths.iter().enumerate() {
                let song = at / 3;
                same(&fs::read(group.join(path))?, &noise(song as u64 + 5, 4000 + song * 7))?;
            }
            Ok(if together { "flushed together" } else { "flushed one by one, which is the slow way" }.into())
        });
        answer.check(&self.root, "20 small files one by one", || {
            for number in 0..20 { durable::write(&self.place(&format!("single{number}")), &noise(number, 4000))?; }
            Ok(String::new())
        });
        answer
    }

    /// The speed of a long song. `source` is a folder of the app.
    pub fn big(&mut self, source: &Path, megabytes: usize) -> Answer {
        let mut answer = Answer::new();
        if !self.is_here(&mut answer) { return answer; }
        let (from, to) = (source.join("rbxport-test-song"), self.place(SONG));
        answer.check(&self.root, &format!("write {megabytes} MB"), || {
            let mut file = File::create(&from)?;
            for part in 0..megabytes { file.write_all(&noise(part as u64 + 9, 1_000_000))?; }
            drop(file);
            let start = Instant::now();
            durable::copy(&from, &to)?;
            Ok(speed(megabytes, start))
        });
        let _ = fs::remove_file(&from);
        self.song = megabytes;
        // What the system has just written, it still knows. Only `back` asks the stick itself.
        answer.check(&self.root, "read it back, perhaps from the iPad's memory", || self.read_song());
        answer
    }

    fn read_song(&self) -> io::Result<String> {
        let start = Instant::now();
        let mut file = File::open(self.place(SONG))?;
        let mut part = vec![0; 1_000_000];
        for number in 0..self.song {
            file.read_exact(&mut part)?;
            same(&part, &noise(number as u64 + 9, 1_000_000))?;
        }
        Ok(speed(self.song, start))
    }

    /// Both libraries on a stick are read and written by a database engine, which has its own way to reserve a file.
    pub fn database(&self, second_ways: impl Fn() -> (u32, u32)) -> Answer {
        let mut answer = Answer::new();
        if !self.is_here(&mut answer) { return answer; }
        let before = second_ways();
        answer.check(&self.root, "a database on the stick", || {
            let work = || -> rusqlite::Result<(i64, String)> {
                let mut base = rusqlite::Connection::open(self.place("test.db"))?;
                let fill = base.transaction()?;
                fill.execute("CREATE TABLE song (id INTEGER PRIMARY KEY, title TEXT)", [])?;
                for id in 0..1000 { fill.execute("INSERT INTO song VALUES (?1, ?2)", rusqlite::params![id, format!("Song {id}")])?; }
                fill.commit()?;
                base.close().map_err(|(_, error)| error)?;
                let base = rusqlite::Connection::open(self.place("test.db"))?;
                Ok((base.query_row("SELECT count(*) FROM song", [], |row| row.get(0))?, base.query_row("PRAGMA integrity_check", [], |row| row.get(0))?))
            };
            match work() {
                Ok((1000, found)) if found == "ok" => Ok("1000 rows written and read".into()),
                Ok((count, found)) => Err(wrong(format!("{count} rows, {found}"))),
                Err(error) => Err(wrong(format!("{error} (SQLite {})", error.sqlite_error().map_or(0, |error| error.extended_code)))),
            }
        });
        if second_ways() != before { answer.say("database: the system hid a folder above it, and the second way helped"); }
        answer
    }

    /// After the person has pulled out the stick: how the system says so.
    pub fn gone(&self, patience: Duration, drives: impl Fn() -> Vec<Device>) -> Answer {
        let mut answer = Answer::new();
        let start = Instant::now();
        while fs::metadata(self.place(PROBE)).is_ok() {
            if start.elapsed() > patience {
                answer.good = false;
                answer.say(format!("after {} s the stick still answers: was it pulled out?", patience.as_secs()));
                return answer;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let root = &self.root;
        let noticed = start.elapsed().as_millis();
        answer.say(if noticed < 100 { "gone when the test looked".into() } else { format!("gone {noticed} ms after the first look") });
        answer.say(format!("its folder: {}", told(fs::metadata(root), root, |_| "still there".into())));
        answer.say(format!("a list of its files: {}", told(fs::read_dir(root), root, |list| format!("{} entries", list.count()))));
        answer.say(format!("a file on it: {}", told(fs::metadata(self.place(PROBE)), root, |_| "still there".into())));
        let left = root.join(format!("{}.tmp", self.folder));
        let written = OpenOptions::new().write(true).create_new(true).open(&left).and_then(|mut file| file.write_all(b"x"));
        if written.is_ok() { let _ = fs::remove_file(&left); }
        answer.say(format!("a new file: {}", told(written, root, |()| "CAN BE WRITTEN, into a folder that is no stick".into())));
        let listed = drives().iter().any(|drive| drive.mount_point == *root);
        answer.good &= !listed;
        answer.say(if listed { "the app's list: STILL SHOWS IT" } else { "the app's list: does not show it any more" });
        answer
    }

    /// After the person has plugged it in again: whether the app finds it, and whether all is on it that was.
    pub fn back(&mut self, patience: Duration, drives: impl Fn() -> Vec<Device>) -> Answer {
        let mut answer = Answer::new();
        let start = Instant::now();
        let found = loop {
            let found = drives().into_iter().find(|drive| fs::read(drive.mount_point.join(&self.folder).join(PROBE)).is_ok_and(|bytes| bytes == self.probe));
            if found.is_some() || start.elapsed() > patience { break found; }
            std::thread::sleep(Duration::from_millis(500));
        };
        let Some(found) = found else {
            answer.good = false;
            answer.say(format!("not found within {} s: it has to be chosen again", patience.as_secs()));
            return answer;
        };
        answer.say(format!("found after {} s, {}", start.elapsed().as_secs(), if found.mount_point == self.root { "at the same place" } else { "at another place" }));
        self.root = found.mount_point;
        let root = self.root.clone();
        answer.check(&root, "a file from before the pull", || same(&fs::read(self.place("one.bin"))?, &noise(2, 50_000)));
        if self.song > 0 { answer.check(&root, &format!("{} MB from before the pull, read from the stick itself", self.song), || self.read_song()); }
        answer.check(&root, "a new file", || durable::write(&self.place("after.bin"), &noise(6, 1000)).map(|()| String::new()));
        match durable::VolumeIdentity::capture(&root) {
            Ok(same) => self.same = same,
            Err(error) => answer.say(format!("the stick's number: {}", explain(&error, &root))),
        }
        answer
    }

    /// Reserves the stick, as an export does, for the time in which the person leaves the app.
    pub fn sleep(&mut self, note: &Path, run: u32) -> Result<(), String> { self.reserve_until_morning(note, run).map_err(|error| explain(&error, &self.root)) }

    fn reserve_until_morning(&mut self, note: &Path, run: u32) -> io::Result<()> {
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(self.place("lock"))?;
        FileExt::try_lock_exclusive(&lock)?;
        let since = SystemTime::now();
        fs::write(note, serde_json::to_vec(&Asleep { run, since: seconds(since) })?)?;
        let (beats, morning) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (count, end) = (Arc::clone(&beats), Arc::clone(&morning));
        // It stands still when iPadOS puts the app to sleep.
        std::thread::spawn(move || while !end.load(Relaxed) { std::thread::sleep(Duration::from_millis(100)); count.fetch_add(1, Relaxed); });
        self.night = Some(Night { _lock: lock, since, beats, morning });
        Ok(())
    }

    /// The person is back, and the app is still the same one.
    pub fn awake(&mut self, note: &Path) -> Answer {
        let mut answer = Answer::new();
        let _ = fs::remove_file(note);
        let Some(night) = self.night.take() else { answer.good = false; answer.say("nothing was reserved"); return answer };
        let away = night.since.elapsed().unwrap_or_default().as_secs();
        answer.say(format!("iPadOS kept the app: {away} s passed, and it ran for {} s of them", night.beats.load(Relaxed) / 10));
        answer.check(&self.root, "the stick is still reserved", || {
            let second = File::open(self.place("lock"))?;
            if FileExt::try_lock_exclusive(&second).is_ok() { Err(wrong("a second writer got it")) } else { Ok(String::new()) }
        });
        drop(night);
        answer.check(&self.root, "write a file after it", || durable::write(&self.place("awake.bin"), &noise(8, 1000)).map(|()| String::new()));
        answer
    }
}

/// Whether iPadOS ended the app while it held a stick. Asked once, at the next start of the test.
pub fn ended_asleep(note: &Path, run: u32) -> Option<String> {
    let kept: Asleep = serde_json::from_slice(&fs::read(note).ok()?).ok()?;
    if kept.run == run { return None; }
    let _ = fs::remove_file(note);
    Some(format!("sleeping with a reserved stick: THE APP HAS ENDED. The stick had been reserved {} s ago", seconds(SystemTime::now()).saturating_sub(kept.since)))
}

/// The answer of the stick checker, without the names it found.
pub fn checked(report: &rbl_stickcheck::Report) -> Answer {
    let mut answer = Answer::new();
    answer.good = matches!(report.verdict(), rbl_stickcheck::Verdict::Ready | rbl_stickcheck::Verdict::ReadyWithWarnings);
    answer.say(format!("the stick checker says: {:?}", report.verdict()));
    answer.say(format!("{} songs in {} playlists, {} exactly as exported, {} decoded to the end", report.songs, report.playlists, report.songs_as_exported, report.songs_decoded));
    answer.say(format!("read {} MB, {:.0} MB per second", report.bytes / 1_000_000, report.bytes as f64 / 1e6 / report.read_seconds.max(0.001)));
    let mut kinds = std::collections::BTreeMap::new();
    for problem in &report.problems { *kinds.entry((problem.code, format!("{:?}", problem.level))).or_insert(0_usize) += 1; }
    for ((code, level), count) in kinds { answer.say(format!("{level}: {code}, {count} times")); }
    answer
}

fn same(found: &[u8], wanted: &[u8]) -> io::Result<String> {
    if found == wanted { Ok(String::new()) } else { Err(wrong(format!("read {} bytes that are not the {} written", found.len(), wanted.len()))) }
}
