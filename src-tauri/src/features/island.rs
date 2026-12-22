//! The island: a small always-on-top window at the top of the screen. The shell
//! owns where it is and when it takes the mouse; the page draws it.

mod displays;
mod prefs;
mod rules;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{async_runtime, AppHandle, Emitter, EventTarget, Manager, WebviewWindow};

use crate::overlays::{
    give_keyboard_back, place_window, set_click_through, show_inactive, take_keyboard, Bounds,
    Overlay,
};
use crate::{browser, chat_windows, tray};
pub use displays::DisplayChoice;
pub use prefs::{Patch, Prefs};
use rules::Shape;

const LABEL: &str = "ovl-island";
const TICK: Duration = Duration::from_millis(16);
/// While the pointer is nowhere near.
const FAR_TICK: Duration = Duration::from_millis(50);
/// While folded: a glance, so nothing runs 60 times a second for an idle island.
const FOLDED_TICK: Duration = Duration::from_millis(250);
const SCREEN_CHECK: Duration = Duration::from_millis(500);

struct Island {
    path: Option<PathBuf>,
    prefs: Mutex<Prefs>,
    /// Shared by the commands and the tick, which both run on the UI thread.
    gate: Arc<Mutex<Gate>>,
    /// Ends the folded glance's wait the moment the island unfolds.
    wake: Arc<tokio::sync::Notify>,
    /// Held only off the UI thread: creating a window waits on that thread.
    overlay: Mutex<Option<Overlay>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Screen {
    monitor: Bounds,
    work_y: i32,
    scale: f64,
}

struct Gate {
    folded: bool,
    folded_size: (f64, f64),
    shape: Option<Shape>,
    /// What the window was last told; `None` asks for it to be told again.
    ignoring: Option<bool>,
    pointer: Option<(f64, f64)>,
    far: bool,
    screen: Option<Screen>,
    screen_checked: Instant,
    zoom: f64,
    /// The chosen display, as the preferences have it.
    display: String,
    /// The preferences moved the island: place it at the next tick.
    moved: bool,
    /// The window that had the keyboard before the island took it.
    keyboard_from: Option<isize>,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            folded: true,
            folded_size: rules::FOLDED,
            shape: None,
            ignoring: None,
            pointer: None,
            far: false,
            screen: None,
            screen_checked: Instant::now(),
            zoom: 1.0,
            display: prefs::PRIMARY.to_owned(),
            moved: false,
            keyboard_from: None,
        }
    }
}

pub(crate) fn install(app: &AppHandle) {
    let path = app
        .path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("island.json"));
    let prefs = Prefs::load(path.as_deref());
    let enabled = prefs.enabled;
    app.manage(Island {
        path,
        prefs: Mutex::new(prefs),
        gate: Arc::default(),
        wake: Arc::default(),
        overlay: Mutex::new(None),
    });
    if enabled {
        let app = app.clone();
        async_runtime::spawn(async move {
            if let Err(error) = sync(&app) {
                eprintln!("openremote: the island could not open: {error}");
            }
        });
    }
}

/// Takes the island away without changing the setting: the app is closing.
pub(crate) fn close(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let island = app.state::<Island>();
        let overlay = island.overlay.lock().expect("island window lock").take();
        drop(overlay);
    });
}

pub(crate) fn current(app: &AppHandle) -> Prefs {
    app.state::<Island>()
        .prefs
        .lock()
        .expect("island prefs lock")
        .clone()
}

