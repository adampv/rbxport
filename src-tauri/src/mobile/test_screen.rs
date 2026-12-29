//! The engine's side of the page's "Test This iPad" (`src/ipad/trial.ts`): what this iPad is, and one command for all steps
//! of [`super::trial`].
#![allow(unsafe_code, reason = "one call that has no safe form")]
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use objc2_foundation::NSProcessInfo;
use serde::Deserialize;

use super::dialogs::{doors, wrong, REFUSED};
use super::files::describe;
use super::parents::helped;
use super::trial::{checked, ended_asleep, Answer, Trial};
use crate::commands::blocking;
use crate::error::AppResult;

static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// What this iPad is.
    Facts,
    /// Makes the test's folder on a stick. The next ones need it.
    Begin,
    Write,
    Small,
    Big,
    Database,
    /// The person has pulled the stick out, and plugged it in again.
    Gone,
    Back,
    /// The person leaves the app for a while, and is back.
    Sleep,
    Awake,
    End,
    /// Reads a stick that an export has written.
    Check,
}

#[tauri::command]
pub async fn ipad_trial(step: Step, stick: Option<String>) -> AppResult<Answer> {
    blocking("ipad_trial", move || {
        let places = &doors()?.places;
        let note = std::env::temp_dir().join("rbxport-asleep.json");
        let mut answer = Answer::new();
        let mut trial = TRIAL.lock().unwrap_or_else(PoisonError::into_inner);
        // Only a stick from the app's own list, whatever the page says.
        let chosen = || stick.map(PathBuf::from).filter(|stick| places.drives().iter().any(|drive| drive.mount_point == *stick))
            .ok_or_else(|| wrong("The stick is not plugged in, or iPadOS does not let the app use it."));
        let failed = |error: std::io::Error| wrong("The test could not write on the stick.").with_detail(error.to_string());
        match step {
            Step::Facts => { answer.lines = facts(); return Ok(answer); }
            Step::Check => {
                let options = rbl_stickcheck::Options { workers: 2, ..Default::default() };
                return Ok(checked(&rbl_stickcheck::check_stick(&chosen()?, &options, &mut |_| true)));
            }
            Step::Begin => {
                let root = chosen()?;
                let begun = Trial::begin(&root).map_err(failed)?;
                let look = begun.look(helped);
                answer.good = look.good;
                answer.lines = [describe(&root), look.lines].concat();
                *trial = Some(begun);
                return Ok(answer);
            }
            // The app may have been ended meanwhile, and with it the test.
            Step::Awake => if let Some(line) = ended_asleep(&note, answer.run) {
                answer.good = false;
                answer.say(line);
                return Ok(answer);
            },
            Step::End => return Ok(trial.take().map_or(answer, Trial::end)),
            _ => {}
        }
        let trial = trial.as_mut().ok_or_else(|| wrong("Choose the stick first."))?;
        Ok(match step {
            Step::Write => trial.write(),
            Step::Small => trial.many(100),
            Step::Big => trial.big(&std::env::temp_dir(), 64),
            Step::Database => trial.database(helped),
            Step::Gone => trial.gone(Duration::from_secs(8), || places.drives()),
            Step::Back => trial.back(Duration::from_secs(25), || places.drives()),
            Step::Sleep => { trial.sleep(&note, answer.run).map_err(failed)?; answer }
            _ => trial.awake(&note),
        })
    }).await
}

fn facts() -> Vec<String> {
    extern "C" {
        fn os_proc_available_memory() -> usize;
    }
    // SAFETY: it takes nothing, and iPadOS has had it since version 13.
    let free = unsafe { os_proc_available_memory() } / 1_000_000;
    let system = NSProcessInfo::processInfo();
    let mut lines = vec![
        format!("iPadOS: {}", system.operatingSystemVersionString()),
        format!("iPad: {}, {} GB of memory", rustix::system::uname().machine().to_string_lossy(), system.physicalMemory() / 1_000_000_000),
        format!("memory that the app may still take: {free} MB"),
    ];
    let refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
    lines.extend(refused.as_ref().map(|why| format!("a drive was not taken: {why}")));
    lines
}
