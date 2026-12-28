//! Standalone pop-out conversation windows on the desktop.
//!
//! Each popped-out chat lives in its own frameless Tauri window with a single
//! webview labeled `chat-win-<n>` (never hosting built-in browser tabs). That
//! webview connects directly to the shared `openremote-daemon` sidecar, gets
//! its own independent always-on-top pin flag, remembers the preferred pop-out
//! size, cascades cleanly across the active monitor when several chats are
//! open at once, and can dock its conversation back into the main window.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, EventTarget, Manager, WebviewUrl, WebviewWindowBuilder, Window};

use crate::{browser, geometry, tray};

/// Prefix for every pop-out chat window and webview label.
/// Distinct from `main` and from built-in browser tabs (`tab-<n>`), matching
/// `capabilities/chat-window.json` (`"webviews": ["chat-win-*"]`).
pub const LABEL_PREFIX: &str = "chat-win-";

/// Starting size for a pop-out conversation window in logical pixels.
const DEFAULT_SIZE: (f64, f64) = (640.0, 740.0);

/// Smallest allowed pop-out size: narrow enough to tile several windows across
/// one monitor while keeping the titlebar and composer comfortable.
const MIN_SIZE: (f64, f64) = (360.0, 340.0);

/// Offset between consecutive pop-out windows so newly opened chats stay
/// distinguishable instead of stacking on top of each other.
const CASCADE_STEP: f64 = 32.0;
const MAX_CASCADE_STEPS: u64 = 8;

/// How often a resize may rewrite the remembered pop-out size on disk.
const SAVE_EVERY: Duration = Duration::from_millis(750);

/// Only these cross-window requests may be forwarded from a pop-out window
/// back to the main console.
const ALLOWED_FORWARD_ACTIONS: &[&str] = &[
    "view",
    "popup",
    "browser",
    "new-chat",
    "open-chat",
    "beside",
];

#[derive(Clone, Debug)]
struct ChatWindowEntry {
    chat_id: String,
    pinned: bool,
}

