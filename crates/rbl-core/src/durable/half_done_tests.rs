//! Cuts a publication inside every one of its moves, the way a pulled FAT stick does, and recovers it.
use super::*;
use std::collections::BTreeSet;

const JOURNAL: &str = ".journal";

/// One published file: what the stick held, what the new library holds, and where a moved one comes from.
struct File { path: &'static str, old: Option<&'static str>, new: Option<&'static str>, from: Option<&'static str> }

const fn file(path: &'static str, old: Option<&'static str>, new: Option<&'static str>) -> File {
    File { path, old, new, from: None }
}

/// Every kind of change, among them the empty files that could be mistaken for a leftover.
const FILES: &[File] = &[
    file("Contents/A/A song with a new recording.mp3", Some("first recording"), Some("second recording, longer")),
    file("Contents/A/Same length as before.mp3", Some("AAAA"), Some("BBBB")),
    file("Contents/A/Nothing changed at all.mp3", Some("same"), Some("same")),
    file("Contents/B/A new song.mp3", None, Some("new song")),
    file("Contents/B/No longer wanted.mp3", Some("old song"), None),
    file("Contents/C/Was empty before.mp3", Some(""), Some("whole at last")),
    file("Contents/C/Was empty and goes.mp3", Some(""), None),
    file("Contents/C/Becomes an empty file.txt", Some("words"), Some("")),
    file("Contents/C/New and empty.txt", None, Some("")),
    File { path: "Contents/D/A song that moves.mp3", old: None, new: Some("moving"), from: Some("Contents/Z/A song that moves.mp3") },
    file("PIONEER/USBANLZ/P001/0001/ANLZ0000.DAT", Some("old grid"), Some("new grid")),
    file("PIONEER/rbxport/manifest.json", Some("{old}"), Some("{new}")),
    file("PIONEER/rekordbox/export.pdb", Some("old catalog"), Some("new catalog")),
    file("PIONEER/rekordbox/exportLibrary.db", Some("old database"), Some("new database")),
    file("PIONEER/rekordbox/exportLibrary.db-wal", Some("old log"), None),
];

type Library = BTreeMap<PathBuf, String>;

fn previous() -> Library {
    let mut library: Library = FILES.iter().filter_map(|f| Some((f.path.into(), f.old?.to_owned()))).collect();
    library.extend(FILES.iter().filter_map(|f| Some((f.from?.into(), f.new?.to_owned()))));
    library.insert("Contents/A/Not touched.mp3".into(), "not touched".into());
    library
}

fn new() -> Library {
    let mut library: Library = FILES.iter().filter_map(|f| Some((f.path.into(), f.new?.to_owned()))).collect();
    library.insert("Contents/A/Not touched.mp3".into(), "not touched".into());
    library
}

fn put(root: &Path, path: &Path, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn tree(at: &Path) -> Library {
    fn walk(root: &Path, at: &Path, into: &mut Library) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { walk(root, &path, into); }
            else { into.insert(path.strip_prefix(root).unwrap().to_owned(), std::fs::read_to_string(&path).unwrap()); }
        }
    }
    let mut into = Library::new();
    walk(at, at, &mut into);
    into
}

/// What a player sees. An empty file under a short name belongs to no library, and holds nothing.
fn library(root: &Path) -> Library {
    let ours = |path: &Path| path.starts_with(JOURNAL) || path == Path::new(".rbxport-write.lock");
    let nothing = |path: &Path, text: &str| text.is_empty() && path.to_string_lossy().contains("~1");
    tree(root).into_iter().filter(|(path, text)| !ours(path) && !nothing(path, text)).collect()
}

