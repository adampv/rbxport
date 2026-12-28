//! Long jobs on the iPad: tells iPadOS what is running, holds the work still when iPadOS is about to pause the
//! app, and carries on with the waiting tracks while the page is asleep. `BackgroundJobs.swift` is the other half.
#![allow(unsafe_code, reason = "the calls into Swift")]

use std::ffi::{CString, c_char};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Listener, Manager};

use super::ahead::{Ahead, Claim};
use super::hold::Gate;
use crate::analysis::{AnalysisResultDto, AnalysisSettings};
use crate::dto::ExportProgressDto;
use crate::error::{AppError, AppResult};
use crate::key_tag::KeyNotation;
use crate::state::AppState;

unsafe extern "C" {
    fn rbx_jobs_start(callback: extern "C" fn(i32));
    fn rbx_job_begin(id: u64, kind: i32, title: *const c_char);
    fn rbx_job_update(kind: i32, fraction: f64, detail: *const c_char);
    fn rbx_job_end(id: u64);
    fn rbx_ask_to_return();
}

/// Same numbers as in `BackgroundJobs.swift`.
#[derive(Clone, Copy)]
enum Kind {
    Stick = 1,
    Analysis = 2,
    Link = 3,
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static GATE: Gate = Gate::new();
static LINK: Mutex<Option<Job>> = Mutex::new(None);
static LINK_PAUSED: AtomicBool = AtomicBool::new(false);
static ANALYSIS: Mutex<Option<Job>> = Mutex::new(None);
static AT_ONCE: AtomicUsize = AtomicUsize::new(1);
static AHEAD: LazyLock<Mutex<Ahead<Track, AppResult<AnalysisResultDto>>>> = LazyLock::new(|| Mutex::new(Ahead::new()));

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(PoisonError::into_inner) }
fn text(words: &str) -> CString { CString::new(words.replace('\0', "")).unwrap_or_default() }

/// iPadOS knows about the job for as long as this lives.
struct Job(u64);

impl Job {
    fn new(kind: Kind, title: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        // SAFETY: Swift copies the text before it returns.
        unsafe { rbx_job_begin(id, kind as i32, text(title).as_ptr()) };
        Self(id)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        how_far();
        // SAFETY: takes a number only.
        unsafe { rbx_job_end(self.0) };
    }
}

/// Call once from `setup`.
pub fn install(app: &AppHandle) {
    let _ = APP.set(app.clone());
    // SAFETY: the callback is a plain function that lives as long as the app.
    unsafe { rbx_jobs_start(from_ipados) };
    // Every stick write takes this request, whoever starts it.
    rbl_devices::ipad::on_keep_awake(|_| Box::new(Job::new(Kind::Stick, "Writing the USB stick")));
    app.listen("link:status", |event| {
        let on = serde_json::from_str::<serde_json::Value>(event.payload()).is_ok_and(|status| status["on"] == true);
        let mut job = lock(&LINK);
        if on != job.is_some() { *job = on.then(|| Job::new(Kind::Link, "PRO DJ LINK")); }
    });
}

/// Swift calls this on the main thread, so nothing here may wait.
extern "C" fn from_ipados(event: i32) {
    let Some(app) = APP.get() else { return };
    match event {
        1 => {
            GATE.person_left();
            lock(&AHEAD).page_sleeps(true);
            for _ in 0..AT_ONCE.load(Ordering::Relaxed) { tauri::async_runtime::spawn(run_ahead(app.clone())); }
        }
        2 => {
            lock(&AHEAD).page_sleeps(false);
            GATE.person_returned();
            // The page starts LINK again with the settings it used before.
            if LINK_PAUSED.swap(false, Ordering::Relaxed) { let _ = app.emit("ipad:start-link", ()); }
        }
        3 => {
            GATE.time_is_up();
            lock(&AHEAD).page_sleeps(false);
            pause_link(app.clone());
        }
        4 | 5 => {
            let stick = crate::commands::export_progress().iter().any(is_written);
            let _ = app.emit("ipad:may-leave", serde_json::json!({ "may": event == 4, "stick": stick }));
        }
        6 => how_far(),
        7 => { let _ = app.emit("ipad:may-leave", ()); }
        _ => {}
    }
}

/// iPadOS takes the sockets away from a paused app, so LINK ends properly first and the players see it go.
fn pause_link(app: AppHandle) {
    // An app that plays is not paused.
    if super::audio::playing() { return; }
    std::thread::spawn(move || {
        if let Some(session) = app.state::<Arc<AppState>>().set_link(None) {
            LINK_PAUSED.store(true, Ordering::Relaxed);
            drop(session);
        }
    });
}

/// The engine calls this between two blocks of a stick write. It asks for the last time while it saves what it has
/// copied, which is already called "publishing". The swap follows at once, and nothing can hold that.
pub fn hold(path: &str) {
    let last = |job: &ExportProgressDto| job.path == path && matches!(job.state, "verifying" | "publishing");
    let ready = || crate::commands::export_progress().iter().any(last);
    // SAFETY: takes nothing.
    GATE.wait(ready(), || unsafe { rbx_ask_to_return() });
}

