//! `/sessions/{id}/added-context`: how much RMA has added to a chat, for the
//! console, and what the chat's own MCP server (another process) reports of
//! its tool list and results. Characters and part names, never text.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openremote_core::SessionId;
use serde::Deserialize;

use crate::app::App;

pub fn routes() -> Router<Arc<App>> {
    Router::new().route(
        "/sessions/{id}/added-context",
        get(get_added_context).post(post_added_context),
    )
}

/// The chat a path names, or the answer that there is none.
fn chat(app: &App, id: &str) -> Result<SessionId, Box<Response>> {
    let refuse = |status: StatusCode, why: &str| {
        Box::new((status, Json(serde_json::json!({"error": why}))).into_response())
    };
    let id =
        SessionId::parse(id).ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "bad session id"))?;
    match app.supervisor.session(&id) {
        Ok(_) => Ok(id),
        Err(_) => Err(refuse(StatusCode::NOT_FOUND, "no such chat")),
    }
}

async fn get_added_context(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match chat(&app, &id) {
        Ok(id) => Json(app.supervisor.ledger().sizes(&id)).into_response(),
        Err(refused) => *refused,
    }
}

/// Sizes in characters. Either may be left out.
#[derive(Deserialize)]
struct Report {
    tool_list: Option<usize>,
    tool_result: Option<usize>,
}

async fn post_added_context(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(report): Json<Report>,
) -> Response {
    let id = match chat(&app, &id) {
        Ok(id) => id,
        Err(refused) => return *refused,
    };
    let ledger = app.supervisor.ledger();
    if let Some(chars) = report.tool_list {
        ledger.note_tool_list(&id, chars);
    }
    if let Some(chars) = report.tool_result {
        ledger.note_tool_result(&id, chars);
    }
    StatusCode::NO_CONTENT.into_response()
}
