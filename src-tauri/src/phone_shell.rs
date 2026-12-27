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
            let handle = api
                .register_android_plugin("space.moreweb.openremote.phone", "PhoneShellPlugin")?;
            app.manage(PhoneShell(handle));
            Ok(())
        })
        .build()
}

async fn ask(shell: &PhoneShell, command: &str, args: Value) -> Result<(), String> {
    shell
        .0
        .run_mobile_plugin_async::<Option<Value>>(command, args)
        .await
        .map(drop)
        .map_err(|error| error.to_string())
}

/// `tick`, `confirm`, `success` or `warning` (src/haptics.js).
#[tauri::command]
pub async fn phone_haptic(shell: State<'_, PhoneShell>, kind: String) -> Result<(), String> {
    ask(&shell, "haptic", json!({ "kind": kind })).await
}

/// Whether the console shows its dark theme.
#[tauri::command]
pub async fn phone_theme(shell: State<'_, PhoneShell>, dark: bool) -> Result<(), String> {
    ask(&shell, "theme", json!({ "dark": dark })).await
}
