//! The owner's page: the switch, the link, and what agents are doing.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRequestParts, Path, Query};
use axum::http::StatusCode;
use axum::http::request::Parts;
use openremote_machine::{Access, UndoError};
use serde::Deserialize;
use serde_json::{Value, json};

use super::activity::{NoUndo, sha256_hex};
use super::{MachineMcp, Refusal, computer_name, home};
use crate::app::App;

const ACTIVITY_SHOWN: usize = 50;
const ACTIVITY_MOST: usize = 200;

/// The daemon, on a computer. A phone runs nothing for anybody.
pub(super) struct Desktop(Arc<App>);

impl FromRequestParts<Arc<App>> for Desktop {
    type Rejection = Refusal;

    async fn from_request_parts(_: &mut Parts, app: &Arc<App>) -> Result<Self, Refusal> {
        if openremote_cloud::config::is_phone(&app.cloud.config().platform) {
            return Err(Refusal::new(
                StatusCode::NOT_FOUND,
                "not_available",
                "Machine MCP is not available on a phone.",
            ));
        }
        Ok(Self(Arc::clone(app)))
    }
}

fn not_found() -> Refusal {
    Refusal::new(
        StatusCode::NOT_FOUND,
        "not_found",
        "That entry is no longer in the list.",
    )
}

#[derive(Deserialize)]
pub(super) struct ViewQuery {
    activity_limit: Option<usize>,
}

pub(super) async fn view(Desktop(app): Desktop, Query(query): Query<ViewQuery>) -> Json<Value> {
    let limit = query
        .activity_limit
        .unwrap_or(ACTIVITY_SHOWN)
        .min(ACTIVITY_MOST);
    page(&app, limit).await
}

async fn page(app: &Arc<App>, limit: usize) -> Json<Value> {
    let hosted = MachineMcp::hosted(app).await;
    let feature = &app.machine_mcp;
    let settings = feature.settings();
    let account = app.cloud.account_id();
    let mut cloud = json!({
        "state": app.cloud.phase(),
        "can_manage": app.cloud.can_manage_account(),
    });
    if let Some(mode) = &hosted.privacy_mode {
        cloud["privacy_mode"] = json!(mode);
    }
    let tasks: Vec<_> = feature
        .engine()
        .tasks()
        .into_iter()
        .filter(|task| task.running)
        .collect();
    let mut page = json!({
        "enabled": feature.live(app).is_some(),
        "access": settings.access,
        "start_in": settings.start_in,
        "default_start_in": feature.default_start_in(),
        "computer": computer_name(app),
        "shell": feature.engine().shell_name(),
        "cloud": cloud,
        "agents": hosted.agents,
        "tasks": tasks,
        "activity": feature.activity().list(limit),
    });
    let endpoint = settings
        .endpoint
        .filter(|e| Some(&e.account) == account.as_ref());
    if let Some(endpoint) = endpoint {
        page["endpoint"] = json!({"id": endpoint.id, "url": endpoint.url});
        if let Some(state) = hosted.state {
            page["endpoint"]["state"] = json!(state);
        }
    }
    if let Some(error) = hosted.agents_error {
        page["agents_error"] = json!(error);
    }
    Json(page)
}

#[derive(Default, Deserialize)]
pub(super) struct TurnOn {
    #[serde(default)]
    allow_cloud_features: bool,
}

pub(super) async fn turn_on(
    Desktop(app): Desktop,
    body: Option<Json<TurnOn>>,
) -> Result<Json<Value>, Refusal> {
    let Json(body) = body.unwrap_or_default();
    MachineMcp::turn_on(&app, body.allow_cloud_features).await?;
    Ok(page(&app, ACTIVITY_SHOWN).await)
}

pub(super) async fn turn_off(Desktop(app): Desktop) -> Result<Json<Value>, Refusal> {
    MachineMcp::turn_off(&app).await?;
    Ok(page(&app, ACTIVITY_SHOWN).await)
}

pub(super) async fn new_link(Desktop(app): Desktop) -> Result<Json<Value>, Refusal> {
    MachineMcp::new_link(&app).await?;
    Ok(page(&app, ACTIVITY_SHOWN).await)
}

/// A folder the owner typed: `~` is their home, and it has to be there.
fn folder(typed: &str) -> Result<PathBuf, Refusal> {
    let typed = typed.trim();
    let path = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home().map(|home| home.join(rest.trim_start_matches(['/', '\\'])))
        }
        _ => Some(PathBuf::from(typed)),
    };
    path.filter(|p| p.is_absolute() && p.is_dir())
        .ok_or_else(|| {
            Refusal::new(
                StatusCode::BAD_REQUEST,
                "bad_folder",
                "Choose a folder that exists on this computer, by its full path.",
            )
        })
}

