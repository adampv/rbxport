//! Tests of the iPad's waiting list and of the gate that holds a stick write. Both need no iPad.
#![allow(dead_code)]
#[path = "../src/mobile/ahead.rs"]
mod ahead;
#[path = "../src/mobile/hold.rs"]
mod hold;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;

/// Runs a write of `blocks` blocks on its own thread and counts them.
fn write(gate: &Arc<hold::Gate>, blocks: u32, last_step_at: u32) -> (Arc<AtomicU32>, std::thread::JoinHandle<()>) {
    let (gate, written) = (Arc::clone(gate), Arc::new(AtomicU32::new(0)));
    let count = Arc::clone(&written);
    let thread = std::thread::spawn(move || for block in 0..blocks {
        gate.wait(block == last_step_at, || {});
        count.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_millis(1));
    });
    (written, thread)
}

#[test]
fn a_write_waits_when_time_is_up_and_goes_on_when_the_person_returns() {
    let gate = Arc::new(hold::Gate::new());
    let (written, thread) = write(&gate, 200, u32::MAX);
    gate.person_left();
    std::thread::sleep(Duration::from_millis(20));
    gate.time_is_up();
    std::thread::sleep(Duration::from_millis(20));
    let held_at = written.load(SeqCst);
    assert!(held_at < 200, "it stopped in time");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(written.load(SeqCst), held_at, "nothing is written while it is held");
    gate.person_returned();
    thread.join().unwrap();
    assert_eq!(written.load(SeqCst), 200);
}

#[test]
fn the_last_step_never_starts_while_the_person_is_away() {
    let gate = Arc::new(hold::Gate::new());
    gate.person_left();
    let (written, thread) = write(&gate, 50, 30);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(written.load(SeqCst), 30, "the copies go on, the last step waits");
    gate.person_returned();
    thread.join().unwrap();
    assert_eq!(written.load(SeqCst), 50);
}
