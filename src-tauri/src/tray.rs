//! Keeping RMA in the tray when its window closes. A computer that is
//! a machine serves the user's other devices only while RMA runs, and
//! synced chats running here stop with it - so closing the window can leave
//! it running in the tray instead. A setting, on by default when this
//! computer is a machine; Quit is always one click away in the tray menu.

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TrayPrefs {
    /// The user's choice; None follows `machine`.
    pub keep_running: Option<bool>,
    /// This computer is a machine (the console reports it).
    #[serde(default)]
    pub machine: bool,
}

impl TrayPrefs {
    pub fn effective(&self) -> bool {
        self.keep_running.unwrap_or(self.machine)
    }
}

#[derive(serde::Serialize)]
pub struct TrayView {
    keep_running: bool,
    machine: bool,
    /// False where no tray could be shown (no appindicator on this Linux).
    available: bool,
}

#[derive(Default)]
pub struct TrayState {
    prefs: Mutex<TrayPrefs>,
    icon: Mutex<Option<TrayIcon>>,
    unavailable: Mutex<bool>,
    /// Lines above the menu's own items that say something and do nothing.
    notes: Mutex<Vec<String>>,
}

fn prefs_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("tray.json"))
}

pub fn load(app: &AppHandle) {
    let prefs = prefs_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    *app.state::<TrayState>().prefs.lock().expect("tray lock") = prefs;
}

fn save(app: &AppHandle, prefs: &TrayPrefs) {
    if let Some(path) = prefs_path(app) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(prefs) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// Whether closing the window should hide it instead of quitting.
pub fn keeps_running(app: &AppHandle) -> bool {
    let state = app.state::<TrayState>();
    let effective = state.prefs.lock().expect("tray lock").effective();
    effective && state.icon.lock().expect("tray lock").is_some()
}

pub fn show_main(app: &AppHandle) {
    // get_window, not get_webview_window: once the built-in browser adds a
    // tab, the window holds more than one webview and is no longer a
    // "webview window", so the latter would find nothing.
    if let Some(window) = app.get_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    let notes = app
        .state::<TrayState>()
        .notes
        .lock()
        .expect("tray lock")
        .clone();
    for line in &notes {
        // A lone ampersand would underline the letter after it.
        let line = line.replace('&', "&&");
        menu.append(&MenuItem::new(app, line, false, None::<&str>)?)?;
    }
    if !notes.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(
        app,
        "open",
        "Open RMA",
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "quit",
        "Quit RMA",
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

/// A few short lines, whatever the caller sends.
fn trimmed_notes(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .take(8)
        .map(|line| line.chars().take(80).collect())
        .collect()
}

/// Shows these lines in the menu, now and in a tray that is built later.
pub fn set_notes(app: &AppHandle, lines: Vec<String>) {
    let lines = trimmed_notes(lines);
    let state = app.state::<TrayState>();
    {
        let mut notes = state.notes.lock().expect("tray lock");
        if *notes == lines {
            return;
        }
        *notes = lines;
    }
    let icon = state.icon.lock().expect("tray lock").clone();
    if let (Some(icon), Ok(menu)) = (icon, menu(app)) {
        let _ = icon.set_menu(Some(menu));
    }
}

fn build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let menu = menu(app)?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("RMA")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        // Windows: a left click brings the window back. (Linux tray icons
        // send no clicks; the menu is the way there.)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)
}

/// Shows or hides the tray icon to match the setting. Built on first need:
/// on Linux the tray loads appindicator at runtime and panics without it,
/// so the build is caught and the setting quietly becomes unavailable.
pub fn apply(app: &AppHandle) {
    let state = app.state::<TrayState>();
    let effective = state.prefs.lock().expect("tray lock").effective();
    let mut icon = state.icon.lock().expect("tray lock");
    match (effective, icon.as_ref()) {
        (true, None) => {
            if *state.unavailable.lock().expect("tray lock") {
                return;
            }
            let handle = app.clone();
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || build(&handle))) {
                Ok(Ok(built)) => *icon = Some(built),
                _ => *state.unavailable.lock().expect("tray lock") = true,
            }
        }
        (true, Some(existing)) => {
            let _ = existing.set_visible(true);
        }
        (false, Some(existing)) => {
            let _ = existing.set_visible(false);
        }
        (false, None) => {}
    }
}

fn view(app: &AppHandle) -> TrayView {
    let state = app.state::<TrayState>();
    let prefs = state.prefs.lock().expect("tray lock").clone();
    let unavailable = *state.unavailable.lock().expect("tray lock");
    TrayView {
        keep_running: prefs.effective(),
        machine: prefs.machine,
        available: !unavailable,
    }
}

#[tauri::command]
pub fn tray_prefs(app: AppHandle) -> TrayView {
    view(&app)
}

/// The console reports `machine` as it changes, and the user's own choice
/// as `keep_running`.
#[tauri::command]
pub fn set_tray_prefs(
    app: AppHandle,
    keep_running: Option<bool>,
    machine: Option<bool>,
) -> TrayView {
    {
        let state = app.state::<TrayState>();
        let mut prefs = state.prefs.lock().expect("tray lock");
        if let Some(keep) = keep_running {
            prefs.keep_running = Some(keep);
        }
        if let Some(machine) = machine {
            prefs.machine = machine;
        }
        save(&app, &prefs);
    }
    apply(&app);
    view(&app)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_notes_are_few_and_short() {
        let notes = super::trimmed_notes(vec!["x".repeat(200); 20]);
        assert_eq!(notes.len(), 8);
        assert!(notes.iter().all(|line| line.len() == 80));
    }
}
