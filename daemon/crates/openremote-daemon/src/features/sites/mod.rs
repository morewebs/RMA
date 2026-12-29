//! Sites that run on the owner's other machines, opened on this computer: a
//! dev server on `localhost:3000` there answers on a loopback address here.
//!
//! Opening one listens on this computer's loopback only ([`door`]), and each
//! connection goes over the devices' own link as a channel. The other end
//! ([`serve`]) connects to that machine's loopback only, and never to RMA
//! itself. The routes that open and close are for this computer's console:
//! none of them is one of `PEER_ROUTES`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use openremote_cloud::{Mesh, MeshError};
use openremote_core::DeviceId;
use openremote_machine::ports::open_ports;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::AbortHandle;
use uuid::Uuid;

use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;

mod door;
mod openapi;
mod serve;
#[cfg(test)]
mod tests;

pub(crate) use serve::{Visits, serve};

/// The `op` of a channel to a port of the machine.
pub(crate) const OP: &str = "port";
const MAX_OPEN: usize = 32;
/// How long a machine may take to say whether something answers there.
const ANSWER: Duration = Duration::from_secs(15);

pub(super) const REGISTRATION: Registration = Registration {
    id: "sites",
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/sites", get(list).post(open))
                .route("/sites/{id}", delete(close))
                .route("/machine/ports", get(ports)),
        )
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

/// A port of another machine that this computer listens for.
#[derive(Clone, Debug, Serialize)]
struct Site {
    id: Uuid,
    machine: DeviceId,
    port: u16,
    /// The port here: the same one when it was free.
    at: u16,
}

#[derive(Default)]
pub(crate) struct Sites {
    open: Mutex<HashMap<Uuid, (Site, AbortHandle)>>,
    /// Two presses at once open one site.
    turn: tokio::sync::Mutex<()>,
}

impl Sites {
    fn open(&self) -> MutexGuard<'_, HashMap<Uuid, (Site, AbortHandle)>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, machine: DeviceId, port: u16) -> Option<Site> {
        let open = self.open();
        let mut sites = open.values().map(|(site, _)| site);
        sites
            .find(|site| site.machine == machine && site.port == port)
            .cloned()
    }

    /// Whether `port` here leads to another machine.
    fn listens_on(&self, port: u16) -> bool {
        self.open().values().any(|(site, _)| site.at == port)
    }

    fn forget(&self, id: Uuid) -> bool {
        let gone = self.open().remove(&id);
        if let Some((_, task)) = &gone {
            task.abort();
        }
        gone.is_some()
    }
}

/// Why a site does not open. The console has its own words for each code.
#[derive(Debug, thiserror::Error)]
enum Trouble {
    #[error("{0}")]
    Unknown(String),
    /// Its key is not the one this account knew.
    #[error("{0}")]
    KeyChanged(String),
    #[error("{0}")]
    Offline(String),
    /// This computer itself has no connection.
    #[error("{0}")]
    CutOff(String),
    #[error("{0}")]
    TooOld(String),
    #[error("nothing answers on port {0} there")]
    Silent(u16),
    #[error("{0}")]
    Refused(String),
    #[error("port {0} is in use on this computer")]
    Taken(u16),
    #[error("too many sites are open; close one first")]
    TooMany,
    #[error("{0}")]
    Failed(String),
}

impl Trouble {
    fn code(&self) -> &'static str {
        match self {
            Self::Unknown(_) => "unknown",
            Self::KeyChanged(_) => "key-changed",
            Self::Offline(_) => "offline",
            Self::CutOff(_) => "cut-off",
            Self::TooOld(_) => "too-old",
            Self::Silent(_) => "silent",
            Self::Refused(_) => "refused",
            Self::Taken(_) => "taken",
            Self::TooMany => "too-many",
            Self::Failed(_) => "failed",
        }
    }
}

impl From<MeshError> for Trouble {
    fn from(error: MeshError) -> Self {
        let words = error.to_string();
        match error {
            MeshError::Unknown => Self::Unknown(words),
            MeshError::KeyChanged(_) => Self::KeyChanged(words),
            MeshError::CutOff | MeshError::NotConnected => Self::CutOff(words),
            MeshError::TooOld(_) => Self::TooOld(words),
            MeshError::Offline(_) | MeshError::Unreachable(_) => Self::Offline(words),
            _ => Self::Failed(words),
        }
    }
}