#[derive(Default)]
pub struct ChatWindowsState {
    next: AtomicU64,
    cascade: AtomicU64,
    open_lock: tokio::sync::Mutex<()>,
    entries: Mutex<HashMap<String, ChatWindowEntry>>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct SavedSize {
    width: f64,
    height: f64,
}

impl SavedSize {
    fn usable(&self) -> bool {
        self.width.is_finite()
            && self.height.is_finite()
            && self.width >= MIN_SIZE.0
            && self.height >= MIN_SIZE.1
    }
}

static LAST_SIZE_WRITE: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Clone, Debug, Serialize)]
pub struct ChatWindowInfo {
    pub label: String,
    pub chat_id: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChatWindowStateView {
    pub label: String,
    pub chat_id: Option<String>,
    pub pinned: bool,
    pub open_chat_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
struct FocusInMainPayload {
    #[serde(rename = "chatId")]
    chat_id: String,
}

#[derive(Clone, Debug, Serialize)]
struct ForwardActionPayload {
    kind: String,
    payload: serde_json::Value,
}

#[derive(Clone, Debug, Serialize)]
struct OpenListPayload {
    #[serde(rename = "chatIds")]
    chat_ids: Vec<String>,
}

pub fn is_chat_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

/// Every live pop-out webview label, for shell-level broadcasts such as
/// `daemon:status`. Built-in browser tabs (`tab-*`) are never included.
pub fn all_labels(app: &AppHandle) -> Vec<String> {
    let state = app.state::<ChatWindowsState>();
    let entries = state.entries.lock().expect("chat windows lock");
    entries.keys().cloned().collect()
}

pub fn has_open_windows(app: &AppHandle) -> bool {
    let state = app.state::<ChatWindowsState>();
    let mut entries = state.entries.lock().expect("chat windows lock");
    entries.retain(|label, _| app.get_webview_window(label).is_some());
    !entries.is_empty()
}

fn open_chat_ids_locked(entries: &HashMap<String, ChatWindowEntry>) -> Vec<String> {
    let mut ids: Vec<String> = entries.values().map(|e| e.chat_id.clone()).collect();
    ids.sort();
    ids.dedup();
    ids
}

fn emit_open_list(app: &AppHandle) {
    let chat_ids = {
        let state = app.state::<ChatWindowsState>();
        let mut entries = state.entries.lock().expect("chat windows lock");
        entries.retain(|label, _| app.get_webview_window(label).is_some());
        open_chat_ids_locked(&entries)
    };
    let payload = OpenListPayload { chat_ids };
    let _ = app.emit_to(browser::console(), "chat-window:list", payload.clone());
    for label in all_labels(app) {
        let _ = app.emit_to(
            EventTarget::Webview { label },
            "chat-window:list",
            payload.clone(),
        );
    }
}

/// Percent-encode one query parameter value per RFC 3986 unreserved characters.
pub(crate) fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Compute the initial size and position of a pop-out window on `work`.
///
/// The size is fitted into `work` (never below `MIN_SIZE` unless the display
/// itself is smaller). Consecutive windows cascade down-right by `CASCADE_STEP`
/// and clamp inside `work` so the draggable titlebar is always reachable.
pub(crate) fn place_popout(
    saved_size: Option<(f64, f64)>,
    work: geometry::Rect,
    cascade_index: u64,
) -> ((f64, f64), (f64, f64)) {
    let want = saved_size
        .filter(|(w, h)| w.is_finite() && h.is_finite() && *w >= MIN_SIZE.0 && *h >= MIN_SIZE.1)
        .unwrap_or(DEFAULT_SIZE);
    let size = geometry::fit(want, MIN_SIZE, (work.width, work.height));
    let base = geometry::centred(size, work);
    let step = (cascade_index % MAX_CASCADE_STEPS) as f64;
    // Start slightly up-left of center so the cascade fans across the center
    // of the screen rather than drifting straight into the bottom-right corner.
    let shift = (step - 1.5) * CASCADE_STEP;
    let max_x = (work.x + work.width - size.0).max(work.x);
    let max_y = (work.y + work.height - size.1).max(work.y);
    let x = (base.0 + shift).clamp(work.x, max_x);
    let y = (base.1 + shift).clamp(work.y, max_y);
    (size, (x, y))
}

fn size_store_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("chat_window.json"))
}

fn read_saved_size(app: &AppHandle) -> Option<(f64, f64)> {
    let path = size_store_path(app)?;
    let raw = std::fs::read(path).ok()?;
    let saved: SavedSize = serde_json::from_slice(&raw).ok()?;
    saved.usable().then_some((saved.width, saved.height))
}

fn write_saved_size(window: &Window) {
    if !geometry::window_is_resting(window) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let logical = size.to_logical::<f64>(scale);
    let saved = SavedSize {
        width: logical.width,
        height: logical.height,
    };
    if !saved.usable() {
        return;
    }
    if let Some(path) = size_store_path(window.app_handle()) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec(&saved) {
            let _ = std::fs::write(path, json);
        }
    }
}

