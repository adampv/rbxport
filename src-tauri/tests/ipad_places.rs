//! The iPad's memory of chosen sticks and folders, against a made-up iPad.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

#[path = "../src/mobile/places.rs"]
mod places;

use places::{refusal, Drive, Pick, Places, System};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SERVICE: &str = "/private/var/mobile/Library/LiveFiles/com.apple.filesystems.userfsd";
const HOME: &str = "/var/mobile/Containers/Data/Application/AAAA";

#[derive(Default)]
struct World {
    /// Where each medium is now, and how often it has been plugged in.
    plugged: BTreeMap<String, (PathBuf, u32)>,
    count: u32,
    /// Permissions that have not ended: which medium, and which plugging in it was for.
    held: Vec<(u32, String, u32)>,
    most_held: usize,
    asked: Vec<String>,
    /// iPadOS might let go of a permission when the stick is unplugged...
    forgets: bool,
    /// ...and might not find a stick by its bookmark after that.
    loses: bool,
    renews: bool,
    /// Folders that stay on the iPad, empty, after their stick was pulled out. Asked about them, the system tells of
    /// this drive.
    leaves_folder: Vec<PathBuf>,
    behind: Option<Drive>,
    /// A folder on a server that is gone. Every question about it takes long.
    dead: Option<String>,
    waiting: usize,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<World>>);

struct Held(Fake, u32);
impl Drop for Held {
    fn drop(&mut self) { self.0.0.lock().unwrap().held.retain(|(id, ..)| *id != self.1); }
}

fn drive(root: &str) -> Drive {
    Drive { root: root.into(), format: "msdos".into(), piece: 32_768, pieces: 900_000, free_pieces: 100, read_only: false, local: true, inside: false }
}

fn inside() -> Drive { Drive { format: "apfs".into(), pieces: 7, inside: true, ..drive("/private/var") } }

impl Fake {
    fn plug(&self, medium: &str, path: &str) {
        let mut world = self.0.lock().unwrap();
        world.count += 1;
        let count = world.count;
        world.plugged.insert(medium.into(), (path.into(), count));
    }
    fn pull(&self, medium: &str) { self.0.lock().unwrap().plugged.remove(medium); }
    fn hold(&self, medium: &str) -> Held {
        let mut world = self.0.lock().unwrap();
        world.count += 1;
        let (id, plugging) = (world.count, world.plugged[medium].1);
        world.held.push((id, medium.into(), plugging));
        world.most_held = world.most_held.max(world.held.len());
        Held(self.clone(), id)
    }
    /// What the dialog gives after a tap on this medium, or on a folder.
    fn pick(&self, medium: &str) -> Pick<Held> {
        let path = self.0.lock().unwrap().plugged[medium].0.clone();
        Pick { path, name: Some(format!("{medium} by name")), bookmark: Some(medium.into()), access: self.hold(medium) }
    }
    fn held(&self) -> usize { self.0.lock().unwrap().held.len() }
    fn asked(&self) -> Vec<String> { std::mem::take(&mut self.0.lock().unwrap().asked) }
    /// Until the server is back, or for two seconds.
    fn wait_for(&self, medium: &str) {
        if self.0.lock().unwrap().dead.as_deref() != Some(medium) { return; }
        self.0.lock().unwrap().waiting += 1;
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(10));
            if self.0.lock().unwrap().dead.is_none() { break; }
        }
        self.0.lock().unwrap().waiting -= 1;
    }
    fn wait_until_someone_waits(&self) {
        while self.0.lock().unwrap().waiting == 0 { std::thread::sleep(Duration::from_millis(1)); }
    }
}

