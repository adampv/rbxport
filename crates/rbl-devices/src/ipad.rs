//! iPadOS shows an app only the drives a person has picked in the Files dialog, so that dialog keeps
//! this list, and every place that asks for the connected drives reads it.
use std::any::Any;
use std::sync::{OnceLock, PoisonError, RwLock};

use crate::Device;

static PICKED: RwLock<Vec<Device>> = RwLock::new(Vec::new());

/// Replaces the list, whenever a drive is picked, let go of or unplugged.
pub fn set_drives(mut drives: Vec<Device>) {
    drives.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    for drive in &drives {
        // Otherwise a drive whose very first save was cut can look unreadable, see that function.
        if let Err(error) = rbl_core::durable::clear_the_first_folders(&drive.mount_point) {
            tracing::warn!(%error, "could not look for folders that were cut");
        }
    }
    *PICKED.write().unwrap_or_else(PoisonError::into_inner) = drives;
}

pub(crate) fn devices_from(_disks: &sysinfo::Disks) -> Vec<Device> {
    PICKED.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Dropping it ends the request.
pub type Hold = Box<dyn Any + Send + Sync>;
static KEEP_AWAKE: OnceLock<fn(&str) -> Hold> = OnceLock::new();

/// What `awake::KeepAwake` does here. The app sets it once, because this crate cannot talk to iPadOS itself.
pub fn on_keep_awake(hold: fn(&str) -> Hold) { let _ = KEEP_AWAKE.set(hold); }
pub(crate) fn keep_awake(reason: &str) -> Option<Hold> { KEEP_AWAKE.get().map(|hold| hold(reason)) }
