//! Pulls a stick out inside every single move of a publication, of its way back and of their repair, damages what is on
//! it, lets another program write to it, and looks at what the next start makes of it.
use super::*;
use std::{cell::Cell, fmt::Write as _};

const JOURNAL: &str = ".journal";
const RECEIPT: &str = "PIONEER/rbxport/manifest.json";
const CATALOG: &str = "PIONEER/rekordbox/export.pdb";
const DATABASE: &str = "PIONEER/rekordbox/exportLibrary.db";

/// One published file: what the stick held, what the new library holds, and where a moved one comes from.
struct File { path: &'static str, old: Option<&'static str>, new: Option<&'static str>, from: Option<&'static str> }

const fn file(path: &'static str, old: Option<&'static str>, new: Option<&'static str>) -> File {
    File { path, old, new, from: None }
}

const MOVED: File = File { path: "Contents/D/A song that moves.mp3", old: None, new: Some("moving"), from: Some("Contents/Z/A song that moves.mp3") };

/// Every kind of change.
const FILES: &[File] = &[
    file("Contents/A/A song with a new recording.mp3", Some("first recording"), Some("second recording, longer")),
    file("Contents/A/Same length as before.mp3", Some("AAAA"), Some("BBBB")),
    file("Contents/A/Nothing changed at all.mp3", Some("same"), Some("same")),
    file("Contents/B/Émilie 1. Überraschung.mp3", None, Some("new song")),
    file("Contents/B/No longer wanted.mp3", Some("old song"), None),
    MOVED,
    file("Contents/E/A new album/Its first song.mp3", None, Some("first song")),
    file("PIONEER/USBANLZ/P001/0001/ANLZ0000.DAT", Some("old grid"), Some("new grid")),
    file(RECEIPT, Some("{old}"), Some("{new}")),
    file(CATALOG, Some("old catalog"), Some("new catalog")),
    file("PIONEER/rekordbox/exportExt.pdb", Some("old extras"), Some("new extras, more")),
    file(DATABASE, Some("old database"), Some("new database")),
    file("PIONEER/rekordbox/exportLibrary.db-wal", Some("old log"), None),
];

/// Few enough for two pulls, one after the other, at every combination of moves.
const FEW: &[File] = &[
    file("Contents/A/A song with a new recording.mp3", Some("first recording"), Some("second recording, longer")),
    file("Contents/B/A new song.mp3", None, Some("new song")),
    file("Contents/B/No longer wanted.mp3", Some("old song"), None),
    MOVED,
    file(CATALOG, Some("old catalog"), Some("new catalog")),
    file(DATABASE, Some("old database"), Some("new database")),
    file("PIONEER/rekordbox/exportLibrary.db-wal", Some("old log"), None),
];

/// Empty files that could be mistaken for a leftover.
const EMPTY: &[File] = &[
    file("Contents/C/Was empty before.mp3", Some(""), Some("whole at last")),
    file("Contents/C/Was empty and goes.mp3", Some(""), None),
    file("Contents/C/Becomes an empty file.txt", Some("words"), Some("")),
    file("Contents/C/New and empty.txt", None, Some("")),
    file(CATALOG, Some("old catalog"), Some("new catalog")),
    file(DATABASE, Some("old database"), Some("new database")),
    file("PIONEER/rekordbox/exportLibrary.db-wal", Some(""), None),
    file("PIONEER/rekordbox/exportLibrary.db-shm", Some("old index"), Some("")),
];

/// The first save on an empty stick.
const FIRST: &[File] = &[
    file("Contents/B/A new song.mp3", None, Some("new song")),
    file("Contents/B/Another new song.mp3", None, Some("another new song")),
    file(CATALOG, None, Some("new catalog")),
    file(DATABASE, None, Some("new database")),
];

type Files = BTreeMap<PathBuf, String>;

fn previous(files: &[File]) -> Files {
    let mut library: Files = files.iter().filter_map(|f| Some((f.path.into(), f.old?.to_owned()))).collect();
    library.extend(files.iter().filter_map(|f| Some((f.from?.into(), f.new?.to_owned()))));
    library.insert("Contents/A/Not touched.mp3".into(), "not touched".into());
    library
}

fn new(files: &[File]) -> Files {
    let mut library: Files = files.iter().filter_map(|f| Some((f.path.into(), f.new?.to_owned()))).collect();
    library.insert("Contents/A/Not touched.mp3".into(), "not touched".into());
    library
}

fn put(root: &Path, path: impl AsRef<Path>, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

const HOUR: Duration = Duration::from_secs(3600);

fn dated(file: &Path, when: SystemTime) {
    fs::File::options().write(true).open(file).unwrap().set_modified(when).unwrap();
}

fn tree(at: &Path) -> Files {
    fn walk(root: &Path, at: &Path, into: &mut Files) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { walk(root, &path, into); }
            else { into.insert(path.strip_prefix(root).unwrap().to_owned(), fs::read_to_string(&path).unwrap()); }
        }
    }
    let mut into = Files::new();
    walk(at, at, &mut into);
    into
}

/// The short names that FAT can keep beside a long one. It takes the first that is free.
fn short_names(path: &Path) -> Vec<PathBuf> {
    let letters = |text: &str, most: usize| text.chars().filter(|c| !" .".contains(*c)).flat_map(char::to_uppercase).take(most).collect::<String>();
    let name = path.file_name().unwrap().to_string_lossy();
    let (base, kind) = name.rsplit_once('.').unwrap();
    let fits = letters(base, 9) == base.to_uppercase() && base.len() <= 8 && kind.len() <= 3;
    if fits || base.contains('~') { return vec![path.to_owned()]; } // `export.pdb` is `EXPORT.PDB` there, which answers to both.
    (1..5).map(|number| path.with_file_name(format!("{}~{number}.{}", letters(base, 6), letters(kind, 3)))).collect()
}

/// What is left of a file once its long name is gone.
fn half_name(path: &Path) -> PathBuf {
    let names = short_names(path);
    if names[0] == path { names[0].clone() } else { names.into_iter().find(|name| !name.exists()).unwrap() }
}

/// What the stick holds after a pull inside a move, once the system has checked it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut {
    BeforeIt, OldNameEmptied, NewNameEmptied, HalfTheOldNameGone, HalfGoneAndEmptied,
    /// Only a Mac may write the two names in this order.
    NoName, HalfAName,
    /// No check has run.
    TwoNames,
}
const IPAD: [Cut; 5] = [Cut::BeforeIt, Cut::OldNameEmptied, Cut::NewNameEmptied, Cut::HalfTheOldNameGone, Cut::HalfGoneAndEmptied];
const MAC: [Cut; 2] = [Cut::NoName, Cut::HalfAName];

