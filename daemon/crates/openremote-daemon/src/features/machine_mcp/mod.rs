//! Machine MCP: one link, pasted into any MCP client, that lets the agent
//! there read and change files and run commands on this computer.
//!
//! The hosted gateway speaks MCP and knows who is calling. It asks this
//! daemon, over the account's encrypted mesh, for the tools and for each
//! call ([`peer`]); `openremote-machine` runs them. Nothing answers until the
//! owner turns it on here ([`console`]), and only the gateway's own device is
//! ever let through ([`peer::refusal`]).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use openremote_machine::{Access, Engine, EngineOptions};
use serde_json::{Value, json};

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
/// How long the start folder may take to answer: enough for most disks to wake
/// up, and with a tool's own 50 seconds still less than the gateway waits.
const START_IN_TIME: Duration = Duration::from_secs(8);
/// How long project folders may take before agents are not told of them.
const PROJECTS_TIME: Duration = Duration::from_secs(3);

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
    /// The daemon is going away.
    leaving: bool,
}

/// The feature's state, held on [`App`].
pub(crate) struct MachineMcp {
    ctx: FeatureContext,
    data_dir: PathBuf,
    switch: Mutex<Switch>,
    /// Held while the hosted link changes.
    changing: tokio::sync::Mutex<()>,
    undoing: tokio::sync::Mutex<()>,
    engine: Arc<OnceLock<Engine>>,
    activity: OnceLock<Arc<Activity>>,
    hosted: tokio::sync::Mutex<link::Hosted>,
    /// Apps that have worked here on this link, by what the gateway calls
    /// them.
    met: Mutex<HashSet<String>>,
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
                leaving: false,
            }),
            changing: tokio::sync::Mutex::new(()),
            undoing: tokio::sync::Mutex::new(()),
            engine: Arc::default(),
            activity: OnceLock::new(),
            hosted: tokio::sync::Mutex::default(),
            met: Mutex::default(),
        }
    }

    fn switch(&self) -> MutexGuard<'_, Switch> {
        self.switch.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn met(&self) -> MutexGuard<'_, HashSet<String>> {
        self.met.lock().unwrap_or_else(|e| e.into_inner())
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
                observer: Arc::new(Watcher {
                    activity: Arc::clone(self.activity()),
                    engine: Arc::downgrade(&self.engine),
                    ctx: self.ctx.clone(),
                }),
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

    /// What agents may do through this link now, or why they may not. A call
    /// takes its [`Engine::admit`] before it asks, so whoever changes the
    /// answer and then stops all work stops that call too.
    fn allowed(app: &App, endpoint_id: &str) -> Result<Access, Refusal> {
        let feature = &app.machine_mcp;
        if feature.switch().leaving {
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
        Ok(access)
    }

    /// Stops every command and call, those let in but not started included.
    /// Returns when they are gone. False when something would not end. No
    /// engine means nothing was ever let in.
    async fn stop_work(&self) -> bool {
        match self.engine.get() {
            Some(engine) => engine.stop_all().await,
            None => true,
        }
    }

    /// Stops the commands one app started, in whichever conversation.
    async fn stop_client(&self, client: &str) {
        let Some(engine) = self.engine.get() else {
            return;
        };
        let stopping = engine
            .tasks()
            .into_iter()
            .filter(|task| task.running && task.client_id == client)
            .map(|task| async move { engine.stop_task(&task.id).await });
        futures_util::future::join_all(stopping).await;
    }

    /// This computer is out of the account, or in another one: what agents of
    /// the old one still run here ends. Does not make the caller wait.
    pub(crate) fn left_account(app: &Arc<App>) {
        let app = Arc::clone(app);
        tokio::spawn(async move {
            app.machine_mcp.stop_work().await;
            app.machine_mcp.changed();
        });
    }

    /// The account's sign-in was renewed, so what the gateway last said, or
    /// refused to say, is out of date.
    pub(crate) fn signed_in(app: &Arc<App>) {
        let app = Arc::clone(app);
        tokio::spawn(async move {
            app.machine_mcp.look_again().await;
            app.machine_mcp.changed();
        });
    }

    /// The daemon is leaving: no new calls, every command and what it
    /// started gone, and the list on disk.
    pub(crate) async fn shutdown(&self) {
        self.switch().leaving = true;
        self.stop_work().await;
        if let Some(activity) = self.activity.get() {
            activity.flush().await;
        }
    }

    /// One entry with its command, output and diff. A command's output is
    /// read from its log while that is there, so it grows as the command runs.
    async fn details(&self, id: &str) -> Option<Value> {
        let mut whole = self.activity().details(id).await?;
        let output = whole["task_id"]
            .as_str()
            .and_then(|task| self.engine.get()?.task_output(task));
        if let Some(output) = output {
            activity::put_output(&mut whole, &output);
        }
        Some(whole)
    }

    /// Where commands start and relative paths begin. `Err` is the folder the
    /// owner chose, when it is not there right now, whatever the reason:
    /// working somewhere else instead would put files where nobody expects
    /// them.
    async fn start_in(&self) -> Result<PathBuf, PathBuf> {
        let Some(chosen) = self.settings().start_in else {
            return Ok(self.default_start_in());
        };
        let folder = chosen.clone();
        match in_time(START_IN_TIME, move || folder.is_dir()).await {
            Some(true) => Ok(chosen),
            _ => Err(chosen),
        }
    }

    fn default_start_in(&self) -> PathBuf {
        home().unwrap_or_else(|| self.data_dir.clone())
    }
}

