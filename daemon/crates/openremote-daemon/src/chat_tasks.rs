//! `/sessions/{id}/tasks`: the commands a chat's App has running, and the
//! stop of one. An App with nothing to say has an empty list, and so has a
//! chat whose App is not up. Asking starts nothing.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::SessionId;
use serde::Deserialize;

use crate::app::App;
use crate::http::{error, supervisor_error};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/sessions/{id}/tasks", get(get_tasks))
        .route("/sessions/{id}/tasks/{task}/stop", post(stop_task))
}

#[derive(Deserialize)]
struct Reading {
    /// Ask the App for each task's latest line too.
    #[serde(default)]
    output: bool,
}

async fn get_tasks(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(reading): Query<Reading>,
) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app.supervisor.running_tasks(&id, reading.output).await {
        Ok(tasks) => Json(serde_json::json!({ "tasks": tasks })).into_response(),
        Err(err) => supervisor_error(err),
    }
}

async fn stop_task(
    State(app): State<Arc<App>>,
    Path((id, task)): Path<(String, String)>,
) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app.supervisor.stop_task(&id, &task).await {
        Ok(tasks) => Json(serde_json::json!({ "tasks": tasks })).into_response(),
        Err(err) => supervisor_error(err),
    }
}
