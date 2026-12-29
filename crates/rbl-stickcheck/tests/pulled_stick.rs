//! Pulls a stick out of a Mac in the middle of a save, again and again, and plugs it back in.
//!
//! The stick is a FAT32 disk image, so Apple's own driver writes it and Apple's own check mends it. While an export
//! changes the library on it, the test copies the image over and over. Each copy holds what a stick would hold if it
//! had been pulled at that moment, and every one of them has to come back: the app finishes or undoes the save, a
//! player can play everything the library lists, and the next save works.
//!
//! A Mac can erase the old name of a file before it writes the new one, and no program finds a file without a name.
//! Then the app has to say which one is lost, and the next save has to bring it back.
//!
//! What this cannot show: a stick that says data is written before it is, and iPadOS itself. Its driver comes from
//! the same source, but writes some things at once that a Mac writes a little later.
//!
//!     cargo test -p rbl-stickcheck --test pulled_stick -- --ignored --nocapture
//!
//! `STICKS` can name the folder for the images, such as one on a disk in memory, where this takes less time.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::print_stdout, clippy::print_stderr)]

mod common;

use common::{codes, cues, playlist, tracks, wav};
use rbl_export::{ExportOptions, SourceTrack, SyncSource};
use rbl_stickcheck::{check_stick, Level, Options, Report};
use std::{
    path::{Path, PathBuf}, process::Command, thread::sleep, time::{Duration, Instant},
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Mutex},
};

/// How many different moments of the swap are looked at, and a third as many before and after it, if there is time.
const MOMENTS: usize = 60;
/// Sticks plugged in at the same time.
const PORTS: usize = 3;
/// No further moment is looked at after this. One of GitHub's Macs looked at twenty in fifty minutes, but GitHub stops
/// all jobs of a fork that uses its machines too much (docs/ipad/building.md).
const ENOUGH: Duration = Duration::from_secs(30 * 60);

fn run(command: &mut Command) -> Result<String, String> {
    let done = command.output().unwrap_or_else(|error| panic!("{command:?}: {error}"));
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    if done.status.success() { return Ok(said); }
    Err(format!("{command:?}: {said}{}", String::from_utf8_lossy(&done.stderr)))
}

/// A stick while it is plugged in. Ejected when dropped.
struct Plugged { device: String, place: tempfile::TempDir }

impl Plugged {
    /// Tries again when the Mac does not open a stick at once, and says so: the machine may only be too busy.
    fn new(image: &Path, how: &[&str]) -> Result<Self, String> {
        let mut said = String::new();
        for wait in [0, 5, 20, 60] {
            sleep(Duration::from_secs(wait));
            match Self::once(image, how) {
                Ok(stick) => {
                    if wait > 0 { println!("{} opened only on another try, {wait} s later: {said}", image.display()); }
                    return Ok(stick);
                }
                Err(error) => said = error,
            }
        }
        Err(said)
    }
    fn once(image: &Path, how: &[&str]) -> Result<Self, String> {
        let place = tempfile::tempdir().unwrap();
        let said = run(Command::new("hdiutil").args(["attach", "-nobrowse", "-mountpoint"]).arg(place.path()).args(how).arg(image))?;
        let device = said.split_whitespace().find(|word| word.starts_with("/dev/disk")).ok_or(said.clone())?.to_owned();
        Ok(Self { device, place })
    }
    fn root(&self) -> &Path { self.place.path() }
}

impl Drop for Plugged {
    fn drop(&mut self) {
        for force in [&[][..], &["-force"], &["-force"], &["-force"]] {
            if run(Command::new("hdiutil").arg("detach").arg(&self.device).args(force)).is_ok() { return; }
            sleep(Duration::from_secs(1));
        }
        eprintln!("{} could not be ejected", self.device);
    }
}

/// What Disk Utility's First Aid does.
fn first_aid(image: &Path) -> Result<String, String> {
    unopened(image, |disk| run(Command::new("/sbin/fsck_msdos").arg("-y").arg(disk.replace("/dev/", "/dev/r"))))?
}

/// What Apple's check finds on a stick that the Mac did not open, and whether it opens when asked by hand.
fn second_opinion(image: &Path) -> String {
    format!("{:?}", unopened(image, |disk| {
        let found = run(Command::new("/sbin/fsck_msdos").arg("-n").arg(disk.replace("/dev/", "/dev/r")));
        (found, run(Command::new("diskutil").args(["mount", disk])))
    }))
}