/// Asks the disk something on a thread of its own, and stops waiting after
/// `limit`: a network drive that is away can take a minute to say so.
async fn in_time<T: Send + 'static>(
    limit: Duration,
    ask: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    tokio::time::timeout(limit, tokio::task::spawn_blocking(ask))
        .await
        .ok()?
        .ok()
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

/// The project folders that are there, the one last worked in first. Each is
/// looked for on its own, so one that is away hides no other.
async fn projects(app: &Arc<App>) -> Vec<PathBuf> {
    let shared = Arc::clone(app);
    let folders = tokio::task::spawn_blocking(move || project_folders(&shared))
        .await
        .unwrap_or_default();
    let looks = folders.into_iter().map(|folder| async move {
        let there = folder.clone();
        in_time(PROJECTS_TIME, move || there.is_dir())
            .await
            .unwrap_or(false)
            .then_some(folder)
    });
    let found = futures_util::future::join_all(looks).await;
    found.into_iter().flatten().collect()
}

/// Every project folder, the one last worked in first.
fn project_folders(app: &App) -> Vec<PathBuf> {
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
    folders.into_iter().map(|(_, folder)| folder).collect()
}

/// Files the engine's reports in the owner's list.
struct Watcher {
    activity: Arc<Activity>,
    /// Weak, because the engine holds its watcher.
    engine: Weak<OnceLock<Engine>>,
    ctx: FeatureContext,
}

impl openremote_machine::Observer for Watcher {
    fn started(&self, start: &openremote_machine::CallStart) {
        self.activity.started(start);
    }
    fn ended(&self, end: &openremote_machine::CallEnd) {
        self.activity.ended(end);
    }
    fn task_ended(&self, task_id: &str, exit_code: Option<i32>, stopped: bool) {
        self.activity.task_ended(task_id, exit_code, stopped);
        let engine = self.engine.upgrade().and_then(|e| e.get().cloned());
        if let Some(engine) = engine {
            let task = task_id.to_string();
            self.activity
                .keep_output(task_id, move || engine.task_output(&task));
        }
    }
    fn tasks_changed(&self) {
        self.ctx.notify_data_changed(CHANGED, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_drive_that_does_not_answer_is_not_waited_for() {
        let (answer, wait) = std::sync::mpsc::channel::<bool>();
        let asked = in_time(Duration::from_millis(50), move || wait.recv()).await;
        assert!(asked.is_none(), "nothing has answered yet");
        // Lets the thread go, or the test would wait for it at its end.
        drop(answer);
        let there = in_time(Duration::from_secs(60), || true).await;
        assert_eq!(there, Some(true));
    }
}
