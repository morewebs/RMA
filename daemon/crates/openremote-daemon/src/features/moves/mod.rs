//! Moving a chat to another of the owner's machines.
//!
//! The computer the chat is on does the work ([`send`]), so a move asked for
//! from a phone goes on when the phone is put away. The other machine makes a
//! chat of its own from what arrives ([`arrive`]): the history ([`history`]),
//! and the project with its commits and unsaved changes ([`repo`]). Only when
//! that chat is there does the one here become one to read. Whatever goes
//! wrong before leaves it as it was.
//!
//! Logins, model connections and files git ignores never go along.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use openremote_cloud::MeshError;
use openremote_cloud::channel::ChannelError;
use openremote_core::{DeviceId, SessionId};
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

pub(crate) use arrive::serve;

/// The `op` of a channel that a chat moves over.
pub(crate) const OP: &str = "move";
/// How long this computer waits for a chat its own console asked for.
const EXPECTED: Duration = Duration::from_secs(24 * 60 * 60);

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
                .route("/moves/expect", post(expect)),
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
}

struct Job {
    progress: Progress,
    task: Option<AbortHandle>,
}

/// A move whose end was never heard of. Asked for again while the chat is the
/// same, it is the same move, so the other machine never makes two chats.
#[derive(Clone, Copy, PartialEq)]
struct Unheard {
    machine: DeviceId,
    /// How far the chat had come.
    at: u64,
    chat: SessionId,
}

#[derive(Default)]
pub(crate) struct Moves {
    jobs: Mutex<HashMap<SessionId, Job>>,
    unheard: Mutex<HashMap<SessionId, Unheard>>,
    /// Chats this computer's own console asked another machine to send.
    expected: Mutex<HashMap<(DeviceId, SessionId), Instant>>,
    /// Which connection brings an arriving chat now, for each of them.
    pub(super) receiving: Mutex<HashMap<SessionId, u64>>,
    /// One arriving chat is laid out at a time.
    pub(super) opening: tokio::sync::Mutex<()>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Moves {
    fn update(&self, id: &SessionId, change: impl FnOnce(&mut Progress)) {
        if let Some(job) = held(&self.jobs).get_mut(id) {
            change(&mut job.progress);
        }
    }

    /// The id of the chat a move makes there.
    fn chat_there(&self, id: SessionId, machine: DeviceId, at: u64) -> SessionId {
        let mut unheard = held(&self.unheard);
        let before = unheard.get(&id).copied();
        match before.filter(|b| b.machine == machine && b.at == at) {
            Some(before) => before.chat,
            None => {
                let chat = SessionId::new();
                unheard.insert(id, Unheard { machine, at, chat });
                chat
            }
        }
    }

    fn heard(&self, id: &SessionId) {
        held(&self.unheard).remove(id);
    }

    fn expects(&self, from: DeviceId, chat: SessionId) -> bool {
        let mut expected = held(&self.expected);
        expected.retain(|_, since| since.elapsed() < EXPECTED);
        expected.contains_key(&(from, chat))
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

/// Calls off a move that has not arrived, or goes on with a chat that moved.
async fn undo(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let undone = || {
        let id = chat(&id)?;
        {
            let mut jobs = held(&app.moves.jobs);
            match jobs.get(&id).map(|job| job.progress.step) {
                Some(Step::Opening) => {
                    return Err(Trouble::NotNow(
                        "The other machine is opening the chat already.".into(),
                    ));
                }
                Some(_) => {
                    if let Some(task) = jobs.remove(&id).and_then(|job| job.task) {
                        task.abort();
                    }
                }
                None => {}
            }
        }
        Ok(app.supervisor.goes_on_here(&id)?)
    };
    match undone() {
        Ok(session) => Json(session).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

#[derive(Deserialize)]
struct Expect {
    from: DeviceId,
    chat: SessionId,
}

/// The person at this computer wants a chat of another machine here. That
/// lets this one chat in on a computer nobody else may drive.
async fn expect(State(app): State<Arc<App>>, Json(body): Json<Expect>) -> StatusCode {
    held(&app.moves.expected).insert((body.from, body.chat), Instant::now());
    StatusCode::NO_CONTENT
}
