//! iPad stand-in for `menu.rs`: same commands, no native menu bar behind them.
#![allow(clippy::needless_pass_by_value, clippy::implicit_hasher, reason = "the page's arguments, in the shape upstream's commands have")]
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Runtime};

pub const EVENT: &str = "menu";

pub fn build<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> { Ok(()) }

#[tauri::command]
pub fn set_history_menu<R: Runtime>(_app: AppHandle<R>, undo: Option<String>, redo: Option<String>) -> Result<(), String> {
    let _ = (undo, redo);
    Ok(())
}
#[tauri::command]
pub fn set_menu_enabled<R: Runtime>(_app: AppHandle<R>, items: HashMap<String, bool>) -> Result<(), String> {
    let _ = items;
    Ok(())
}
#[tauri::command]
pub fn set_menu_targets<R: Runtime>(_app: AppHandle<R>, targets: serde_json::Value) -> Result<(), String> {
    let _ = targets;
    Ok(())
}
#[tauri::command]
pub fn set_menu_labels<R: Runtime>(_app: AppHandle<R>, labels: HashMap<String, String>, released: Vec<String>) -> Result<(), String> {
    let _ = (labels, released);
    Ok(())
}
#[tauri::command]
pub fn set_keyboard_capture<R: Runtime>(_app: AppHandle<R>, active: bool) -> Result<(), String> {
    let _ = active;
    Ok(())
}

pub fn on_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let _ = app.emit(EVENT, id);
}