/// Keeps the new preferences, then makes the window match them.
pub(crate) fn change(app: &AppHandle, patch: Patch) -> Result<Prefs, String> {
    let island = app.state::<Island>();
    let next = {
        let mut prefs = island.prefs.lock().expect("island prefs lock");
        let next = prefs.merged(patch);
        let path = island
            .path
            .as_deref()
            .ok_or("The island settings folder is unavailable.")?;
        next.save(path)
            .map_err(|error| format!("Could not save the island settings: {error}"))?;
        *prefs = next.clone();
        next
    };
    let _ = app.emit_to(EventTarget::webview(LABEL), "island:prefs", &next);
    {
        let mut gate = island.gate.lock().expect("island gate lock");
        if gate.display != next.display {
            gate.display.clone_from(&next.display);
            gate.moved = true;
        }
    }
    island.wake.notify_one();
    sync(app)?;
    Ok(next)
}

/// No island, no window and no worker.
fn sync(app: &AppHandle) -> Result<(), String> {
    let island = app.state::<Island>();
    let mut overlay = island.overlay.lock().expect("island window lock");
    if !current(app).enabled {
        drop(overlay.take());
        return Ok(());
    }
    if overlay.is_some() && app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    drop(overlay.take());
    *island.gate.lock().expect("island gate lock") = Gate {
        display: current(app).display,
        ..Gate::default()
    };
    let mut created = Overlay::create(app, "island")?;
    let (app, gate) = (app.clone(), island.gate.clone());
    // Nothing is read while the window is still hidden (before `island_hello`).
    created.watch(island.wake.clone(), move |window| {
        tick(&app, window, &mut gate.lock().expect("island gate lock"))
    });
    *overlay = Some(created);
    Ok(())
}

/// The chosen display's place, work area and scale.
fn screen(app: &AppHandle, display: &str, cursor: Option<(f64, f64)>) -> Option<Screen> {
    let monitor = displays::target(app, display, cursor)?;
    let (at, size) = (*monitor.position(), *monitor.size());
    Some(Screen {
        monitor: Bounds {
            x: at.x,
            y: at.y,
            width: size.width,
            height: size.height,
        },
        // Only Windows lets the island sit under a top taskbar.
        work_y: if cfg!(windows) {
            monitor.work_area().position.y
        } else {
            at.y
        },
        scale: monitor.scale_factor(),
    })
}

fn place(app: &AppHandle, window: &WebviewWindow, gate: &mut Gate) -> Result<(), String> {
    let cursor = window.cursor_position().ok().map(|at| (at.x, at.y));
    let screen =
        screen(app, &gate.display, cursor).ok_or("No display is available for the island")?;
    let size = if gate.folded {
        gate.folded_size
    } else {
        rules::PANEL
    };
    let bounds = rules::island_bounds(screen.monitor, screen.work_y, screen.scale, size);
    gate.screen = Some(screen);
    // The folded window always takes the mouse; otherwise the next tick says.
    gate.ignoring = gate.folded.then_some(false);
    gate.pointer = None;
    set_click_through(window, false);
    place_window(window, bounds).map_err(|error| error.to_string())
}

fn tell<T: serde::Serialize + Clone>(app: &AppHandle, event: &str, payload: T) {
    let _ = app.emit_to(EventTarget::webview(LABEL), event, payload);
}

#[derive(Clone, serde::Serialize)]
struct Pointer {
    x: f64,
    y: f64,
}

/// What a look at the displays calls for.
#[derive(Debug, PartialEq)]
enum Look {
    /// Not the moment to move, or no display to go to: ask again.
    Wait,
    Stay,
    Move,
}

fn look<T: PartialEq>(may_move: bool, found: Option<T>, last: Option<T>) -> Look {
    match found {
        Some(found) if may_move && Some(&found) != last.as_ref() => Look::Move,
        Some(_) if may_move => Look::Stay,
        _ => Look::Wait,
    }
}