pub fn remember_size(window: &Window) {
    if !geometry::window_is_resting(window) {
        return;
    }
    {
        let mut last = LAST_SIZE_WRITE.lock().expect("chat window size lock");
        if last.is_some_and(|at| at.elapsed() < SAVE_EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    write_saved_size(window);
}

pub fn save_size_now(window: &Window) {
    write_saved_size(window);
}

fn active_work_area(app: &AppHandle) -> Option<geometry::Rect> {
    if let Some(main) = app.get_window("main") {
        if let Ok(Some(monitor)) = main.current_monitor() {
            let scale = monitor.scale_factor();
            let work = monitor.work_area();
            return Some(geometry::Rect {
                x: work.position.x as f64 / scale,
                y: work.position.y as f64 / scale,
                width: work.size.width as f64 / scale,
                height: work.size.height as f64 / scale,
            });
        }
    }
    geometry::screens(app).map(|(_, primary)| primary)
}

fn sanitize_window_title(title: Option<&str>) -> String {
    let trimmed = title.unwrap_or("").trim();
    if trimmed.is_empty() {
        "RMA".to_string()
    } else {
        format!("{trimmed} - RMA")
    }
}

/// Open a conversation in its own standalone window, or focus the existing
/// window if this conversation is already popped out.
///
/// This command must be async: WebView2 window creation can deadlock inside
/// a synchronous Tauri IPC handler on Windows.
#[tauri::command]
pub async fn chat_window_open(
    app: AppHandle,
    chat_id: String,
    title: Option<String>,
) -> Result<ChatWindowInfo, String> {
    let chat_id = chat_id.trim().to_string();
    if chat_id.is_empty() {
        return Err("chat_id must not be empty".into());
    }

    // Serialize the lookup and creation across async calls without holding
    // the entries lock while the native event loop creates a window.
    let state = app.state::<ChatWindowsState>();
    let _opening = state.open_lock.lock().await;

    // If this chat already has a live pop-out window, bring it forward instead
    // of creating a duplicate.
    let existing = {
        let mut entries = state.entries.lock().expect("chat windows lock");
        entries.retain(|label, _| app.get_webview_window(label).is_some());
        entries
            .iter()
            .find(|(_, entry)| entry.chat_id == chat_id)
            .map(|(label, entry)| (label.clone(), entry.clone()))
    };
    if let Some((label, entry)) = existing {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            return Ok(ChatWindowInfo {
                label,
                chat_id: entry.chat_id,
                pinned: entry.pinned,
            });
        }
    }

    let seq = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    let label = format!("{LABEL_PREFIX}{seq}");
    let cascade = state.cascade.fetch_add(1, Ordering::Relaxed);
    let url = format!(
        "index.html?window=chat&chatId={}",
        encode_query_component(&chat_id)
    );
    let win_title = sanitize_window_title(title.as_deref());

    let (size, pos) = match active_work_area(&app) {
        Some(work) => place_popout(read_saved_size(&app), work, cascade),
        None => (
            read_saved_size(&app).unwrap_or(DEFAULT_SIZE),
            (
                120.0 + (cascade % MAX_CASCADE_STEPS) as f64 * CASCADE_STEP,
                80.0,
            ),
        ),
    };

    let builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
        .title(&win_title)
        .inner_size(size.0, size.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .position(pos.0, pos.1)
        .resizable(true)
        .disable_drag_drop_handler()
        .background_color(tauri::window::Color(0x17, 0x18, 0x1b, 0xff));

    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(14.0, 12.0));

    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);

    let win = builder.build().map_err(|e| e.to_string())?;

    if let Some(webview) = app.get_webview(&label) {
        browser::no_engine_menu(&webview);
        #[cfg(target_os = "linux")]
        crate::linux_window::resize_from_edges(&webview);
    }

    {
        let mut entries = state.entries.lock().expect("chat windows lock");
        entries.insert(
            label.clone(),
            ChatWindowEntry {
                chat_id: chat_id.clone(),
                pinned: false,
            },
        );
    }
    let _ = win.set_focus();
    emit_open_list(&app);

    Ok(ChatWindowInfo {
        label,
        chat_id,
        pinned: false,
    })
}

/// The window of its own this chat is shown in, when it has one.
pub(crate) fn window_for(app: &AppHandle, chat_id: &str) -> Option<String> {
    let state = app.state::<ChatWindowsState>();
    let entries = state.entries.lock().expect("chat windows lock");
    entries
        .iter()
        .find(|(label, entry)| entry.chat_id == chat_id && app.get_webview_window(label).is_some())
        .map(|(label, _)| label.clone())
}

