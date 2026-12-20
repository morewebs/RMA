//! Native global hotkeys. A named handler plus a saved, explicitly enabled
//! binding is required. No hooks, synthetic input or raw plugin grants.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcut, GlobalShortcutExt, Shortcut, ShortcutState};
use tokio::sync::oneshot;

mod registry;
use registry::{parse, Backend, Binding, Bindings, Registry, Row};

const MAX_ACTIONS: usize = 128;
const EVENT: &str = "global-key";

#[derive(Default)]
pub struct GlobalKeys(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    saved: Bindings,
    handlers: Vec<String>,
    in_app: HashSet<Shortcut>,
    suspended: bool,
    registry: Registry,
    storage_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    actions: Vec<Row>,
    suspended: bool,
    release_errors: Vec<String>,
    storage_error: Option<String>,
}

impl Inner {
    fn report(&self) -> Report {
        Report {
            actions: self.registry.rows.clone(),
            suspended: self.suspended,
            release_errors: self.registry.release_errors.clone(),
            storage_error: self.storage_error.clone(),
        }
    }

    fn apply(&mut self, app: &AppHandle) -> Report {
        self.registry.apply(
            &mut Native(app),
            &self.saved,
            &self.handlers,
            &self.in_app,
            self.suspended,
        );
        self.report()
    }
}

#[derive(Clone, Serialize)]
struct Activated<'a> {
    id: &'a str,
}

struct Native<'a>(&'a AppHandle);

impl Backend for Native<'_> {
    fn register(&mut self, key: Shortcut) -> Result<(), String> {
        let app = self.0;
        // Loading the plugin on first use also isolates an unavailable native
        // backend from app startup. This operation runs on the main thread.
        if app.try_state::<GlobalShortcut<Wry>>().is_none() {
            app.plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, key, event| {
                        if event.state != ShortcutState::Pressed {
                            return;
                        }
                        let state = app.state::<GlobalKeys>();
                        let Ok(inner) = state.0.try_lock() else {
                            return;
                        };
                        if let Some(id) = inner.registry.action(*key) {
                            let _ =
                                app.emit_to(EventTarget::webview("main"), EVENT, Activated { id });
                        }
                    })
                    .build(),
            )
            .map_err(|error| error.to_string())?;
        }
        app.global_shortcut()
            .register(key)
            .map_err(|error| error.to_string())
    }

    fn unregister(&mut self, key: Shortcut) -> Result<(), String> {
        self.0
            .global_shortcut()
            .unregister(key)
            .map_err(|error| error.to_string())
    }
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("global-keys.json"))
        .map_err(|error| error.to_string())
}

fn read(path: &std::path::Path) -> Result<Bindings, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Bindings::new()),
        Err(error) => Err(error.to_string()),
    }
}

fn write(path: &std::path::Path, saved: &Bindings) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().ok_or("Shortcut settings have no directory")?)
        .map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(saved).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, bytes)
        .and_then(|()| std::fs::rename(&temp, path))
        .map_err(|error| error.to_string())
}

pub fn load(app: &AppHandle) {
    let state = app.state::<GlobalKeys>();
    let mut inner = state.0.lock().expect("global keys lock");
    match path(app).and_then(|path| read(&path)) {
        Ok(saved) => inner.saved = saved,
        Err(error) => inner.storage_error = Some(error),
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'.'))
}

async fn change(
    app: AppHandle,
    update: impl FnOnce(&AppHandle, &mut Inner) -> Result<(), String> + Send + 'static,
) -> Result<Report, String> {
    let (send, receive) = oneshot::channel();
    let main = app.clone();
    app.run_on_main_thread(move || {
        let state = main.state::<GlobalKeys>();
        let mut inner = state.0.lock().expect("global keys lock");
        let result = update(&main, &mut inner).map(|()| inner.apply(&main));
        let _ = send.send(result);
    })
    .map_err(|error| error.to_string())?;
    receive.await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn global_keys_report(state: State<'_, GlobalKeys>) -> Report {
    state.0.lock().expect("global keys lock").report()
}

/// Replace the available handlers and the focused console's live chords.
/// No action is bound until reported here, even when saved on disk.
#[tauri::command]
pub async fn global_keys_handlers(
    app: AppHandle,
    ids: Vec<String>,
    in_app: Vec<String>,
) -> Result<Report, String> {
    if ids.len() > MAX_ACTIONS
        || ids.iter().any(|id| !valid_id(id))
        || ids.iter().collect::<HashSet<_>>().len() != ids.len()
    {
        return Err("Invalid global shortcut actions".into());
    }
    change(app, move |_, inner| {
        inner.handlers = ids;
        inner.in_app = in_app.iter().filter_map(|keys| parse(keys).ok()).collect();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn global_keys_save(
    app: AppHandle,
    id: String,
    keys: Option<String>,
    enabled: bool,
) -> Result<Report, String> {
    change(app, move |app, inner| {
        if !inner.handlers.contains(&id) {
            return Err("This global shortcut action is unavailable".into());
        }
        let keys = keys.filter(|keys| !keys.trim().is_empty());
        if let Some(keys) = &keys {
            parse(keys)?;
        }
        let mut saved = inner.saved.clone();
        match keys {
            Some(keys) => {
                saved.insert(
                    id,
                    Binding {
                        keys: Some(keys),
                        enabled,
                    },
                );
            }
            None => {
                saved.remove(&id);
            }
        }
        replace_saved(app, inner, saved)
    })
    .await
}

#[tauri::command]
pub async fn global_keys_reset(app: AppHandle) -> Result<Report, String> {
    change(app, |app, inner| replace_saved(app, inner, Bindings::new())).await
}

fn replace_saved(app: &AppHandle, inner: &mut Inner, saved: Bindings) -> Result<(), String> {
    write(&path(app)?, &saved)?;
    inner.saved = saved;
    inner.storage_error = None;
    Ok(())
}

/// Recording, if a feature adds it later, should happen inside the focused
/// console and call this to give the system chords back while recording.
#[tauri::command]
pub async fn global_keys_suspend(app: AppHandle, on: bool) -> Result<Report, String> {
    change(app, move |_, inner| {
        inner.suspended = on;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_settings_replace_and_reload_a_fixture_file() {
        let dir =
            std::env::temp_dir().join(format!("rma-global-keys-fixture-{}", std::process::id()));
        let file = dir.join("global-keys.json");
        assert!(read(&file).unwrap().is_empty());
        let saved = Bindings::from([(
            "fixture".into(),
            Binding {
                keys: Some("Ctrl+Shift+K".into()),
                enabled: true,
            },
        )]);
        write(&file, &saved).unwrap();
        assert!(read(&file).unwrap()["fixture"].enabled);
        write(&file, &Bindings::new()).unwrap();
        assert!(read(&file).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
