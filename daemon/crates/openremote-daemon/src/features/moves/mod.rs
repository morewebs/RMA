//! Moving a chat to another of the owner's machines.
//!
//! The computer the chat is on does the work ([`send`]), so a move asked for
//! from a phone goes on when the phone is put away. The other machine makes a
//! chat of its own from what arrives ([`arrive`]): the history ([`history`]),
//! and the project with its commits and unsaved changes ([`repo`]). Only when
//! that chat is there does the one here become one to read. Whatever goes
//! wrong before leaves it as it was.
//!
//! Once everything is sent, the chat may be there although nobody heard so.
//! From then on this computer asks until it knows, also after a restart
//! ([`Session::moving_to`](openremote_core::Session::moving_to)).
//!
//! Logins, model connections and files git ignores never go along.
//!
//! A worker an agent starts on another machine goes the same way ([`workers`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use openremote_cloud::MeshError;
use openremote_cloud::channel::ChannelError;
use openremote_core::{DeviceId, Session, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::task::AbortHandle;

use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::supervisor::SupervisorError;

mod arrive;
mod history;
mod openapi;
mod parcel;
mod repo;
mod send;
#[cfg(test)]
mod tests;
mod workers;

pub(crate) use arrive::serve;

/// The `op` of a channel that a chat moves over.
pub(crate) const OP: &str = "move";
/// The `op` of one that a worker goes over, and its work comes back.
pub(crate) const WORKER: &str = "worker";
/// How long this computer waits for a chat its own console asked for.
const EXPECTED: Duration = Duration::from_secs(24 * 60 * 60);
/// How long another machine may ask where such a chat would land here.
const LOOKED_AT: Duration = Duration::from_secs(10 * 60);

pub(super) const REGISTRATION: Registration = Registration {
    id: "moves",
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/sessions/{id}/move/look", post(look))
                .route(
                    "/sessions/{id}/move",
                    post(start).get(progress).delete(undo),
                )
                .route("/sessions/{id}/move/stay", post(stay))
                .route("/moves/expect", post(expect))
                .route("/sessions/{id}/as-lead", post(workers::as_lead)),
        )
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Step {
    /// Reading the chat and its project here.
    Packing,
    Sending,
    /// The other machine lays it all out.
    Opening,
    Done,
    Failed,
}

/// One move, as the console follows it.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Progress {
    pub machine: DeviceId,
    pub step: Step,
    pub sent: u64,
    pub total: u64,
    /// The chat there, once it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<SessionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    /// The chat may be there already, and that machine does not answer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

impl Progress {
    fn new(machine: DeviceId, step: Step) -> Self {
        Self {
            machine,
            step,
            sent: 0,
            total: 0,
            chat: None,
            folder: None,
            error: None,
            code: None,
            unsure: false,
        }
    }

    fn ended(&self) -> bool {
        matches!(self.step, Step::Done | Step::Failed)
    }
}

struct Job {
    progress: Progress,
    task: Option<AbortHandle>,
    /// Which move of the chat this is.
    turn: u64,
}

/// A parcel that may be there in part. The same one, sent again, goes on
/// where it stopped.
#[derive(Clone, PartialEq)]
struct Partly {
    machine: DeviceId,
    sha: String,
    /// The chat it becomes.
    chat: SessionId,
}

/// What this computer's own console asked of another machine for one chat.
struct Expected {
    since: Instant,
    comes: Comes,
}

#[derive(Clone, Copy, PartialEq)]
enum Comes {
    /// Only to be told where it would land.
    Looks,
    /// To arrive once, as the chat named by the first parcel.
    Arrives(Option<SessionId>),
}

#[derive(Default)]
pub(crate) struct Moves {
    /// Always locked before the store, never after it.
    jobs: Mutex<HashMap<SessionId, Job>>,
    turns: AtomicU64,
    partly: Mutex<HashMap<SessionId, Partly>>,
    expected: Mutex<HashMap<(DeviceId, SessionId), Expected>>,
    /// Which connection brings an arriving chat now, for each of them.
    pub(super) receiving: Mutex<HashMap<SessionId, u64>>,
    /// One arriving chat is laid out at a time.
    pub(super) opening: tokio::sync::Mutex<()>,
    /// The work of one worker is brought here once at a time.
    fetching: Mutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Moves {
    /// Does `work` with a move, unless it was called off. Nothing calls it
    /// off meanwhile.
    fn with<T>(
        &self,
        id: &SessionId,
        turn: u64,
        work: impl FnOnce(&mut Progress) -> Result<T, Trouble>,
    ) -> Result<T, Trouble> {
        match held(&self.jobs).get_mut(id) {
            Some(job) if job.turn == turn => work(&mut job.progress),
            _ => Err(Trouble::NotNow("The move was called off.".into())),
        }
    }

    /// The id of the chat a parcel becomes there.
    fn chat_there(&self, id: SessionId, machine: DeviceId, sha: &str) -> SessionId {
        let mut partly = held(&self.partly);
        let before = partly.get(&id);
        if let Some(same) = before.filter(|b| b.machine == machine && b.sha == sha) {
            return same.chat;
        }
        let chat = SessionId::new();
        let sha = sha.to_string();
        partly.insert(id, Partly { machine, sha, chat });
        chat
    }

    /// Whether this computer's own user asked for the chat. `coming` is the
    /// chat it would become, when it is about to arrive.
    fn expects(&self, from: DeviceId, chat: SessionId, coming: Option<SessionId>) -> bool {
        let mut expected = held(&self.expected);
        expected.retain(|_, each| {
            let long = match each.comes {
                Comes::Looks => LOOKED_AT,
                Comes::Arrives(_) => EXPECTED,
            };
            each.since.elapsed() < long
        });
        let Some(each) = expected.get_mut(&(from, chat)) else {
            return false;
        };
        match (coming, each.comes) {
            (None, _) => true,
            (Some(_), Comes::Looks) => false,
            (Some(new), Comes::Arrives(named)) => {
                each.comes = Comes::Arrives(named.or(Some(new)));
                named.is_none_or(|named| named == new)
            }
        }
    }

    /// The chat is gone, so nothing of it moves any more.
    pub(crate) fn chat_gone(&self, id: &SessionId) {
        if let Some(task) = held(&self.jobs).remove(id).and_then(|job| job.task) {
            task.abort();
        }
        held(&self.partly).remove(id);
        held(&self.fetching).remove(id);
    }

    fn no_longer_expects(&self, from: DeviceId, chat: SessionId) {
        held(&self.expected).remove(&(from, chat));
    }
}

/// Takes up what a restart cut short, on both ends, and keeps the folders of
/// parcels tidy.
pub(crate) fn start_up(app: &Arc<App>) {
    let app = Arc::downgrade(app);
    workers::start_up(&app);
    tokio::spawn(async move {
        if let Some(app) = app.upgrade() {
            arrive::tidy(&app).await;
            send::take_up(&app).await;
        }
        loop {
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
            let Some(app) = app.upgrade() else {
                return;
            };
            arrive::forget(&app);
        }
    });
}

/// Ends the move of a chat that is being deleted. Refused while the chat may
/// be coming to life on the other machine.
pub(crate) fn before_delete(app: &Arc<App>, id: SessionId) -> Result<(), String> {
    if app.supervisor.is_ours(&id).is_err() {
        return Ok(());
    }
    match call_off(app, id) {
        Err(Trouble::NotNow(_)) => Err(
            "The other machine is opening this chat. Wait until it has moved, or continue here, then delete it."
                .into(),
        ),
        _ => Ok(()),
    }
}

/// Why a chat does not move. The console has its own words for some codes.
#[derive(Debug, thiserror::Error)]
pub(super) enum Trouble {
    #[error("{0}")]
    Unknown(String),
    #[error("{0}")]
    Offline(String),
    #[error("{0}")]
    TooOld(String),
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    NotNow(String),
    #[error("Only a chat in a Git project can move for now.")]
    NoGit,
    #[error("This project has no commit yet. Make one, then move the chat.")]
    NoCommit,
    #[error("Git is in the middle of {0} in this project. Finish it, then move the chat.")]
    Unfinished(&'static str),
    #[error("The unsaved changes are larger than 2 GB. Commit or remove some of them first.")]
    TooBig,
    #[error(
        "Some unsaved changes are in files kept with Git LFS. Commit and push them, then move the chat."
    )]
    Lfs,
    #[error(
        "This project was cloned without its full history, and the other machine does not have it. Clone it there first."
    )]
    Shallow,
    #[error("{0} is not installed on that machine.")]
    NoApp(String),
    #[error("The chat is on the other machine already.")]
    Arrived,
    #[error("RMA was restarted during the move, so the chat stayed where it is.")]
    CutShort,
    #[error("{0}")]
    Failed(String),
}