/// Toggle always-on-top for the calling pop-out window independently of other
/// windows and of the main window's preference.
#[tauri::command]
pub fn chat_window_set_pin(app: AppHandle, window: Window, pinned: bool) -> Result<bool, String> {
    let label = window.label().to_string();
    if !is_chat_window(&label) {
        return Err("only pop-out conversation windows can toggle this pin".into());
    }
    window
        .set_always_on_top(pinned)
        .map_err(|e| e.to_string())?;
    let state = app.state::<ChatWindowsState>();
    let mut entries = state.entries.lock().expect("chat windows lock");
    if let Some(entry) = entries.get_mut(&label) {
        entry.pinned = pinned;
    }
    Ok(pinned)
}

/// Read the calling window's pop-out state plus the list of chat IDs currently
/// open in standalone windows.
#[tauri::command]
pub fn chat_window_state(app: AppHandle, window: Window) -> ChatWindowStateView {
    let label = window.label().to_string();
    let state = app.state::<ChatWindowsState>();
    let mut entries = state.entries.lock().expect("chat windows lock");
    entries.retain(|k, _| app.get_webview_window(k).is_some());
    let own = entries.get(&label).cloned();
    let open_chat_ids = open_chat_ids_locked(&entries);
    ChatWindowStateView {
        label,
        chat_id: own.as_ref().map(|e| e.chat_id.clone()),
        pinned: own.is_some_and(|e| e.pinned),
        open_chat_ids,
    }
}

/// Update the tracked chat ID and native taskbar title for the calling pop-out
/// window (for example after renaming or forking via edit-and-rewind).
#[tauri::command]
pub fn chat_window_update(
    app: AppHandle,
    window: Window,
    chat_id: Option<String>,
    title: Option<String>,
) -> Result<(), String> {
    let label = window.label().to_string();
    if !is_chat_window(&label) {
        return Err("only pop-out conversation windows can update their binding".into());
    }
    let mut list_changed = false;
    if let Some(next_id) = chat_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let state = app.state::<ChatWindowsState>();
        let mut entries = state.entries.lock().expect("chat windows lock");
        if let Some(entry) = entries.get_mut(&label) {
            if entry.chat_id != next_id {
                entry.chat_id = next_id;
                list_changed = true;
            }
        }
    }
    if let Some(next_title) = title {
        let _ = window.set_title(&sanitize_window_title(Some(&next_title)));
    }
    if list_changed {
        emit_open_list(&app);
    }
    Ok(())
}

/// Reopen this pop-out conversation in the main window, bring the main window
/// to the front, and close this standalone window.
#[tauri::command]
pub fn chat_window_dock(
    app: AppHandle,
    window: Window,
    chat_id: Option<String>,
) -> Result<(), String> {
    let label = window.label().to_string();
    if !is_chat_window(&label) {
        return Err("only pop-out conversation windows can dock back into main".into());
    }
    let resolved_id = chat_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let state = app.state::<ChatWindowsState>();
            let entries = state.entries.lock().expect("chat windows lock");
            entries.get(&label).map(|e| e.chat_id.clone())
        })
        .ok_or("no conversation to reopen")?;

    tray::show_main(&app);
    let _ = app.emit_to(
        browser::console(),
        "chat-window:focus-in-main",
        FocusInMainPayload {
            chat_id: resolved_id,
        },
    );
    let _ = window.close();
    Ok(())
}

/// Bring the main window to the front without closing the calling pop-out.
#[tauri::command]
pub fn chat_window_show_main(app: AppHandle) -> Result<(), String> {
    tray::show_main(&app);
    Ok(())
}

/// Forward an app-level navigation request (such as Settings, Plugins, or
/// opening a dev server in the built-in browser) from a pop-out window to the
/// main window.
#[tauri::command]
pub fn chat_window_forward_action(
    app: AppHandle,
    window: Window,
    kind: String,
    payload: serde_json::Value,
) -> Result<(), String> {
    if !is_chat_window(window.label()) {
        return Err("only pop-out conversation windows can forward actions".into());
    }
    if !ALLOWED_FORWARD_ACTIONS.contains(&kind.as_str()) {
        return Err(format!("unsupported forwarded action: {kind}"));
    }
    tray::show_main(&app);
    let _ = app.emit_to(
        browser::console(),
        "chat-window:forward-action",
        ForwardActionPayload { kind, payload },
    );
    Ok(())
}

