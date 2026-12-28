//! iPadOS shows an app only the drives a person has picked in the Files dialog, so that dialog keeps
//! this list, and every place that asks for the connected drives reads it.
use std::sync::{PoisonError, RwLock};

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
