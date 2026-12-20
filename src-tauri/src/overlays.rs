//! Desktop overlay windows. Nothing is created until a feature opts in.
//! The page is compiled into the feature with `include_str!`, not loaded
//! through the console, the dev server, a file URL or a caller's URL.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::async_runtime::{self, JoinHandle};
use tauri::http::{Method, Request, Response, StatusCode};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Wry,
};
use tokio::sync::oneshot;

mod rules;
use rules::{ignore_cursor, overlay_label, page_url, place, Bounds, PAGE, SCHEME};
pub(crate) use rules::{Align, ClickMode, HitRegion};

#[derive(Default)]
struct Pages(Mutex<HashMap<String, &'static str>>);

pub(crate) fn install(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    builder.manage(Pages::default()).register_uri_scheme_protocol(SCHEME, |ctx, request| {
        let page = ctx.app_handle().state::<Pages>();
        let body = serve(&page, ctx.webview_label(), &request);
        Response::builder()
            .status(if body.is_some() { StatusCode::OK } else { StatusCode::NOT_FOUND })
            .header("content-type", "text/html; charset=utf-8")
            .header("cache-control", "no-store")
            .header("x-content-type-options", "nosniff")
            .header("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
            .body(body.unwrap_or_default().as_bytes())
            .expect("static overlay response headers")
    })
}

fn serve(pages: &Pages, label: &str, request: &Request<Vec<u8>>) -> Option<&'static str> {
    if request.method() != Method::GET || !page_url(&request.uri().to_string()) {
        return None;
    }
    pages.0.lock().ok()?.get(label).copied()
}

/// Options for explicit show. A caller can choose any connected monitor, or
/// default to the main window's monitor (then the primary monitor).
pub(crate) struct Placement<'a> {
    pub monitor: Option<&'a Monitor>,
    pub size: (f64, f64),
    pub anchor: (Align, Align),
    pub inset: f64,
}

pub(crate) struct Overlay {
    window: WebviewWindow,
    poll: Option<Poll>,
}

impl Overlay {
    /// Create a hidden window. Call from an async command or a worker, not a
    /// synchronous IPC command or window event (WebView2 creation can block).
    pub(crate) fn create(app: &AppHandle, kind: &str, html: &'static str) -> Result<Self, String> {
        let label = overlay_label(kind).ok_or("Invalid overlay kind")?;
        {
            use std::collections::hash_map::Entry;
            let pages = app.state::<Pages>();
            let mut pages = pages.0.lock().expect("overlay pages lock");
            match pages.entry(label.clone()) {
                Entry::Occupied(_) => return Err("This overlay already exists".into()),
                Entry::Vacant(page) => page.insert(html),
            };
        }
        let builder = WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::CustomProtocol(PAGE.parse().expect("static overlay URL")),
        )
        .title("RMA")
        .visible(false)
        .focused(false)
        .focusable(false)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .devtools(false)
        .disable_drag_drop_handler()
        .on_navigation(|url| page_url(url.as_str()))
        .on_new_window(|_, _| NewWindowResponse::Deny);
        // macOS window transparency requires Tauri's private API feature.
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true);
        match builder.build() {
            Ok(window) => Ok(Self { window, poll: None }),
            Err(error) => {
                remove_page(app, &label);
                Err(error.to_string())
            }
        }
    }

    pub(crate) fn show(&mut self, placement: Placement<'_>, mode: ClickMode) -> Result<(), String> {
        let app = self.window.app_handle();
        let monitor = placement
            .monitor
            .cloned()
            .or_else(|| {
                app.get_window("main")
                    .and_then(|window| window.current_monitor().ok().flatten())
                    .or_else(|| app.primary_monitor().ok().flatten())
            })
            .ok_or("No display is available for this overlay")?;
        let area = monitor.work_area();
        let work = Bounds {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width,
            height: area.size.height,
        };
        let bounds = place(
            work,
            monitor.scale_factor(),
            placement.size,
            placement.anchor,
            placement.inset,
        )
        .ok_or("Invalid overlay placement")?;

        self.stop_poll();
        let window = &self.window;
        let open = (|| {
            window.set_position(PhysicalPosition::new(bounds.x, bounds.y))?;
            window.set_size(PhysicalSize::new(bounds.width, bounds.height))?;
            // A regional overlay starts safe even before its first tick.
            window.set_ignore_cursor_events(!matches!(mode, ClickMode::Interactive))?;
            window.show()
        })();
        if let Err(error) = open {
            let _ = self.hide();
            return Err(error.to_string());
        }
        if let ClickMode::Region(region) = mode {
            self.poll = Some(Poll::start(window.clone(), region));
        }
        Ok(())
    }

    pub(crate) fn hide(&mut self) -> tauri::Result<()> {
        self.stop_poll();
        let _ = self.window.set_ignore_cursor_events(true);
        self.window.hide()
    }

    fn stop_poll(&mut self) {
        if let Some(poll) = self.poll.take() {
            // A closure already queued on the UI thread checks this too.
            poll.live.store(false, Ordering::Release);
            poll.task.abort();
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.stop_poll();
        let _ = self.window.destroy();
        remove_page(self.window.app_handle(), self.window.label());
    }
}

fn remove_page(app: &AppHandle, label: &str) {
    if let Some(pages) = app.try_state::<Pages>() {
        pages.0.lock().expect("overlay pages lock").remove(label);
    }
}

struct Poll {
    live: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl Poll {
    fn start(window: WebviewWindow, region: HitRegion) -> Self {
        let live = Arc::new(AtomicBool::new(true));
        let running = live.clone();
        let task = async_runtime::spawn(async move {
            let mut last = true;
            loop {
                let (send, receive) = oneshot::channel();
                let live = running.clone();
                let current = window.clone();
                if window
                    .run_on_main_thread(move || {
                        // Cursor read, hit test and input-region update are one UI
                        // tick. Hidden windows neither read the pointer nor wake.
                        if !live.load(Ordering::Acquire) || !current.is_visible().unwrap_or(false) {
                            return;
                        }
                        let ignore = ignore_cursor(true, ClickMode::Region(region), || {
                            let pos = current.outer_position().ok()?;
                            let scale = current.scale_factor().ok()?;
                            let pointer = current.cursor_position().ok()?;
                            Some((
                                (pointer.x - f64::from(pos.x)) / scale,
                                (pointer.y - f64::from(pos.y)) / scale,
                            ))
                        });
                        let updated =
                            ignore == last || current.set_ignore_cursor_events(ignore).is_ok();
                        let _ = send.send(if updated { ignore } else { last });
                    })
                    .is_err()
                {
                    break;
                }
                // At most one pending tick, even when the UI thread is busy.
                let Ok(ignore) = receive.await else { break };
                last = ignore;
                tokio::time::sleep(Duration::from_millis(32)).await;
            }
        });
        Self { live, task }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_protocol_only_serves_the_named_overlay_its_own_page() {
        let pages = Pages::default();
        pages
            .0
            .lock()
            .unwrap()
            .insert("ovl-fixture".into(), "<p>Fixture overlay</p>");
        let get = Request::get(PAGE).body(vec![]).unwrap();
        assert_eq!(
            serve(&pages, "ovl-fixture", &get),
            Some("<p>Fixture overlay</p>")
        );
        for untrusted in ["main", "chat-win-1", "tab-1", "ovl-other"] {
            assert_eq!(serve(&pages, untrusted, &get), None);
        }
        let post = Request::post(PAGE).body(vec![]).unwrap();
        assert_eq!(serve(&pages, "ovl-fixture", &post), None);
    }
}
