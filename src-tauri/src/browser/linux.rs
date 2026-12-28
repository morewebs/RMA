//! WebKitGTK specifics for the browser's tabs, the counterpart of `win.rs`:
//! the page's picture, the browser's keys taken before the page sees them,
//! history, find in page, permissions and full screen. Calls run on the
//! window's thread (`with_webview`) and answer back over a channel.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use gtk::gdk::{self, keys::constants as key, ModifierType};
use gtk::glib::Propagation;
use gtk::prelude::*;
use gtk::{cairo, gio};
use tauri::{AppHandle, Emitter, Webview};
use webkit2gtk::{
    FindController, FindControllerExt, FindOptions, GeolocationPermissionRequest, HitTestResultExt,
    NotificationPermissionRequest, PermissionRequest, PermissionRequestExt,
    PointerLockPermissionRequest, SnapshotOptions, SnapshotRegion, UserMediaPermissionRequest,
    UserMediaPermissionRequestExt, WebContextExt, WebView, WebViewExt,
};

use super::{Clip, FindState, KeyPress, PermissionAsk, Status, TAKEN};

/// The most matches find in page counts before it stops.
const MOST_MATCHES: u32 = 1000;

/// A key and the modifiers held, as a chord (`Mod+Shift+T`).
fn chord(key: gdk::keys::Key, held: ModifierType) -> Option<String> {
    let name = match key {
        key::Tab | key::ISO_Left_Tab => "Tab".to_string(),
        key::Left => "Left".into(),
        key::Right => "Right".into(),
        key::F5 => "F5".into(),
        key::F12 => "F12".into(),
        other => {
            let letter = other.to_unicode().filter(char::is_ascii_graphic)?;
            letter.to_ascii_uppercase().to_string()
        }
    };
    let mut parts = Vec::new();
    if held.contains(ModifierType::CONTROL_MASK) {
        parts.push("Mod");
    }
    if held.contains(ModifierType::MOD1_MASK) {
        parts.push("Alt");
    }
    if held.contains(ModifierType::SHIFT_MASK) {
        parts.push("Shift");
    }
    parts.push(&name);
    Some(parts.join("+"))
}

/// The browser's chord for a key press, if it is one of the browser's. On a
/// keyboard that types another alphabet, the Latin letter of the same key.
fn taken(event: &gdk::EventKey) -> Option<String> {
    let ours = |key| chord(key, event.state()).filter(|c| TAKEN.contains(&c.as_str()));
    ours(event.keyval()).or_else(|| {
        if event.keyval().to_unicode().is_none_or(|c| c.is_ascii()) {
            return None;
        }
        gdk::Keymap::for_display(&gdk::Display::default()?)?
            .entries_for_keycode(event.hardware_keycode().into())
            .into_iter()
            .find_map(|(_, value)| ours(value.into()))
    })
}

/// Hook a new tab: its keys, what the toolbar and tab strip show about its
/// page, its searches, and what the page asks of the browser.
pub fn attach(app: &AppHandle, webview: &Webview, icons: Option<PathBuf>) {
    let (app, tab) = (app.clone(), webview.label().to_string());
    let _ = webview.with_webview(move |platform| {
        let view = platform.inner();
        watch_keys(&view, &app, &tab);
        watch_page(&view, &app, &tab, icons);
        watch_find(&view, &app, &tab);
        watch_requests(&view, &app, &tab);
    });
}

fn watch_keys(view: &WebView, app: &AppHandle, tab: &str) {
    let (app, tab) = (app.clone(), tab.to_string());
    view.connect_key_press_event(move |_, event| {
        let Some(chord) = taken(event) else {
            return Propagation::Proceed;
        };
        let _ = app.emit_to(
            super::console(),
            "browser:key",
            KeyPress {
                tab: tab.clone(),
                chord,
            },
        );
        Propagation::Stop
    });
}

/// Whether back and forward go anywhere, the page's icon, and the address of
/// a link under the pointer.
fn watch_page(view: &WebView, app: &AppHandle, tab: &str, icons: Option<PathBuf>) {
    if let Some(history) = view.back_forward_list() {
        let (app, tab, view) = (app.clone(), tab.to_string(), view.downgrade());
        history.connect_local("changed", false, move |_| {
            if let Some(view) = view.upgrade() {
                let (back, forward) = (view.can_go_back(), view.can_go_forward());
                super::update(&app, &tab, |t| {
                    t.can_back = back;
                    t.can_forward = forward;
                });
            }
            None
        });
    }

    // WebKit only fetches icons once it has a place to keep them.
    if let (Some(dir), Some(context)) = (icons, view.context()) {
        context.set_favicon_database_directory(dir.to_str());
    }
    {
        let (app, tab) = (app.clone(), tab.to_string());
        view.connect_favicon_notify(move |view| {
            let icon = view.favicon().and_then(|s| picture(s, None, "png").ok());
            super::update(&app, &tab, |t| t.favicon = icon);
        });
    }

    let (app, tab) = (app.clone(), tab.to_string());
    let last = RefCell::new(String::new());
    view.connect_mouse_target_changed(move |_, hit, _| {
        let text = hit
            .link_uri()
            .filter(|_| hit.context_is_link())
            .map(String::from)
            .unwrap_or_default();
        if *last.borrow() == text {
            return;
        }
        last.replace(text.clone());
        let _ = app.emit_to(
            super::console(),
            "browser:status",
            Status {
                tab: tab.clone(),
                text,
            },
        );
    });
}

