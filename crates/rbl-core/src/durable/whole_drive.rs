//! The last step of a save: the drive is no longer marked as in use.
//!
//! Every file and folder of a save is flushed on its own. But Apple's FAT driver also sets a mark on the stick at the
//! first change, and takes it off only when it is asked to sync the whole drive. A Mac keeps the clean mark back until
//! the stick is ejected; an iPad, where nobody can eject, writes both at once [OBS `synchronizeWithFlags` in
//! `FATVolume.m`, `setDirtyBitValue` in `FATManager.m`, msdosfs-788.100.31]. The next computer checks a stick that is
//! still marked before it lets anyone write on it.
#![cfg_attr(target_os = "ios", allow(unsafe_code, reason = "Apple's call has no safe form"))]
use std::io::Result;
use std::path::Path;

/// Asks for that and waits for it. A drive that says no has all files of the save all the same.
pub fn settle(root: &Path) {
    if let Err(_refused) = sync_drive(root) {
        // Also asks every drive, but does not wait, and nothing can refuse it.
        #[cfg(target_os = "ios")]
        rustix::fs::sync();
    }
}

/// The same with the system's answer.
#[cfg(target_os = "ios")]
pub fn sync_drive(root: &Path) -> Result<()> {
    use std::ffi::{c_char, c_int, CString};
    use std::os::unix::ffi::OsStrExt;
    // Both from Apple's unistd.h: down to the medium, and wait for it.
    const FULLSYNC: c_int = 1;
    const WAIT: c_int = 2;
    extern "C" {
        /// Gives an error number, and 0 for none.
        fn sync_volume_np(path: *const c_char, flags: c_int) -> c_int;
    }
    let path = CString::new(root.as_os_str().as_bytes())?;
    // SAFETY: the path ends with a zero and outlives the call.
    match unsafe { sync_volume_np(path.as_ptr(), FULLSYNC | WAIT) } {
        0 => Ok(()),
        error => Err(std::io::Error::from_raw_os_error(error)),
    }
}

/// Elsewhere the drive is ejected, and that does it.
#[cfg(not(target_os = "ios"))]
#[allow(clippy::unnecessary_wraps, clippy::missing_const_for_fn, reason = "an iPad can say no")]
pub fn sync_drive(_root: &Path) -> Result<()> { Ok(()) }