pub(super) async fn change_settings(
    Desktop(app): Desktop,
    Json(body): Json<serde_json::Map<String, Value>>,
) -> Result<Json<Value>, Refusal> {
    let access = match body.get("access") {
        None => None,
        Some(word) => Some(Access::deserialize(word).map_err(|_| {
            Refusal::new(
                StatusCode::BAD_REQUEST,
                "bad_access",
                "Access is read, edit or full.",
            )
        })?),
    };
    let start_in = match body.get("start_in") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(typed) => Some(Some(folder(typed.as_str().unwrap_or_default())?)),
    };
    let feature = &app.machine_mcp;
    let lowered = {
        let mut switch = feature.switch();
        let mut next = switch.settings.clone();
        if let Some(access) = access {
            next.access = access;
        }
        if let Some(start_in) = start_in {
            next.start_in = start_in;
        }
        next.save(&feature.ctx).map_err(|e| {
            Refusal::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "not_saved",
                format!("Could not save the Machine MCP settings: {e}"),
            )
        })?;
        let lowered = switch.settings.access == Access::Full && next.access != Access::Full;
        switch.settings = next;
        lowered
    };
    if lowered {
        // Agents may no longer run commands, and that goes for the ones
        // already running.
        feature.stop_work().await;
    }
    feature.changed();
    Ok(page(&app, ACTIVITY_SHOWN).await)
}

#[derive(Deserialize)]
pub(super) struct Disconnect {
    client_id: String,
}

pub(super) async fn disconnect(
    Desktop(app): Desktop,
    Json(body): Json<Disconnect>,
) -> Result<Json<Value>, Refusal> {
    MachineMcp::disconnect(&app, &body.client_id).await?;
    Ok(Json(json!({"disconnected": true})))
}

pub(super) async fn stop_task(
    Desktop(app): Desktop,
    Path(id): Path<String>,
) -> Result<Json<Value>, Refusal> {
    let engine = app.machine_mcp.engine();
    if !engine.stop_task(&id).await {
        if engine.is_active(&id) {
            app.machine_mcp.changed();
            return Err(Refusal::new(
                StatusCode::CONFLICT,
                "still_running",
                "Some of this command would not end.",
            ));
        }
        return Err(Refusal::new(
            StatusCode::NOT_FOUND,
            "not_running",
            "That command is no longer running.",
        ));
    }
    app.machine_mcp.changed();
    Ok(Json(json!({"stopped": true})))
}

pub(super) async fn stop_all(Desktop(app): Desktop) -> Json<Value> {
    let stopped = app.machine_mcp.stop_work().await;
    app.machine_mcp.changed();
    Json(json!({"stopped": stopped}))
}

pub(super) async fn activity(
    Desktop(app): Desktop,
    Path(id): Path<String>,
) -> Result<Json<Value>, Refusal> {
    let whole = app.machine_mcp.details(&id).await;
    whole.map(Json).ok_or_else(not_found)
}

pub(super) async fn undo(
    Desktop(app): Desktop,
    Path(id): Path<String>,
) -> Result<Json<Value>, Refusal> {
    let feature = &app.machine_mcp;
    let conflict = |code: &str, message: &str| Refusal::new(StatusCode::CONFLICT, code, message);
    let changed_since = || {
        conflict(
            "changed_since",
            "The file has changed since the agent's edit, so it was left as it is.",
        )
    };
    let _one_at_a_time = feature.undoing.lock().await;
    let kept = feature
        .activity()
        .undoable(&id)
        .await
        .map_err(|why| match why {
            NoUndo::Unknown => not_found(),
            NoUndo::AlreadyUndone => conflict("already_undone", "This edit was already undone."),
            NoUndo::Unavailable => conflict("cannot_undo", "This cannot be undone here."),
        })?;
    // Only the hash of what the agent left is kept. A file that still has it
    // is what the engine then checks again, under the lock edits take.
    let now = match tokio::fs::read(&kept.path).await {
        Ok(now) if sha256_hex(&now) == kept.after => now,
        Ok(_) => return Err(changed_since()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(changed_since()),
        Err(e) => return Err(io_failed(&e)),
    };
    feature
        .engine()
        .undo(&kept.path, kept.before.as_deref(), &now)
        .await
        .map_err(|e| match e {
            UndoError::ChangedSince => changed_since(),
            UndoError::Io(e) => io_failed(&e),
        })?;
    feature.activity().undone(&id);
    let whole = feature.activity().details(&id).await;
    whole.map(Json).ok_or_else(not_found)
}

fn io_failed(e: &std::io::Error) -> Refusal {
    Refusal::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "undo_failed",
        format!("Could not put the file back: {e}"),
    )
}
