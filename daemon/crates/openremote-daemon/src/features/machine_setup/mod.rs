//! Installing RMA on other machines over SSH, from this computer.
//!
//! Three things hold everywhere in here. Nothing of the user's SSH setup is
//! read before they ask for their hosts ([`hosts`]). Nothing connects before
//! they say on which ([`start`]), or tell a chat to ([`agent`]). And only this
//! computer may ask for either: no route here is one of `PEER_ROUTES`, so no
//! other device reaches it.
//!
//! A chat has routes of its own, which are there only while the user lets
//! chats add servers (Settings > Context). It can start one host and read how
//! that is going. Confirming a new host's key, and stopping, stay with the
//! console.
//!
//! Each host goes at its own pace ([`flow`]), and goes on when the window that
//! started it is closed.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use openremote_core::{DeviceId, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;
use uuid::Uuid;

use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::http::error;

mod account;
mod agent;
mod flow;
mod hosts;
mod openapi;
mod ssh;
#[cfg(test)]
mod tests;

pub(crate) const ID: &str = "machine-setup";

const MAX_HOSTS: usize = 100;
const MAX_APPS: usize = 30;
/// How many hosts are worked on at once.
const AT_ONCE: usize = 6;

pub(super) const REGISTRATION: Registration = Registration {
    id: ID,
    mount: |_| {
        let folder = openremote_harness::paths::home_dir().map(|home| home.join(".ssh"));
        Mounted::new().app_routes(routes(Arc::new(Setup::new(folder, Box::new(ssh::program)))))
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

fn routes(setup: Arc<Setup>) -> Router<Arc<App>> {
    Router::new()
        .route("/machine-setup", get(list))
        .route("/machine-setup/hosts", post(read_hosts))
        .route("/machine-setup/runs", post(start))
        .route("/machine-setup/runs/{id}/trust", post(trust))
        .route("/machine-setup/runs/{id}/retry", post(retry))
        .route("/machine-setup/runs/{id}/joined", post(joined))
        .route("/machine-setup/runs/{id}/cancel", post(cancel))
        .merge(agent::routes())
        .layer(Extension(setup))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    Connecting,
    ConfirmHost,
    Installing,
    Joining,
    Apps,
    Ready,
    Failed,
}

impl Step {
    /// Nothing more happens to it by itself or on the user's word.
    fn ended(self) -> bool {
        matches!(self, Step::Ready | Step::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Problem {
    Password,
    Refused,
    Unreachable,
    Unsupported,
    Sudo,
    NotRunning,
    KeyChanged,
}

/// One host on its way to being a machine.
#[derive(Clone, Serialize)]
struct Run {
    id: Uuid,
    host: String,
    apps: Vec<String>,
    state: Step,
    /// What went wrong, where the console has its own words for it.
    problem: Option<Problem>,
    /// What went wrong otherwise.
    message: Option<String>,
    /// What the host itself said about it.
    detail: Option<String>,
    fingerprint: Option<String>,
    key_type: Option<String>,
    device_id: Option<DeviceId>,
    /// The App being installed.
    app: Option<String>,
    /// The chat that started it, which alone may read how it goes.
    #[serde(skip)]
    chat: Option<SessionId>,
    #[serde(skip)]
    key: Option<ssh::HostKey>,
    /// The user said yes to `key`.
    #[serde(skip)]
    trusted: bool,
    /// Only the newest task of a run writes to it.
    #[serde(skip)]
    turn: Uuid,
    #[serde(skip)]
    task: Option<AbortHandle>,
}

impl Run {
    fn new(host: String, apps: Vec<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            host,
            apps,
            state: Step::Connecting,
            problem: None,
            message: None,
            detail: None,
            fingerprint: None,
            key_type: None,
            device_id: None,
            app: None,
            chat: None,
            key: None,
            trusted: false,
            turn: Uuid::new_v4(),
            task: None,
        }
    }

    fn stop(&mut self) {
        self.turn = Uuid::new_v4();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    /// Ready to go on from `state`, with nothing left of what went wrong.
    fn renew(&mut self, state: Step) {
        self.stop();
        self.state = state;
        (self.problem, self.message, self.detail, self.app) = (None, None, None, None);
    }
}

type FindSsh = Box<dyn Fn() -> Option<PathBuf> + Send + Sync>;
type FindAccount = Box<dyn Fn(&App) -> Arc<dyn account::Account> + Send + Sync>;

struct Setup {
    folder: Option<hosts::SshFolder>,
    program: FindSsh,
    account: FindAccount,
    runs: Mutex<Vec<Run>>,
    gate: Arc<Semaphore>,
}

impl Setup {
    fn new(folder: Option<PathBuf>, program: FindSsh) -> Self {
        Self {
            folder: folder.map(hosts::SshFolder::new),
            program,
            account: Box::new(|app| Arc::new(account::Mine(Arc::clone(&app.cloud)))),
            runs: Mutex::new(Vec::new()),
            gate: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }

    fn runs(&self) -> MutexGuard<'_, Vec<Run>> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes a run for the task that works on it. False: that task's time is
    /// over, because the run was cancelled or began again.
    fn tell(&self, turn: Uuid, change: impl FnOnce(&mut Run)) -> bool {
        let mut runs = self.runs();
        let run = runs.iter_mut().find(|run| run.turn == turn);
        run.map(change).is_some()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        for run in self.runs().iter_mut() {
            run.stop();
        }
    }
}

fn done() -> Response {
    Json(json!({ "ok": true })).into_response()
}

fn no_such_run() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "that machine is no longer being set up",
    )
}

async fn list(Extension(setup): Extension<Arc<Setup>>) -> Response {
    let runs: Vec<Value> = setup.runs().iter().map(|run| json!(run)).collect();
    Json(json!({ "runs": runs })).into_response()
}

/// The names, users and ports in the user's SSH config. A POST, because it
/// reads what nothing else in RMA may read, and only a press asks for it.
async fn read_hosts(Extension(setup): Extension<Arc<Setup>>) -> Response {
    let read = tokio::task::spawn_blocking(move || match &setup.folder {
        Some(folder) => folder.hosts(),
        None => Ok(Vec::new()),
    });
    match read.await {
        Ok(Ok(hosts)) => Json(json!({ "hosts": hosts })).into_response(),
        Ok(Err(e)) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!("Your SSH config could not be read: {e}"),
        ),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Your SSH config could not be read",
        ),
    }
}

#[derive(Deserialize)]
struct StartBody {
    hosts: Vec<String>,
    #[serde(default)]
    apps: Vec<String>,
}

fn is_app(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=40).contains(&id.len()) && id.bytes().all(plain)
}

async fn start(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    Json(body): Json<StartBody>,
) -> Response {
    let account = (setup.account)(&app);
    match checked(account.as_ref(), body.hosts, &body.apps) {
        Ok(hosts) => begin(&setup, &account, hosts, &body.apps),
        Err(refused) => return *refused,
    }
    done()
}

/// The hosts to set up, each once, if all of it may begin.
fn checked(
    account: &dyn account::Account,
    said: Vec<String>,
    apps: &[String],
) -> Result<Vec<String>, Box<Response>> {
    let refuse = |status, why: &str| Err(Box::new(error(status, why)));
    let mut hosts: Vec<String> = Vec::new();
    for host in said {
        if ssh::Target::read(&host).is_none() {
            return refuse(StatusCode::BAD_REQUEST, "that is not an SSH address");
        }
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    if hosts.is_empty() || hosts.len() > MAX_HOSTS {
        return refuse(
            StatusCode::BAD_REQUEST,
            &format!("choose between 1 and {MAX_HOSTS} machines"),
        );
    }
    if apps.len() > MAX_APPS || !apps.iter().all(|id| is_app(id)) {
        return refuse(StatusCode::BAD_REQUEST, "that is not a list of Apps");
    }
    if !account.may_add() {
        return refuse(
            StatusCode::UNAUTHORIZED,
            "sign in to RMA Cloud again to add a machine",
        );
    }
    Ok(hosts)
}

fn begin(
    setup: &Arc<Setup>,
    account: &Arc<dyn account::Account>,
    hosts: Vec<String>,
    apps: &[String],
) {
    let mut runs = setup.runs();
    runs.retain_mut(|run| {
        // The chat that started one has yet to read that it is ready.
        let over = run.state == Step::Ready && run.chat.is_none();
        let keep = !over && !hosts.contains(&run.host);
        if !keep {
            run.stop();
        }
        keep
    });
    for host in hosts {
        let mut run = Run::new(host, apps.to_vec());
        flow::spawn(setup, account, &mut run, flow::Begin::Connecting);
        runs.push(run);
    }
}

/// Finds a run that has not become a machine yet, and lets `act` change it.
fn with_run(setup: &Setup, id: Uuid, act: impl FnOnce(&mut Run) -> Response) -> Response {
    let mut runs = setup.runs();
    match runs.iter_mut().find(|run| run.id == id) {
        Some(run) => act(run),
        None => no_such_run(),
    }
}

#[derive(Deserialize)]
struct TrustBody {
    fingerprint: String,
}

/// The user compared the key of a host that is new here and says it is right.
async fn trust(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    AxumPath(id): AxumPath<Uuid>,
    Json(body): Json<TrustBody>,
) -> Response {
    confirm(&setup, &(setup.account)(&app), id, &body.fingerprint)
}

fn confirm(
    setup: &Arc<Setup>,
    account: &Arc<dyn account::Account>,
    id: Uuid,
    fingerprint: &str,
) -> Response {
    with_run(setup, id, |run| {
        let asked = run.state == Step::ConfirmHost;
        let line = match &run.key {
            Some(key) if asked && key.fingerprint == fingerprint => key.line.clone(),
            _ => {
                return error(
                    StatusCode::CONFLICT,
                    "that is not the key it was asked about",
                );
            }
        };
        // This run knows the key either way. Without the file the user is
        // asked again another time.
        if let Some(Err(e)) = setup.folder.as_ref().map(|folder| folder.remember(&line)) {
            crate::shutdown::note(&format!("rma: could not add to known_hosts: {e}"));
        }
        run.trusted = true;
        run.renew(Step::Connecting);
        flow::spawn(setup, account, run, flow::Begin::Connecting);
        done()
    })
}

async fn retry(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    AxumPath(id): AxumPath<Uuid>,
) -> Response {
    let account = (setup.account)(&app);
    with_run(&setup, id, |run| {
        if run.state != Step::Failed {
            return error(StatusCode::CONFLICT, "it is still under way");
        }
        run.renew(Step::Connecting);
        flow::spawn(&setup, &account, run, flow::Begin::Connecting);
        done()
    })
}

#[derive(Deserialize)]
struct JoinedBody {
    device_id: DeviceId,
}

/// The user ran the command on the host themselves, and it joined.
async fn joined(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    AxumPath(id): AxumPath<Uuid>,
    Json(body): Json<JoinedBody>,
) -> Response {
    let account = (setup.account)(&app);
    with_run(&setup, id, |run| {
        if run.state != Step::Failed {
            return error(StatusCode::CONFLICT, "it is still under way");
        }
        run.renew(Step::Joining);
        run.device_id = Some(body.device_id);
        flow::spawn(&setup, &account, run, flow::Begin::Joined(body.device_id));
        done()
    })
}

/// Stops one that is under way, and takes one that ended off the list.
async fn cancel(Extension(setup): Extension<Arc<Setup>>, AxumPath(id): AxumPath<Uuid>) -> Response {
    setup.runs().retain_mut(|run| {
        if run.id == id {
            run.stop();
        }
        run.id != id
    });
    done()
}
