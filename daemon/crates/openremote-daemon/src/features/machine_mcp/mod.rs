//! Machine MCP: one link, pasted into any MCP client, that lets the agent
//! there read and change files and run commands on this computer.
//!
//! The hosted gateway speaks MCP and knows who is calling. It asks this
//! daemon, over the account's encrypted mesh, for the tools and for each
//! call ([`peer`]); `openremote-machine` runs them. Nothing answers until the
//! owner turns it on here ([`console`]), and only the gateway's own device is
//! ever let through ([`peer::refusal`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use openremote_machine::{Access, Computer, Engine, EngineOptions};
use serde_json::json;

use super::{FeatureContext, Mounted, Registration};
use crate::app::App;

mod activity;
mod console;
mod link;
mod openapi;
pub(crate) mod peer;
mod settings;

use activity::{Activity, Limits};
use settings::{Endpoint, Settings};

pub(crate) const ID: &str = "machine-mcp";
/// What `data_changed` calls a change of the switch, a command or the list.
const CHANGED: &str = "machine_mcp";

pub(super) const REGISTRATION: Registration = Registration {
    id: ID,
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/machine-mcp", get(console::view))
                .route("/machine-mcp/turn-on", post(console::turn_on))
                .route("/machine-mcp/turn-off", post(console::turn_off))
                .route("/machine-mcp/settings", put(console::change_settings))
                .route("/machine-mcp/new-link", post(console::new_link))
                .route("/machine-mcp/agents/disconnect", post(console::disconnect))
                .route("/machine-mcp/tasks/{id}/stop", post(console::stop_task))
                .route("/machine-mcp/stop-all", post(console::stop_all))
                .route("/machine-mcp/activity/{id}", get(console::activity))
                .route("/machine-mcp/activity/{id}/undo", post(console::undo))
                .merge(peer::routes()),
        )
    },
    openapi: openapi::part,
};

/// A refusal: a sentence for a person and a code for the program.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl Refusal {
    fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let body = json!({"error": self.message, "code": self.code});
        (self.status, axum::Json(body)).into_response()
    }
}

struct Switch {
    settings: Settings,
    /// Moves every time the owner turns it off, so a turn-on still waiting
    /// for the gateway finds out that it lost.
    turned_off: u64,
}

/// The feature's state, held on [`App`].
pub(crate) struct MachineMcp {
    ctx: FeatureContext,
    data_dir: PathBuf,
    switch: Mutex<Switch>,
    /// Held while the hosted link changes.
    changing: tokio::sync::Mutex<()>,
    undoing: tokio::sync::Mutex<()>,
    engine: OnceLock<Engine>,
    activity: OnceLock<Arc<Activity>>,
    hosted: tokio::sync::Mutex<link::Hosted>,
    calls: AtomicUsize,
    /// Those of `calls` that may run commands.
    full_calls: AtomicUsize,
    leaving: AtomicBool,
}

