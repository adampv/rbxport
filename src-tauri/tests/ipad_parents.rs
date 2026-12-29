//! A stick whose parent folders the system does not talk about. The test plays that system.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic, unsafe_code, dead_code)]
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "../src/mobile/parents.rs"]
mod parents;

/// An iPadOS that says "not permitted" about some folders, but opens what lies below them.
mod pretend {
    use std::ffi::{c_char, c_int, CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::RwLock;

    pub static HIDDEN: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

    fn asked(path: *const c_char) -> PathBuf {
        if path.is_null() { return PathBuf::new(); }
        Path::new(OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes())).to_owned()
    }
    /// Meets every folder on the way.
    pub unsafe fn realpath(path: *const c_char, out: *mut c_char) -> *mut c_char {
        let hidden = HIDDEN.read().unwrap().iter().any(|hidden| asked(path).starts_with(hidden));
        if hidden { super::parents::set_errno(libc::EPERM); return std::ptr::null_mut(); }
        unsafe { super::parents::next_realpath(path, out) }
    }
    /// Asks about one.
    pub unsafe extern "C" fn lstat(path: *const c_char, out: *mut libc::stat) -> c_int {
        if HIDDEN.read().unwrap().contains(&asked(path)) { super::parents::set_errno(libc::EPERM); return -1; }
        unsafe { libc::lstat(path, out) }
    }
    /// SQLite on this iPadOS, without any help.
    pub fn give_to_sqlite() {
        unsafe {
            let files = rusqlite::ffi::sqlite3_vfs_find(std::ptr::null());
            let ours: unsafe extern "C" fn(*const c_char, *mut libc::stat) -> c_int = lstat;
            (*files).xSetSystemCall.unwrap()(files, c"lstat".as_ptr(), Some(std::mem::transmute::<unsafe extern "C" fn(*const c_char, *mut libc::stat) -> c_int, unsafe extern "C" fn()>(ours)));
        }
    }
}

use rusqlite::Connection;
use std::io::ErrorKind;
use std::path::PathBuf;

/// One test, because all of this belongs to the whole process.
#[test]
fn full_paths_and_databases_work_below_hidden_folders() {
    let place = tempfile::tempdir().unwrap();
    let top = std::fs::canonicalize(place.path()).unwrap();
    let stick = top.join("userfsd/1111");
    std::fs::create_dir_all(stick.join("PIONEER/rekordbox")).unwrap();
    std::fs::write(stick.join("PIONEER/song.wav"), b"song").unwrap();
    std::os::unix::fs::symlink(stick.join("PIONEER"), stick.join("link")).unwrap();
    let database = stick.join("PIONEER/rekordbox/exportLibrary.db");
    let use_it = || -> rusqlite::Result<i64> {
        let connection = Connection::open(&database)?;
        connection.execute_batch("PRAGMA journal_mode=DELETE; CREATE TABLE IF NOT EXISTS t(x); INSERT INTO t VALUES (1);")?;
        connection.query_row("SELECT count(*) FROM t", [], |row| row.get(0))
    };
    let song = stick.join("PIONEER/song.wav");

    // With nothing hidden, all is as if the stand-ins were not there.
    assert_eq!(stick.join("link/../PIONEER/./song.wav").canonicalize().unwrap(), song);
    assert_eq!(stick.join("nothing").canonicalize().unwrap_err().kind(), ErrorKind::NotFound);
    assert_eq!(use_it().unwrap(), 1);
    assert_eq!(parents::helped(), (0, 0));

    let hide = |folders: &[PathBuf]| *pretend::HIDDEN.write().unwrap() = folders.to_vec();
    hide(&[top.clone(), top.join("userfsd")]);
    pretend::give_to_sqlite();
    // This is what would stop every export.
    assert!(use_it().unwrap_err().to_string().contains("unable to open"));
    assert!(parents::help_sqlite());
    assert_eq!(use_it().unwrap(), 2);
    assert_eq!(parents::helped().1, 2, "two folders are hidden");

    // Through Rust's own function, for a file, a folder, a link and something that is not there.
    assert_eq!(song.canonicalize().unwrap(), song);
    assert_eq!(stick.canonicalize().unwrap(), stick);
    assert_eq!(stick.join("link/song.wav").canonicalize().unwrap(), song);
    assert_eq!(parents::helped().0, 3);
    assert_eq!(stick.join("nothing").canonicalize().unwrap_err().raw_os_error(), Some(libc::EPERM), "the system's answer stays");
    // C callers may bring their own room for the answer.
    let mut room = [0_i8; libc::PATH_MAX as usize];
    let path = std::ffi::CString::new(song.to_str().unwrap()).unwrap();
    let answer = unsafe { parents::realpath(path.as_ptr(), room.as_mut_ptr().cast()) };
    assert_eq!(answer.cast::<i8>(), room.as_mut_ptr());
    assert_eq!(unsafe { std::ffi::CStr::from_ptr(answer) }.to_str().unwrap(), song.to_str().unwrap());
    assert!(unsafe { parents::realpath(std::ptr::null(), std::ptr::null_mut()) }.is_null());

    hide(&[]);
    assert_eq!(use_it().unwrap(), 3);
    assert_eq!(song.canonicalize().unwrap(), song);
    assert_eq!(parents::helped(), (4, 2));
}
