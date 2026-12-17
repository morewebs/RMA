//! A feature that exists only in the daemon's tests: the smallest module that
//! uses every part of the hub (own-state routes, an App route, a background
//! loop, its folder, its secrets, `data_changed` and its OpenAPI part). It is
//! also the shape a real feature copies.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{FeatureContext, Mounted, OpenApiPart, Registration};
use crate::app::App;

pub const REGISTRATION: Registration = Registration {
    id: "hub-probe",
    mount,
    openapi,
};

#[derive(Clone)]
struct ProbeState {
    ctx: FeatureContext,
    ticks: Arc<AtomicUsize>,
}

fn mount(ctx: FeatureContext) -> Mounted {
    let state = ProbeState {
        ctx,
        ticks: Arc::new(AtomicUsize::new(0)),
    };
    let ticks = Arc::clone(&state.ticks);
    Mounted::new()
        .routes(
            Router::new()
                .route("/hub-probe", get(status))
                .route("/hub-probe/note", put(save_note))
                .route("/hub-probe/key", put(save_key).delete(forget_key))
                .with_state(state),
        )
        .app_routes(Router::new().route("/hub-probe/daemon", get(daemon)))
        .background("tick", move || async move {
            loop {
                ticks.fetch_add(1, Ordering::Relaxed);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
}

async fn status(State(state): State<ProbeState>) -> Response {
    let note = state
        .ctx
        .read("note.txt")
        .ok()
        .flatten()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    Json(json!({
        "id": state.ctx.id(),
        "note": note,
        // Whether the key is set: never its value.
        "key_set": state.ctx.secrets().is_set("api-key").unwrap_or(false),
        "ticks": state.ticks.load(Ordering::Relaxed),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct NoteBody {
    note: String,
}

async fn save_note(State(state): State<ProbeState>, Json(body): Json<NoteBody>) -> Response {
    match state.ctx.write_private("note.txt", body.note.as_bytes()) {
        Ok(()) => {
            state.ctx.notify_data_changed("hub-probe", None);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct KeyBody {
    value: String,
}

async fn save_key(State(state): State<ProbeState>, Json(body): Json<KeyBody>) -> Response {
    match state.ctx.secrets().set("api-key", &body.value) {
        Ok(()) => Json(json!({ "key_set": true })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn forget_key(State(state): State<ProbeState>) -> Response {
    let removed = state.ctx.secrets().delete("api-key").unwrap_or(false);
    Json(json!({ "removed": removed })).into_response()
}

async fn daemon(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({ "started_at_ms": app.started_at_ms }))
}

fn openapi() -> OpenApiPart {
    OpenApiPart {
        paths: json!({
            "/hub-probe": {
                "get": {
                    "operationId": "getHubProbe",
                    "tags": ["Features"],
                    "summary": "Test-only feature status.",
                    "responses": {
                        "200": {
                            "description": "Status",
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/HubProbeStatus" }
                                }
                            }
                        }
                    }
                }
            }
        }),
        schemas: json!({
            "HubProbeStatus": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "key_set": { "type": "boolean" }
                }
            }
        }),
    }
}
