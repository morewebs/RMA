//! Dropped files, taken by WebView2 itself. The page accepts the HTML5 drag and
//! hands the File objects back; here they become real paths. The window's own
//! drag-drop handler is off: its drop targets never hear drags from Explorer's
//! classic folder view.

use std::path::PathBuf;

use tauri::WebviewWindow;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2File, ICoreWebView2WebMessageReceivedEventArgs2,
};
use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
use windows::core::{Interface, PWSTR};

/// Calls `dropped` with the paths of each drop the page passes back.
pub(crate) fn listen(window: &WebviewWindow, dropped: impl Fn(Vec<PathBuf>) + Send + 'static) {
    let result = window.with_webview(move |platform| {
        // SAFETY: the webview is live, and this runs on the thread that owns it.
        let added = unsafe {
            platform.controller().CoreWebView2().and_then(|core| {
                let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    // The shell's own messages come this way too, without objects.
                    let Ok(args) = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>() else {
                        return Ok(());
                    };
                    let Ok(objects) = args.AdditionalObjects() else {
                        return Ok(());
                    };
                    let mut count = 0;
                    objects.Count(&mut count)?;
                    let mut paths = Vec::new();
                    for i in 0..count {
                        let Ok(file) = objects.GetValueAtIndex(i)?.cast::<ICoreWebView2File>()
                        else {
                            continue;
                        };
                        let mut path = PWSTR::null();
                        file.Path(&mut path)?;
                        paths.push(PathBuf::from(take_pwstr(path)));
                    }
                    if !paths.is_empty() {
                        dropped(paths);
                    }
                    Ok(())
                }));
                let mut token = 0;
                core.add_WebMessageReceived(&handler, &mut token)
            })
        };
        if let Err(error) = added {
            eprintln!("openremote: the island cannot take dropped files: {error}");
        }
    });
    if let Err(error) = result {
        eprintln!("openremote: the island cannot take dropped files: {error}");
    }
}