type Pull = Option<(usize, Cut)>;
thread_local! { static PULL: Cell<Pull> = const { Cell::new(None) }; }

/// Every move and removal asks here first. Pulls the stick out if it is the chosen one.
pub(in crate::durable) fn ask(from: &Path, to: Option<&Path>) -> io::Result<()> {
    let Some((moves, how)) = PULL.take() else { return Ok(()) };
    if moves > 0 { PULL.set(Some((moves - 1, how))); return Ok(()); }
    let half = half_name(from);
    let Some(to) = to else {
        if how != Cut::BeforeIt { fs::rename(from, half).unwrap(); }
        return Err(io::Error::other("pulled out"));
    };
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    if how == Cut::TwoNames { fs::hard_link(from, to).unwrap(); }
    else if how != Cut::BeforeIt {
        fs::copy(from, to).unwrap();
        dated(to, fs::metadata(from).unwrap().modified().unwrap());
    }
    match how {
        Cut::BeforeIt | Cut::TwoNames => {}
        Cut::OldNameEmptied => fs::write(from, "").unwrap(),
        Cut::NewNameEmptied => fs::write(to, "").unwrap(),
        Cut::HalfTheOldNameGone => { fs::write(to, "").unwrap(); fs::rename(from, half).unwrap(); }
        Cut::HalfGoneAndEmptied => { fs::remove_file(from).unwrap(); fs::write(half, "").unwrap(); }
        Cut::NoName => { fs::remove_file(from).unwrap(); fs::remove_file(to).unwrap(); }
        Cut::HalfAName => { fs::remove_file(to).unwrap(); fs::rename(from, half).unwrap(); }
    }
    Err(io::Error::other("pulled out"))
}

/// Runs `work` and says whether the stick was pulled out before it was done.
fn pulled(pull: Pull, work: impl FnOnce() -> io::Result<()>) -> bool {
    PULL.set(pull);
    let result = work();
    let pulled = PULL.take().is_none() && pull.is_some();
    if !pulled { result.unwrap(); }
    pulled
}

struct Stick { dir: tempfile::TempDir, files: &'static [File] }

impl Stick {
    fn new(files: &'static [File]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in previous(files) {
            put(dir.path(), &path, &text);
            dated(&dir.path().join(path), SystemTime::now() - 2000 * HOUR);
        }
        Self { dir, files }
    }
    fn root(&self) -> &Path { self.dir.path() }
    fn journal(&self) -> PathBuf { self.root().join(JOURNAL) }

    /// Publishes the new library. Nobody has checked it then, so everything can still be taken back.
    fn publish(&self, pull: Pull) -> bool {
        let publication = Publication::new(self.root(), JOURNAL).unwrap();
        for f in self.files {
            if let Some(from) = f.from { publication.stage_move(from.as_ref(), f.path.as_ref()).unwrap(); }
            else if let Some(text) = f.new { put(publication.stage(), f.path, text); }
        }
        let paths: Vec<PathBuf> = self.files.iter().map(|f| f.path.into()).collect();
        pulled(pull, || publication.commit_retained(&paths))
    }

    /// A stick that was pulled out while the new library was published.
    fn pulled_at(files: &'static [File], at: usize, how: Cut) -> Option<Self> {
        let stick = Self::new(files);
        stick.publish(Some((at, how))).then_some(stick)
    }

    /// The app has checked everything and written the last lines of its receipt. `left` is what the stick has of it.
    fn seal(&self, receipt: &str, left: Option<&str>) {
        put(&self.journal().join(".sealed"), RECEIPT, receipt);
        match left { Some(text) => put(self.root(), RECEIPT, text), None => fs::remove_file(self.root().join(RECEIPT)).unwrap() }
    }

    /// Takes the publication back, as this version of the app does or as an older one does.
    fn take_back(&self, older: bool, pull: Pull) -> bool {
        put(&self.journal(), ".rollback", "1");
        pulled(pull, || if older { Publication::rollback_at(self.root(), &self.journal()) } else { go_back(self.root(), &self.journal()) })
    }

    /// What the app does with a stick that comes back, around the files of another program if there are any.
    fn repair(&self) -> io::Result<()> {
        match Publication::recover(self.root(), JOURNAL) {
            Err(error) if super::super::is_device_changed(&error) => Publication::set_aside(self.root(), JOURNAL, &self.root().join("kept")).map(drop),
            other => other,
        }
    }

    /// Repairs it until the next save can start: at once, or after one message.
    fn comes_back(&self) -> (Files, Option<String>) {
        let said = self.repair().err().map(|error| error.to_string());
        self.repair().unwrap_or_else(|error| panic!("stuck: {said:?}, then {error}"));
        if self.journal().exists() { Publication::finalize_pending(self.root(), JOURNAL).unwrap(); }
        assert!(!self.journal().exists(), "{said:?}");
        (self.library(), said)
    }

    /// What a player sees. An empty file under a short name belongs to no library, and holds nothing.
    fn library(&self) -> Files {
        let ours = |path: &Path| path.starts_with(JOURNAL) || path.starts_with("kept") || path == Path::new(".rbxport-write.lock")
            || path.to_string_lossy().contains("rbxport/recovered-");
        let nothing = |path: &Path, text: &str| text.is_empty() && path.to_string_lossy().contains('~');
        tree(self.root()).into_iter().filter(|(path, text)| !ours(path) && !nothing(path, text)).collect()
    }

