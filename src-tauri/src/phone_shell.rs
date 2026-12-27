//! What the phone's console asks of the system: a tap the hand feels, and
//! system bars that match its theme. The Kotlin plugin
//! (gen/android/app/src/main/java/space/moreweb/openremote/phone/) also tells
//! the page about insets, the keyboard and the back gesture by itself; its
//! half in the page is src/phone/native.js.

use serde_json::{json, Value};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, State, Wry};

pub struct PhoneShell(PluginHandle<Wry>);

pub fn init() -> TauriPlugin<Wry> {
    Builder::new("phone-shell")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("space.moreweb.openremote.phone", "PhoneShellPlugin")?;
            app.manage(PhoneShell(handle));
            Ok(())
        })
        .build()
}

async fn ask(shell: &PhoneShell, command: &str, args: Value) -> Result<Option<Value>, String> {
    shell
        .0
        .run_mobile_plugin_async::<Option<Value>>(command, args)
        .await
        .map_err(|error| error.to_string())
}

/// `tick`, `confirm`, `success` or `warning` (src/haptics.js).
#[tauri::command]
pub async fn phone_haptic(shell: State<'_, PhoneShell>, kind: String) -> Result<(), String> {
    ask(&shell, "haptic", json!({ "kind": kind }))
        .await
        .map(drop)
}

/// Whether the console shows its dark theme.
#[tauri::command]
pub async fn phone_theme(shell: State<'_, PhoneShell>, dark: bool) -> Result<(), String> {
    ask(&shell, "theme", json!({ "dark": dark }))
        .await
        .map(drop)
}

/// What another app handed over with Share, once: `{ id, text, files, left }`,
/// or nothing (src/phone/shared.js).
#[tauri::command]
pub async fn phone_shared(shell: State<'_, PhoneShell>) -> Result<Option<Value>, String> {
    ask(&shell, "shared", json!({})).await
}

/// One file of that share, as `{ data }` in base64.
#[tauri::command]
pub async fn phone_file(
    shell: State<'_, PhoneShell>,
    share: i32,
    index: i32,
) -> Result<Option<Value>, String> {
    ask(&shell, "file", json!({ "share": share, "index": index })).await
}

/// The app lock (phone/AppLock.kt): `{ available, on }`.
#[tauri::command]
pub async fn phone_lock(shell: State<'_, PhoneShell>) -> Result<Option<Value>, String> {
    ask(&shell, "lock", json!({})).await
}

/// Turns it on or off once the owner of the phone has confirmed, and answers
/// with what is true then.
#[tauri::command]
pub async fn phone_set_lock(
    shell: State<'_, PhoneShell>,
    on: bool,
) -> Result<Option<Value>, String> {
    ask(&shell, "setLock", json!({ "on": on })).await
}