/// A picture as a data URL, or a part of it given in the page's pixels
/// together with the page's width.
fn picture(
    surface: cairo::Surface,
    part: Option<(Clip, f64)>,
    format: &str,
) -> Result<String, String> {
    let image = cairo::ImageSurface::try_from(surface).map_err(|_| "no picture came back")?;
    // On a sharper screen the picture has more pixels than the page: take
    // them all, not the page's size of them.
    image.set_device_scale(1.0, 1.0);
    let (full_w, full_h) = (image.width(), image.height());
    let (mut x, mut y, mut w, mut h) = (0, 0, full_w, full_h);
    if let Some((clip, page)) = part {
        let scale = if page > 0.0 {
            f64::from(full_w) / page
        } else {
            1.0
        };
        let px = |v: f64| (v * scale).round() as i32;
        x = px(clip.x).clamp(0, (full_w - 1).max(0));
        y = px(clip.y).clamp(0, (full_h - 1).max(0));
        w = px(clip.width).clamp(1, (full_w - x).max(1));
        h = px(clip.height).clamp(1, (full_h - y).max(1));
    }
    let pixels = gdk::pixbuf_get_from_surface(&image, x, y, w, h).ok_or("no picture came back")?;
    let options: &[(&str, &str)] = if format == "jpeg" {
        &[("quality", "80")]
    } else {
        &[]
    };
    let bytes = pixels
        .save_to_bufferv(format, options)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/{format};base64,{}",
        BASE64.encode(bytes)
    ))
}

/// A picture of what the tab shows, or of a part of it.
pub async fn capture(webview: &Webview, clip: Option<Clip>) -> Result<String, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
    webview
        .with_webview(move |platform| {
            let view = platform.inner();
            let page = f64::from(view.allocated_width()) / view.zoom_level().max(0.01);
            view.snapshot(
                SnapshotRegion::Visible,
                SnapshotOptions::NONE,
                None::<&gio::Cancellable>,
                move |shot| {
                    let part = clip.map(|clip| (clip, page));
                    let made = shot
                        .map_err(|e| e.to_string())
                        .and_then(|surface| picture(surface, part, "jpeg"));
                    let _ = tx.send(made);
                },
            );
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "the tab did not answer".to_string())?
}

fn watch_find(view: &WebView, app: &AppHandle, tab: &str) {
    let Some(finder) = view.find_controller() else {
        return;
    };
    // WebKit says how many matches there are, not which one is shown.
    let report = |app: AppHandle, tab: String| {
        move |count: u32| {
            let _ = app.emit_to(
                super::console(),
                "browser:find",
                FindState {
                    tab: tab.clone(),
                    count: count.min(MOST_MATCHES) as i32,
                    active: 0,
                },
            );
        }
    };
    let found = report(app.clone(), tab.to_string());
    finder.connect_found_text(move |_, count| found(count));
    let failed = report(app.clone(), tab.to_string());
    finder.connect_failed_to_find_text(move |_| failed(0));
}

pub fn find(webview: &Webview, term: String, step: i32) -> Result<(), String> {
    webview
        .with_webview(move |platform| {
            let Some(finder) = platform.inner().find_controller() else {
                return;
            };
            if term.is_empty() {
                finder.search_finish();
            } else if step != 0 && searching_for(&finder, &term) {
                if step < 0 {
                    finder.search_previous();
                } else {
                    finder.search_next();
                }
            } else {
                let options = FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND;
                finder.search(&term, options.bits(), MOST_MATCHES);
            }
        })
        .map_err(|e| e.to_string())
}

fn searching_for(finder: &FindController, term: &str) -> bool {
    FindControllerExt::search_text(finder).is_some_and(|now| now == term)
}

pub fn stop(webview: &Webview) -> Result<(), String> {
    webview
        .with_webview(|platform| platform.inner().stop_loading())
        .map_err(|e| e.to_string())
}