/// Called from `desktop.rs` when a pop-out window is destroyed. Cleans up
/// tracking state, notifies the main window's sidebar, and exits the app if no
/// visible window remains and tray keep-running is disabled.
pub fn on_window_destroyed(app: &AppHandle, label: &str) {
    if !is_chat_window(label) {
        return;
    }
    let remaining = {
        let state = app.state::<ChatWindowsState>();
        let mut entries = state.entries.lock().expect("chat windows lock");
        entries.remove(label);
        entries.retain(|k, _| app.get_webview_window(k).is_some());
        entries.len()
    };
    emit_open_list(app);
    if remaining == 0 && !tray::keeps_running(app) {
        let main_visible = app
            .get_window("main")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        // The last window on screen. The question needs one to stand over.
        if !main_visible {
            let asked = app.get_window("main").is_some_and(|main| {
                let asks = tray::ask_before_quitting(&main);
                if asks {
                    tray::show_main(app);
                }
                asks
            });
            if !asked {
                app.exit(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        encode_query_component, is_chat_window, place_popout, sanitize_window_title, DEFAULT_SIZE,
        MIN_SIZE,
    };
    use crate::geometry::Rect;

    fn work(width: f64, height: f64) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    #[test]
    fn label_prefix_never_matches_main_or_browser_tabs() {
        assert!(is_chat_window("chat-win-1"));
        assert!(is_chat_window("chat-win-42"));
        assert!(!is_chat_window("main"));
        assert!(!is_chat_window("tab-1"));
        assert!(!is_chat_window("chat-1"));
    }

    #[test]
    fn query_component_encoding_handles_reserved_and_utf8_characters() {
        assert_eq!(encode_query_component("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(
            encode_query_component("a/b?c=d&e#f g"),
            "a%2Fb%3Fc%3Dd%26e%23f%20g"
        );
    }

    #[test]
    fn consecutive_popouts_cascade_inside_the_monitor_work_area() {
        let screen = work(1920.0, 1040.0);
        let (s0, p0) = place_popout(None, screen, 0);
        let (s1, p1) = place_popout(None, screen, 1);
        let (s2, p2) = place_popout(None, screen, 2);
        assert_eq!(s0, DEFAULT_SIZE);
        assert_eq!(s1, DEFAULT_SIZE);
        assert_eq!(s2, DEFAULT_SIZE);
        assert!(p1.0 > p0.0 && p1.1 > p0.1);
        assert!(p2.0 > p1.0 && p2.1 > p1.1);
    }

    #[test]
    fn popout_shrinks_and_clamps_on_small_displays() {
        let small = work(500.0, 480.0);
        let (size, pos) = place_popout(Some((900.0, 900.0)), small, 7);
        assert_eq!(size, (500.0, 480.0));
        assert_eq!(pos, (0.0, 0.0));
    }

    #[test]
    fn invalid_saved_size_falls_back_to_default() {
        let screen = work(1920.0, 1040.0);
        let (size, _) = place_popout(Some((100.0, 50.0)), screen, 0);
        assert_eq!(size, DEFAULT_SIZE);
        let (saved_ok, _) = place_popout(Some((MIN_SIZE.0, MIN_SIZE.1)), screen, 0);
        assert_eq!(saved_ok, MIN_SIZE);
    }

    #[test]
    fn window_title_falls_back_when_blank() {
        assert_eq!(sanitize_window_title(None), "RMA");
        assert_eq!(sanitize_window_title(Some("   ")), "RMA");
        assert_eq!(
            sanitize_window_title(Some("Germany latency")),
            "Germany latency - RMA"
        );
    }
}