/// Does something with the disk of a stick that the Mac was not asked to open.
fn unopened<T>(image: &Path, what: impl FnOnce(&str) -> T) -> Result<T, String> {
    let said = run(Command::new("hdiutil").args(["attach", "-nomount"]).arg(image))?;
    let devices: Vec<_> = said.split_whitespace().filter(|word| word.starts_with("/dev/disk")).collect();
    let done = what(devices.last().unwrap());
    run(Command::new("hdiutil").args(["detach", devices[0]]))?;
    Ok(done)
}

/// Twenty-five songs. The second library leaves three of them out, has five new ones, and a new recording, new
/// cues and a new artist, which moves the file, for two each.
fn library(folder: &Path, second: bool) -> Vec<SourceTrack> {
    std::fs::create_dir_all(folder).unwrap();
    let names: Vec<_> = (0..30).map(|n| format!("A song with a rather long name, number {n}.wav")).collect();
    let songs: Vec<_> = (0..).zip(&names).map(|(n, name)| (name.as_str(), wav(if second && (3..5).contains(&n) { 2 } else { 1 }))).collect();
    let mut library = tracks(folder, &songs, &cues()[..3]);
    for (n, track) in library.iter_mut().enumerate() {
        track.artist = format!("Artist {}", n % 7);
        track.duration_sec = if second && (3..5).contains(&n) { 2 } else { 1 };
        if second && (5..7).contains(&n) { track.cues = Some(cues()[1..4].to_vec()); }
        if second && (7..9).contains(&n) { track.artist = "Somebody else".into(); }
    }
    if second { library.split_off(3) } else { library.truncate(25); library }
}

fn save(stick: &Path, tracks: &[SourceTrack]) -> Result<(), String> {
    let volume = rbl_core::durable::VolumeIdentity::capture(stick).map_err(|error| error.to_string())?;
    let sync = SyncSource { db_id: 4242, ..SyncSource::default() };
    let options = ExportOptions { sync: Some(&sync), expected_volume: Some(&volume), ..ExportOptions::default() };
    let report = rbl_export::export_with_options(stick, tracks, &[playlist(tracks)], &[], &options, &mut |_| {}).map_err(|error| error.to_string())?;
    if report.verified && report.failed.is_empty() && report.skipped.is_empty() { Ok(()) } else { Err(format!("{report:?}")) }
}

fn check(stick: &Path) -> Report {
    check_stick(stick, &Options { workers: 1, ..Options::default() }, &mut |_| true)
}

/// Copies `image` until `done`, as fast as it can while the swap goes on, and says of each copy whether it did.
fn pull(image: &Path, stick: &Path, album: &Path, done: &AtomicBool) -> Vec<(bool, PathBuf)> {
    let mut pulled = Vec::new();
    while !done.load(Ordering::Relaxed) {
        let copy = album.join(format!("{}.dmg", pulled.len()));
        let swapping = stick.join(".rbxport-publication/publication.json").exists();
        std::fs::copy(image, &copy).unwrap(); // Takes no time and no room on APFS.
        pulled.push((swapping, copy));
        if !swapping { sleep(Duration::from_millis(10)); }
    }
    pulled
}

/// What became of a stick that was pulled.
#[derive(Default)]
struct Fate {
    /// Whether a player would play everything, had nobody plugged the stick in again. `None`: could not be looked at.
    played: Option<bool>,
    /// Whether the app would refuse it without this fork's record of both versions of every file.
    refused_before: bool,
    mended_by_hand: bool,
    new_library: bool,
    /// What the app said was lost.
    lost: Option<String>,
    /// Whether the library lists something that is lost, until the next save.
    incomplete: bool,
    trouble: Vec<String>,
}

impl Fate {
    fn in_words(&self) -> String {
        let library = if self.new_library { "the new library" } else { "the previous library" };
        match (self.trouble.as_slice(), &self.lost) {
            ([], None) => format!("whole again with {library}"),
            ([], Some(said)) => format!("{library}: {said}"),
            (trouble, _) => format!("TROUBLE: {trouble:?}"),
        }
    }
}