    /// Works out from the contents of all files which library has to be left, and what has to be said.
    fn best(&self) -> (Files, Option<String>) {
        let all = tree(self.root());
        let holds = |place: PathBuf, text: &str| short_names(&place).iter().chain([&place]).any(|path| all.get(path).is_some_and(|found| found == text));
        let kept = |folder: &str, f: &File| Path::new(JOURNAL).join(folder).join(f.path);
        let has: Vec<(bool, bool)> = self.files.iter().map(|f| {
            let waits = |text: &str| f.from.map_or_else(|| holds(kept("", f), text) || holds(kept(".rejected", f), text), |from| holds(from.into(), text));
            // If nothing changed at all, only the date tells them apart.
            let is_old = |path: &Path| fs::metadata(self.root().join(path)).unwrap().modified().unwrap() < SystemTime::now() - 1500 * HOUR;
            let in_place = |text: &str, old: bool| short_names(f.path.as_ref()).iter().chain([&f.path.into()]).any(|path| {
                all.get(path).is_some_and(|found| found == text) && (f.old != f.new || old == is_old(path))
            });
            let new = f.new.is_some_and(|text| waits(text) || in_place(text, false));
            let old = f.old.is_some_and(|text| holds(kept(".previous", f), text) || in_place(text, true));
            (new, old)
        }).collect();
        let companion = |f: &File| sqlite_companion_of(f.path.as_ref()).is_some();
        let files = || self.files.iter().zip(&has).filter(|(f, _)| !companion(f));
        let lost = |new: bool| -> Vec<&File> {
            files().filter(|(f, has)| if new || f.from.is_some() { f.new.is_some() && !has.0 } else { f.old.is_some() && !has.1 }).map(|(f, _)| f).collect()
        };
        let has_catalogs = |new: bool| !lost(new).iter().any(|f| catalog(f.path.as_ref()));
        let first = self.files.iter().filter(|f| catalog(f.path.as_ref())).all(|f| f.old.is_none());
        let why = all.get(&Path::new(JOURNAL).join(".rollback"));
        let forward = if why.is_some() { !has_catalogs(false) }
            else { lost(true).is_empty() || (!lost(false).is_empty() || first) && (has_catalogs(true) || !has_catalogs(false)) };

        // The library, with the other version of what is lost.
        let ends = |f: &File, has: &(bool, bool), both: bool| -> Option<&'static str> {
            let (new, old) = (f.new.filter(|_| has.0), f.old.filter(|_| has.1));
            if f.from.is_some() { return new.filter(|_| both || forward); }
            if forward { new.or(old.filter(|_| both || f.new.is_some())) } else { old.or(new.filter(|_| both || f.old.is_some())) }
        };
        let both = files().filter(|(f, _)| lists_songs(f.path.as_ref())).any(|(f, has)| {
            ends(f, has, false).is_some_and(|text| Some(text) != if forward { f.new } else { f.old })
        });
        let mut library = Files::from([("Contents/A/Not touched.mp3".into(), "not touched".to_owned())]);
        for (f, has) in files() {
            if let Some(text) = ends(f, has, both) { library.insert(f.path.into(), text.to_owned()); }
            if let (true, true, Some(from), Some(text)) = (both || !forward, has.0, f.from, f.new) { library.insert(from.into(), text.to_owned()); }
        }
        for (f, has) in self.files.iter().zip(&has).filter(|(f, _)| companion(f)) {
            let database = self.files.iter().find(|other| Some(other.path.into()) == sqlite_companion_of(f.path.as_ref())).unwrap();
            if has.1 && library.get(Path::new(database.path)).map(String::as_str) == database.old { library.insert(f.path.into(), f.old.unwrap().to_owned()); }
        }
        let missing: Vec<&str> = self.sorted(&lost(forward));
        let said = match missing.as_slice() {
            [] if forward && why.is_some() => Some("so the new one stays".to_owned()),
            [] if forward || why.is_some_and(|why| why == "1") => None,
            [] => Some("so the previous library was put back".to_owned()),
            [first] => Some(format!("lost {first}, so the library on this device is not complete")),
            [first, more @ ..] => Some(format!("lost {first} and {} more, so the library on this device is not complete", more.len())),
        };
        (library, said)
    }

    /// In the order of the journal.
    fn sorted(&self, files: &[&File]) -> Vec<&'static str> {
        let record = fs::read(self.journal().join("publication.json")).unwrap();
        let entries: Vec<PublicationEntry> = serde_json::from_slice(&record).unwrap();
        let mut paths: Vec<&str> = files.iter().map(|f| f.path).collect();
        paths.sort_by_key(|path| entries.iter().position(|entry| entry.path == Path::new(path)));
        paths
    }

    fn check(&self, what: &str) {
        let (library, expected) = self.best();
        let (mut left, said) = self.comes_back();
        // Half a song is better than none, but does not count. Half a catalog would stop the next save.
        let half = |text: &str| text.len() == 2 || text.starts_with('?');
        left.retain(|path, text| !half(text) || (catalog(path) && !path.to_string_lossy().contains('~')));
        assert_eq!(left, library, "{what}; {said:?}");
        match (&expected, &said) {
            (None, None) => {}
            (Some(expected), Some(said)) => assert!(said.contains(expected) && said.contains("Save to this device again."), "{what}: {said:?}, not {expected:?}"),
            _ => panic!("{what}: {said:?}, not {expected:?}"),
        }
    }
}