/// One look at the pointer and the display, on the UI thread, so a click-through
/// change lands in the same tick as the pointer read that asked for it.
fn tick(app: &AppHandle, window: &WebviewWindow, gate: &mut Gate) -> Duration {
    if !window.is_visible().unwrap_or(false) {
        return FOLDED_TICK;
    }
    if gate.moved || gate.screen_checked.elapsed() >= SCREEN_CHECK {
        gate.screen_checked = Instant::now();
        let follows = gate.display == prefs::CURSOR;
        let may_move = !follows
            || displays::should_follow(
                gate.folded,
                gate.shape.map_or(0.0, |shape| shape.h),
                left_button_down(),
            );
        let cursor = window.cursor_position().ok().map(|at| (at.x, at.y));
        let what = look(may_move, screen(app, &gate.display, cursor), gate.screen);
        // A choice that lands on the screen already in use is settled too.
        gate.moved &= what == Look::Wait;
        if what == Look::Move {
            let _ = place(app, window, gate);
            tell(app, "island:screen-changed", ());
        }
    }
    let (Ok(cursor), Ok(origin), Ok(size), Ok(scale)) = (
        window.cursor_position(),
        window.outer_position(),
        window.outer_size(),
        window.scale_factor(),
    ) else {
        return FOLDED_TICK;
    };
    let (dx, dy) = (
        cursor.x - f64::from(origin.x),
        cursor.y - f64::from(origin.y),
    );
    let size = (f64::from(size.width), f64::from(size.height));
    if gate.folded {
        if rules::wakes((dx, dy), size) {
            tell(app, "island:folded-hover", ());
        }
        return FOLDED_TICK;
    }
    let at = (dx / scale, dy / scale);
    // No drop card yet, so a drag over the panel is left to what is under it.
    let ignore = !rules::hit_test(gate.shape, at, false);
    if gate.ignoring != Some(ignore) && set_click_through(window, ignore) {
        gate.ignoring = Some(ignore);
    }
    let moved = gate
        .pointer
        .is_none_or(|last| (at.0 - last.0).abs() >= 1.0 || (at.1 - last.1).abs() >= 1.0);
    if moved {
        gate.pointer = Some(at);
        let near = rules::near_zone(at, (size.0 / scale, size.1 / scale));
        // Far away the page hears once that the pointer left, then nothing.
        if near || !gate.far {
            tell(app, "island:cursor", Pointer { x: at.0, y: at.1 });
        }
        gate.far = !near;
    }
    if gate.far {
        FAR_TICK
    } else {
        TICK
    }
}

fn left_button_down() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        // SAFETY: a plain read of the key's state.
        unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 }
    }
    #[cfg(not(windows))]
    false
}

fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window(LABEL)
        .ok_or_else(|| "The island is not open.".to_owned())
}

/// The page is listening: show the window, folded.
#[tauri::command]
pub fn island_hello(app: AppHandle) -> Result<Prefs, String> {
    let prefs = current(&app);
    let window = window(&app)?;
    {
        let island = app.state::<Island>();
        let mut gate = island.gate.lock().expect("island gate lock");
        gate.folded = true;
        gate.display.clone_from(&prefs.display);
        gate.folded_size = if prefs.shows_nothing() {
            rules::STRIP
        } else {
            rules::FOLDED
        };
        place(&app, &window, &mut gate)?;
    }
    // Never the active window: turning the island on must not take the keyboard.
    show_inactive(&window).map_err(|error| error.to_string())?;
    // Showing rebuilds the extended style too.
    set_click_through(&window, false);
    Ok(prefs)
}