/// Back or forward one page in the tab's own history.
pub fn history(webview: &Webview, step: i32) -> Result<(), String> {
    webview
        .with_webview(move |platform| {
            if step < 0 {
                platform.inner().go_back();
            } else {
                platform.inner().go_forward();
            }
        })
        .map_err(|e| e.to_string())
}

thread_local! {
    /// Sites' requests waiting for the user's answer. They belong to the
    /// window's thread, so they wait there.
    static ASKING: RefCell<HashMap<u64, PermissionRequest>> = RefCell::new(HashMap::new());
}

static ASKS: AtomicU64 = AtomicU64::new(0);

/// What a site asked for, in the console's words. None for what the browser
/// answers itself.
fn permission_kind(request: &PermissionRequest) -> Option<&'static str> {
    if let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() {
        return Some(
            match (media.is_for_video_device(), media.is_for_audio_device()) {
                (true, true) => "camera,microphone",
                (true, false) => "camera",
                (false, true) => "microphone",
                // Sharing the screen: the desktop asks which window itself.
                (false, false) => "screen",
            },
        );
    }
    if request.is::<GeolocationPermissionRequest>() {
        return Some("geolocation");
    }
    if request.is::<NotificationPermissionRequest>() {
        return Some("notifications");
    }
    None
}

/// What a page asks of the browser itself: permissions (held until the user
/// answers in the console; refused when nobody does) and going full screen.
fn watch_requests(view: &WebView, app: &AppHandle, tab: &str) {
    let (a, t) = (app.clone(), tab.to_string());
    view.connect_permission_request(move |view, request| {
        // A game holding the pointer: Esc always gives it back.
        if request.is::<PointerLockPermissionRequest>() {
            request.allow();
            return true;
        }
        let Some(kind) = permission_kind(request) else {
            return false;
        };
        let origin = view
            .uri()
            .and_then(|uri| tauri::Url::parse(&uri).ok())
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default();
        let id = ASKS.fetch_add(1, Ordering::Relaxed) + 1;
        ASKING.with_borrow_mut(|asking| asking.insert(id, request.clone()));
        let _ = a.emit_to(
            super::console(),
            "browser:permission",
            PermissionAsk {
                tab: t.clone(),
                id,
                label: origin.clone(),
                origin,
                kind,
            },
        );
        // Unanswered requests are refused, so a page never waits forever on
        // a question nobody saw.
        gtk::glib::timeout_add_seconds_local_once(60, move || answer(id, false));
        true
    });

    // WebKit fills its own view; the window and the console follow.
    let on = std::rc::Rc::new(Cell::new(false));
    let (a, t, now) = (app.clone(), tab.to_string(), on.clone());
    view.connect_enter_fullscreen(move |_| {
        if !now.replace(true) {
            super::fullscreen_changed(&a, &t, true);
        }
        false
    });
    let (a, t) = (app.clone(), tab.to_string());
    view.connect_leave_fullscreen(move |_| {
        if on.replace(false) {
            super::fullscreen_changed(&a, &t, false);
        }
        false
    });
}

fn answer(id: u64, allow: bool) {
    let Some(request) = ASKING.with_borrow_mut(|asking| asking.remove(&id)) else {
        return;
    };
    if allow {
        request.allow();
    } else {
        request.deny();
    }
}

/// The user's answer to a site's permission request.
pub fn answer_permission(webview: &Webview, id: u64, allow: bool) -> Result<(), String> {
    webview
        .with_webview(move |_| answer(id, allow))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_named_as_the_console_names_them() {
        let ctrl = ModifierType::CONTROL_MASK;
        let shift = ModifierType::SHIFT_MASK;
        for (key, held, name) in [
            (key::t, ctrl, "Mod+T"),
            (key::T, ctrl | shift, "Mod+Shift+T"),
            (key::ISO_Left_Tab, ctrl | shift, "Mod+Shift+Tab"),
            (key::Left, ModifierType::MOD1_MASK, "Alt+Left"),
            (key::F5, ModifierType::empty(), "F5"),
            (key::equal, ctrl, "Mod+="),
            (key::comma, ctrl, "Mod+,"),
            (key::_0, ctrl, "Mod+0"),
        ] {
            let chord = chord(key, held).unwrap();
            assert_eq!(chord, name);
            assert!(TAKEN.contains(&chord.as_str()), "{name}");
        }
        // Num Lock and Caps Lock are held, not pressed.
        let locks = ModifierType::MOD2_MASK | ModifierType::LOCK_MASK;
        assert_eq!(chord(key::T, ctrl | locks).unwrap(), "Mod+T");
        // What the page types stays the page's.
        assert!(!TAKEN.contains(&chord(key::t, ModifierType::empty()).unwrap().as_str()));
        assert_eq!(chord(key::Return, ctrl), None);
    }
}