/// How many moves a whole publication takes.
fn moves(files: &'static [File]) -> usize { (0..999).find(|at| Stick::pulled_at(files, *at, Cut::BeforeIt).is_none()).unwrap() }

#[test]
fn the_stick_plays_at_almost_every_moment() {
    let stick = Stick::pulled_at(FILES, 0, Cut::BeforeIt).unwrap();
    let entries: Vec<PublicationEntry> = serde_json::from_slice(&fs::read(stick.journal().join("publication.json")).unwrap()).unwrap();
    let moves = Publication::moves(&stick.journal()).unwrap();
    let turns: Vec<Turn> = entries.iter().map(|entry| turn(entry, &moves)).collect();
    assert!(turns.is_sorted(), "{turns:?}");
    let at = |path: &str| entries.iter().position(|e| e.path == Path::new(path)).unwrap();
    let catalogs = [at(CATALOG), at(DATABASE)];
    assert!(at("Contents/E/A new album/Its first song.mp3") < catalogs[0], "nothing may list a song that is not there yet");
    assert!(at("Contents/B/No longer wanted.mp3") > catalogs[1], "the previous library still plays it");
    assert!(at("PIONEER/rekordbox/exportLibrary.db-wal") < catalogs[1], "an old log must not meet the new database");
    let taken_off = |path: &str| turn(&PublicationEntry { path: path.into(), present: false, had_target: Some(true), exact: true }, &moves);
    assert_eq!(taken_off(DATABASE), Turn::Catalog);
    assert_eq!(taken_off(".PIONEER/rekordbox/export.pdb"), Turn::Catalog, "some sticks hide the folder");
    assert_eq!(taken_off("Contents/rekordbox/rekordbox/Song.mp3"), Turn::Removed, "an album can have any name");
}

#[test]
fn a_pull_inside_any_move_ends_in_the_new_library() {
    for files in [FILES, EMPTY, FIRST] {
        for at in 0..moves(files) {
            for how in IPAD {
                let stick = Stick::pulled_at(files, at, how).unwrap();
                assert_eq!(stick.comes_back(), (new(files), None), "{how:?} at move {at}");
            }
        }
    }
}

#[test]
fn a_pull_on_the_way_back_ends_in_the_previous_library() {
    for files in [FILES, EMPTY, FIRST] {
        for done in 0..=moves(files) {
            for older in [false, true] {
                for at in 0.. {
                    let stick = Stick::new(files);
                    stick.publish(Some((done, Cut::BeforeIt)));
                    let how = IPAD[(done + at) % IPAD.len()];
                    let back = !stick.take_back(older, Some((at, how)));
                    if !back { assert_eq!(stick.comes_back(), (previous(files), None), "{how:?} at move {at} back from {done}, older {older}"); }
                    if back { assert_eq!(stick.library(), previous(files), "back from {done}, older {older}"); break; }
                }
            }
        }
    }
}

/// The repair takes its time, too, and nobody knows that it runs.
#[test]
fn a_second_pull_inside_the_repair_changes_nothing() {
    for back in [false, true] {
        for at in 0..moves(FEW) {
            for how in IPAD {
                for again in 0.. {
                    let stick = Stick::new(FEW);
                    if back { stick.publish(None); stick.take_back(false, Some((at, how))); } else { stick.publish(Some((at, how))); }
                    let then = IPAD[(at + again) % IPAD.len()];
                    if !pulled(Some((again, then)), || stick.repair()) { break; }
                    let expected = if back { previous(FEW) } else { new(FEW) };
                    assert_eq!(stick.comes_back(), (expected, None), "{how:?} at {at}, then {then:?} at {again}, back {back}");
                }
            }
        }
    }
}

#[test]
fn a_verified_publication_can_still_be_taken_back() {
    for receipt in ["{new, sealed}", "{NEW}"] {
        for left in [Some(receipt), Some("{new}"), Some(""), None] {
            for older in [false, true] {
                if older && left.is_none_or(str::is_empty) { continue; } // It gives up on those.
                for at in 0.. {
                    let stick = Stick::new(FILES);
                    stick.publish(None);
                    stick.seal(receipt, left);
                    let back = !stick.take_back(older, Some((at, IPAD[at % IPAD.len()])));
                    if back { assert_eq!(stick.library(), previous(FILES)); break; }
                    assert_eq!(stick.comes_back(), (previous(FILES), None), "{receipt} left as {left:?}, move {at}, older {older}");
                }
            }
        }
    }
}

/// A Mac collects the changes to a folder and may write them in any order, so a file can lose its old name first.
#[test]
fn a_file_without_any_name_does_not_block_the_stick() {
    for files in [FILES, FIRST] {
        for at in 0..moves(files) {
            for how in MAC {
                Stick::pulled_at(files, at, how).unwrap().check(&format!("{how:?} at move {at}"));
                let stick = Stick::new(files);
                stick.publish(None);
                if stick.take_back(false, Some((at, how))) { stick.check(&format!("{how:?} at move {at} back")); }
            }
        }
    }
}

/// What a pull and the disk check can do to a file whose data the stick only said it had written.
#[derive(Clone, Copy, Debug)]
enum Damage { Emptied, CutShort, Gone, /** Only noticed in a catalog. */ Garbled }
const DAMAGES: [Damage; 4] = [Damage::Emptied, Damage::CutShort, Damage::Gone, Damage::Garbled];

/// Nobody writes the file, so its date stays.
fn damage(path: &Path, how: Damage) {
    let date = fs::metadata(path).unwrap().modified().unwrap();
    let text = fs::read_to_string(path).unwrap();
    match how {
        Damage::Emptied => fs::write(path, "").unwrap(),
        Damage::Garbled if path.to_string_lossy().contains("PIONEER/rekordbox/") => fs::write(path, "?".repeat(text.len())).unwrap(),
        Damage::CutShort | Damage::Garbled => fs::write(path, &text[..text.len().min(2)]).unwrap(),
        Damage::Gone => return fs::remove_file(path).unwrap(),
    }
    dated(path, date);
}

/// Every file that differs between the two libraries, wherever it is just now.
fn places(stick: &Stick) -> Vec<PathBuf> {
    let record = |path: &Path| path.starts_with(JOURNAL) && path.components().count() == 2;
    let same = |path: &Path| path.ends_with("Not touched.mp3") || path.ends_with("Nothing changed at all.mp3");
    tree(stick.root()).into_iter().filter(|(path, text)| !record(path) && !same(path) && text.len() > 2).map(|(path, _)| path).collect()
}

#[test]
fn a_file_that_is_lost_costs_as_little_as_possible() {
    for files in [FILES, FIRST] {
        for done in 0..=moves(files) {
            let stick = |rollback: bool| {
                let stick = Stick::new(files);
                stick.publish(Some((done, Cut::BeforeIt)));
                if rollback { put(&stick.journal(), ".rollback", "1"); }
                stick
            };
            for (number, place) in places(&stick(false)).into_iter().enumerate() {
                let how = DAMAGES[(done + number) % 4];
                for rollback in [false, true] {
                    let stick = stick(rollback);
                    damage(&stick.root().join(&place), how);
                    stick.check(&format!("{place:?}: {how:?} after {done} moves, rollback {rollback}"));
                }
            }
        }
    }
}

/// Numbers that look random and are the same every time.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

#[test]
fn whatever_happens_together_the_next_save_can_start_and_nothing_is_kept_quiet() {
    let all: Vec<Cut> = IPAD.into_iter().chain(MAC).collect();
    // SEED and ROUNDS try other stories.
    let number = |name: &str, default: u64| std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(default);
    let mut dice = Dice(number("SEED", 20_261_228));
    for round in 0..number("ROUNDS", 1500) {
        let files = [FILES, FEW, FEW, FIRST][dice.roll(4)];
        let stick = Stick::new(files);
        let mut story = format!("round {round}, {} files", files.len());
        let pull = (dice.roll(moves_of(files) + 1), all[dice.roll(all.len())]);
        stick.publish(Some(pull));
        if dice.roll(3) == 0 {
            let back = (dice.roll(moves_of(files)), all[dice.roll(all.len())]);
            if stick.repair().is_err() || !stick.journal().exists() { stick.comes_back(); continue; }
            put(&stick.journal(), ".rollback", "1");
            PULL.set(Some(back));
            let _ = if dice.roll(2) == 0 { Publication::rollback_at(stick.root(), &stick.journal()) } else { go_back(stick.root(), &stick.journal()) };
            if PULL.take().is_some() || !stick.journal().exists() { stick.comes_back(); continue; }
            write!(story, ", back {back:?}").unwrap();
        }
        for _ in 0..dice.roll(4) {
            let places = places(&stick);
            let (place, how) = (&places[dice.roll(places.len())], DAMAGES[dice.roll(4)]);
            damage(&stick.root().join(place), how);
            write!(story, ", {place:?} {how:?}").unwrap();
        }
        for _ in 0..dice.roll(3) {
            let (again, before) = ((dice.roll(12), all[dice.roll(all.len())]), stick.best());
            PULL.set(Some(again));
            let _ = stick.repair();
            if PULL.take().is_some() || !stick.journal().exists() { break; }
            write!(story, ", again {again:?}").unwrap();
            if IPAD.contains(&again.1) { assert_eq!(stick.best().0, before.0, "{pull:?} {story}"); }
        }
        if stick.journal().exists() { stick.check(&format!("{pull:?} {story}")); } else { stick.comes_back(); }
    }
}

/// Counted once.
fn moves_of(files: &'static [File]) -> usize {
    thread_local! { static KNOWN: Cell<[usize; 3]> = const { Cell::new([0; 3]) }; }
    let at = [FILES.len(), FEW.len(), FIRST.len()].iter().position(|len| *len == files.len()).unwrap();
    let mut known = KNOWN.get();
    if known[at] == 0 { known[at] = moves(files); KNOWN.set(known); }
    known[at]
}

#[test]
fn two_whole_names_are_left_alone_until_the_system_has_checked_the_stick() {
    for back in [false, true] {
        for at in 0..moves(FILES) {
            let stick = Stick::new(FILES);
            if back { stick.publish(None); stick.take_back(false, Some((at, Cut::TwoNames))); } else { stick.publish(Some((at, Cut::TwoNames))); }
            let before = tree(stick.root());
            let Err(error) = stick.repair() else { // It holds no data that could be lost.
                assert_eq!(stick.comes_back(), (if back { previous(FILES) } else { new(FILES) }, None), "move {at}, back {back}");
                continue;
            };
            assert!(error.to_string().contains("two names"), "{error} at move {at}");
            assert_eq!(tree(stick.root()), before);
        }
    }
}

/// How another program leaves a file, with a clock that may be ahead or behind.
fn written(stick: &Stick, path: &str, text: &str, late: bool) {
    put(stick.root(), path, text);
    dated(&stick.root().join(path), if late { SystemTime::now() + HOUR } else { SystemTime::now() - 1000 * HOUR });
}

/// The first song that a catalog of the new or the previous library lists and that is not there. If catalogs of `both`
/// stay, a song has only one version for the two.
fn missing(stick: &Stick, new: bool, both: bool) -> Option<&'static str> {
    let left = stick.library();
    stick.files.iter().filter(|f| f.path.starts_with("Contents") || f.path.starts_with("PIONEER/USBANLZ")).find_map(|f| {
        let (path, text) = match f.from { Some(from) if !new => (from, f.new?), _ => (f.path, if new { f.new? } else { f.old? }) };
        let found = left.get(Path::new(path)).map(String::as_str);
        (found != Some(text) && !(both && found.is_some() && (found == f.new || found == f.old))).then_some(path)
    })
}