/// Plugs a pulled stick in again. Says whether the Mac asked for First Aid first.
fn plug_in_again(image: &Path) -> Result<(Plugged, bool), String> {
    if let Ok(stick) = Plugged::new(image, &[]) { return Ok((stick, false)); }
    let mended = first_aid(image)?;
    let stick = Plugged::new(image, &[]).map_err(|error| format!("{error} after First Aid, which said: {mended}"))?;
    Ok((stick, true))
}

fn look(image: &Path, second: &[SourceTrack]) -> Result<Fate, String> {
    let mut fate = Fate::default();
    if let Ok(stick) = Plugged::new(image, &["-readonly"]) {
        // The export's own record is ahead of the libraries now, so what differs from it says nothing.
        let silent = ["missing-song", "empty", "cut-off", "damaged", "not-music", "unreadable", "missing-library", "damaged-library"];
        fate.played = Some(!codes(&check(stick.root()), Level::Error).iter().any(|code| silent.contains(code)));
    }
    let twin = image.with_extension("twin.dmg");
    std::fs::copy(image, &twin).unwrap();
    let (stick, _) = plug_in_again(&twin)?;
    let _ = std::fs::remove_file(stick.root().join(".rbxport-publication/.versions.json"));
    fate.refused_before = rbl_export::recover(stick.root()).is_err();
    drop(stick);
    std::fs::remove_file(twin).unwrap();

    let (stick, by_hand) = plug_in_again(image)?;
    fate.mended_by_hand = by_hand;
    if let Err(error) = rbl_export::recover(stick.root()) {
        let said = error.to_string();
        if said.contains(" lost ") && said.ends_with("Save to this device again.") { fate.lost = Some(said); }
        else { fate.trouble.push(format!("the app does not finish the save: {said}")); }
    }
    drop(stick);

    // Read again from the drive, not from the memory of the Mac.
    let stick = Plugged::new(image, &[]).map_err(|error| format!("after the app: {error}"))?;
    let report = check(stick.root());
    fate.new_library = report.songs == second.len();
    // The work folder of an export that had not started to swap stays until the next save.
    let faults: Vec<_> = report.problems.iter().filter(|p| p.level == Level::Error && p.code != "stopped-export").collect();
    fate.incomplete = fate.lost.as_ref().is_some_and(|said| said.contains("is not complete"));
    if !faults.is_empty() && !fate.incomplete { fate.trouble.push(format!("after the app: {faults:?}")); }
    if let Err(error) = save(stick.root(), second) { fate.trouble.push(format!("the next save fails: {error}")); }
    drop(stick);

    let stick = Plugged::new(image, &[]).map_err(|error| format!("after the next save: {error}"))?;
    let report = check(stick.root());
    let faults: Vec<_> = report.problems.iter().filter(|p| p.level == Level::Error).collect();
    if !faults.is_empty() || report.songs != second.len() { fate.trouble.push(format!("after the next save: {} songs, {faults:?}", report.songs)); }
    Ok(fate)
}

/// At most `most` of them, evenly spread, so that every part of the save is looked at.
fn some<T>(moments: Vec<T>, most: usize) -> Vec<T> {
    let step = moments.len().div_ceil(most).max(1);
    moments.into_iter().step_by(step).collect()
}

