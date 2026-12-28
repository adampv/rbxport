//! Cuts a publication inside every one of its moves, the way a pulled FAT stick does, and recovers it.
use super::*;
use std::collections::BTreeSet;

const JOURNAL: &str = ".journal";
const RECEIPT: &str = "PIONEER/rbxport/manifest.json";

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
    file("Contents/E/A new album/Its first song.mp3", None, Some("first song")),
    file("PIONEER/USBANLZ/P001/0001/ANLZ0000.DAT", Some("old grid"), Some("new grid")),
    file(RECEIPT, Some("{old}"), Some("{new}")),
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

    /// What a verified publication leaves behind just before its journal is retired, with `left` as the published receipt.
    fn sealed(&self, receipt: &str, left: Option<&str>) {
        self.forward().iter().for_each(step);
        put(&self.kept(".sealed", Path::new("")), RECEIPT.as_ref(), receipt);
        match left { Some(text) => put(self.root(), RECEIPT.as_ref(), text), None => std::fs::remove_file(self.root().join(RECEIPT)).unwrap() }
    }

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

fn short_name(path: &Path) -> PathBuf {
    let extension: String = path.extension().unwrap().to_string_lossy().to_uppercase().chars().take(3).collect();
    path.with_file_name(format!("SHORTN~1.{extension}"))
}

fn cut((from, to): &(PathBuf, PathBuf), how: Cut) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
    let short = short_name(from);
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
    assert_eq!(taken_off(".PIONEER/rekordbox/export.pdb"), Turn::Catalog, "some sticks hide the folder");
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

/// Pulls inside every move of the way back from the state that `stopped` makes.
fn pull_on_the_way_back(stopped: impl Fn() -> Stick) {
    for undone in 0.. {
        let mut last = true;
        for how in CHECKED {
            let stick = stopped();
            put(&stick.journal(), ".rollback".as_ref(), "1");
            for _ in 0..undone { if let Some(next) = stick.next_back() { step(&next); } }
            let Some(next) = stick.next_back() else { assert_eq!(stick.recover(), previous()); continue };
            last = false;
            cut(&next, how);
            assert_eq!(stick.recover(), previous(), "{how:?} while moving {next:?} back");
        }
        if last { break; }
    }
}

#[test]
fn a_pull_on_the_way_back_ends_in_the_previous_library() {
    let real = journal();
    for done in 0..=Stick::new(&real).forward().len() {
        pull_on_the_way_back(|| {
            let stick = Stick::new(&real);
            stick.forward()[..done].iter().for_each(step);
            stick
        });
    }
}

