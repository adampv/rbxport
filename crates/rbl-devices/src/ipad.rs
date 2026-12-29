//! iPadOS shows an app only the drives a person has picked in Apple's dialog. The app remembers them, and tells this
//! module how to look for them (`src-tauri/src/mobile/places.rs`). Every place that asks for the connected drives gets
//! that answer.
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::Device;

/// The app's own memory of the picked drives.
pub trait Source: Send + Sync {
    fn drives(&self) -> Vec<Device>;
    /// Leaves a drive alone until it has been unplugged or picked again.
    fn let_go(&self, root: &Path);
}

static SOURCE: OnceLock<&'static dyn Source> = OnceLock::new();
/// Where the drives of the last look were, and which medium was there.
static SEEN: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Says whom to ask. The app does so once, when it starts; `false` when it had been done before.
pub fn set_source(source: &'static dyn Source) -> bool { SOURCE.set(source).is_ok() }

/// Keeps the iPad awake until it is dropped.
pub type Hold = Box<dyn Any + Send + Sync>;
static KEEP_AWAKE: OnceLock<Box<dyn Fn() -> Hold + Send + Sync>> = OnceLock::new();

/// Says how `awake::KeepAwake` works here. The app does so once, because this crate cannot talk to iPadOS itself.
pub fn on_keep_awake(hold: impl Fn() -> Hold + Send + Sync + 'static) { let _ = KEEP_AWAKE.set(Box::new(hold)); }
#[cfg_attr(not(target_os = "ios"), allow(dead_code, reason = "only an iPad asks this way"))]
pub(crate) fn keep_awake() -> Option<Hold> { KEEP_AWAKE.get().map(|hold| hold()) }

/// An app cannot eject. It can finish all writing and then leave the drive alone, and after that a person can pull it out.
#[cfg_attr(not(target_os = "ios"), allow(dead_code, reason = "only an iPad ejects this way"))]
pub(crate) fn let_go(root: &Path) -> std::io::Result<()> {
    rbl_core::durable::sync_dir(root)?;
    rbl_core::durable::settle(root);
    if let Some(source) = SOURCE.get() { source.let_go(root); }
    Ok(())
}

/// The drives that are plugged in now, with the space that is free now.
pub(crate) fn drives() -> Vec<Device> {
    let mut drives = SOURCE.get().map_or_else(Vec::new, |source| source.drives());
    drives.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let now: Vec<_> = drives.iter().map(|drive| (drive.mount_point.clone(), drive.volume_id.clone())).collect();
    for (root, _) in now.iter().filter(|drive| !seen.contains(drive)) {
        // Otherwise a drive whose very first save was cut can look unreadable, see that function.
        if let Err(error) = rbl_core::durable::clear_the_first_folders(root) {
            tracing::warn!(%error, "could not look for folders that were cut");
        }
    }
    *seen = now;
    drives
}

#[cfg(target_os = "ios")]
pub(crate) fn devices_from(_disks: &sysinfo::Disks) -> Vec<Device> {
    drives()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Two { roots: [PathBuf; 2], left: Mutex<Vec<PathBuf>> }
    impl Source for Two {
        fn drives(&self) -> Vec<Device> {
            let left = self.left.lock().unwrap();
            self.roots.iter().filter(|root| root.is_dir() && !left.contains(root)).map(|root| Device {
                name: "STICK".into(), mount_point: root.clone(), total_bytes: 2, free_bytes: 1, file_system: "msdos".into(), removable: true,
                volume_id: crate::volume_id(root),
            }).collect()
        }
        fn let_go(&self, root: &Path) { self.left.lock().unwrap().push(root.to_owned()); }
    }

    /// One test, because the process has one list.
    #[test]
    fn a_drive_is_mended_when_it_comes_and_left_alone_while_it_stays() {
        let place = tempfile::tempdir().unwrap();
        let [first, second] = ["B", "A"].map(|name| place.path().join(name));
        let source = Box::leak(Box::new(Two { roots: [first.clone(), second.clone()], left: Mutex::default() }));
        assert_eq!(drives(), []);
        assert!(set_source(source));
        assert!(!set_source(source));
        assert_eq!(drives(), []);

        let cut = |root: &PathBuf| std::fs::write(root.join("Contents"), b"").unwrap();
        std::fs::create_dir(&first).unwrap();
        cut(&first);
        assert_eq!(drives().len(), 1);
        assert!(!first.join("Contents").exists(), "an empty file in the way of the library was left");
        // It may be in use from now on.
        cut(&first);
        std::fs::create_dir(&second).unwrap();
        cut(&second);
        let names: Vec<_> = drives().into_iter().map(|drive| drive.mount_point).collect();
        assert_eq!(names, [second.clone(), first.clone()]);
        assert!(first.join("Contents").exists() && !second.join("Contents").exists());
        // Pulled out and plugged in again.
        std::fs::rename(&first, place.path().join("elsewhere")).unwrap();
        assert_eq!(drives().len(), 1);
        std::fs::rename(place.path().join("elsewhere"), &first).unwrap();
        assert_eq!(drives().len(), 2);
        assert!(!first.join("Contents").exists());

        let_go(&first).unwrap();
        assert_eq!(source.left.lock().unwrap().as_slice(), std::slice::from_ref(&first));
        assert_eq!(drives().into_iter().map(|drive| drive.mount_point).collect::<Vec<_>>(), [second]);
        std::fs::remove_dir_all(&first).unwrap();
        assert!(let_go(&first).is_err(), "nobody may pull out a drive that did not answer");
        assert_eq!(source.left.lock().unwrap().len(), 1);
    }
}
