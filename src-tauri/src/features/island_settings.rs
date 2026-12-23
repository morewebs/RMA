//! The island's preferences for Settings, in the console's webview. The island
//! window's own commands are in `island.rs`.

use tauri::AppHandle;

use super::island::{self, DisplayChoice, Patch, Prefs};

#[tauri::command]
pub fn island_prefs(app: AppHandle) -> Prefs {
    island::current(&app)
}

// Async: turning the island on creates a window, which waits on the UI thread.
#[tauri::command]
pub async fn island_set_prefs(app: AppHandle, patch: Patch) -> Result<Prefs, String> {
    island::change(&app, patch)
}

#[tauri::command]
pub fn island_list_displays(app: AppHandle) -> Vec<DisplayChoice> {
    island::display_list(&app)
}

#[tauri::command]
pub fn island_toggle(app: AppHandle) {
    island::toggle(&app);
}

#[tauri::command]
pub fn island_new_chat(app: AppHandle) {
    island::new_chat(&app);
}