/// Before the stick comes back somebody plays from it, or opens it on another computer.
#[test]
fn what_another_program_has_written_stays_with_every_song_it_lists() {
    let hot = [&[CATALOG][..], &[DATABASE], &[CATALOG, DATABASE], &[CATALOG, "PIONEER/rekordbox/exportExt.pdb"]];
    let stories = [FEW, FIRST].into_iter().flat_map(|files| (0..=moves(files)).flat_map(move |at| [false, true].map(|back| (files, at, back))));
    for (files, at, back) in stories {
        for (number, theirs) in hot.iter().enumerate() {
            for (late, on_a_mac) in [(false, false), (true, false), (false, true), (true, true)] {
                for again in 0.. {
                    let stick = Stick::new(files);
                    let how = if on_a_mac { MAC[(at + number) % MAC.len()] } else { IPAD[(at + number) % IPAD.len()] };
                    if back { stick.publish(None); stick.take_back(false, Some((at, how))); } else { stick.publish(Some((at, how))); }
                    if !stick.journal().exists() { break; }
                    // A player only writes to a catalog that it finds, and that one is of the previous library or of the new one.
                    let found: Vec<(&str, bool, String)> = theirs.iter().filter_map(|path| {
                        let text = fs::read_to_string(stick.root().join(path)).ok().filter(|text| !text.is_empty())?;
                        Some((*path, text.starts_with("new"), text + " and what was played"))
                    }).collect();
                    if found.is_empty() { break; }
                    for (path, _, text) in &found { written(&stick, path, text, late); }
                    let what = format!("{how:?} at move {at}, back {back}, {found:?}, late {late}, again at {again}");
                    let done = !pulled(Some((again, IPAD[(again + number) % IPAD.len()])), || stick.repair().or(Ok(())));
                    let (left, said) = stick.comes_back();
                    for (path, _, text) in &found { assert_eq!(left.get(Path::new(path)), Some(text), "{what}"); }
                    let (some_new, some_old) = (found.iter().any(|(_, new, _)| *new), found.iter().any(|(_, new, _)| !new));
                    for new in [true, false].into_iter().filter(|new| if *new { some_new } else { some_old }) {
                        if !on_a_mac { assert_eq!((missing(&stick, new, some_new && some_old), &said), (None, &None), "{what}"); }
                        // One message is enough. The second pull may have come after it.
                        else if let Some(song) = missing(&stick, new, some_new && some_old).filter(|_| again > 0 || done) {
                            assert!(done || said.is_some(), "{what}: {song} is missing");
                        }
                    }
                    if done { break; }
                }
            }
        }
    }
}

