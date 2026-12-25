//! Notifications the system shows, for when RMA is not in front. They are
//! always silent: RMA's own sound has already played. On Windows pressing one
//! brings RMA forward on its chat; elsewhere it is only shown.

use tauri::AppHandle;

const TITLE_MAX: usize = 120;
const BODY_MAX: usize = 300;

/// One line, no control characters, and no longer than the system shows.
fn line(text: &str, max: usize) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// `key` names the event, so it can be taken back once it is answered. `chat`
/// is the chat to open when the notification is pressed.
#[tauri::command]
pub async fn system_notify_show(
    app: AppHandle,
    key: String,
    title: String,
    body: String,
    chat: Option<String>,
) -> Result<(), String> {
    let title = line(&title, TITLE_MAX);
    if title.is_empty() {
        return Err("A notification needs a title.".into());
    }
    native::show(&app, &key, &title, &line(&body, BODY_MAX), chat)
}

#[tauri::command]
pub async fn system_notify_clear(app: AppHandle, key: String) {
    native::clear(&app, &key);
}

#[cfg(windows)]
mod native {
    use std::collections::hash_map::DefaultHasher;
    use std::collections::VecDeque;
    use std::hash::{Hash, Hasher};
    use std::sync::{Mutex, Once};

    use tauri::{AppHandle, Emitter, EventTarget};
    use windows::core::{IInspectable, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    /// Windows reports a press only to a toast that is still held.
    static HELD: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
    const HELD_MAX: usize = 32;
    const GROUP: &str = "rma";

    /// Windows shows toasts only for an app it knows by this id. The installer
    /// puts it on the Start menu shortcut; a portable or dev build has none, so
    /// the name is also written where Windows looks for one.
    fn register(id: &str, name: &str) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{id}"));
            let value: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // A refusal leaves the shortcut's own registration to do the work.
            let _ = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    &HSTRING::from("DisplayName"),
                    REG_SZ.0,
                    Some(value.as_ptr().cast()),
                    (value.len() * 2) as u32,
                )
            };
        });
    }

    /// A tag is at most 64 characters, and a key may be longer.
    fn tag(key: &str) -> HSTRING {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        HSTRING::from(format!("{:016x}", hasher.finish()))
    }

    pub(super) fn escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    pub fn show(
        app: &AppHandle,
        key: &str,
        title: &str,
        body: &str,
        chat: Option<String>,
    ) -> Result<(), String> {
        let id = app.config().identifier.clone();
        register(&id, &app.package_info().name);
        let toast = build(key, title, body).map_err(|err| err.message())?;
        let handle = app.clone();
        toast
            .Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    let app = handle.clone();
                    let chat = chat.clone();
                    let _ = handle.run_on_main_thread(move || {
                        crate::tray::show_main(&app);
                        if let Some(chat) = chat {
                            let to = EventTarget::webview("main");
                            let _ = app.emit_to(to, "system-notify-open", chat);
                        }
                    });
                    Ok(())
                },
            ))
            .and_then(|_| {
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&id))?
                    .Show(&toast)
            })
            .map_err(|err| err.message())?;
        let mut held = HELD.lock().expect("notification lock");
        held.push_back(toast);
        while held.len() > HELD_MAX {
            held.pop_front();
        }
        Ok(())
    }

    fn build(key: &str, title: &str, body: &str) -> windows::core::Result<ToastNotification> {
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><audio silent=\"true\"/></toast>",
            escape(title),
            escape(body),
        )))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.SetTag(&tag(key))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        Ok(toast)
    }

    pub fn clear(app: &AppHandle, key: &str) {
        let tag = tag(key);
        let id = HSTRING::from(&app.config().identifier);
        if let Ok(history) = ToastNotificationManager::History() {
            // It may have been pressed or swept away already.
            let _ = history.RemoveGroupedTagWithId(&tag, &HSTRING::from(GROUP), &id);
        }
        let mut held = HELD.lock().expect("notification lock");
        held.retain(|toast| toast.Tag().ok().as_ref() != Some(&tag));
    }
}

#[cfg(not(windows))]
mod native {
    use tauri::AppHandle;
    use tauri_plugin_notification::NotificationExt;

    pub fn show(
        app: &AppHandle,
        _key: &str,
        title: &str,
        body: &str,
        _chat: Option<String>,
    ) -> Result<(), String> {
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|err| err.to_string())
    }

    /// Neither system lets one be taken back by name through this plugin.
    pub fn clear(_app: &AppHandle, _key: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_one_short_line() {
        assert_eq!(line("  Fix\n the\tbuild\u{7} ", 40), "Fix the build");
        assert_eq!(line("abcdef", 3), "abc");
        assert_eq!(line("\n \t", 10), "");
    }

    #[cfg(windows)]
    #[test]
    fn a_chat_title_cannot_add_markup() {
        assert_eq!(
            native::escape("a < b && <audio src=\"x\"/>"),
            "a &lt; b &amp;&amp; &lt;audio src=\"x\"/&gt;"
        );
    }
}
