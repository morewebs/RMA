//! The phone apps, Android and iOS. Neither has sidecars, so the daemon runs
//! in this process: the same API on loopback for the console, no harnesses (a
//! phone drives the user's machines and runs nothing itself), and data in
//! the app's own private directory. Cloud signs in through the app's own
//! scheme, which the OS hands back here.
//!
//! What only Android has: the built-in browser (a Kotlin plugin), the
//! nightly updater, and the system properties that name the phone. The
//! iPhone app is the same daemon and sign-in without those; its updates come
//! from the App Store.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use openremote_cloud::config::{app_redirect_query, APP_REDIRECT};
use openremote_cloud::CloudConfig;
use openremote_daemon::app::App;
use tauri::{Manager, RunEvent};
#[cfg(target_os = "android")]
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_opener::OpenerExt;

use crate::{DaemonFailure, DaemonFailureKind, DaemonInfo, DaemonState};

/// The daemon, once it has started.
static DAEMON: OnceLock<Arc<App>> = OnceLock::new();

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(DaemonState {
            info: std::sync::Mutex::new(DaemonInfo {
                mobile: true,
                ..DaemonInfo::default()
            }),
        });
    // The built-in browser: native pages over the console, the same
    // browser_* commands and browser:* events as the desktop.
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(crate::mobile_browser::init())
        .plugin(crate::mobile_updates::init())
        .plugin(crate::phone_shell::init())
        .invoke_handler(tauri::generate_handler![
            crate::daemon_info,
            open_url,
            crate::mobile_updates::android_nightly_update_check,
            crate::mobile_updates::android_nightly_update_install,
            crate::mobile_browser::browser_open,
            crate::mobile_browser::browser_features,
            crate::mobile_browser::browser_tabs,
            crate::mobile_browser::browser_close,
            crate::mobile_browser::browser_set_bounds,
            crate::mobile_browser::browser_show,
            crate::mobile_browser::browser_hide,
            crate::mobile_browser::browser_navigate,
            crate::mobile_browser::browser_back,
            crate::mobile_browser::browser_forward,
            crate::mobile_browser::browser_reload,
            crate::mobile_browser::browser_stop,
            crate::mobile_browser::browser_capture,
            crate::mobile_browser::browser_zoom,
            crate::mobile_browser::browser_find,
            crate::mobile_browser::browser_permission,
            crate::mobile_browser::browser_clear_site,
            crate::mobile_browser::browser_clear_data,
            crate::mobile_browser::browser_open_external,
            crate::mobile_browser::browser_share,
            crate::mobile_browser::browser_save_file,
            crate::mobile_browser::browser_reveal,
            crate::mobile_browser::browser_desktop_site,
            crate::mobile_browser::browser_share_sheet,
            crate::mobile_browser::browser_download,
            crate::mobile_browser::browser_haptic,
            crate::phone_shell::phone_haptic,
            crate::phone_shell::phone_theme,
            crate::phone_shell::phone_shared,
            crate::phone_shell::phone_file,
            crate::phone_shell::phone_lock,
            crate::phone_shell::phone_set_lock,
            crate::phone_shell::phone_pressed,
            crate::phone_shell::phone_notice,
            crate::phone_shell::phone_clear_notice,
            crate::phone_shell::phone_work,
            crate::phone_shell::phone_ask_notices,
            crate::phone_shell::phone_notice_settings,
            // ---- feature commands ----
            // Shell feature blocks (docs/shell-features.md): each mobile or
            // all-platform feature appends its commands here, one per line, as
            // crate::features::<module>::<command>, for every command its
            // manifest (src-tauri/features/<id>.json) lists. Nothing else goes
            // in this block; scripts/check-tab-acl.mjs holds it to the manifests.
            // ---- end feature commands ----
        ]);
    // The iPhone: the daemon and the sign-in, nothing else of the shell's.
    #[cfg(target_os = "ios")]
    let builder = builder.invoke_handler(tauri::generate_handler![crate::daemon_info, open_url]);
    builder
        .setup(|app| {
            start_daemon(app.handle().clone(), app.path().app_data_dir()?);
            #[cfg(target_os = "ios")]
            ios::fit_to_safe_area(app.handle());
            #[cfg(target_os = "android")]
            {
                app.deep_link().on_open_url(|event| {
                    for url in event.urls() {
                        sign_in_returned(url.to_string());
                    }
                });
                // The return address can also be what started the app.
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    for url in urls {
                        sign_in_returned(url.to_string());
                    }
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building OpenRemote")
        .run(|_app, event| {
            // iOS delivers external URLs directly through the event loop.
            // Keep the sign-in callback native, rather than broadcasting a
            // URL carrying a sign-in code to the webview.
            #[cfg(target_os = "ios")]
            if let RunEvent::Opened { ref urls, .. } = event {
                for url in urls {
                    // Diagnostics describe the URL's shape, never its
                    // address or parameters, which may carry credentials.
                    eprintln!(
                        "openremote: iOS URL matches sign-in scheme={}, hostless={}, callback path={}, query={}",
                        url.scheme() == "space.moreweb.openremote",
                        url.host_str().is_none_or(str::is_empty),
                        url.path() == "/cloud/callback",
                        url.query().is_some()
                    );
                    sign_in_returned(url.to_string());
                }
            }
            // Back in front: the relay link may have died while the OS had
            // the app frozen. Check it now rather than when the backoff
            // says, so the chats catch up as the screen appears.
            if let RunEvent::Resumed = event {
                if let Some(daemon) = DAEMON.get() {
                    daemon.cloud.reconnect_now();
                }
            }
        });
}

fn start_daemon(app: tauri::AppHandle, data_dir: std::path::PathBuf) {
    eprintln!("openremote: starting the in-app daemon");
    openremote_daemon::plugins::set_app_version(app.package_info().version.to_string());
    tauri::async_runtime::spawn(async move {
        match openremote_daemon::embedded::start(data_dir, cloud_config()).await {
            Ok(daemon) => {
                eprintln!("openremote: the in-app daemon is up at {}", daemon.url);
                let state = app.state::<DaemonState>();
                *state.info.lock().expect("daemon state lock") = DaemonInfo {
                    url: Some(daemon.url),
                    token: Some(daemon.token),
                    data_dir: Some(daemon.data_dir.display().to_string()),
                    mobile: true,
                    ..DaemonInfo::default()
                };
                // Agents can work in the phone's tabs through this daemon.
                #[cfg(target_os = "android")]
                crate::mobile_browser::attach_daemon(&app, &daemon.app);
                let _ = DAEMON.set(daemon.app);
            }
            Err(e) => {
                eprintln!("openremote: the daemon didn't start: {e}");
                // A phone cannot restart it from a button: give the console
                // the reason so it can say to reopen the app.
                let state = app.state::<DaemonState>();
                *state.info.lock().expect("daemon state lock") = DaemonInfo {
                    error: Some(DaemonFailure {
                        kind: DaemonFailureKind::Start,
                        text: e.to_string(),
                    }),
                    mobile: true,
                    ..DaemonInfo::default()
                };
            }
        }
    });
}

fn cloud_config() -> CloudConfig {
    let mut config = CloudConfig::from_env();
    // A build made to try the app against a local stand-in (fake-cloud)
    // carries its address; release builds never set these.
    if let Some(api) = option_env!("OPENREMOTE_CLOUD_API") {
        config.api_base = api.trim_end_matches('/').to_string();
    }
    config.auth_issuer = auth_issuer();
    // "android" or "ios": the Cloud registers a phone, never a machine.
    config.platform = std::env::consts::OS.to_string();
    config.redirect_uri = Some(APP_REDIRECT.to_string());
    config.device_name = device_name();
    config
}

/// The account service this build signs in to: the daemon builds the sign-in
/// page's address from it (`openremote_cloud::oauth`), so it is also the only
/// service whose page may open in the sign-in frame.
fn auth_issuer() -> String {
    match option_env!("OPENREMOTE_AUTH_ISSUER") {
        Some(issuer) => issuer.trim_end_matches('/').to_string(),
        None => CloudConfig::from_env().auth_issuer,
    }
}

/// The phone's own name for itself ("Google Pixel 8"): the hostname every
/// Android device reports is "localhost".
#[cfg(target_os = "android")]
fn device_name() -> String {
    let props = android_system_properties::AndroidSystemProperties::new();
    let maker = props.get("ro.product.manufacturer").unwrap_or_default();
    let model = props.get("ro.product.model").unwrap_or_default();
    let (maker, model) = (maker.trim(), model.trim());
    let name = if model.to_lowercase().starts_with(&maker.to_lowercase()) {
        model.to_string()
    } else {
        let mut chars = maker.chars();
        let maker: String = chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect())
            .unwrap_or_default();
        format!("{maker} {model}")
    };
    let name = name.trim();
    if name.is_empty() {
        "Android phone".to_string()
    } else {
        name.chars().take(64).collect()
    }
}

/// The iPhone's name for itself. Since iOS 16 an app reads only the generic
/// model name ("iPhone") without a special entitlement, and the hostname is
/// no better, so the device list says what it is and the person can rename it.
#[cfg(target_os = "ios")]
fn device_name() -> String {
    "iPhone".to_string()
}

/// The browser came back to the app's scheme: hand the address to the
/// daemon, which finishes the sign-in as its loopback callback would. The
/// console's poll sees the result.
fn sign_in_returned(url: String) {
    let Some(query) = app_redirect_query(&url) else {
        return;
    };
    let url = format!("{APP_REDIRECT}?{query}");
    tauri::async_runtime::spawn(async move {
        // The address can arrive before the daemon is up (a cold start).
        for _ in 0..300 {
            if let Some(daemon) = DAEMON.get() {
                let accepted = openremote_daemon::embedded::sign_in_returned(daemon, &url).await;
                // Wake the console now instead of waiting for its fallback poll.
                daemon.supervisor.bump_workspace_rev();
                // Never the address: it carries the sign-in code.
                #[cfg(target_os = "ios")]
                ios::log_sign_in_return(accepted);
                #[cfg(target_os = "android")]
                eprintln!(
                    "openremote: the sign-in came back to the app ({})",
                    if accepted { "accepted" } else { "refused" }
                );
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        eprintln!("openremote: the sign-in came back, but the in-app daemon never started");
    });
}

/// Cloud sign-in uses an authentication session on iOS and a custom tab on
/// Android. Ordinary links open in the phone's browser.
#[tauri::command]
async fn open_url(app: tauri::AppHandle, url: String, sign_in: Option<bool>) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("only web pages open from here".into());
    }
    if sign_in.unwrap_or(false) {
        // The in-app browser is the frame the sign-in page is trusted with,
        // and the frame whose return address the app listens for. Only the
        // account service this build signs in to may have it; any other page
        // there would borrow the sign-in's clothes for a caller that names it.
        if !crate::signin::trusted_sign_in_page(&url, &auth_issuer()) {
            return Err(
                "that page is not the sign-in page of this build's account service; \
                 open it in the browser instead"
                    .into(),
            );
        }
        #[cfg(target_os = "ios")]
        return ios::start_sign_in(&app, url).await;
    }
    // A site of one of the user's machines, which this app itself carries.
    #[cfg(target_os = "ios")]
    if is_here(&url) {
        return ios::show_page(&app, url).await;
    }
    #[cfg(target_os = "android")]
    let with = sign_in.unwrap_or(false).then_some("inAppBrowser");
    #[cfg(target_os = "ios")]
    let with = None::<&str>;
    app.opener().open_url(url, with).map_err(|e| e.to_string())
}

/// Whether an address is on this phone itself.
#[cfg(target_os = "ios")]
fn is_here(url: &str) -> bool {
    let Ok(url) = tauri::Url::parse(url) else {
        return false;
    };
    url.host_str().is_some_and(|host| {
        host == "localhost" || host == "127.0.0.1" || host.ends_with(".localhost")
    })
}

/// What only the iPhone's shell does, on the console's WKWebView and its
/// view controller (UIKit, on the main thread: `with_webview` runs there).
#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{c_char, c_void, CStr, CString};

    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use tauri::Manager;

    extern "C" {
        fn rma_log_sign_in_return(accepted: bool);
        fn rma_start_web_authentication(
            view: *mut c_void,
            address: *const c_char,
            callback_scheme: *const c_char,
            remaining_seconds: f64,
            returned: extern "C" fn(*const c_char),
            cancelled: extern "C" fn(*const c_char),
        ) -> bool;
        fn rma_show_page(view: *mut c_void, address: *const c_char) -> bool;
    }

    pub fn log_sign_in_return(accepted: bool) {
        // SAFETY: the bridge logs only this boolean and can run on any thread.
        unsafe { rma_log_sign_in_return(accepted) };
    }

    /// Shows a page over the app, which goes on running beneath it.
    pub async fn show_page(app: &tauri::AppHandle, url: String) -> Result<(), String> {
        let window = app.get_webview_window("main").ok_or("no window")?;
        let address = CString::new(url).map_err(|_| "invalid address")?;
        let (send, receive) = tokio::sync::oneshot::channel();
        window
            .with_webview(move |platform| {
                let view = platform.inner();
                // SAFETY: with_webview supplies a live WKWebView on the main
                // thread. The bridge copies the address before returning.
                let shown = !view.is_null() && unsafe { rma_show_page(view, address.as_ptr()) };
                let _ = send.send(shown);
            })
            .map_err(|e| e.to_string())?;
        if receive.await.unwrap_or(false) {
            Ok(())
        } else {
            Err("iOS could not show the page".into())
        }
    }

    pub async fn start_sign_in(app: &tauri::AppHandle, url: String) -> Result<(), String> {
        let window = app.get_webview_window("main").ok_or("no sign-in window")?;
        let address = CString::new(url).map_err(|_| "invalid sign-in address")?;
        let (scheme, _) = super::APP_REDIRECT
            .split_once(':')
            .ok_or("no callback scheme")?;
        let scheme = CString::new(scheme).map_err(|_| "invalid callback scheme")?;
        let (send, receive) = tokio::sync::oneshot::channel();
        window
            .with_webview(move |platform| {
                let view = platform.inner();
                let remaining = super::DAEMON
                    .get()
                    .and_then(|daemon| daemon.cloud.ios_signin_remaining())
                    .unwrap_or_default();
                // SAFETY: with_webview supplies a live WKWebView on the main
                // thread. The bridge copies both strings before returning.
                let started = !view.is_null()
                    && !remaining.is_zero()
                    && unsafe {
                        rma_start_web_authentication(
                            view,
                            address.as_ptr(),
                            scheme.as_ptr(),
                            remaining.as_secs_f64(),
                            returned,
                            cancelled,
                        )
                    };
                let _ = send.send(started);
            })
            .map_err(|e| e.to_string())?;
        // Report whether the system opened the session, not whether the user
        // has finished. The console keeps polling the daemon for that.
        if receive.await.unwrap_or(false) {
            Ok(())
        } else {
            Err("iOS could not start the sign-in session".into())
        }
    }

    extern "C" fn cancelled(state: *const c_char) {
        if state.is_null() {
            return;
        }
        // SAFETY: the sheet owns this NUL-terminated state for the call.
        if let (Some(daemon), Ok(state)) = (
            super::DAEMON.get(),
            unsafe { CStr::from_ptr(state) }.to_str(),
        ) {
            daemon.cloud.cancel_browser_signin(state);
            daemon.supervisor.bump_workspace_rev();
        }
    }

    extern "C" fn returned(url: *const c_char) {
        if !url.is_null() {
            // SAFETY: the bridge supplies a NUL-terminated UTF-8 string
            // valid for this call. Copy it before handing it to the daemon.
            if let Ok(url) = unsafe { CStr::from_ptr(url) }.to_str() {
                super::sign_in_returned(url.to_owned());
            }
        }
    }

    /// UIScrollViewContentInsetAdjustmentNever.
    const INSET_ADJUSTMENT_NEVER: isize = 2;

    /// The web view keeps out of the status bar, the home indicator and the
    /// keyboard, as Android's shell pads its view (MainActivity.kt): its top
    /// and sides follow the safe area, its bottom the top of the keyboard
    /// (which is the safe area's bottom while the keyboard is down). The
    /// page sees no insets and lays out as it does on Android; the strip
    /// around it is the window's background colour (tauri.conf.json).
    pub fn fit_to_safe_area(app: &tauri::AppHandle) {
        let Some(window) = app.get_webview_window("main") else {
            eprintln!("openremote: no main window to fit to the safe area");
            return;
        };
        let _ = window.with_webview(|platform| {
            let webview = platform.inner().cast::<AnyObject>();
            if webview.is_null() {
                return;
            }
            // SAFETY: a live WKWebView and the view wry added it to, messaged
            // on the main thread (with_webview runs there).
            unsafe {
                let parent: *mut AnyObject = msg_send![webview, superview];
                if parent.is_null() {
                    eprintln!("openremote: the web view has no parent view to fit to");
                    return;
                }
                // UIKit's own inset would move the page a second time.
                let scroll: *mut AnyObject = msg_send![webview, scrollView];
                if !scroll.is_null() {
                    let () = msg_send![scroll, setContentInsetAdjustmentBehavior: INSET_ADJUSTMENT_NEVER];
                }
                // wry sizes the web view with autoresizing; constraints instead.
                let () = msg_send![webview, setTranslatesAutoresizingMaskIntoConstraints: false];
                let safe: *mut AnyObject = msg_send![parent, safeAreaLayoutGuide];
                let keyboard: *mut AnyObject = msg_send![parent, keyboardLayoutGuide];
                let pin = |edge: *mut AnyObject, to: *mut AnyObject| {
                    let constraint: *mut AnyObject = msg_send![edge, constraintEqualToAnchor: to];
                    let () = msg_send![constraint, setActive: true];
                };
                pin(msg_send![webview, topAnchor], msg_send![safe, topAnchor]);
                pin(msg_send![webview, leadingAnchor], msg_send![safe, leadingAnchor]);
                pin(msg_send![webview, trailingAnchor], msg_send![safe, trailingAnchor]);
                pin(msg_send![webview, bottomAnchor], msg_send![keyboard, topAnchor]);
            }
            eprintln!("openremote: the web view follows the safe area and the keyboard");
        });
    }
}