impl System for Fake {
    type Access = Held;
    fn find(&self, bookmark: &[u8]) -> Option<Pick<Held>> {
        let medium = String::from_utf8(bookmark.to_vec()).unwrap().trim_end_matches('+').to_owned();
        self.wait_for(&medium);
        let (path, renews) = {
            let mut world = self.0.lock().unwrap();
            world.asked.push(medium.clone());
            let (path, plugging) = world.plugged.get(&medium)?.clone();
            if world.loses && plugging > 1 { return None; }
            (path, world.renews)
        };
        Some(Pick { path, name: None, bookmark: renews.then(|| [bookmark, b"+"].concat()), access: self.hold(&medium) })
    }
    fn opens(&self, folder: &Path) -> bool {
        let here = self.0.lock().unwrap().plugged.iter().find(|(_, (path, _))| path == folder).map(|(medium, _)| medium.clone());
        if let Some(medium) = here { self.wait_for(&medium); }
        let world = self.0.lock().unwrap();
        world.plugged.iter().any(|(medium, (path, plugging))| {
            path == folder && world.held.iter().any(|(_, held, at)| held == medium && (!world.forgets || at == plugging))
        })
    }
    fn drive(&self, folder: &Path) -> Option<Drive> {
        let world = self.0.lock().unwrap();
        let (path, _) = world.plugged.values().find(|(path, _)| folder.starts_with(path))?;
        // Only what lies in the service's folder is a drive of its own.
        if world.leaves_folder.contains(path) { return world.behind.clone(); }
        Some(if path.starts_with(SERVICE) { drive(path.to_str().unwrap()) } else { inside() })
    }
}

fn app(fake: &Fake, folder: &Path) -> Places<Fake> {
    Places::new(fake.clone(), HOME.into(), folder.join("app/places.json"))
}

fn names(places: &Places<Fake>, now: Instant) -> Vec<String> {
    places.drives_at(now).into_iter().map(|drive| drive.name).collect()
}

fn at(name: &str) -> String { format!("{SERVICE}/{name}") }

#[test]
fn a_stick_is_picked_once_and_found_after_every_start() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("RED", &at("1111"));
    let first = app(&fake, folder.path());
    assert!(!first.has_folders());
    assert_eq!(first.take(fake.pick("RED"), true).unwrap(), Path::new(&at("1111")));
    let found = first.drives();
    assert_eq!((found[0].name.as_str(), found[0].file_system.as_str()), ("RED by name", "FAT32"));
    assert_eq!((found[0].total_bytes, found[0].free_bytes), (900_000 * 32_768, 100 * 32_768));
    drop(first);
    assert_eq!(fake.held(), 0);

    for _ in 0..3 {
        let next = app(&fake, folder.path());
        assert!(names(&next, Instant::now()).is_empty() || fake.held() == 1);
        next.reopen();
        assert_eq!(names(&next, Instant::now()), ["RED by name"]);
        assert_eq!(fake.held(), 1);
    }
}

#[test]
fn a_stick_that_was_pulled_out_comes_back_in_every_way_ipados_may_allow() {
    // What iPadOS really does is not published: it may keep the permission, renew it through the bookmark, or neither.
    for (forgets, loses, tries) in [(false, false, 0), (false, true, 0), (true, false, 1), (true, true, 1)] {
        let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
        { let mut world = fake.0.lock().unwrap(); world.forgets = forgets; world.loses = loses; }
        fake.plug("RED", &at("1111"));
        let places = app(&fake, folder.path());
        places.take(fake.pick("RED"), true).unwrap();
        let start = Instant::now();
        assert_eq!(names(&places, start), ["RED by name"]);
        fake.pull("RED");
        assert!(names(&places, start).is_empty());
        assert_eq!(fake.asked(), ["RED"], "a stick that is gone is looked for once...");
        for second in 1..8 { assert!(names(&places, start + Duration::from_secs(second)).is_empty()); }
        assert!(fake.asked().is_empty(), "...and then left alone for a while");

        fake.plug("RED", &at("1111"));
        let later = start + Duration::from_secs(9);
        let back = !(forgets && loses);
        assert_eq!(names(&places, later).len(), usize::from(back), "forgets {forgets}, loses {loses}");
        assert_eq!(fake.asked().len(), tries);
        if !back {
            // Then the person picks it again, and it is one stick, not two.
            places.take(fake.pick("RED"), true).unwrap();
            assert_eq!(names(&places, later), ["RED by name"]);
        }
        assert_eq!(fake.held(), 1);
        assert_eq!(std::fs::read_to_string(folder.path().join("app/places.json")).unwrap().matches("\"path\"").count(), 1);
    }
}