/// Another program has written the lists of both libraries. Each has a moved song in another place.
#[test]
fn a_moved_song_is_there_for_the_lists_of_both_libraries() {
    let mut both = 0;
    for at in 0..moves(FEW) {
        let stick = Stick::pulled_at(FEW, at, Cut::BeforeIt).unwrap();
        let text = |path: &str| fs::read_to_string(stick.root().join(path)).unwrap_or_default();
        if !text(CATALOG).starts_with("new") || !text(DATABASE).starts_with("old") { continue; }
        for path in [CATALOG, DATABASE] { let text = text(path) + ", again"; written(&stick, path, &text, true); }
        assert_eq!(stick.comes_back().1, None);
        assert_eq!((missing(&stick, true, true), missing(&stick, false, true)), (None, None), "move {at}");
        both += 1;
    }
    assert!(both > 0);
}

/// The other program puts the very same song on the stick.
#[test]
fn a_copy_from_another_program_is_not_a_second_name() {
    for (song, whole) in [("Contents/E/A new album/Its first song.mp3", false), ("Contents/B/No longer wanted.mp3", true)] {
        let stick = Stick::new(FILES);
        stick.publish((!whole).then_some((0, Cut::BeforeIt)));
        let text = FILES.iter().find(|f| f.path == song).and_then(|f| f.new.or(f.old)).unwrap();
        for (path, text) in [(song, text), (CATALOG, "catalog of another program")] { written(&stick, path, text, true); }
        let (left, said) = stick.comes_back();
        assert_eq!(said, None);
        assert_eq!(left.get(Path::new(song)).map(String::as_str), Some(text));
        assert_eq!(left[Path::new(CATALOG)], "catalog of another program");
        assert_eq!(missing(&stick, whole, false), None);
    }
}

/// Somebody has deleted everything they could see. The journal is hidden on most computers.
#[test]
fn a_stick_that_was_emptied_by_hand_can_be_used_again() {
    for files in [FILES, FEW, FIRST] {
        for at in 0..=moves(files) {
            let stick = Stick::new(files);
            stick.publish(Some((at, Cut::BeforeIt)));
            for folder in ["Contents", "PIONEER"] { let _ = fs::remove_dir_all(stick.root().join(folder)); }
            stick.comes_back();
        }
    }
}

/// Before the stick comes back a player adds a cue to one song and takes one out of another.
#[test]
fn an_analysis_file_that_a_player_wrote_again_is_not_a_lost_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ANLZ0000.EXT");
    let version = Some(Version { bytes: 1000, sum: None, date: 0 });
    let nowhere = || folder.path().join("nothing here");
    for (new, old, found) in [(version, None, Found::New), (None, version, Found::Old)] {
        let item = Item {
            path: "PIONEER/USBANLZ/P001/0001/ANLZ0000.EXT".into(), new, old, moves: false,
            image: nowhere(), rejected: nowhere(), previous: nowhere(), target: path.clone(), sealed: nowhere(),
        };
        let look = |says: u32, bytes: usize| {
            let mut file = [b"PMAI\0\0\0\x1c".as_slice(), &says.to_be_bytes()].concat();
            file.resize(bytes, 0);
            fs::write(&path, file).unwrap();
            item.found().unwrap()
        };
        assert_eq!([look(1000, 1000), look(1056, 1056), look(944, 944)], [(found, true), (found, false), (found, false)]);
        assert_eq!(look(1000, 944), (Found::Foreign, false), "the header says what is missing");
        fs::write(&path, "PMAI").unwrap();
        assert_eq!(item.found().unwrap(), (Found::Foreign, false));
    }
}

#[test]
fn two_songs_of_the_same_length_are_told_apart_by_their_dates() {
    let stick = Stick::pulled_at(FILES, moves(FILES) - 1, Cut::BeforeIt).unwrap();
    let song = "Contents/A/Same length as before.mp3";
    fs::remove_file(stick.journal().join(".previous").join(song)).unwrap();
    assert_eq!(stick.comes_back(), (new(FILES), None));

    let stick = Stick::pulled_at(FILES, moves(FILES) - 1, Cut::BeforeIt).unwrap();
    fs::remove_file(stick.journal().join(".previous").join(song)).unwrap();
    dated(&stick.root().join(song), SystemTime::now() - 2000 * HOUR);
    let (left, said) = stick.comes_back();
    assert_eq!(left[Path::new(CATALOG)], "old catalog");
    assert!(said.unwrap().contains("so the previous library was put back"));
}

/// FAT keeps local time. After a flight to the west everything on the stick is from the future.
#[test]
fn a_stick_can_travel_to_another_time_zone() {
    let shift_all = |stick: &Stick, by: i64| {
        for path in tree(stick.root()).into_keys().map(|path| stick.root().join(path)) {
            let (date, by) = (fs::metadata(&path).unwrap().modified().unwrap(), (HOUR / 4 * u32::try_from(by.abs()).unwrap(), by < 0));
            dated(&path, if by.1 { date - by.0 } else { date + by.0 });
        }
    };
    for quarters in [-95, -36, -1, 0, 1, 23, 96] {
        for at in 0..moves(FILES) {
            for back in [false, true] {
                // It travels after the pull.
                let stick = Stick::new(FILES);
                if back { stick.publish(None); stick.take_back(false, Some((at, IPAD[at % 5]))); } else { stick.publish(Some((at, IPAD[at % 5]))); }
                if !stick.journal().exists() { continue; }
                shift_all(&stick, quarters);
                let expected = if back { previous(FILES) } else { new(FILES) };
                assert_eq!(stick.comes_back(), (expected, None), "{quarters} quarters of an hour, move {at}, back {back}");
            }
            // It has travelled before the save.
            let stick = Stick::new(FILES);
            shift_all(&stick, 4 * 2000 + quarters);
            stick.publish(Some((at, IPAD[at % 5])));
            assert_eq!(stick.comes_back(), (new(FILES), None), "{quarters} quarters of an hour before the save, move {at}");
            assert!(!stick.root().join("kept").exists(), "nobody else has written to it");
        }
    }
}

/// Before the stick comes back somebody sets a cue on a player.
#[test]
fn a_cue_stays_whatever_the_clock_of_the_player_says() {
    let grid = "PIONEER/USBANLZ/P001/0001/ANLZ0000.DAT";
    for at in 0..=moves(FILES) {
        for late in [false, true] {
            for longer in ["", " and a cue"] {
                let stick = Stick::new(FILES);
                stick.publish(Some((at, Cut::BeforeIt)));
                let Ok(text) = fs::read_to_string(stick.root().join(grid)) else { continue };
                let text = text.to_uppercase() + longer;
                written(&stick, grid, &text, late);
                let (left, said) = stick.comes_back();
                assert_eq!((left.get(Path::new(grid)), said), (Some(&text), None), "after {at} moves, late {late}");
            }
        }
    }
}