#[test]
#[ignore = "needs a Mac, a few gigabytes and half an hour"]
fn a_pulled_stick_always_comes_back() {
    // Only the images: a Mac opens a stick at a folder that belongs to the user, and a disk in memory has no owners.
    let work = std::env::var_os("STICKS").map_or_else(tempfile::tempdir, tempfile::tempdir_in).unwrap();
    let (first, second) = (library(&work.path().join("first"), false), library(&work.path().join("second"), true));
    let base = work.path().join("base.dmg");
    run(Command::new("hdiutil").args(["create", "-size", "300m", "-layout", "MBRSPUD", "-fs", "MS-DOS FAT32", "-volname", "STICK"]).arg(&base)).unwrap();
    let stick = Plugged::new(&base, &[]).unwrap();
    println!("{}", run(Command::new("mount").arg("-v")).unwrap_or_default().lines().filter(|line| line.contains(&stick.device)).collect::<String>());
    save(stick.root(), &first).unwrap();
    drop(stick);
    sleep(Duration::from_secs(3)); // FAT counts in steps of two seconds.

    // Which moments one save shows is up to chance, so it is repeated until there are enough.
    let (mut swap, mut rest) = (Vec::new(), Vec::new());
    let (mut seen, mut copies) = (std::collections::HashSet::new(), 0);
    let start = Instant::now();
    for round in 0..12 {
        if swap.len() >= MOMENTS { break; }
        let (image, album) = (work.path().join("stick.dmg"), work.path().join(format!("round-{round}")));
        std::fs::create_dir(&album).unwrap();
        std::fs::copy(&base, &image).unwrap();
        let stick = Plugged::new(&image, &[]).unwrap();
        let done = AtomicBool::new(false);
        let pulled = std::thread::scope(|scope| {
            let camera = scope.spawn(|| pull(&image, stick.root(), &album, &done));
            let saved = save(stick.root(), &second);
            done.store(true, Ordering::Relaxed);
            let pulled = camera.join().unwrap();
            saved.unwrap();
            pulled
        });
        drop(stick);
        copies += pulled.len();
        let (during, around): (Vec<_>, Vec<_>) = pulled.into_iter().partition(|(swapping, _)| *swapping);
        rest.extend(around.into_iter().map(|(_, copy)| copy));
        for (_, copy) in some(during, 4 * MOMENTS) {
            let sum = blake3::Hasher::new().update_reader(std::fs::File::open(&copy).unwrap()).unwrap().finalize();
            if seen.insert(sum) { swap.push(copy); }
        }
        println!("Save {}: {copies} copies so far, {} different ones during the swap, after {:?}", round + 1, swap.len(), start.elapsed());
    }
    assert!(swap.len() >= 20, "too few moments to say anything");

    let mut moments: Vec<_> = some(swap, MOMENTS).into_iter().map(|copy| (true, copy))
        .chain(some(rest, MOMENTS / 3).into_iter().map(|copy| (false, copy))).enumerate().collect();
    moments.sort_by_key(|(number, _)| number.reverse_bits()); // Evenly spread, however many there is time for.
    let (next, fates, started) = (AtomicUsize::new(0), Mutex::new(Vec::new()), Instant::now());
    let one = || moments.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| started.elapsed() < ENOUGH);
    std::thread::scope(|scope| {
        for _ in 0..PORTS {
            scope.spawn(|| while let Some((number, (swapping, copy))) = one() {
                let plugged = Instant::now();
                let fate = look(copy, &second).unwrap_or_else(|error| Fate { trouble: vec![error, second_opinion(copy)], ..Fate::default() });
                let mut fates = fates.lock().unwrap();
                println!("{} of {}, after {:?}, in {:?}: moment {number}, {}", fates.len() + 1, moments.len(), started.elapsed(), plugged.elapsed(), fate.in_words());
                fates.push((*swapping, fate));
            });
        }
    });
    let fates = fates.into_inner().unwrap();
    if fates.len() < moments.len() { println!("Time is up: {} moments were not looked at.", moments.len() - fates.len()); }
    for (when, during) in [("during the swap", true), ("before and after it", false)] {
        let count = |what: &dyn Fn(&Fate) -> bool| fates.iter().filter(|(swapping, fate)| *swapping == during && what(fate)).count();
        println!("Pulled {when}: {} times", count(&|_| true));
        println!("  straight into a player: everything plays {}, something is silent {}, not looked at {}", count(&|f| f.played == Some(true)), count(&|f| f.played == Some(false)), count(&|f| f.played.is_none()));
        println!("  back into the app without this fork's repair: refused {}", count(&|f| f.refused_before));
        if during && count(&|f| f.refused_before) == 0 { println!("    so none of them was pulled inside a move, and this run says nothing about those"); }
        println!("  back into the app: whole again {}, in trouble {}", count(&|f| f.trouble.is_empty() && !f.incomplete), count(&|f| !f.trouble.is_empty()));
        println!("    not whole before the next save, and the app says so {}", count(&|f| f.trouble.is_empty() && f.incomplete));
        println!("    a file had lost its name {}", count(&|f| f.lost.is_some()));
        println!("    with the new library {}, with the previous one {}", count(&|f| f.new_library), count(&|f| !f.new_library));
        println!("    only after First Aid {}", count(&|f| f.mended_by_hand));
    }
    println!("All of that took {:?}", start.elapsed());
    let lost = fates.iter().filter(|(_, fate)| !fate.trouble.is_empty()).count();
    assert_eq!(lost, 0, "of {} pulled sticks", fates.len());
}
