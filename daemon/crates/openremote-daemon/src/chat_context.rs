//! `/sessions/{id}/context`: what fills a running chat's context, in its
//! App's own numbers, and when that App summarizes on its own. Names and
//! sizes, never text. `null` when there is no reading to give.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openremote_core::SessionId;
use serde::Deserialize;

use crate::app::App;
use crate::http::{error, supervisor_error};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route(
        "/sessions/{id}/context",
        get(get_context).post(post_context),
    )
}

async fn get_context(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app.supervisor.context_usage(&id).await {
        Ok(usage) => Json(usage).into_response(),
        Err(err) => supervisor_error(err),
    }
}

#[derive(Deserialize)]
struct Change {
    /// Tokens, or `null` to let the App choose.
    auto_compact: Option<u64>,
}

async fn post_context(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(change): Json<Change>,
) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app
        .supervisor
        .set_auto_compact(&id, change.auto_compact)
        .await
    {
        Ok(usage) => Json(usage).into_response(),
        Err(err) => supervisor_error(err),
    }
}
