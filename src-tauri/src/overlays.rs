//! Desktop overlay windows. Nothing is created until a feature opts in.
//! Each one shows the console's own page as `index.html?window=<kind>` and
//! cannot leave it. What it may call is set per kind in capabilities/.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::async_runtime::{self, JoinHandle};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tokio::sync::oneshot;

mod rules;
use rules::{ignore_cursor, overlay_label, own_page, page_path, place};
pub(crate) use rules::{Align, Bounds, ClickMode, HitRegion};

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
    pub(crate) fn create(app: &AppHandle, kind: &str) -> Result<Self, String> {
        let label = overlay_label(kind).ok_or("Invalid overlay kind")?;
        let dev = app
            .config()
            .build
            .dev_url
            .clone()
            .filter(|_| tauri::is_dev());
        let kind = kind.to_owned();
        let builder =
            WebviewWindowBuilder::new(app, &label, WebviewUrl::App(page_path(&kind).into()))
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
                .on_navigation(move |url| own_page(url, &kind, dev.as_ref()))
                .on_new_window(|_, _| NewWindowResponse::Deny);
        // macOS window transparency requires Tauri's private API feature.
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true);
        let window = builder.build().map_err(|error| error.to_string())?;
        if let Some(webview) = app.get_webview(&label) {
            crate::browser::no_engine_menu(&webview);
        }
        keep_off_switcher(&window);
        Ok(Self { window, poll: None })
    }

    pub(crate) fn window(&self) -> &WebviewWindow {
        &self.window
    }

    /// Runs `tick` on the UI thread, again after whatever it answers, until the
    /// overlay is dropped or hidden. For an overlay whose shape and pointer
    /// rules are its own; it replaces the region worker, never joins it.
    pub(crate) fn watch(&mut self, tick: impl FnMut(&WebviewWindow) -> Duration + Send + 'static) {
        self.stop_poll();
        self.poll = Some(Poll::watch(self.window.clone(), tick));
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
                        let updated = ignore == last || set_click_through(&current, ignore);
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

    fn watch(
        window: WebviewWindow,
        tick: impl FnMut(&WebviewWindow) -> Duration + Send + 'static,
    ) -> Self {
        let live = Arc::new(AtomicBool::new(true));
        let running = live.clone();
        let tick = Arc::new(Mutex::new(tick));
        let task = async_runtime::spawn(async move {
            loop {
                let (send, receive) = oneshot::channel();
                let (live, current, tick) = (running.clone(), window.clone(), tick.clone());
                if window
                    .run_on_main_thread(move || {
                        if !live.load(Ordering::Acquire) {
                            return;
                        }
                        let _ = send.send((tick.lock().expect("overlay tick lock"))(&current));
                    })
                    .is_err()
                {
                    break;
                }
                // At most one pending tick, even when the UI thread is busy.
                let Ok(wait) = receive.await else { break };
                tokio::time::sleep(wait).await;
            }
        });
        Self { live, task }
    }
}

/// Puts an overlay at physical bounds. A move across displays can rescale the
/// window, so the size is set again and read back once.
pub(crate) fn place_window(window: &WebviewWindow, bounds: Bounds) -> tauri::Result<()> {
    let size = PhysicalSize::new(bounds.width, bounds.height);
    let at = PhysicalPosition::new(bounds.x, bounds.y);
    window.set_size(size)?;
    window.set_position(at)?;
    window.set_size(size)?;
    window.set_always_on_top(true)?;
    if window.inner_size().is_ok_and(|got| got != size) {
        window.set_size(size)?;
        window.set_position(at)?;
    }
    Ok(())
}

/// Click-through on or off; answers whether the window took it.
pub(crate) fn set_click_through(window: &WebviewWindow, ignore: bool) -> bool {
    let done = window.set_ignore_cursor_events(ignore).is_ok();
    // The windowing layer rebuilds the extended style when it does this.
    keep_off_switcher(window);
    done
}

/// An overlay is a tool window that a click never activates: no taskbar (the
/// system's or a replacement) and no Alt+Tab lists it.
fn keep_off_switcher(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        };
        let current = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Ok(hwnd) = current.hwnd() else { return };
            // SAFETY: the handle belongs to a live window of this process, and
            // this runs on the thread that owns it.
            unsafe {
                let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let want = (style | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize)
                    & !(WS_EX_APPWINDOW.0 as isize);
                if want != style {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}