impl Trouble {
    fn code(&self) -> &'static str {
        match self {
            Self::Unknown(_) => "unknown",
            Self::Offline(_) => "offline",
            Self::TooOld(_) => "too-old",
            Self::Refused(_) => "refused",
            Self::NotNow(_) => "not-now",
            Self::NoGit => "no-git",
            Self::NoCommit => "no-commit",
            Self::Unfinished(_) => "unfinished",
            Self::TooBig => "too-big",
            Self::Lfs => "lfs",
            Self::Shallow => "shallow",
            Self::NoApp(_) => "no-app",
            Self::Arrived => "arrived",
            Self::CutShort => "cut-short",
            Self::Failed(_) => "failed",
        }
    }
}

impl From<String> for Trouble {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl From<std::io::Error> for Trouble {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<SupervisorError> for Trouble {
    fn from(error: SupervisorError) -> Self {
        let words = error.to_string();
        match error {
            SupervisorError::NotFound(_) => Self::Unknown(words),
            SupervisorError::Conflict(_) => Self::NotNow(words),
            _ => Self::Failed(words),
        }
    }
}

impl From<MeshError> for Trouble {
    fn from(error: MeshError) -> Self {
        let words = error.to_string();
        match error {
            MeshError::Unknown | MeshError::KeyChanged(_) => Self::Unknown(words),
            MeshError::TooOld(_) => Self::TooOld(words),
            MeshError::TooLarge => Self::Failed(words),
            _ => Self::Offline(words),
        }
    }
}

impl From<ChannelError> for Trouble {
    fn from(error: ChannelError) -> Self {
        match error {
            // What an RMA that knows no moves answers.
            ChannelError::Refused(why) if why == "not supported" => {
                Self::TooOld("that machine's RMA is too old for this".into())
            }
            ChannelError::Refused(why) => Self::Failed(why),
            ChannelError::Dropped => Self::Offline("the connection to that machine dropped".into()),
        }
    }
}

impl IntoResponse for Trouble {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Unknown(_) => StatusCode::NOT_FOUND,
            Self::Offline(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Refused(_) => StatusCode::FORBIDDEN,
            Self::Failed(_) => StatusCode::BAD_GATEWAY,
            _ => StatusCode::CONFLICT,
        };
        let body = json!({"error": self.to_string(), "code": self.code()});
        (status, Json(body)).into_response()
    }
}

#[derive(Deserialize)]
struct To {
    machine: DeviceId,
}

fn chat(id: &str) -> Result<SessionId, Trouble> {
    SessionId::parse(id).ok_or_else(|| Trouble::Unknown("no such chat".into()))
}

/// What would go along to the machine, and where it would land there.
async fn look(State(app): State<Arc<App>>, Path(id): Path<String>, Json(to): Json<To>) -> Response {
    let looked = async { send::look(&app, chat(&id)?, to.machine).await };
    match looked.await {
        Ok(seen) => Json(seen).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

async fn start(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(to): Json<To>,
) -> Response {
    let started = async {
        let id = chat(&id)?;
        app.supervisor.can_leave(&id)?;
        send::start(&app, id, to.machine)
    };
    match started.await {
        Ok(progress) => (StatusCode::ACCEPTED, Json(progress)).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

/// How the chat's last move goes, or null.
async fn progress(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let id = match chat(&id) {
        Ok(id) => id,
        Err(trouble) => return trouble.into_response(),
    };
    let jobs = held(&app.moves.jobs);
    Json(json!({"move": jobs.get(&id).map(|job| &job.progress)})).into_response()
}

/// Ends a move that cannot have arrived yet.
fn call_off(app: &Arc<App>, id: SessionId) -> Result<Session, Trouble> {
    app.supervisor.is_ours(&id)?;
    let mut jobs = held(&app.moves.jobs);
    let session = app.supervisor.session(&id)?;
    if session.moved_to.is_some() {
        return Err(Trouble::Arrived);
    }
    if session.moving_to.is_some_and(|to| to.chat.is_some()) {
        return Err(Trouble::NotNow(
            "The other machine is opening the chat already.".into(),
        ));
    }
    if let Some(task) = jobs.remove(&id).and_then(|job| job.task) {
        task.abort();
    }
    app.supervisor.on_its_way(&id, None)?;
    drop(jobs);
    if let Some(parcel) = held(&app.moves.partly).remove(&id) {
        send::never_mind(app, OP, id, parcel);
    }
    Ok(app.supervisor.session(&id)?)
}

async fn undo(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match chat(&id).and_then(|id| call_off(&app, id)) {
        Ok(session) => Json(session).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

/// Goes on here with a chat that moved, or that may have.
async fn stay(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let stays = || {
        let id = chat(&id)?;
        app.supervisor.is_ours(&id)?;
        let mut jobs = held(&app.moves.jobs);
        if let Some(job) = jobs.get(&id) {
            if !job.progress.ended() && !job.progress.unsure {
                return Err(Trouble::NotNow("The chat is still moving.".into()));
            }
        }
        if let Some(task) = jobs.remove(&id).and_then(|job| job.task) {
            task.abort();
        }
        Ok(app.supervisor.goes_on_here(&id)?)
    };
    match stays() {
        Ok(session) => Json(session).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum For {
    Look,
    Move,
    Nothing,
}

#[derive(Deserialize)]
struct Expect {
    from: DeviceId,
    chat: SessionId,
    #[serde(rename = "for")]
    what: For,
}

/// The person at this computer wants a chat of another machine here. That
/// lets this one chat in, once, on a computer nobody else may drive.
async fn expect(State(app): State<Arc<App>>, Json(body): Json<Expect>) -> StatusCode {
    let comes = match body.what {
        For::Look => Comes::Looks,
        For::Move => Comes::Arrives(None),
        For::Nothing => {
            app.moves.no_longer_expects(body.from, body.chat);
            return StatusCode::NO_CONTENT;
        }
    };
    let since = Instant::now();
    held(&app.moves.expected).insert((body.from, body.chat), Expected { since, comes });
    StatusCode::NO_CONTENT
}