/// One admitted call. Counted before the switch is read, so whoever turns
/// the switch off can wait for every call that still saw it on.
pub(crate) struct Admitted {
    app: Arc<App>,
    access: Access,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let feature = &self.app.machine_mcp;
        feature.calls.fetch_sub(1, Ordering::SeqCst);
        if self.access == Access::Full {
            feature.full_calls.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn off() -> Refusal {
    Refusal::new(
        StatusCode::FORBIDDEN,
        "machine_mcp_off",
        "Machine MCP is off on this computer",
    )
}

impl MachineMcp {
    pub(crate) fn new(ctx: FeatureContext, data_dir: &Path) -> Self {
        let settings = Settings::load(&ctx);
        Self {
            ctx,
            data_dir: data_dir.to_path_buf(),
            switch: Mutex::new(Switch {
                settings,
                turned_off: 0,
            }),
            changing: tokio::sync::Mutex::new(()),
            undoing: tokio::sync::Mutex::new(()),
            engine: OnceLock::new(),
            activity: OnceLock::new(),
            hosted: tokio::sync::Mutex::default(),
            calls: AtomicUsize::new(0),
            full_calls: AtomicUsize::new(0),
            leaving: AtomicBool::new(false),
        }
    }

    fn switch(&self) -> MutexGuard<'_, Switch> {
        self.switch.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn settings(&self) -> Settings {
        self.switch().settings.clone()
    }

    fn changed(&self) {
        self.ctx.notify_data_changed(CHANGED, None);
    }

    /// The link agents may call through now: the switch is on, and it was
    /// turned on in the account this computer is in.
    fn live(&self, app: &App) -> Option<(Endpoint, Access)> {
        let account = app.cloud.account_id()?;
        let switch = self.switch();
        let settings = &switch.settings;
        settings
            .endpoint
            .clone()
            .filter(|e| settings.enabled && e.account == account)
            .map(|e| (e, settings.access))
    }

    /// The tools. Built on first use, inside the runtime.
    fn engine(&self) -> &Engine {
        self.engine.get_or_init(|| {
            Engine::new(EngineOptions {
                dir: self
                    .ctx
                    .create_private_dir("logs")
                    .unwrap_or_else(|_| self.ctx.dir().join("logs")),
                private_dirs: vec![self.data_dir.clone()],
                observer: Arc::new(Watcher(Arc::clone(self.activity()))),
            })
        })
    }

    fn activity(&self) -> &Arc<Activity> {
        self.activity.get_or_init(|| {
            let ctx = self.ctx.clone();
            Activity::open(
                self.ctx.dir().join("activity"),
                Limits::default(),
                move || {
                    ctx.notify_data_changed(CHANGED, None);
                },
            )
        })
    }

    /// Lets one call in, if the switch is on and it came through this
    /// computer's own link.
    fn admit(app: &Arc<App>, endpoint_id: &str) -> Result<Admitted, Refusal> {
        let feature = &app.machine_mcp;
        // Counted as one that may run commands until the level is known.
        feature.calls.fetch_add(1, Ordering::SeqCst);
        feature.full_calls.fetch_add(1, Ordering::SeqCst);
        let mut admitted = Admitted {
            app: Arc::clone(app),
            access: Access::Full,
        };
        if feature.leaving.load(Ordering::SeqCst) {
            return Err(Refusal::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "shutting_down",
                "RMA is closing on this computer",
            ));
        }
        let (endpoint, access) = feature.live(app).ok_or_else(off)?;
        if endpoint.id != endpoint_id {
            return Err(Refusal::new(
                StatusCode::FORBIDDEN,
                "wrong_endpoint",
                "This link does not belong to this computer",
            ));
        }
        if access != Access::Full {
            admitted.access = access;
            feature.full_calls.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(admitted)
    }

    /// Stops all work, and again until no call that `counted` still counts
    /// can start more. Bounded: a call never lasts much longer than this.
    async fn stop_work(&self, counted: &AtomicUsize) {
        for _ in 0..1_200 {
            if let Some(engine) = self.engine.get() {
                engine.stop_all().await;
            }
            if counted.load(Ordering::SeqCst) == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The daemon is leaving: no new calls, every command and what it
    /// started gone, and the list on disk.
    pub(crate) async fn shutdown(&self) {
        self.leaving.store(true, Ordering::SeqCst);
        self.stop_work(&self.calls).await;
        if let Some(activity) = self.activity.get() {
            activity.flush().await;
        }
    }

    /// Where commands start and relative paths begin.
    fn start_in(&self) -> PathBuf {
        self.settings()
            .start_in
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(|| self.default_start_in())
    }

    fn default_start_in(&self) -> PathBuf {
        home().unwrap_or_else(|| self.data_dir.clone())
    }
}

fn home() -> Option<PathBuf> {
    ["USERPROFILE", "HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|dir| dir.is_absolute() && dir.is_dir())
}

/// The name the user gave this computer.
fn computer_name(app: &App) -> String {
    app.cloud
        .mesh()
        .and_then(|mesh| mesh.peer(mesh.me()))
        .map(|me| me.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| app.cloud.config().device_name.clone())
}

/// This computer as agents are told about it. Off the runtime's threads: a
/// project on a network drive that is away can take its time.
async fn computer(app: &Arc<App>) -> Computer {
    let shared = Arc::clone(app);
    let looked = tokio::task::spawn_blocking(move || Computer {
        name: computer_name(&shared),
        start_in: shared.machine_mcp.start_in(),
        projects: projects(&shared),
    })
    .await;
    looked.unwrap_or_else(|_| Computer {
        name: computer_name(app),
        start_in: app.machine_mcp.default_start_in(),
        projects: Vec::new(),
    })
}

/// The project folders that are there, the one last worked in first.
fn projects(app: &App) -> Vec<PathBuf> {
    let mut folders: Vec<(i64, PathBuf)> = Vec::new();
    for project in app.supervisor.projects() {
        for folder in project.folders {
            folders.push((project.updated_at, folder));
        }
    }
    {
        let store = crate::supervisor::lock_recovering(&app.store);
        for session in store.sessions() {
            let Some(workspace) = &session.workspace else {
                continue;
            };
            for (at, folder) in &mut folders {
                if workspace.starts_with(&*folder) {
                    *at = (*at).max(session.updated_at);
                }
            }
        }
    }
    folders.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    folders
        .into_iter()
        .map(|(_, folder)| folder)
        .filter(|folder| folder.is_dir())
        .collect()
}

/// Files the engine's reports in the owner's list.
struct Watcher(Arc<Activity>);

impl openremote_machine::Observer for Watcher {
    fn started(&self, start: &openremote_machine::CallStart) {
        self.0.started(start);
    }
    fn ended(&self, end: &openremote_machine::CallEnd) {
        self.0.ended(end);
    }
    fn task_ended(&self, task_id: &str, exit_code: Option<i32>, stopped: bool) {
        self.0.task_ended(task_id, exit_code, stopped);
    }
}
