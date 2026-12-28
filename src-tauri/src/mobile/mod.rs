//! Everything the iPad build adds to the shell. Desktop builds never compile it.
pub mod ahead;
pub mod audio;
pub mod compat;
pub mod hold;
pub mod jobs;

// The Swift half of `audio.rs` and `jobs.rs`. Named here so that the linker keeps it.
#[cfg(target_os = "ios")]
use rbl_ipad as _;

// Rubber Band calculates with Apple's Accelerate library. Its build script asks for that on a Mac only.
#[cfg(target_os = "ios")]
#[link(name = "Accelerate", kind = "framework")]
#[allow(unsafe_code, reason = "names a library and declares nothing")]
unsafe extern "C" {}