impl IntoResponse for Trouble {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Unknown(_) => StatusCode::NOT_FOUND,
            Self::Offline(_) | Self::CutOff(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::KeyChanged(_) | Self::TooOld(_) | Self::Taken(_) | Self::TooMany => {
                StatusCode::CONFLICT
            }
            Self::Refused(_) => StatusCode::FORBIDDEN,
            Self::Silent(_) | Self::Failed(_) => StatusCode::BAD_GATEWAY,
        };
        let body = json!({"error": self.to_string(), "code": self.code()});
        (status, Json(body)).into_response()
    }
}

/// What a channel to `port` is asked with.
fn wanted(port: u16) -> Value {
    json!({"op": OP, "port": port})
}

/// What the machine answered with, before any bytes of the site.
fn answered(head: Option<Value>, port: u16) -> Result<(), Trouble> {
    let head = head.unwrap_or_default();
    if head["ok"] == true {
        return Ok(());
    }
    Err(match head["code"].as_str() {
        Some("silent") => Trouble::Silent(port),
        _ => Trouble::Refused(
            head["error"]
                .as_str()
                .unwrap_or("that machine does not open its sites")
                .into(),
        ),
    })
}

/// Asks the machine whether something answers on `port`, and hangs up.
async fn knock(mesh: &Arc<Mesh>, machine: DeviceId, port: u16) -> Result<(), Trouble> {
    let ask = async {
        let mut channel = mesh.open_channel(machine, &wanted(port)).await?;
        let head = channel.receiver.head().await;
        answered(head.map_err(|e| Trouble::Failed(e.to_string()))?, port)
    };
    tokio::time::timeout(ANSWER, ask)
        .await
        .unwrap_or_else(|_| Err(Trouble::Offline("that machine did not answer".into())))
}

async fn list(State(app): State<Arc<App>>) -> Json<Value> {
    let open = app.sites.open();
    let mut sites: Vec<Site> = open.values().map(|(site, _)| site.clone()).collect();
    sites.sort_by_key(|site| site.at);
    Json(json!({ "sites": sites }))
}

#[derive(Deserialize)]
struct OpenBody {
    machine: DeviceId,
    port: u16,
    /// Only this port here will do, for a page that is already on it.
    at: Option<u16>,
}

async fn open(State(app): State<Arc<App>>, Json(body): Json<OpenBody>) -> Response {
    match opened(&app, body).await {
        Ok(site) => Json(site).into_response(),
        Err(trouble) => trouble.into_response(),
    }
}

async fn opened(app: &Arc<App>, body: OpenBody) -> Result<Site, Trouble> {
    let OpenBody { machine, port, at } = body;
    let mesh = app.cloud.mesh().ok_or_else(|| {
        Trouble::CutOff("this computer is not connected to your other machines".into())
    })?;
    knock(&mesh, machine, port).await?;
    let _turn = app.sites.turn.lock().await;
    if let Some(site) = app.sites.find(machine, port) {
        return match at {
            Some(at) if at != site.at => Err(Trouble::Taken(at)),
            _ => Ok(site),
        };
    }
    if app.sites.open().len() >= MAX_OPEN {
        return Err(Trouble::TooMany);
    }
    let door = door::Door::listen(port, at).await?;
    let site = Site {
        id: Uuid::new_v4(),
        machine,
        port,
        at: door.at,
    };
    let (weak, id) = (Arc::downgrade(app), site.id);
    let mut open = app.sites.open();
    let task = tokio::spawn(async move {
        door.stand(mesh, machine, port).await;
        if let Some(app) = weak.upgrade() {
            app.sites.open().remove(&id);
        }
    });
    open.insert(id, (site.clone(), task.abort_handle()));
    Ok(site)
}

async fn close(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Json<Value> {
    Json(json!({"ok": app.sites.forget(id)}))
}

/// What listens on this computer, without RMA itself.
async fn ports(State(app): State<Arc<App>>) -> Json<Value> {
    let found = tokio::task::spawn_blocking(|| open_ports(std::process::id())).await;
    let mut found = found.unwrap_or_default();
    found.retain(|open| !serve::is_rma(&app, open.port));
    Json(json!({ "ports": found }))
}
