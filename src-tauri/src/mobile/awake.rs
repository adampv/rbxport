//! Keeps the screen on while a stick is being written. Without a touch iPadOS would lock the iPad after some minutes and
//! stop the app in the middle of it. And a dark iPad looks as if all was done.
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use objc2::MainThreadMarker;
use objc2_ui_kit::UIApplication;
use tauri::AppHandle;

/// Several sticks can be written at the same time.
static HOLDS: AtomicUsize = AtomicUsize::new(0);

struct Hold(AppHandle);

impl Hold {
    fn new(app: &AppHandle) -> Self {
        HOLDS.fetch_add(1, SeqCst);
        let hold = Self(app.clone());
        hold.tell();
        hold
    }

    fn tell(&self) {
        let told = self.0.run_on_main_thread(|| {
            if let Some(main) = MainThreadMarker::new() { UIApplication::sharedApplication(main).setIdleTimerDisabled(HOLDS.load(SeqCst) > 0); }
        });
        if let Err(error) = told { tracing::warn!(%error, "could not tell iPadOS to keep the screen on"); }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        HOLDS.fetch_sub(1, SeqCst);
        self.tell();
    }
}

pub fn install(app: &AppHandle) {
    let app = app.clone();
    rbl_devices::ipad::on_keep_awake(move || Box::new(Hold::new(&app)));
}