/// The journal of a real publication, taken at the last moment before it starts.
fn journal() -> (Library, Vec<PublicationEntry>, Moves) {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in previous() { put(root.path(), &path, &text); }
    let publication = Publication::new(root.path(), JOURNAL).unwrap();
    for f in FILES {
        if let Some(from) = f.from { publication.stage_move(from.as_ref(), f.path.as_ref()).unwrap(); }
        else if let Some(text) = f.new { put(publication.stage(), f.path.as_ref(), text); }
    }
    let paths: Vec<PathBuf> = FILES.iter().map(|f| f.path.into()).collect();
    let mut found = None;
    let stopped = publication.commit_retained_with_absent_checked(&paths, &BTreeSet::new(), || {
        found = Some(tree(publication.stage()));
        Err(io::Error::other("stop here"))
    });
    assert_eq!(stopped.unwrap_err().to_string(), "stop here");
    let found = found.unwrap();
    let entries = serde_json::from_str(&found[Path::new("publication.json")]).unwrap();
    let moves = serde_json::from_str(&found[Path::new(".moves.json")]).unwrap();
    (found, entries, moves)
}

struct Stick { dir: tempfile::TempDir, entries: Vec<PublicationEntry>, moves: Moves }

impl Stick {
    /// The previous library beside a journal of which nothing has happened yet.
    fn new((found, entries, moves): &(Library, Vec<PublicationEntry>, Moves)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in previous() { put(dir.path(), &path, &text); }
        for (path, text) in found { put(&dir.path().join(JOURNAL), path, text); }
        let entries = entries.iter().map(|e| PublicationEntry { path: e.path.clone(), ..*e }).collect();
        Self { dir, entries, moves: moves.clone() }
    }
    fn root(&self) -> &Path { self.dir.path() }
    fn journal(&self) -> PathBuf { self.root().join(JOURNAL) }
    fn kept(&self, folder: &str, path: &Path) -> PathBuf { self.journal().join(folder).join(path) }

    /// The moves of a whole publication, in their order.
    fn forward(&self) -> Vec<(PathBuf, PathBuf)> {
        let mut all = Vec::new();
        for entry in &self.entries {
            let target = self.root().join(&entry.path);
            if let Some(from) = self.moves.get(&entry.path) { all.push((self.root().join(from), target)); continue; }
            if entry.had_target == Some(true) { all.push((target.clone(), self.kept(".previous", &entry.path))); }
            if entry.present { all.push((self.journal().join(&entry.path), target)); }
        }
        all
    }

    /// The next move of a rollback, as things are now.
    fn next_back(&self) -> Option<(PathBuf, PathBuf)> {
        for (to, from) in &self.moves {
            if self.root().join(to).exists() { return Some((self.root().join(to), self.root().join(from))); }
        }
        self.entries.iter().rev().filter(|entry| !self.moves.contains_key(&entry.path)).find_map(|entry| {
            let (target, previous, rejected) =
                (self.root().join(&entry.path), self.kept(".previous", &entry.path), self.kept(".rejected", &entry.path));
            let created = entry.had_target == Some(false) && entry.present && !self.journal().join(&entry.path).exists();
            if target.exists() && !rejected.exists() && (previous.exists() || created) { return Some((target, rejected)); }
            previous.exists().then_some((previous, target))
        })
    }

    /// Recovers as the next start does, twice, and says which library is left.
    fn recover(&self) -> Library {
        Publication::recover(self.root(), JOURNAL).unwrap();
        Publication::recover(self.root(), JOURNAL).unwrap();
        if self.journal().exists() { Publication::finalize_pending(self.root(), JOURNAL).unwrap(); }
        assert!(!self.journal().exists());
        library(self.root())
    }
}

fn step((from, to): &(PathBuf, PathBuf)) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(from, to).unwrap();
}

/// What the stick holds after a pull inside a move, once the system has checked it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut { OldNameEmptied, NewNameEmptied, HalfTheOldNameGone, HalfGoneAndEmptied, NotChecked }
const CHECKED: [Cut; 4] = [Cut::OldNameEmptied, Cut::NewNameEmptied, Cut::HalfTheOldNameGone, Cut::HalfGoneAndEmptied];

