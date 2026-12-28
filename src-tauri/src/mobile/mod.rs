//! Everything the iPad build adds to the shell. Desktop builds never compile it.
pub mod compat;

// Rubber Band calculates with Apple's Accelerate library. Its build script asks for that on a Mac only.
#[cfg(target_os = "ios")]
#[link(name = "Accelerate", kind = "framework")]
#[allow(unsafe_code, reason = "names a library and declares nothing")]
unsafe extern "C" {}
