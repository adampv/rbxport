//! The parts of the iPad app that have to be written in Swift, because Apple offers them to Swift only.
//!
//! - `ios/Sources/AudioSession.swift`: the sound output, and what interrupts it
//! - `ios/Sources/BackgroundJobs.swift`: long jobs that go on after the person leaves the app
//!
//! The Rust half of each is in `src-tauri/src/mobile`.