#[test]
fn a_verified_publication_can_still_be_taken_back() {
    let real = journal();
    for receipt in ["{new, sealed}", "{NEW}"] {
        for left in [Some(receipt), Some("{new}"), Some(""), None] {
            pull_on_the_way_back(|| { let stick = Stick::new(&real); stick.sealed(receipt, left); stick });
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

/// A stick can say that data is written before it is.
#[test]
fn a_file_that_did_not_reach_the_stick_whole_is_not_published() {
    let real = journal();
    for f in FILES.iter().filter(|f| f.new.is_some_and(|text| text.len() > 3) && f.from.is_none()) {
        let its_turn = Stick::new(&real).forward().iter().position(|(from, _)| from.ends_with(Path::new(JOURNAL).join(f.path))).unwrap();
        for done in 0..=its_turn {
            for left in [Some(""), Some("cut"), None] {
                let stick = Stick::new(&real);
                stick.forward()[..done].iter().for_each(step);
                let waiting = stick.journal().join(f.path);
                match left { Some(text) => std::fs::write(waiting, text).unwrap(), None => std::fs::remove_file(waiting).unwrap() }
                let error = Publication::recover(stick.root(), JOURNAL).unwrap_err().to_string();
                assert!(error.contains(f.path) && error.contains("Save to this device again"), "{error}");
                assert_eq!(library(stick.root()), previous(), "{} left as {left:?} after {done} moves", f.path);
                assert!(!stick.journal().exists(), "the next save must be able to start");
            }
        }
    }
}

#[test]
fn a_receipt_cut_while_it_replaced_the_published_one_is_written_again() {
    let real = journal();
    for left in [None, Some(""), Some("{new}")] {
        let stick = Stick::new(&real);
        stick.sealed("{new, sealed}", left);
        let mut expected = new();
        expected.insert(RECEIPT.into(), if left == Some("{new}") { "{new}" } else { "{new, sealed}" }.into());
        assert_eq!(stick.recover(), expected);
    }
}

/// A version without this module misses the receipt, puts the previous one back, and refuses the stick from then on.
#[test]
fn a_stick_that_an_older_version_gave_up_on_is_finished() {
    let real = journal();
    let stick = Stick::new(&real);
    stick.sealed("{new, sealed}", Some("{old}"));
    put(&stick.journal(), ".incomplete".as_ref(), RECEIPT);
    let mut expected = new();
    expected.insert(RECEIPT.into(), "{new, sealed}".into());
    assert_eq!(stick.recover(), expected);
}

/// A Mac collects the changes to a folder and may write them in any order, so a file can lose its old name first.
#[test]
fn a_file_without_any_name_does_not_block_the_stick() {
    let real = journal();
    for at in 0..Stick::new(&real).forward().len() {
        for half in [false, true] {
            let stick = Stick::new(&real);
            let (from, to) = &stick.forward()[at];
            stick.forward()[..at].iter().for_each(step);
            let image = from.starts_with(stick.journal());
            let song = from.ends_with("Contents/Z/A song that moves.mp3");
            if half {
                cut(&(from.clone(), to.clone()), Cut::HalfTheOldNameGone);
                std::fs::remove_file(to).unwrap();
            } else {
                std::fs::remove_file(from).unwrap();
            }
            let mut expected = new();
            let result = Publication::recover(stick.root(), JOURNAL);
            if image || (song && !half) {
                let error = result.unwrap_err().to_string();
                assert!(error.contains("Save to this device again"), "{from:?}: {error}");
                assert_eq!(error.contains("without that song"), song, "{error}");
                expected = previous();
                if song { expected.remove(Path::new("Contents/Z/A song that moves.mp3")); }
            }
            assert_eq!(stick.recover(), expected, "{from:?}, half gone: {half}");
        }
    }
}

/// The folders that a move has to make first. The disk check leaves an empty file of one that was cut while it was made.
fn folders_to_make((_, to): &(PathBuf, PathBuf)) -> Vec<PathBuf> {
    to.ancestors().skip(1).take_while(|folder| !folder.exists()).map(Path::to_path_buf).collect()
}

fn cut_folder(folder: &Path) {
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(folder, "").unwrap();
}

#[test]
fn a_folder_that_was_cut_while_it_was_made_is_made_again() {
    let real = journal();
    let mut cuts = 0;
    for at in 0..Stick::new(&real).forward().len() {
        for level in 0.. {
            let stick = Stick::new(&real);
            let all = stick.forward();
            all[..at].iter().for_each(step);
            let Some(folder) = folders_to_make(&all[at]).get(level).cloned() else { break };
            cut_folder(&folder);
            cuts += 1;
            assert_eq!(stick.recover(), new(), "{folder:?} for {:?}", all[at]);
        }
    }
    assert!(cuts > 10, "{cuts}");
    for undone in 0.. {
        let mut last = true;
        for level in 0.. {
            let stick = Stick::new(&real);
            stick.forward().iter().for_each(step);
            put(&stick.journal(), ".rollback".as_ref(), "1");
            for _ in 0..undone { if let Some(next) = stick.next_back() { step(&next); } }
            let Some(next) = stick.next_back() else { break };
            last = false;
            let Some(folder) = folders_to_make(&next).get(level).cloned() else { break };
            cut_folder(&folder);
            assert_eq!(stick.recover(), previous(), "{folder:?} for {next:?} back");
        }
        if last { break; }
    }
    for folder in [".sealed", ".sealed/PIONEER", ".sealed/PIONEER/rbxport"] {
        for back in [false, true] {
            let stick = Stick::new(&real);
            stick.forward().iter().for_each(step);
            put(&stick.journal(), ".verification-required".as_ref(), "1");
            cut_folder(&stick.journal().join(folder));
            if back { Publication::rollback_pending(stick.root(), JOURNAL).unwrap(); }
            assert_eq!(stick.recover(), if back { previous() } else { new() }, "{folder}");
        }
    }
}

/// The folders every stick has are made before there is a journal.
#[test]
fn a_new_stick_does_not_stay_blocked_by_a_folder_that_was_cut() {
    let stick = tempfile::tempdir().unwrap();
    let there = |name: &str| stick.path().join(name).exists();
    for empty in ["Contents", ".rbxport-staging-1", ".rbxport-retired-1"] { put(stick.path(), empty.as_ref(), ""); }
    for whole in ["PIONEER", ".rbxport-staging-2"] { put(stick.path(), whole.as_ref(), "not ours"); }
    create_dir_all(stick.path().join("Contents/A")).unwrap();
    assert!(create_dir_all(stick.path().join("PIONEER/rekordbox")).is_err());
    drop(Publication::new(stick.path(), JOURNAL).unwrap());
    assert!(!there(".rbxport-staging-1") && !there(".rbxport-retired-1"));
    for whole in ["PIONEER", ".rbxport-staging-2"] { assert_eq!(std::fs::read(stick.path().join(whole)).unwrap(), b"not ours"); }
}

/// An empty file that no save can have left is somebody's, even if it is in the way.
#[test]
fn an_empty_file_outside_the_library_stays() {
    let disk = tempfile::tempdir().unwrap();
    for (file, folder) in [("Music", "Music/A"), ("Contents of my bag", "Contents of my bag/A"), ("A/PIONEER.txt", "A/PIONEER.txt/B")] {
        put(disk.path(), file.as_ref(), "");
        assert!(create_dir_all(disk.path().join(folder)).is_err(), "{file}");
        assert!(disk.path().join(file).is_file(), "{file}");
    }
    // The drive itself is never the folder in question, whatever it is called.
    put(disk.path(), "Contents".as_ref(), "");
    assert!(clear_the_first_folders(&disk.path().join("Contents")).is_ok() && disk.path().join("Contents").is_file());
    assert!(clear_the_first_folders(disk.path()).is_ok() && !disk.path().join("Contents").exists());
}

/// Leaves the file only under its short name, as when the old name goes first and only half of it is gone.
fn only_half_a_name((from, to): &(PathBuf, PathBuf)) -> (PathBuf, PathBuf) {
    let short = short_name(from);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(from, &short).unwrap();
    (short, from.clone())
}

#[test]
fn half_a_name_is_enough_even_if_giving_the_other_half_back_is_cut_short() {
    let real = journal();
    let whole = |(from, _): &(PathBuf, PathBuf)| !std::fs::read(from).unwrap().is_empty();
    for how in [None, Some(Cut::OldNameEmptied), Some(Cut::NewNameEmptied)] {
        for at in 0..Stick::new(&real).forward().len() {
            let stick = Stick::new(&real);
            put(&stick.journal(), ".verification-required".as_ref(), "1");
            let all = stick.forward();
            if all[at].0.starts_with(stick.journal()) || !whole(&all[at]) && how.is_some() { continue; }
            all[..at].iter().for_each(step);
            let back = only_half_a_name(&all[at]);
            if let Some(how) = how { cut(&back, how); }
            Publication::recover(stick.root(), JOURNAL).unwrap();
            assert_eq!(library(stick.root()), new(), "{how:?}, {:?}", all[at]);
            Publication::rollback_pending(stick.root(), JOURNAL).unwrap();
            assert_eq!(library(stick.root()), previous(), "{how:?}, {:?}", all[at]);
        }
        for undone in 0.. {
            let stick = Stick::new(&real);
            stick.forward().iter().for_each(step);
            put(&stick.journal(), ".rollback".as_ref(), "1");
            for _ in 0..undone { if let Some(next) = stick.next_back() { step(&next); } }
            let Some(next) = stick.next_back() else { break };
            let needed = next.0.starts_with(stick.journal()) || next.1.ends_with("Contents/Z/A song that moves.mp3");
            if !needed || !whole(&next) && how.is_some() { continue; }
            let back = only_half_a_name(&next);
            if let Some(how) = how { cut(&back, how); }
            assert_eq!(stick.recover(), previous(), "{how:?}, {next:?}");
        }
    }
}

/// The new file can lie beside its place under a short name, and be just as long. It is not the one that is missing.
#[test]
fn a_previous_file_that_is_lost_on_the_way_back_is_named_and_not_made_up() {
    let real = journal();
    for f in FILES.iter().filter(|f| f.old.is_some_and(|text| !text.is_empty())) {
        for emptied in [false, true] {
            let stick = Stick::new(&real);
            stick.forward().iter().for_each(step);
            put(&stick.journal(), ".rollback".as_ref(), "1");
            let previous = stick.kept(".previous", f.path.as_ref());
            while let Some(next) = stick.next_back().filter(|next| next.0 != previous) { step(&next); }
            std::fs::remove_file(previous).unwrap();
            let target = stick.root().join(f.path);
            if emptied { std::fs::write(&target, "").unwrap(); }
            if let Some(text) = f.new { std::fs::write(short_name(&target), text).unwrap(); }
            for _ in 0..2 {
                let error = Publication::recover(stick.root(), JOURNAL).unwrap_err().to_string();
                assert!(error.contains(f.path) && error.contains("Erase the device"), "{error}");
            }
        }
    }
}

/// A stick that loses power can also damage what was on it before. The new library does not need the previous file.
#[test]
fn an_emptied_previous_file_does_not_block_the_stick_or_pass_for_a_whole_one() {
    let real = journal();
    for f in FILES.iter().filter(|f| f.old.is_some_and(|text| !text.is_empty())) {
        for how in [None, Some(Cut::OldNameEmptied), Some(Cut::NewNameEmptied)] {
            let stick = Stick::new(&real);
            put(&stick.journal(), ".verification-required".as_ref(), "1");
            let all = stick.forward();
            let at = all.iter().position(|(from, _)| *from == stick.root().join(f.path)).unwrap();
            all[..at].iter().for_each(step);
            std::fs::write(&all[at].0, "").unwrap();
            if let (Some(how), true) = (how, f.new.is_some_and(|text| !text.is_empty())) {
                settle(stick.root(), &stick.journal(), &stick.entries, &stick.moves, false).unwrap();
                cut(&all[at + 1], how);
            }
            Publication::recover(stick.root(), JOURNAL).unwrap();
            assert_eq!(library(stick.root()), new(), "{how:?}, {}", f.path);
            let error = Publication::rollback_pending(stick.root(), JOURNAL).unwrap_err().to_string();
            assert!(error.contains(f.path) && error.contains("Erase the device"), "{error}");
            assert_eq!(library(stick.root()), new());
        }
    }
}

/// Once a previous file is lost, only the new library is left to go to, also through another pull.
#[test]
fn a_library_that_is_not_whole_any_more_is_not_put_back() {
    let real = journal();
    for path in ["Contents/A/A song with a new recording.mp3", "PIONEER/rekordbox/export.pdb"] {
        for how in CHECKED {
            let stick = Stick::new(&real);
            put(&stick.journal(), ".verification-required".as_ref(), "1");
            let all = stick.forward();
            let at = all.iter().position(|(from, _)| *from == stick.root().join(path)).unwrap();
            all[..at].iter().for_each(step);
            std::fs::remove_file(&all[at].0).unwrap();
            settle(stick.root(), &stick.journal(), &stick.entries, &stick.moves, false).unwrap();
            cut(&all[at + 1], how);
            Publication::recover(stick.root(), JOURNAL).unwrap();
            assert_eq!(library(stick.root()), new(), "{how:?}, {path}");
            let error = Publication::rollback_pending(stick.root(), JOURNAL).unwrap_err().to_string();
            assert!(error.contains(path) && error.contains("Erase the device"), "{error}");
            assert_eq!(library(stick.root()), new());
        }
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
