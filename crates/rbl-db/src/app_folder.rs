//! The app's own folder on an iPad. Its path changes with every app update, so the library stores a
//! fixed stand-in and the existing drive substitution swaps it, when reading and when writing.
use std::sync::RwLock;

pub const STAND_IN: &str = "/rbxport-ipad/";
static CURRENT: RwLock<Option<String>> = RwLock::new(None);

pub fn current() -> Option<String> {
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

pub fn set(folder: Option<String>) {
    *CURRENT.write().unwrap_or_else(std::sync::PoisonError::into_inner) = folder;
}
