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
use tokio::sync::{oneshot, Notify};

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
    /// `wake.notify_one()` brings the next tick forward, so a slow glance does
    /// not outlast the change that ends it.
    pub(crate) fn watch(
        &mut self,
        wake: Arc<Notify>,
        tick: impl FnMut(&WebviewWindow) -> Duration + Send + 'static,
    ) {
        self.stop_poll();
        self.poll = Some(Poll::watch(self.window.clone(), wake, tick));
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
            show_inactive(window)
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
        wake: Arc<Notify>,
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
                rest(wait, &wake).await;
            }
        });
        Self { live, task }
    }
}

/// Sleeps between two ticks, or until `wake` says there is something to see.
async fn rest(wait: Duration, wake: &Notify) {
    let _ = tokio::time::timeout(wait, wake.notified()).await;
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

/// Gives an overlay the keyboard, for a field or its own keys. Answers the
/// window that had it, to hand it back to.
pub(crate) fn take_keyboard(window: &WebviewWindow) -> tauri::Result<Option<isize>> {
    #[cfg(windows)]
    let from = {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        // SAFETY: a plain read.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let own = window.hwnd().map(|hwnd| hwnd.0 as isize).ok();
        (front != 0 && Some(front) != own).then_some(front)
    };
    #[cfg(not(windows))]
    let from = None;
    window.set_focusable(true)?;
    keep_off_switcher(window);
    window.set_focus()?;
    Ok(from)
}

/// Makes the overlay unfocusable again and, if it still has the keyboard,
/// hands it back.
pub(crate) fn give_keyboard_back(window: &WebviewWindow, to: Option<isize>) -> tauri::Result<()> {
    #[cfg(windows)]
    if let (Some(to), Ok(own)) = (to, window.hwnd()) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
        // SAFETY: a plain read, and a request the system checks the handle of.
        unsafe {
            if GetForegroundWindow() == own {
                let _ = SetForegroundWindow(HWND(to as *mut _));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = to;
    window.set_focusable(false)?;
    keep_off_switcher(window);
    Ok(())
}

/// Shows an overlay without letting it become the active window. The windowing
/// layer shows a window made hidden with `SW_SHOW`, which activates even a
/// no-activate tool window and takes the keyboard from whoever had it.
pub(crate) fn show_inactive(window: &WebviewWindow) -> tauri::Result<()> {
    let current = window.clone();
    // Inline when already on the UI thread, which owns the window.
    window.run_on_main_thread(move || {
        #[cfg(windows)]
        let shown = current
            .hwnd()
            .and_then(|hwnd| without_activation(hwnd, || current.show()));
        #[cfg(not(windows))]
        let shown = current.show();
        if let Err(error) = shown {
            eprintln!("openremote: an overlay could not be shown: {error}");
        }
    })
}

/// Runs `run`, which shows `window`, while this thread refuses to activate it.
#[cfg(windows)]
fn without_activation<R>(window: windows::Win32::Foundation::HWND, run: impl FnOnce() -> R) -> R {
    use std::cell::Cell;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetWindowThreadProcessId, SetWindowsHookExW, UnhookWindowsHookEx,
        HCBT_ACTIVATE, WH_CBT,
    };

    thread_local!(static REFUSED: Cell<usize> = const { Cell::new(0) });

    unsafe extern "system" fn refuse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HCBT_ACTIVATE as i32 && wparam.0 == REFUSED.get() {
            return LRESULT(1);
        }
        // SAFETY: the arguments are passed on as they came.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    REFUSED.set(window.0 as usize);
    // SAFETY: a hook on the window's own thread, which is the calling one, and
    // taken off before this returns.
    let hook = unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        SetWindowsHookExW(WH_CBT, Some(refuse), None, thread)
    };
    let result = run();
    if let Ok(hook) = hook {
        // SAFETY: the hook set just above.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
    REFUSED.set(0);
    result
}

#[cfg(all(test, windows))]
mod activation_tests {
    use super::without_activation;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindowVisible, ShowWindow, SW_SHOW, WINDOW_EX_STYLE,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    // Declared here so no windows-crate feature is turned on for a test.
    #[link(name = "user32")]
    extern "system" {
        fn CreateDesktopW(
            name: PCWSTR,
            device: PCWSTR,
            mode: *const u8,
            flags: u32,
            access: u32,
            security: *const u8,
        ) -> isize;
        fn SetThreadDesktop(desktop: isize) -> i32;
    }

    fn window(style: WINDOW_EX_STYLE) -> HWND {
        // SAFETY: a system class, on this thread, with no parameters to keep.
        unsafe {
            CreateWindowExW(
                style,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                80,
                24,
                None,
                None,
                None,
                None,
            )
        }
        .expect("a test window")
    }

    #[test]
    fn showing_an_overlay_leaves_the_active_window_alone() {
        // A thread with a desktop of its own, so nothing reaches the screen.
        std::thread::spawn(|| {
            const GENERIC_ALL: u32 = 0x1000_0000;
            // SAFETY: plain calls on a thread that owns no window yet.
            unsafe {
                let null = std::ptr::null();
                let desktop = CreateDesktopW(
                    w!("rma-overlay-test"),
                    PCWSTR::null(),
                    null,
                    0,
                    GENERIC_ALL,
                    null,
                );
                assert!(desktop != 0 && SetThreadDesktop(desktop) != 0);
            }
            let other = window(WINDOW_EX_STYLE(0));
            let overlay = window(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
            // SAFETY: both windows belong to this thread and are alive.
            unsafe {
                let _ = ShowWindow(other, SW_SHOW);
                let _ = SetActiveWindow(other);
                assert_eq!(GetActiveWindow(), other);
                // What the windowing layer does for a window made hidden.
                without_activation(overlay, || {
                    let _ = ShowWindow(overlay, SW_SHOW);
                });
                assert!(IsWindowVisible(overlay).as_bool());
                assert_eq!(GetActiveWindow(), other, "showing it took the keyboard");
                // The hook is gone: a later activation is not refused.
                let _ = SetActiveWindow(overlay);
                assert_eq!(GetActiveWindow(), overlay);
                let _ = DestroyWindow(overlay);
                let _ = DestroyWindow(other);
            }
        })
        .join()
        .expect("the window thread");
    }
}

#[cfg(test)]
mod rest_tests {
    use std::time::{Duration, Instant};

    #[test]
    fn a_nudge_ends_the_wait_between_two_ticks() {
        let wake = tokio::sync::Notify::new();
        // Said before the loop reached its rest: still heard.
        wake.notify_one();
        let started = Instant::now();
        tauri::async_runtime::block_on(super::rest(Duration::from_secs(2), &wake));
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
