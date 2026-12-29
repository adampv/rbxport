//! Paths on a stick, in case iPadOS hides the folders above it.
//!
//! An app may use a folder that a person has picked. Whether it may also ask about the folders above that one is not
//! written down anywhere. Two calls ask about every one of them: `realpath`, which is behind Rust's `canonicalize` and
//! tells the stick writer that a file really lies on the stick, and `lstat` in SQLite, which opens no database when it
//! fails. A "no" would stop every export. So both have a second way here, which is used only after iPadOS has said no.
//! The test screen counts how often that happens. If it never does, and "full path of a file" works there all the same,
//! this file can go.
#![allow(unsafe_code, reason = "stands in for two functions of the system, and calls them")]
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

// The test puts an iPadOS in between that says no.
#[cfg(test)]
use crate::pretend::{lstat as system_lstat, realpath as system_realpath};
#[cfg(not(test))]
use {libc::lstat as system_lstat, next_realpath as system_realpath};

const LONGEST: usize = libc::PATH_MAX as usize;

/// What Rust calls the system's `realpath`. On Apple's systems that is not its plain name.
const REALPATH: &CStr = if cfg!(target_vendor = "apple") { c"realpath$DARWIN_EXTSN" } else { c"realpath" };

static FULL_PATHS: AtomicU32 = AtomicU32::new(0);
static FOLDERS: AtomicU32 = AtomicU32::new(0);

/// How often the second way was needed: for full paths, and for folders above a database.
pub fn helped() -> (u32, u32) { (FULL_PATHS.load(Relaxed), FOLDERS.load(Relaxed)) }

/// Every `canonicalize` in the app ends up here and not in the system's function of this name, because an app's own
/// functions come first when it is put together. The system's frameworks keep using theirs.
///
/// # Safety
/// As for the system's `realpath`: `path` is null or a C string, and `out` is null or has room for `PATH_MAX` bytes.
#[cfg_attr(target_vendor = "apple", export_name = "realpath$DARWIN_EXTSN")]
#[cfg_attr(not(target_vendor = "apple"), no_mangle)]
pub unsafe extern "C" fn realpath(path: *const c_char, out: *mut c_char) -> *mut c_char {
    // SAFETY: passes on what the caller vouches for.
    let answer = unsafe { system_realpath(path, out) };
    if !answer.is_null() || path.is_null() || !refused() { return answer; }
    let error = errno();
    let mut found = [0_u8; LONGEST];
    // SAFETY: `path` is a C string, `found` ends with a zero, and `out` has room for all of it.
    unsafe {
        if !by_handle(path, &mut found) { set_errno(error); return std::ptr::null_mut(); }
        FULL_PATHS.fetch_add(1, Relaxed);
        if out.is_null() { return libc::strdup(found.as_ptr().cast()); }
        std::ptr::copy_nonoverlapping(found.as_ptr().cast(), out, LONGEST);
    }
    out
}

/// The system's `realpath`, which stands behind the one above.
///
/// # Safety
/// The same as for that one.
pub unsafe fn next_realpath(path: *const c_char, out: *mut c_char) -> *mut c_char {
    type RealPath = unsafe extern "C" fn(*const c_char, *mut c_char) -> *mut c_char;
    static NEXT: OnceLock<Option<RealPath>> = OnceLock::new();
    // SAFETY: the name is a C string, and what the system finds under it is a function of this shape.
    let next = *NEXT.get_or_init(|| unsafe {
        let found = libc::dlsym(libc::RTLD_NEXT, REALPATH.as_ptr());
        (!found.is_null()).then(|| std::mem::transmute::<*mut c_void, RealPath>(found))
    });
    // Without it there is only the second way.
    let Some(next) = next else { set_errno(libc::EPERM); return std::ptr::null_mut() };
    // SAFETY: passes on what the caller vouches for.
    unsafe { next(path, out) }
}

/// The path of an open file. The system knows it without asking about the folders above.
///
/// # Safety
/// `path` is a C string.
unsafe fn by_handle(path: *const c_char, found: &mut [u8; LONGEST]) -> bool {
    // SAFETY: the buffer is as long as the calls are told, and the handle is closed at the end.
    unsafe {
        let file = libc::open(path, libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NONBLOCK);
        if file < 0 { return false; }
        #[cfg(target_vendor = "apple")]
        let got = libc::fcntl(file, libc::F_GETPATH, found.as_mut_ptr()) == 0;
        #[cfg(not(target_vendor = "apple"))]
        let got = std::ffi::CString::new(format!("/proc/self/fd/{file}"))
            .is_ok_and(|link| libc::readlink(link.as_ptr(), found.as_mut_ptr().cast(), LONGEST - 1) > 0);
        libc::close(file);
        got && found[0] == b'/'
    }
}

/// SQLite looks at every folder above a database, only to see whether it is a link. There are none on the way to a
/// stick, so a folder that iPadOS does not talk about counts as a plain one. Whether the app may open the database is
/// decided when it does.
unsafe extern "C" fn lstat(path: *const c_char, out: *mut libc::stat) -> c_int {
    // SAFETY: SQLite calls this as it calls the system's.
    unsafe {
        let answer = system_lstat(path, out);
        if answer == 0 || !refused() { return answer; }
        FOLDERS.fetch_add(1, Relaxed);
        out.write_bytes(0, 1);
        (*out).st_mode = libc::S_IFDIR | 0o755;
    }
    0
}

/// Has to run before the first database is opened. Says whether SQLite took it.
pub fn help_sqlite() -> bool {
    use rusqlite::ffi;
    type Look = unsafe extern "C" fn(*const c_char, *mut libc::stat) -> c_int;
    // SAFETY: this is SQLite's own way to replace a call to the system, and the new function has the old one's shape.
    unsafe {
        let files = ffi::sqlite3_vfs_find(std::ptr::null());
        if files.is_null() { return false; }
        let Some(replace) = (*files).xSetSystemCall else { return false };
        replace(files, c"lstat".as_ptr(), Some(std::mem::transmute::<Look, unsafe extern "C" fn()>(lstat))) == ffi::SQLITE_OK
    }
}

fn errno() -> c_int { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) }

fn refused() -> bool { matches!(errno(), libc::EPERM | libc::EACCES) }

pub fn set_errno(error: c_int) {
    // SAFETY: each thread may write its own error number.
    #[cfg(target_vendor = "apple")]
    unsafe { *libc::__error() = error; }
    #[cfg(not(target_vendor = "apple"))]
    unsafe { *libc::__errno_location() = error; }
}