fn cut((from, to): &(PathBuf, PathBuf), how: Cut) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
    let short = from.with_file_name(format!("SHORTN~1.{}", from.extension().unwrap().to_string_lossy().to_uppercase().chars().take(3).collect::<String>()));
    match how {
        Cut::OldNameEmptied => std::fs::write(from, "").unwrap(),
        Cut::NewNameEmptied => std::fs::write(to, "").unwrap(),
        Cut::HalfTheOldNameGone => { std::fs::write(to, "").unwrap(); std::fs::rename(from, short).unwrap(); }
        Cut::HalfGoneAndEmptied => { std::fs::remove_file(from).unwrap(); std::fs::write(short, "").unwrap(); }
        Cut::NotChecked => {}
    }
}

#[test]
fn the_stick_plays_at_almost_every_moment() {
    let (_, entries, moves) = journal();
    let turns: Vec<Turn> = entries.iter().map(|entry| turn(entry, &moves)).collect();
    assert!(turns.is_sorted(), "{turns:?}");
    let at = |path: &str| entries.iter().position(|e| e.path == Path::new(path)).unwrap();
    let catalogs = [at("PIONEER/rekordbox/export.pdb"), at("PIONEER/rekordbox/exportLibrary.db")];
    assert!(at("Contents/B/A new song.mp3") < catalogs[0], "nothing may list a song that is not there yet");
    assert!(at("Contents/B/No longer wanted.mp3") > catalogs[1], "the previous library still plays it");
    assert!(at("PIONEER/rekordbox/exportLibrary.db-wal") < catalogs[1], "an old log must not meet the new database");
    let taken_off = |path: &str| turn(&PublicationEntry { path: path.into(), present: false, had_target: Some(true), exact: true }, &moves);
    assert_eq!(taken_off("PIONEER/rekordbox/exportLibrary.db"), Turn::Catalog);
    assert_eq!(taken_off("Contents/rekordbox/rekordbox/Song.mp3"), Turn::Removed, "an album can have any name");
}

#[test]
fn a_pull_inside_any_move_ends_in_the_new_library() {
    let real = journal();
    for at in 0..Stick::new(&real).forward().len() {
        for how in CHECKED {
            let stick = Stick::new(&real);
            let all = stick.forward();
            all[..at].iter().for_each(step);
            cut(&all[at], how);
            assert_eq!(stick.recover(), new(), "{how:?} while moving {:?}", all[at]);
        }
    }
}

/// From every state a publication can stop in, a pull inside any move of the way back.
#[test]
fn a_pull_on_the_way_back_ends_in_the_previous_library() {
    let real = journal();
    for done in 0..=Stick::new(&real).forward().len() {
        for undone in 0.. {
            let mut last = true;
            for how in CHECKED {
                let stick = Stick::new(&real);
                stick.forward()[..done].iter().for_each(step);
                put(&stick.journal(), ".rollback".as_ref(), "1");
                for _ in 0..undone { if let Some(next) = stick.next_back() { step(&next); } }
                let Some(next) = stick.next_back() else { assert_eq!(stick.recover(), previous()); continue };
                last = false;
                cut(&next, how);
                assert_eq!(stick.recover(), previous(), "{how:?} while moving {next:?} back, after {done} moves");
            }
            if last { break; }
        }
    }
}

/// A publication that gave up in the middle of a move is rolled back, not replayed.
#[test]
fn a_half_done_move_can_also_be_rolled_back() {
    let real = journal();
    for at in 0..Stick::new(&real).forward().len() {
        for how in [Cut::OldNameEmptied, Cut::NewNameEmptied] {
            let stick = Stick::new(&real);
            let all = stick.forward();
            all[..at].iter().for_each(step);
            cut(&all[at], how);
            put(&stick.journal(), ".rollback".as_ref(), "1");
            assert_eq!(stick.recover(), previous(), "{how:?} while moving {:?}", all[at]);
        }
    }
}

