//! Everything the iPad build adds to the shell. Desktop builds never compile it.
mod awake;
pub mod compat;
mod copies;
pub mod dialogs;
mod files;
mod parents;
mod places;
mod screen;
pub mod test_screen;
mod trial;

/// Runs once, before the library is opened.
pub fn start(app: &tauri::AppHandle) {
    screen::keep_clear(app);
    awake::install(app);
    dialogs::start(app);
}

// Rubber Band calculates with Apple's Accelerate library. Its build script asks for that on a Mac only.
#[cfg(target_os = "ios")]
#[link(name = "Accelerate", kind = "framework")]
#[allow(unsafe_code, reason = "names a library and declares nothing")]
unsafe extern "C" {}
