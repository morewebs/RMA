//! The desktop owns Focus even when no console is visible. Only preferences
//! are persisted; deadlines, paused time and phase notices belong to this run.

mod engine;
mod session;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{async_runtime, AppHandle, Emitter, EventTarget, Manager};

pub use session::Snapshot;
use session::{Action, Preferences, Session};

struct Focus {
    path: Option<PathBuf>,
    inner: Mutex<Inner>,
}

struct Wake {
    at: u64,
    token: u64,
    task: async_runtime::JoinHandle<()>,
}

struct Inner {
    session: Session,
    wake: Option<Wake>,
    token: u64,
}

pub(crate) fn install(app: &AppHandle) {
    let path = app
        .path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("focus.json"));
    let session = Session::new(Preferences::load(path.as_deref()));
    app.manage(Focus {
        path,
        inner: Mutex::new(Inner {
            session,
            wake: None,
            token: 0,
        }),
    });
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Inner {
    fn apply(&mut self, app: &AppHandle, action: Action, now: u64) -> Snapshot {
        let before = self.session.revision;
        self.session.apply(action, now);
        let snapshot = self.session.snapshot(now);
        self.arm(app);
        if snapshot.revision != before {
            let _ = app.emit_to(EventTarget::webview("main"), "focus-changed", &snapshot);
        }
        snapshot
    }

    fn arm(&mut self, app: &AppHandle) {
        let at = self.session.wake_at();
        if self.wake.as_ref().map(|wake| wake.at) == at {
            return;
        }
        if let Some(wake) = self.wake.take() {
            wake.task.abort();
        }
        let Some(at) = at else { return };
        self.token += 1;
        let token = self.token;
        let app = app.clone();
        let task = async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let focus = app.state::<Focus>();
            let mut inner = focus.inner.lock().expect("focus timer lock");
            // A cancelled task may already be waiting for the lock. It must
            // not consume a newer deadline (even if that deadline is equal).
            if inner.wake.as_ref().is_some_and(|wake| wake.token == token) {
                inner.wake.take();
                inner.apply(&app, Action::Observe, now_ms());
            }
        });
        self.wake = Some(Wake { at, token, task });
    }
}

fn run(app: &AppHandle, action: Action) -> Snapshot {
    let focus = app.state::<Focus>();
    let mut inner = focus.inner.lock().expect("focus timer lock");
    inner.apply(app, action, now_ms())
}

#[tauri::command]
pub fn focus_state(app: AppHandle) -> Snapshot {
    run(&app, Action::Observe)
}

#[tauri::command]
pub fn focus_start(app: AppHandle) -> Snapshot {
    run(&app, Action::Start)
}

#[tauri::command]
pub fn focus_pause(app: AppHandle) -> Snapshot {
    run(&app, Action::Pause)
}

#[tauri::command]
pub fn focus_resume(app: AppHandle) -> Snapshot {
    run(&app, Action::Resume)
}

#[tauri::command]
pub fn focus_stop(app: AppHandle) -> Snapshot {
    run(&app, Action::Stop)
}

#[tauri::command]
pub fn focus_set(
    app: AppHandle,
    enabled: bool,
    work_minutes: i64,
    rest_minutes: i64,
) -> Result<Snapshot, String> {
    let prefs = Preferences {
        enabled,
        work_minutes,
        rest_minutes,
    }
    .normalized();
    let focus = app.state::<Focus>();
    let mut inner = focus.inner.lock().expect("focus timer lock");
    let now = now_ms();
    if inner.session.prefs != prefs {
        let path = focus
            .path
            .as_deref()
            .ok_or("The Focus timer settings folder is unavailable.")?;
        prefs
            .save(path)
            .map_err(|err| format!("Could not save Focus timer settings: {err}"))?;
    }
    Ok(inner.apply(&app, Action::Set(prefs), now))
}
