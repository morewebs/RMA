//! Keeping RMA in the tray when its window closes. A computer that is
//! a machine serves the user's other devices only while RMA runs, and
//! synced chats running here stop with it - so closing the window can leave
//! it running in the tray instead. A setting, on by default when this
//! computer is a machine; Quit is always one click away in the tray menu.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    /// False where no tray can be shown (a Linux desktop without one).
    available: bool,
}

#[derive(Default)]
pub struct TrayState {
    prefs: Mutex<TrayPrefs>,
    icon: Mutex<Option<TrayIcon>>,
    unavailable: Mutex<bool>,
    /// Lines above the menu's own items that say something and do nothing.
    notes: Mutex<Vec<String>>,
    /// The chats at work on this computer, as the console last reported.
    working: AtomicUsize,
    /// The window was closed and its chats go on: here until it opens again,
    /// whatever the setting says.
    held: AtomicBool,
    /// The question of `ask_before_quitting` is on screen.
    asking: AtomicBool,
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
    wanted(&state) && state.icon.lock().expect("tray lock").is_some() && desktop_shows_icons()
}

/// Whether the desktop has a place for tray icons. On Linux an icon can be
/// built where nothing draws it (GNOME without its extension), and a window
/// hidden there has no way back. The desktop's tray registers itself on the
/// session bus.
#[cfg(target_os = "linux")]
fn desktop_shows_icons() -> bool {
    use gtk::gio;
    use gtk::prelude::ToVariant;
    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return false;
    };
    bus.call_sync(
        Some(WATCHER),
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        500,
        None::<&gio::Cancellable>,
    )
    .ok()
    .and_then(|answer| answer.child_value(0).as_variant()?.get::<bool>())
    .unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn desktop_shows_icons() -> bool {
    true
}

/// Whether RMA can go on in the tray at all.
fn available(state: &TrayState) -> bool {
    !*state.unavailable.lock().expect("tray lock") && desktop_shows_icons()
}

fn wanted(state: &TrayState) -> bool {
    state.held.load(Ordering::SeqCst) || state.prefs.lock().expect("tray lock").effective()
}

pub fn show_main(app: &AppHandle) {
    if app.state::<TrayState>().held.swap(false, Ordering::SeqCst) {
        apply(app);
    }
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
    let effective = wanted(&state);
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

/// How many chats closing RMA would cut off.
#[tauri::command]
pub fn set_working_chats(app: AppHandle, count: usize) {
    app.state::<TrayState>()
        .working
        .store(count, Ordering::SeqCst);
}

const KEEP: &str = "Keep working";
const QUIT: &str = "Stop and quit";
const CANCEL: &str = "Cancel";

fn question(working: usize, can_stay: bool) -> String {
    let chats = match working {
        1 => "1 chat is still working.".to_string(),
        n => format!("{n} chats are still working."),
    };
    if !can_stay {
        let them = if working == 1 { "it" } else { "them" };
        return format!("{chats} Quitting RMA stops {them}.");
    }
    let place = if cfg!(target_os = "macos") {
        "menu bar"
    } else {
        "tray"
    };
    format!("{chats} RMA can go on in the {place} until you quit it there.")
}

/// The window closes and RMA would quit with it. When chats are at work, ask
/// first. Answers whether the window has to stay for that.
pub fn ask_before_quitting(window: &tauri::Window) -> bool {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    let app = window.app_handle().clone();
    let state = app.state::<TrayState>();
    let working = state.working.load(Ordering::SeqCst);
    if working == 0 {
        return false;
    }
    if state.asking.swap(true, Ordering::SeqCst) {
        return true;
    }
    let can_stay = available(&state);
    let buttons = if can_stay {
        MessageDialogButtons::YesNoCancelCustom(KEEP.into(), QUIT.into(), CANCEL.into())
    } else {
        MessageDialogButtons::OkCancelCustom(QUIT.into(), CANCEL.into())
    };
    let window = window.clone();
    app.dialog()
        .message(question(working, can_stay))
        .title("Close RMA?")
        .kind(MessageDialogKind::Warning)
        .parent(&window)
        .buttons(buttons)
        .show_with_result(move |answer| {
            let app = window.app_handle();
            let state = app.state::<TrayState>();
            state.asking.store(false, Ordering::SeqCst);
            match answer {
                MessageDialogResult::Custom(word) if word == QUIT => {
                    crate::features::island::close(app);
                    app.exit(0);
                }
                MessageDialogResult::Custom(word) if word == KEEP => {
                    let app = app.clone();
                    // The tray belongs to the main thread.
                    let _ = window.clone().run_on_main_thread(move || {
                        app.state::<TrayState>().held.store(true, Ordering::SeqCst);
                        apply(&app);
                        // Without an icon there is no way back to the window.
                        if keeps_running(&app) {
                            let _ = window.hide();
                        }
                    });
                }
                _ => {}
            }
        });
    true
}

fn view(app: &AppHandle) -> TrayView {
    let state = app.state::<TrayState>();
    let prefs = state.prefs.lock().expect("tray lock").clone();
    TrayView {
        keep_running: prefs.effective(),
        machine: prefs.machine,
        available: available(&state),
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
    fn the_question_counts_the_chats() {
        let one = super::question(1, false);
        assert_eq!(one, "1 chat is still working. Quitting RMA stops it.");
        let two = super::question(2, true);
        assert!(two.starts_with("2 chats are still working. "), "{two}");
    }

    #[test]
    fn the_notes_are_few_and_short() {
        let notes = super::trimmed_notes(vec!["x".repeat(200); 20]);
        assert_eq!(notes.len(), 8);
        assert!(notes.iter().all(|line| line.len() == 80));
    }
}