#[test]
fn a_receipt_cut_while_it_replaced_the_published_one_is_written_again() {
    for (sealed, left, receipt) in [
        ("{new, sealed}", None, "{new, sealed}"), ("{new, sealed}", Some(""), "{new, sealed}"),
        ("{new, sealed}", Some("{n"), "{new, sealed}"), ("{new, sealed}", Some("{new}"), "{new}"),
        ("{s}", Some("{"), "{s}"), ("{s}", Some("{s}"), "{s}"), // Shorter than it was at first.
    ] {
        let stick = Stick::new(FILES);
        stick.publish(None);
        stick.seal(sealed, left);
        let mut expected = new(FILES);
        expected.insert(RECEIPT.into(), receipt.into());
        assert_eq!(stick.comes_back(), (expected, None), "{sealed} left as {left:?}");
    }
}

/// A version without this module misses the receipt, puts the previous one back, and refuses the stick from then on.
#[test]
fn a_stick_that_an_older_version_gave_up_on_is_finished() {
    for pull in [None, Some((0, Cut::BeforeIt)), Some((0, Cut::HalfTheOldNameGone))] {
        let stick = Stick::new(FILES);
        stick.publish(None);
        stick.seal("{new, sealed}", Some("{old}"));
        put(&stick.journal(), ".incomplete", RECEIPT);
        pulled(pull, || stick.repair());
        let mut expected = new(FILES);
        expected.insert(RECEIPT.into(), "{new, sealed}".into());
        let (mut left, said) = stick.comes_back();
        left.remove(Path::new("PIONEER/rbxport/MANIFE~1.JSO")); // Nobody looks for it there.
        assert_eq!((left, said), (expected, None), "{pull:?}");
    }
}

#[test]
fn an_older_journal_is_recovered_as_before() {
    let stick = Stick::pulled_at(FILES, 5, Cut::BeforeIt).unwrap();
    fs::remove_file(stick.journal().join(RECORD)).unwrap();
    assert_eq!(stick.comes_back(), (new(FILES), None));
    let replaced = (0..999).find(|at| {
        let stick = Stick::pulled_at(FILES, *at, Cut::BeforeIt).unwrap();
        let left = tree(stick.root());
        left.keys().any(|path| path.starts_with(".journal/.previous")) && !left.contains_key(Path::new("Contents/A/A song with a new recording.mp3"))
    });
    let stick = Stick::pulled_at(FILES, replaced.unwrap() - 1, Cut::OldNameEmptied).unwrap();
    fs::remove_file(stick.journal().join(RECORD)).unwrap();
    let error = stick.repair().unwrap_err().to_string();
    assert!(error.contains("Publication conflict"), "{error}");
}

/// A folder that was cut while it was made is an empty file for the system's check, so none may be made halfway.
#[test]
fn all_folders_are_made_before_the_first_move_and_go_again_if_it_does_not_come() {
    let folders = |stick: &Stick| {
        fn walk(at: &Path, into: &mut BTreeSet<PathBuf>) {
            for path in fs::read_dir(at).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir()) { walk(&path, into); into.insert(path); }
        }
        let mut into = BTreeSet::new();
        walk(stick.root(), &mut into);
        into.iter().map(|path| path.strip_prefix(stick.root()).unwrap().to_owned()).collect::<BTreeSet<_>>()
    };
    let first = Stick::pulled_at(FILES, 0, Cut::BeforeIt).unwrap();
    let last = Stick::new(FILES);
    last.publish(None);
    assert_eq!(folders(&first), folders(&last));
    assert!(folders(&first).contains(Path::new("Contents/E/A new album")));

    let stick = Stick::new(FILES);
    let before = folders(&stick);
    let publication = Publication::new(stick.root(), JOURNAL).unwrap();
    for path in ["Contents/E/A new album/Its first song.mp3", "Contents/A/Another song.mp3"] { put(publication.stage(), path, "new"); }
    let paths = ["Contents/E/A new album/Its first song.mp3".into(), "Contents/A/Another song.mp3".into()];
    let stopped = publication.commit_retained_with_absent_checked(&paths, &BTreeSet::new(), || {
        assert!(stick.root().join("Contents/E/A new album").is_dir());
        Err(io::Error::other("the user has changed their mind"))
    });
    assert!(stopped.is_err());
    drop(publication);
    assert_eq!(folders(&stick), before);
}

/// Pulled out while the folders were made, so there is no journal. What is left of one blocks the way to its songs.
#[test]
fn an_empty_file_instead_of_a_folder_does_not_stop_the_next_save() {
    for cut in ["Contents", "Contents/B", "PIONEER", "PIONEER/rekordbox"] {
        let stick = Stick::new(FIRST);
        let _ = fs::remove_dir_all(stick.root().join(cut));
        put(stick.root(), cut, "");
        stick.publish(None);
        assert_eq!(missing(&stick, true, false), None, "{cut}");
    }
}

/// The folders of an older version's journal are made while the files move.
#[test]
fn a_folder_that_was_cut_in_the_journal_is_made_again() {
    for folder in [".previous", ".previous/Contents", ".previous/PIONEER/rekordbox", ".sealed", ".sealed/PIONEER/rbxport", ".rejected"] {
        for back in [false, true] {
            for record in [false, true] {
                let stick = Stick::pulled_at(FEW, 0, Cut::BeforeIt).unwrap();
                if !record { fs::remove_file(stick.journal().join(RECORD)).unwrap(); }
                let _ = fs::remove_dir_all(stick.journal().join(folder));
                put(&stick.journal(), folder, "");
                if back { put(&stick.journal(), ".rollback", "1"); }
                assert_eq!(stick.comes_back(), (if back { previous(FEW) } else { new(FEW) }, None), "{folder}, back {back}, record {record}");
            }
        }
    }
}

