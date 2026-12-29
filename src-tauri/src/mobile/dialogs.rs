//! What the page can ask for: a stick, folders, songs, a place to keep a file. And the step at the start of the app that
//! opens the places of last time again.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use super::files::{choose, describe, hand_over, pick, Apple, Wanted};
use super::places::Places;
use super::{copies, parents};
use crate::commands::blocking;
use crate::error::{AppError, AppResult, ErrorKind};

/// How long the start of the app waits for folders of songs. iPadOS ends an app that starts too slowly.
const PATIENCE: Duration = Duration::from_secs(3);

pub(super) struct Doors {
    pub places: Places<Apple>,
    documents: PathBuf,
}

static DOORS: OnceLock<Doors> = OnceLock::new();

pub(super) fn doors() -> AppResult<&'static Doors> { DOORS.get().ok_or_else(|| AppError::internal("the app's own folder is not known")) }

/// The library must not be opened before this.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let Some(home) = dirs::home_dir() else { tracing::error!("iPadOS did not say where the app's own folder is"); return };
    // Its path changes with every update of the app, and the library keeps this in mind from here on.
    rbl_db::app_folder::set(Some(format!("{}/", home.display())));
    if !parents::help_sqlite() { tracing::warn!("databases on a stick open only if iPadOS shows the folders above it"); }
    copies::forget_all(&std::env::temp_dir());
    let file = app.path().app_data_dir().unwrap_or_else(|_| home.join("Library/Application Support")).join("places.json");
    let documents = home.join("Documents");
    let doors = DOORS.get_or_init(|| Doors { places: Places::new(Apple { home: home.clone() }, home, file), documents });
    let (done, opened) = std::sync::mpsc::channel();
    let wait = doors.places.has_folders();
    std::thread::spawn(move || { doors.places.reopen(); let _ = done.send(()); });
    if wait { let _ = opened.recv_timeout(PATIENCE); }
    rbl_devices::ipad::set_source(doors);
}

impl rbl_devices::ipad::Source for Doors {
    fn drives(&self) -> Vec<rbl_devices::Device> {
        static LOOKING: AtomicBool = AtomicBool::new(false);
        if self.places.has_folders() && !LOOKING.swap(true, Relaxed) {
            std::thread::spawn(|| {
                if let Ok(doors) = doors() { doors.places.folders_at(Instant::now()); }
                LOOKING.store(false, Relaxed);
            });
        }
        self.places.drives()
    }
    fn let_go(&self, root: &Path) { self.places.let_go(root); }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A stick, or another whole drive.
    Drive,
    /// Folders, used where they are.
    Folder,
    /// Songs, kept in the app's music folder.
    Song,
    /// Another file, as a copy for this run of the app.
    File,
}

/// What the person chose. Nothing when they cancelled.
#[derive(Serialize)]
pub struct Chosen {
    paths: Vec<String>,
    /// Songs that a player would trip over, and why.
    faults: Vec<String>,
}

/// Shows Apple's dialog.
#[tauri::command]
pub async fn ipad_choose(window: WebviewWindow, kind: Kind, several: bool, endings: Vec<String>) -> AppResult<Chosen> {
    blocking("ipad_choose", move || {
        let doors = doors()?;
        let in_place = matches!(kind, Kind::Drive | Kind::Folder);
        let mut paths = Vec::new();
        for url in choose(&window, if in_place { Wanted::Folders } else { Wanted::Copies(endings) }, several) {
            let pick = pick(&url).ok_or_else(|| wrong("The app cannot use this place, because iPadOS gives it no path."))?;
            let facts = if matches!(kind, Kind::Drive) { describe(&pick.path) } else { Vec::new() };
            paths.push(match kind {
                // While this is a test version, a refusal comes with all that iPadOS says about the drive.
                Kind::Drive | Kind::Folder => doors.places.take(pick, matches!(kind, Kind::Drive)).map_err(|text| wrong(text).with_detail(facts.join("; ")))?,
                Kind::Song => copies::keep(&pick.path, &doors.documents)
                    .map_err(|error| wrong("A song could not be copied into the app.").with_detail(error.to_string()))?,
                Kind::File => pick.path,
            });
        }
        // The lists of drives ask again on this.
        if in_place && !paths.is_empty() { let _ = window.emit("devices:changed", ()); }
        let faults = if matches!(kind, Kind::Song) { copies::faults(&paths) } else { Vec::new() };
        Ok(Chosen { paths: paths.into_iter().map(|path| path.to_string_lossy().into_owned()).collect(), faults })
    }).await
}

pub(super) fn wrong(text: impl Into<String>) -> AppError { AppError::new(ErrorKind::NotFound, text) }

/// Where to write a file that [`ipad_hand_over`] will offer.
#[tauri::command]
pub async fn ipad_new_file(name: String) -> AppResult<String> {
    blocking("ipad_new_file", move || {
        let file = copies::new_file(&std::env::temp_dir(), &name).map_err(|error| wrong("The iPad has no room for the file.").with_detail(error.to_string()))?;
        Ok(file.to_string_lossy().into_owned())
    }).await
}

/// Shows Apple's dialog for keeping a file from [`ipad_new_file`]. `false` when the person cancelled.
#[tauri::command]
pub async fn ipad_hand_over(window: WebviewWindow, file: String) -> AppResult<bool> {
    blocking("ipad_hand_over", move || {
        let (file, temporary) = (Path::new(&file), std::env::temp_dir());
        if !copies::is_ours(&temporary, file) || !file.is_file() { return Err(wrong("There is no file to keep.")); }
        let kept = hand_over(&window, file);
        copies::forget(&temporary, file);
        Ok(kept)
    }).await
}