#[test]
fn a_stick_that_the_app_let_go_stays_away_until_it_is_plugged_in_or_picked_again() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    let places = app(&fake, folder.path());
    for (name, path) in [("RED", at("1111")), ("BLUE", at("2222"))] {
        fake.plug(name, &path);
        places.take(fake.pick(name), true).unwrap();
    }
    let start = Instant::now();
    places.let_go(Path::new(&at("1111")));
    for second in [0, 20, 40] { assert_eq!(names(&places, start + Duration::from_secs(second)), ["BLUE by name"]); }
    fake.pull("RED");
    assert_eq!(names(&places, start + Duration::from_secs(60)).len(), 1);
    fake.plug("RED", &at("1111"));
    assert_eq!(names(&places, start + Duration::from_secs(80)).len(), 2);
    places.let_go(Path::new(&at("1111")));
    assert_eq!(names(&places, start + Duration::from_secs(80)).len(), 1);
    places.take(fake.pick("RED"), true).unwrap();
    assert_eq!(names(&places, start + Duration::from_secs(80)).len(), 2);
}

#[test]
fn an_empty_folder_that_a_stick_leaves_behind_is_not_the_stick() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("RED", &at("1111"));
    let places = app(&fake, folder.path());
    places.take(fake.pick("RED"), true).unwrap();
    let start = Instant::now();
    assert_eq!(names(&places, start).len(), 1);
    // It still opens, and only the drive behind it is another one. A set written now would go into the iPad.
    fake.0.lock().unwrap().leaves_folder = vec![at("1111").into()];
    // As it probably is, and if iPadOS should have its folders for sticks on a part of the storage that the app is not on.
    for behind in [Some(inside()), Some(Drive { inside: false, ..inside() }), Some(Drive { inside: false, format: "msdos".into(), ..inside() }), None] {
        fake.0.lock().unwrap().behind = behind;
        assert!(fake.opens(Path::new(&at("1111"))));
        assert!(names(&places, start).is_empty());
    }
    fake.0.lock().unwrap().behind = Some(inside());
    assert!(places.take(fake.pick("RED"), true).unwrap_err().contains("on this iPad"));
    fake.0.lock().unwrap().leaves_folder.clear();
    assert_eq!(names(&places, start).len(), 1);
}

#[test]
fn a_permission_ends_only_after_the_next_one_has_begun() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("RED", &at("1111"));
    let places = app(&fake, folder.path());
    for _ in 0..5 {
        places.take(fake.pick("RED"), true).unwrap();
        assert_eq!(fake.held(), 1);
    }
    assert_eq!(fake.0.lock().unwrap().most_held, 2);
}

#[test]
fn a_stick_may_come_back_under_another_path() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.0.lock().unwrap().renews = true;
    fake.plug("RED", &at("1111"));
    let places = app(&fake, folder.path());
    places.take(fake.pick("RED"), true).unwrap();
    fake.pull("RED");
    fake.plug("RED", &at("2222"));
    let start = Instant::now();
    assert_eq!(places.drives_at(start)[0].mount_point, Path::new(&at("2222")));
    // The person had no patience and picked it, too.
    places.take(fake.pick("RED"), true).unwrap();
    assert_eq!((places.drives_at(start).len(), fake.held()), (1, 1));
    drop(places);
    let next = app(&fake, folder.path());
    next.reopen();
    assert_eq!(next.drives()[0].mount_point, Path::new(&at("2222")));
}

#[test]
fn a_folder_of_songs_is_found_again_like_a_stick() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.0.lock().unwrap().forgets = true;
    fake.plug("SONGS", "/private/var/mobile/Library/LiveFiles/com.apple.filesystems.smbclientd/9/Songs");
    let places = app(&fake, folder.path());
    places.take(fake.pick("SONGS"), false).unwrap();
    let start = Instant::now();
    fake.pull("SONGS");
    places.folders_at(start);
    assert_eq!(fake.asked(), ["SONGS"]);
    fake.plug("SONGS", "/private/var/mobile/Library/LiveFiles/com.apple.filesystems.smbclientd/9/Songs");
    for second in 1..8 { places.folders_at(start + Duration::from_secs(second)); }
    assert!(names(&places, start + Duration::from_secs(20)).is_empty());
    assert!(fake.asked().is_empty(), "the list of sticks asks for no folder");
    places.folders_at(start + Duration::from_secs(9));
    assert_eq!(fake.asked(), ["SONGS"]);
    places.folders_at(start + Duration::from_secs(30));
    assert_eq!((fake.asked().len(), fake.held()), (0, 1), "it is there again");
}