#[test]
fn two_whole_names_are_left_alone_until_the_system_has_checked_the_stick() {
    let real = journal();
    for back in [false, true] {
        for at in 0..Stick::new(&real).forward().len() {
            let stick = Stick::new(&real);
            put(stick.root(), ".rbxport-write.lock".as_ref(), "");
            let mut next = stick.forward()[at].clone();
            stick.forward()[..if back { FILES.len() } else { at }].iter().for_each(step);
            if back {
                put(&stick.journal(), ".rollback".as_ref(), "1");
                for _ in 0..at { if let Some(next) = stick.next_back() { step(&next); } }
                let Some(found) = stick.next_back() else { break };
                next = found;
            }
            if std::fs::read(&next.0).unwrap().is_empty() { continue; } // Holds no data to lose.
            cut(&next, Cut::NotChecked);
            let before = tree(stick.root());
            let error = Publication::recover(stick.root(), JOURNAL).unwrap_err().to_string();
            assert!(error.contains("two names"), "{error} while moving {next:?}");
            assert_eq!(tree(stick.root()), before);
        }
    }
}

#[test]
fn a_song_that_is_lost_brings_the_previous_library_back() {
    let real = journal();
    for f in FILES.iter().filter(|f| f.new.is_some_and(|text| !text.is_empty()) && f.from.is_none()) {
        for empty in [true, false] {
            let stick = Stick::new(&real);
            stick.forward().iter().for_each(step);
            let target = stick.root().join(f.path);
            if empty { std::fs::write(&target, "").unwrap(); } else { std::fs::remove_file(&target).unwrap(); }
            let error = Publication::recover(stick.root(), JOURNAL).unwrap_err().to_string();
            assert!(error.contains(f.path) && error.contains("Save to this device again"), "{error}");
            assert_eq!(library(stick.root()), previous());
            assert!(!stick.journal().exists(), "the next save must be able to start");
        }
    }
}

#[test]
fn a_receipt_cut_while_it_replaced_the_published_one_is_written_again() {
    let real = journal();
    let path = Path::new("PIONEER/rbxport/manifest.json");
    for left in [None, Some(""), Some("{new}")] {
        let stick = Stick::new(&real);
        stick.forward().iter().for_each(step);
        put(&stick.kept(".sealed", Path::new("")), path, "{new, sealed}");
        match left { Some(text) => put(stick.root(), path, text), None => std::fs::remove_file(stick.root().join(path)).unwrap() }
        let mut expected = new();
        expected.insert(path.into(), if left == Some("{new}") { "{new}" } else { "{new, sealed}" }.into());
        assert_eq!(stick.recover(), expected);
    }
}

#[test]
fn an_older_journal_is_recovered_as_before() {
    let real = journal();
    let stick = Stick::new(&real);
    std::fs::remove_file(stick.journal().join(LENGTHS)).unwrap();
    let all = stick.forward();
    let at = all.iter().position(|(from, _)| from.ends_with("A song with a new recording.mp3") && !from.starts_with(stick.journal())).unwrap();
    all[..at].iter().for_each(step);
    cut(&all[at], Cut::OldNameEmptied);
    let error = Publication::recover(stick.root(), JOURNAL).unwrap_err().to_string();
    assert!(error.contains("Publication conflict"), "{error}");
}

#[test]
fn two_files_that_could_both_be_the_lost_one_are_not_guessed() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("A long name.sync");
    put(folder.path(), "ALONGN~1.SYN".as_ref(), "12345");
    put(folder.path(), "ALONGN~2.TXT".as_ref(), "12345");
    put(folder.path(), "ALONGN~3.SYN".as_ref(), "123456");
    assert_eq!(under_short_name(&missing, 5).unwrap(), Some(folder.path().join("ALONGN~1.SYN")));
    put(folder.path(), "ALONGN~4.SYN".as_ref(), "54321");
    assert_eq!(under_short_name(&missing, 5).unwrap(), None);
}
