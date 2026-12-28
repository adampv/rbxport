//! Holds a stick write still, between two blocks, while iPadOS may pause the app.
//!
//! Stopping the write instead would delete everything copied so far. A write that is held keeps it, and goes on
//! when the person returns. Until the last step the stick still has its old library, whole and playable.
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy)]
struct Now {
    away: bool,
    time_is_up: bool,
}

pub struct Gate {
    now: Mutex<Now>,
    changed: Condvar,
}

impl Gate {
    pub const fn new() -> Self {
        Self { now: Mutex::new(Now { away: false, time_is_up: false }), changed: Condvar::new() }
    }

    fn now(&self) -> MutexGuard<'_, Now> { self.now.lock().unwrap_or_else(PoisonError::into_inner) }

    pub fn person_left(&self) { self.now().away = true; }

    /// iPadOS pauses the app in a few seconds.
    pub fn time_is_up(&self) { self.now().time_is_up = true; }

    pub fn person_returned(&self) {
        *self.now() = Now { away: false, time_is_up: false };
        self.changed.notify_all();
    }

    /// The engine calls this between two blocks. It returns at once while the app is on screen.
    ///
    /// `last_step_next`: everything is ready on the stick, and what follows swaps the new library in. That step
    /// waits for the person, because a stick pulled out half-way through it may not play.
    pub fn wait(&self, last_step_next: bool, tell_the_person: impl FnOnce()) {
        let hold = |now: &mut Now| now.away && (now.time_is_up || last_step_next);
        if !hold(&mut self.now()) { return; }
        tell_the_person();
        drop(self.changed.wait_while(self.now(), hold).unwrap_or_else(PoisonError::into_inner));
    }
}
