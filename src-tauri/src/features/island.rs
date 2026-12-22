//! The island: a small always-on-top window at the top of the screen. The shell
//! owns where it is and when it takes the mouse; the page draws it.

mod prefs;
mod rules;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{async_runtime, AppHandle, Emitter, EventTarget, Manager, WebviewWindow};

use crate::overlays::{place_window, set_click_through, show_inactive, Bounds, Overlay};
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
    *island.gate.lock().expect("island gate lock") = Gate::default();
    let mut created = Overlay::create(app, "island")?;
    let (app, gate) = (app.clone(), island.gate.clone());
    // Nothing is read while the window is still hidden (before `island_hello`).
    created.watch(island.wake.clone(), move |window| {
        tick(&app, window, &mut gate.lock().expect("island gate lock"))
    });
    *overlay = Some(created);
    Ok(())
}

/// The island lives on the primary display.
fn screen(app: &AppHandle) -> Option<Screen> {
    let monitor = app.primary_monitor().ok().flatten()?;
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
    let screen = screen(app).ok_or("No display is available for the island")?;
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

/// One look at the pointer and the display, on the UI thread, so a click-through
/// change lands in the same tick as the pointer read that asked for it.
fn tick(app: &AppHandle, window: &WebviewWindow, gate: &mut Gate) -> Duration {
    if !window.is_visible().unwrap_or(false) {
        return FOLDED_TICK;
    }
    if gate.screen_checked.elapsed() >= SCREEN_CHECK {
        gate.screen_checked = Instant::now();
        if screen(app).is_some_and(|now| Some(now) != gate.screen) {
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
        gate.folded_size = if prefs.hide_when_folded {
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