#[test]
fn a_server_that_is_gone_holds_up_no_stick() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("SONGS", "/private/var/mobile/Library/LiveFiles/com.apple.filesystems.smbclientd/9");
    fake.plug("RED", &at("1111"));
    let places = app(&fake, folder.path());
    places.take(fake.pick("SONGS"), false).unwrap();
    places.take(fake.pick("RED"), true).unwrap();
    let dead = |server: Option<&str>| fake.0.lock().unwrap().dead = server.map(Into::into);
    let start = Instant::now();
    dead(Some("SONGS"));
    std::thread::scope(|scope| {
        scope.spawn(|| places.folders_at(start));
        fake.wait_until_someone_waits();
        let begun = Instant::now();
        assert_eq!(names(&places, start), ["RED by name"]);
        places.let_go(Path::new(&at("1111")));
        places.take(fake.pick("RED"), true).unwrap();
        assert_eq!(names(&places, start), ["RED by name"]);
        assert!(begun.elapsed() < Duration::from_millis(500), "{:?}", begun.elapsed());
        dead(None);
    });
    drop(places);

    // The next start of the app, still far from the server.
    let next = app(&fake, folder.path());
    dead(Some("SONGS"));
    std::thread::scope(|scope| {
        scope.spawn(|| next.reopen());
        fake.wait_until_someone_waits();
        let begun = Instant::now();
        while names(&next, Instant::now()).is_empty() { assert!(begun.elapsed() < Duration::from_secs(1)); }
        dead(None);
    });
    assert_eq!(fake.held(), 2);
}

#[test]
fn a_stick_that_is_picked_while_the_app_looks_for_it_stays() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.0.lock().unwrap().renews = true;
    fake.plug("RED", &at("1111"));
    let places = app(&fake, folder.path());
    places.take(fake.pick("RED"), true).unwrap();
    let start = Instant::now();
    fake.0.lock().unwrap().dead = Some("RED".into());
    std::thread::scope(|scope| {
        scope.spawn(|| places.drives_at(start));
        fake.wait_until_someone_waits();
        // The answer to the question from before is about the old pick.
        let again = Pick { bookmark: Some(b"RED+".to_vec()), ..fake.pick("RED") };
        fake.0.lock().unwrap().dead = None;
        places.take(again, true).unwrap();
    });
    assert_eq!(names(&places, start), ["RED by name"]);
    assert_eq!(fake.held(), 1);
}

#[test]
fn only_a_whole_drive_is_taken_as_a_stick() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("RED", &at("1111"));
    fake.plug("SONGS", "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Songs");
    let places = app(&fake, folder.path());
    let folder_on_stick = Pick { path: format!("{}/Contents", at("1111")).into(), ..fake.pick("RED") };
    assert!(places.take(folder_on_stick, true).unwrap_err().contains("not a whole stick"));
    assert!(places.take(fake.pick("SONGS"), true).unwrap_err().contains("on this iPad"));
    assert_eq!((names(&places, Instant::now()).len(), fake.held()), (0, 0));
    // As a folder of songs both are fine, and a whole drive is listed as one.
    assert!(places.take(fake.pick("SONGS"), false).is_ok());
    assert!(places.has_folders() && places.drives().is_empty());
    places.take(fake.pick("RED"), false).unwrap();
    assert_eq!(names(&places, Instant::now()), ["RED by name"]);

    let stick = Path::new("/private/var/mobile/Library/LiveFiles/com.apple.filesystems.userfsd/1111");
    let good = drive(stick.to_str().unwrap());
    let says = |drive: Option<&Drive>| refusal(stick, drive).unwrap_or_default();
    assert_eq!(says(Some(&good)), "");
    // Under the other name of the same folder, and when iPadOS calls it something else.
    assert_eq!(refusal(stick.strip_prefix("/private").map(|path| Path::new("/").join(path)).unwrap().as_path(), Some(&good)), None);
    assert_eq!(says(Some(&Drive { root: "/somewhere".into(), ..good.clone() })), "");
    assert!(says(None).contains("plugged in"));
    let (server, far) = ("/private/var/mobile/Library/LiveFiles/com.apple.filesystems.smbclientd/1111", false);
    assert!(refusal(Path::new(server), Some(&Drive { local: far, ..drive(server) })).unwrap().contains("network"));
    // iPadOS may use other words for a stick than a Mac does.
    assert_eq!(says(Some(&Drive { local: far, format: "lifs".into(), ..good.clone() })), "");
    assert!(says(Some(&Drive { inside: true, ..good.clone() })).contains("on this iPad"));
    assert!(says(Some(&Drive { read_only: true, ..good.clone() })).contains("not write"));
    let format = |format: &str, pieces| Drive { format: format.into(), pieces, ..good.clone() }.format_name();
    assert_eq!([format("MSDOS", 70_000), format("msdos", 60_000), format("exfat", 1), format("ntfs", 1)], ["FAT32", "FAT", "exFAT", "ntfs"]);
}