/// The folders every stick has are made before there is a journal.
#[test]
fn a_new_stick_does_not_stay_blocked_by_a_folder_that_was_cut() {
    let stick = tempfile::tempdir().unwrap();
    let there = |name: &str| stick.path().join(name).exists();
    for empty in ["Contents", ".rbxport-staging-1", ".rbxport-retired-1"] { put(stick.path(), empty, ""); }
    for whole in ["PIONEER", ".rbxport-staging-2"] { put(stick.path(), whole, "not ours"); }
    create_dir_all(stick.path().join("Contents/A")).unwrap();
    assert!(create_dir_all(stick.path().join("PIONEER/rekordbox")).is_err());
    drop(Publication::new(stick.path(), JOURNAL).unwrap());
    assert!(!there(".rbxport-staging-1") && !there(".rbxport-retired-1"));
    for whole in ["PIONEER", ".rbxport-staging-2"] { assert_eq!(fs::read(stick.path().join(whole)).unwrap(), b"not ours"); }
}

/// An empty file that no save can have left is somebody's, even if it is in the way.
#[test]
fn an_empty_file_outside_the_library_stays() {
    let disk = tempfile::tempdir().unwrap();
    for (file, folder) in [("Music", "Music/A"), ("Contents of my bag", "Contents of my bag/A"), ("A/PIONEER.txt", "A/PIONEER.txt/B")] {
        put(disk.path(), file, "");
        assert!(create_dir_all(disk.path().join(folder)).is_err(), "{file}");
        assert!(disk.path().join(file).is_file(), "{file}");
    }
    // The drive itself is never the folder in question, whatever it is called.
    put(disk.path(), "Contents", "");
    assert!(clear_the_first_folders(&disk.path().join("Contents")).is_ok() && disk.path().join("Contents").is_file());
    assert!(clear_the_first_folders(disk.path()).is_ok() && !disk.path().join("Contents").exists());
}

/// Players leave the journal of their last change beside the database. Only one that is not finished stands in the way.
#[test]
fn a_finished_sqlite_journal_does_not_block_the_stick() {
    let now = SystemTime::now();
    for (bytes, when, goes) in [
        (&b""[..], now - HOUR, true), (b"\0\0\0\0rest", now - HOUR, true), (b"", now + HOUR, true),
        (b"\xd9\xd5\x05\xf9 a change", now - HOUR, false), (b"\0\0\0\0rest", now, false),
    ] {
        let stick = Stick::pulled_at(FEW, 3, Cut::BeforeIt).unwrap();
        let journal = stick.root().join("PIONEER/rekordbox/exportLibrary.db-journal");
        fs::write(&journal, bytes).unwrap();
        dated(&journal, when);
        clear_the_first_folders(stick.root()).unwrap();
        assert_eq!(journal.exists(), !goes, "{bytes:?}");
        assert_eq!(stick.repair().is_ok(), goes, "{bytes:?}");
    }
}

#[test]
fn leftovers_under_other_names_go_with_the_next_save() {
    let stick = Stick::new(FEW);
    for path in ["PIONEER/rbxport/.tmpAbC123", ".PIONEER/rbxport/.tmpAbC123", "RBXPOR~1/publication.json", "RBXPOR~1/Contents/A/Song.mp3", "RBXPOR~3"] { put(stick.root(), path, ""); }
    for path in ["RBXPOR~2/My own song.mp3", "RBXPOR~2.TXT", "PIONEER/rbxport/manifest.json"] { put(stick.root(), path, "mine"); }
    drop(Publication::new(stick.root(), JOURNAL).unwrap());
    let left = tree(stick.root());
    assert!(!left.keys().any(|path| path.to_string_lossy().contains(".tmp") || path.starts_with("RBXPOR~1") || path.starts_with("RBXPOR~3")), "{left:?}");
    assert_eq!(left.values().filter(|text| *text == "mine").count(), 3);
}

/// FAT erases the old name of the folder last, so an empty file can be left where the journal has to be.
#[test]
fn an_empty_file_with_the_name_of_the_journal_does_not_block_the_stick() {
    let stick = Stick::new(FEW);
    put(stick.root(), JOURNAL, "");
    assert_eq!(stick.comes_back(), (previous(FEW), None));
    put(stick.root(), JOURNAL, "");
    stick.publish(None);
    assert_eq!(stick.library(), new(FEW));
}

#[test]
fn short_names_are_told_from_names_that_only_look_like_one() {
    let short = |short: &str, long: &str| is_short_for(Path::new(short), Path::new(long));
    for (name, long) in [
        ("ASONGW~1.MP3", "A song with a new recording.mp3"), ("LONGN~12.JPE", "Long name.jpeg"), ("EXPORT~1.DB", "exportLibrary.db"),
        ("EXPORT~2.DB-", "exportLibrary.db-wal"), ("MANIFE~1.JSO", "manifest.json"), ("ÉMILIE~1.MP3", "Émilie 1. Überraschung.mp3"),
        ("E\u{301}MILIE~1.MP3", "Émilie 1. Überraschung.mp3"), ("__~1.MP3", "[] what.mp3"), ("AS3F2A~1.MP3", "A song.mp3"), ("A~1.MP3", "a, b.mp3"),
    ] { assert!(short(name, long), "{name} for {long}"); }
    for (name, long) in [
        ("me~you.mp3", "me and you.mp3"), ("ME~YOU.MP3", "me and you.mp3"), ("ASONGW~1.WAV", "A song with a new recording.mp3"),
        ("BSONGW~1.MP3", "A song with a new recording.mp3"), ("asongw~1.mp3", "A song with a new recording.mp3"),
        ("ASONGWITH~1.MP3", "A song with a new recording.mp3"), ("~1.MP3", "A song.mp3"), ("A SONG~1.MP3", "A song.mp3"), ("ASONG~1", "A song.mp3"),
    ] { assert!(!short(name, long), "{name} for {long}"); }
}

#[test]
fn two_files_that_could_both_be_the_lost_one_are_not_guessed() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("A long name.sync");
    let is_it = |path: &Path| Ok(length(path)? == Some(5));
    put(folder.path(), "ALONGN~1.SYN", "12345");
    put(folder.path(), "ALONGN~2.TXT", "12345");
    put(folder.path(), "ALONGN~3.SYN", "123456");
    put(folder.path(), "ALONGN~4.SYN", "54321");
    assert!(!long_name_again(&missing, is_it).unwrap());
    fs::remove_file(folder.path().join("ALONGN~4.SYN")).unwrap();
    assert!(long_name_again(&missing, is_it).unwrap() && !long_name_again(&missing, is_it).unwrap());
    assert_eq!(fs::read(&missing).unwrap(), b"12345");
}