fn is_written(job: &ExportProgressDto) -> bool { !matches!(job.state, "done" | "failed" | "cancelled") }

/// What the card says about all sticks together: how far the slowest is. One that failed stays on the engine's list
/// until the others are done.
fn sticks(jobs: &[ExportProgressDto]) -> Option<(f64, String)> {
    if !jobs.iter().any(is_written) && jobs.iter().any(|job| job.state == "failed") {
        return Some((0.9, "One stick is not finished. Open rbxport".into()));
    }
    let counted = jobs.iter().filter(|job| !matches!(job.state, "failed" | "cancelled"));
    counted.map(stick_progress).min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How much of a stick write is done, and what the card says. The last step gets the last tenth.
fn stick_progress(job: &ExportProgressDto) -> (f64, String) {
    let share = |done: u64, total: u64| if total == 0 { 0.0 } else { (done as f64 / total as f64).min(1.0) };
    // The engine counts in the other two fields at the start of a track, and not at all while files swap their names.
    let (at, of) = if job.tracks_total == 0 && job.unit == "tracks" { (job.done, job.total) } else { (job.tracks_done, job.tracks_total) };
    let copying = if of == 0 { "Copying".into() } else { format!("{at} of {of} tracks") };
    match job.state {
        "done" => (1.0, "Done".into()),
        "publishing" | "finalizing" => (0.9 + 0.09 * share(job.done.into(), job.total.into()), "Finishing. Keep the stick plugged in".into()),
        "database" | "verifying" => (0.9, "Open rbxport to finish".into()),
        "copying" | "converting" => (0.05 + 0.85 * share(at.into(), of.into()), copying),
        _ => (0.02, "Preparing".into()),
    }
}

fn how_far() {
    let tell = |kind: Kind, fraction: f64, detail: &str| {
        // SAFETY: Swift copies the text before it returns.
        unsafe { rbx_job_update(kind as i32, fraction, text(detail).as_ptr()) };
    };
    if let Some((fraction, detail)) = sticks(&crate::commands::export_progress()) { tell(Kind::Stick, fraction, &detail); }
    let (done, total) = lock(&AHEAD).counts();
    if total > 0 { tell(Kind::Analysis, done as f64 / total as f64, &format!("{done} of {total} tracks")); }
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    track_id: String,
    mode: Option<String>,
    settings: Option<AnalysisSettings>,
    key_tag: Option<KeyNotation>,
    key_display: Option<KeyNotation>,
}

/// The page's list of tracks that have not started. Empty when the person stops the run.
#[tauri::command]
pub fn ipad_analysis_waiting(tracks: Vec<Track>, at_once: usize) {
    // In the background iPadOS wants less heat and less memory, not more speed.
    AT_ONCE.store(at_once.clamp(1, 2), Ordering::Relaxed);
    let any = !tracks.is_empty();
    lock(&AHEAD).page_waits_for(tracks.into_iter().map(|track| (track.track_id.clone(), track)));
    let mut job = lock(&ANALYSIS);
    if any && job.is_none() { *job = Some(Job::new(Kind::Analysis, "Analysing tracks")); }
    drop(job);
    end_analysis_when_idle();
}

/// Upstream's `analyse_track`, except that a track the engine has already done is answered at once.
#[tauri::command]
#[allow(clippy::too_many_arguments, reason = "the arguments of upstream's command")]
pub async fn ipad_analyse_track(
    app: AppHandle,
    track_id: String,
    mode: Option<String>,
    settings: Option<AnalysisSettings>,
    key_tag: Option<KeyNotation>,
    drawing: Option<bool>,
    key_display: Option<KeyNotation>,
) -> AppResult<AnalysisResultDto> {
    loop {
        let claim = lock(&AHEAD).claim(&track_id);
        match claim {
            Claim::Done(answer) => return answer,
            Claim::Yours => break,
            Claim::Busy => {
                let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(Duration::from_millis(200))).await;
            }
        }
    }
    let answer = crate::analysis::analyse_track(
        app.clone(), app.state(), app.state(), track_id.clone(), mode, settings, key_tag, drawing, key_display,
    ).await;
    lock(&AHEAD).answered(&track_id);
    // A sleeping page does not start the next one. While it is awake, this finds nothing to do.
    tauri::async_runtime::spawn(run_ahead(app));
    end_analysis_when_idle();
    answer
}

async fn run_ahead(app: AppHandle) {
    loop {
        let next = lock(&AHEAD).take(AT_ONCE.load(Ordering::Relaxed));
        let Some((id, track)) = next else { break };
        let answer = crate::analysis::analyse_track(
            app.clone(), app.state(), app.state(), id.clone(), track.mode, track.settings, track.key_tag, None, track.key_display,
        ).await;
        lock(&AHEAD).done(&id, answer);
    }
    end_analysis_when_idle();
}

fn end_analysis_when_idle() {
    if lock(&AHEAD).idle() { drop(lock(&ANALYSIS).take()); }
}

/// Keeps the compiler honest about what may cross threads.
const _: fn() = || {
    fn sendable<T: Send>() {}
    sendable::<Job>();
    sendable::<AppError>();
};