#[tauri::command]
pub fn island_set_folded(
    app: AppHandle,
    folded: bool,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let window = window(&app)?;
    let island = app.state::<Island>();
    let mut gate = island.gate.lock().expect("island gate lock");
    gate.folded = folded;
    if folded {
        gate.folded_size = rules::clamp_folded((width, height));
    }
    place(&app, &window, &mut gate)?;
    if !folded {
        // The whole panel has the mouse until a tick says otherwise, and the
        // folded glance is slow: look now, or clicks under the panel are lost.
        island.wake.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub fn island_set_rect(app: AppHandle, x: f64, y: f64, width: f64, height: f64) {
    let island = app.state::<Island>();
    island.gate.lock().expect("island gate lock").shape = Some(Shape {
        x,
        y,
        w: width,
        h: height,
    });
}

#[tauri::command]
pub fn island_fit_zoom(app: AppHandle, dpr: f64) -> Result<(), String> {
    let scale = window(&app)?
        .scale_factor()
        .map_err(|error| error.to_string())?;
    let island = app.state::<Island>();
    let mut gate = island.gate.lock().expect("island gate lock");
    let (Some(zoom), Some(webview)) = (
        rules::zoom_correction(gate.zoom, scale, dpr),
        app.get_webview(LABEL),
    ) else {
        return Ok(());
    };
    webview.set_zoom(zoom).map_err(|error| error.to_string())?;
    gate.zoom = zoom;
    Ok(())
}

/// The keyboard, for typing an answer or for the island's own keys, and back.
#[tauri::command]
pub fn island_focus(app: AppHandle, focused: bool) -> Result<(), String> {
    let window = window(&app)?;
    let island = app.state::<Island>();
    if focused {
        let from = take_keyboard(&window).map_err(|error| error.to_string())?;
        let mut gate = island.gate.lock().expect("island gate lock");
        gate.keyboard_from = from.or(gate.keyboard_from);
    } else {
        let from = island
            .gate
            .lock()
            .expect("island gate lock")
            .keyboard_from
            .take();
        give_keyboard_back(&window, from).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Whether a chat is shown in a window of its own, or in the console.
fn opens_popout(has_window: bool, asked: bool) -> bool {
    has_window || asked
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FocusChat {
    chat_id: String,
}

// Async: a pop-out is a new window, which waits on the UI thread.
#[tauri::command]
pub async fn island_open_chat(app: AppHandle, chat_id: String, popout: bool) -> Result<(), String> {
    if opens_popout(chat_windows::has_window_for(&app, &chat_id), popout) {
        chat_windows::chat_window_open(app, chat_id, None).await?;
    } else {
        tray::show_main(&app);
        app.emit_to(
            browser::console(),
            "chat-window:focus-in-main",
            FocusChat { chat_id },
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn island_open_settings(app: AppHandle) -> Result<(), String> {
    tray::show_main(&app);
    app.emit_to(browser::console(), "island:open-settings", ())
        .map_err(|error| error.to_string())
}

/// The quick settings card's one stored choice; the rest of the preferences
/// are the console's to change.
#[tauri::command]
pub async fn island_set_auto_fold(app: AppHandle, seconds: i64) -> Result<(), String> {
    let patch = Patch {
        auto_fold_seconds: Some(seconds),
        ..Patch::default()
    };
    change(&app, patch).map(drop)
}

/// The open-island shortcut, which the console hears: pass it on.
pub(crate) fn toggle(app: &AppHandle) {
    let _ = app.emit_to(EventTarget::webview(LABEL), "island:toggle", ());
}

pub(crate) fn display_list(app: &AppHandle) -> Vec<DisplayChoice> {
    displays::list(app, &current(app).display)
}

#[cfg(test)]
mod tests {
    use super::{look, opens_popout, Look};

    #[test]
    fn a_moved_preference_is_settled_by_one_look() {
        // The new choice is the screen it is on: nothing moves, and no more
        // looking between the half seconds.
        assert_eq!(look(true, Some(1), Some(1)), Look::Stay);
        assert_eq!(look(true, Some(2), Some(1)), Look::Move);
        assert_eq!(look(true, Some(1), None), Look::Move);
        assert_eq!(look(false, Some(2), Some(1)), Look::Wait);
        assert_eq!(look::<u8>(true, None, Some(1)), Look::Wait);
    }

    #[test]
    fn a_chat_with_its_own_window_or_a_shift_press_opens_there() {
        assert!(opens_popout(true, false));
        assert!(opens_popout(false, true));
        assert!(!opens_popout(false, false));
    }
}