#[test]
fn the_apps_own_folder_needs_no_permission_and_keeps_its_own_spelling() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    fake.plug("OWN", &format!("/private{HOME}/Documents/House"));
    let places = app(&fake, folder.path());
    assert_eq!(places.take(fake.pick("OWN"), false).unwrap(), Path::new(HOME).join("Documents/House"));
    assert_eq!(fake.held(), 0);
    assert!(!folder.path().join("app/places.json").exists());
    assert!(places.take(fake.pick("OWN"), true).unwrap_err().contains("on this iPad"));
    assert_eq!(places.own(Path::new("/private/var/mobile/Containers/Data/Application/AAAAB/x")), None);
}

#[test]
fn old_sticks_make_room_for_new_ones_and_songs_stay() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    let places = app(&fake, folder.path());
    fake.plug("SONGS", "/private/var/mobile/Music");
    places.take(fake.pick("SONGS"), false).unwrap();
    for number in 0..30 {
        let (name, path) = (format!("S{number}"), at(&format!("{number}")));
        fake.plug(&name, &path);
        places.take(fake.pick(&name), true).unwrap();
        fake.pull(&name);
        let _ = places.drives();
    }
    assert_eq!(kept(folder.path()), 21);
    assert!(places.has_folders());
    assert_eq!(fake.held(), 21);
}

#[test]
fn a_folder_that_is_there_is_never_let_go_for_another_one() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    let places = app(&fake, folder.path());
    fake.plug("RED", &at("1111"));
    places.take(fake.pick("RED"), true).unwrap();
    let choose = |name: &str, path: &str| { fake.plug(name, path); places.take(fake.pick(name), false) };
    for number in 0..100 { choose(&format!("F{number}"), &format!("/private/var/mobile/Music/{number}")).unwrap(); }
    assert!(choose("ONE MORE", "/private/var/mobile/Other").unwrap_err().contains("counts as one"));
    assert_eq!((kept(folder.path()), fake.held()), (101, 101));
    // A stick has room of its own, and one that is chosen again needs none.
    places.take(fake.pick("RED"), true).unwrap();
    choose("F7", "/private/var/mobile/Music/7").unwrap();
    assert_eq!((kept(folder.path()), fake.held()), (101, 101));
    // The folder above all of them stands for them. The other one is only called nearly the same.
    choose("NEARLY", "/private/var/mobile/Musi").unwrap_err();
    choose("ALL", "/var/mobile/Music").unwrap();
    assert_eq!((kept(folder.path()), fake.held()), (2, 2));
    choose("ONE MORE", "/private/var/mobile/Other").unwrap();
    assert_eq!(names(&places, Instant::now()), ["RED by name"]);
}

fn kept(folder: &Path) -> usize { std::fs::read_to_string(folder.join("app/places.json")).unwrap().matches("\"path\"").count() }

#[test]
fn a_damaged_list_is_an_empty_list() {
    let (fake, folder) = (Fake::default(), tempfile::tempdir().unwrap());
    std::fs::create_dir(folder.path().join("app")).unwrap();
    for text in ["", "[{", "[{\"path\":\"/x\"}]", "null"] {
        std::fs::write(folder.path().join("app/places.json"), text).unwrap();
        let places = app(&fake, folder.path());
        places.reopen();
        assert!(places.drives().is_empty());
        fake.plug("RED", &at("1111"));
        places.take(fake.pick("RED"), true).unwrap();
        assert_eq!(names(&app_after(&fake, folder.path()), Instant::now()), ["RED by name"]);
    }
}

fn app_after(fake: &Fake, folder: &Path) -> Places<Fake> {
    let places = app(fake, folder);
    places.reopen();
    places
}
