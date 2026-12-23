//! What the hosted gateway asks of this computer: which tools there are, one
//! tool call, and to stop one.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use openremote_machine::Call;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{MachineMcp, Refusal, computer, computer_name, off};
use crate::app::App;
use crate::host::PeerOrigin;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/machine-mcp/describe", post(describe))
        .route("/machine-mcp/call", post(call))
        .route("/machine-mcp/cancel", post(cancel))
        .layer(DefaultBodyLimit::max(openremote_cloud::rpc::MAX_REQUEST))
}

/// Why a request may not reach these routes, or `None` when it may.
///
/// Only the gateway's own device passes. The registry gives the pair
/// `web` and `enrollment` to that device alone: a browser signs in, and a
/// code makes a machine. A device it says nothing about does not pass.
pub(crate) fn refusal(app: &App, origin: Option<&PeerOrigin>) -> Option<Refusal> {
    let not_yours = || {
        Some(Refusal::new(
            StatusCode::FORBIDDEN,
            "not_available",
            "not available to your other devices",
        ))
    };
    let Some(PeerOrigin(peer)) = origin else {
        return not_yours();
    };
    if peer.kind != "web" || peer.created_via.as_deref() != Some("enrollment") {
        return not_yours();
    }
    let denied = crate::supervisor::lock_recovering(&app.store)
        .trust_policy()
        .denied_remote_peers
        .contains(&peer.device_id);
    if denied {
        return Some(Refusal::new(
            StatusCode::FORBIDDEN,
            "device_denied",
            "this computer has not consented to remote control from that device",
        ));
    }
    if app.machine_mcp.live(app).is_none() {
        return Some(off());
    }
    None
}

/// The console serves these routes too, behind its token, but they are the
/// gateway's: without a device behind the request there is nobody to answer.
fn from_gateway(app: &App, origin: Option<&Extension<PeerOrigin>>) -> Result<(), Refusal> {
    refusal(app, origin.map(|Extension(origin)| origin)).map_or(Ok(()), Err)
}

fn parsed<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refusal> {
    serde_json::from_slice(body)
        .map_err(|e| Refusal::new(StatusCode::BAD_REQUEST, "bad_request", e.to_string()))
}

#[derive(Deserialize)]
struct DescribeBody {
    endpoint_id: String,
}

async fn describe(
    State(app): State<Arc<App>>,
    origin: Option<Extension<PeerOrigin>>,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    from_gateway(&app, origin.as_ref())?;
    let body: DescribeBody = parsed(&body)?;
    let admitted = MachineMcp::admit(&app, &body.endpoint_id)?;
    let computer = computer(&app).await;
    let described = app
        .machine_mcp
        .engine()
        .describe(&computer, admitted.access)
        .await;
    Ok(Json(json!({
        "computer": computer.name,
        "platform": app.cloud.config().platform,
        "instructions": described.instructions,
        "tools": described.tools,
    })))
}

#[derive(Deserialize)]
struct Agent {
    id: String,
    /// Missing from a gateway that does not send it yet.
    client: Option<String>,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct CallBody {
    endpoint_id: String,
    call_id: String,
    agent: Agent,
    tool: String,
    #[serde(default)]
    arguments: Value,
}

async fn call(
    State(app): State<Arc<App>>,
    origin: Option<Extension<PeerOrigin>>,
    body: Bytes,
) -> Result<Response, Refusal> {
    from_gateway(&app, origin.as_ref())?;
    let body: CallBody = parsed(&body)?;
    if body.call_id.is_empty() || body.agent.id.is_empty() {
        return Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "a call names itself and its agent",
        ));
    }
    let admitted = MachineMcp::admit(&app, &body.endpoint_id)?;
    let computer = computer(&app).await;
    let feature = &app.machine_mcp;
    // The access level may have been lowered since, while the computer was
    // looked at. It is read again as the call starts.
    let access = match feature.live(&app) {
        Some((endpoint, access)) if endpoint.id == body.endpoint_id => access.min(admitted.access),
        _ => return Err(off()),
    };
    let command = body.arguments["command"]
        .as_str()
        .or(body.arguments["cmd"].as_str());
    if let Some(command) = command {
        feature.activity().expect_command(&body.call_id, command);
    }
    let agent_name = match body.agent.name.trim() {
        "" => "Agent".to_string(),
        name => name.to_string(),
    };
    let result = feature
        .engine()
        .call(
            &computer,
            access,
            Call {
                call_id: body.call_id.clone(),
                client_id: body.agent.client.unwrap_or_else(|| body.agent.id.clone()),
                agent_id: body.agent.id,
                agent_name,
                tool: body.tool,
                arguments: body.arguments,
            },
        )
        .await;
    feature.activity().forget_command(&body.call_id);
    drop(admitted);
    Ok(Json(json!({"call_id": body.call_id, "result": result})).into_response())
}

#[derive(Deserialize)]
struct CancelBody {
    endpoint_id: String,
    call_id: String,
    agent: Agent,
}

async fn cancel(
    State(app): State<Arc<App>>,
    origin: Option<Extension<PeerOrigin>>,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    from_gateway(&app, origin.as_ref())?;
    let body: CancelBody = parsed(&body)?;
    let _admitted = MachineMcp::admit(&app, &body.endpoint_id)?;
    let cancelled = app
        .machine_mcp
        .engine()
        .cancel(&body.agent.id, &body.call_id)
        .await;
    Ok(Json(json!({ "cancelled": cancelled })))
}

/// What the console calls this computer, for a link's name: one line, at
/// most 64 characters.
pub(super) fn link_name(app: &App) -> String {
    let name: String = computer_name(app)
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    match name.trim() {
        "" => "This computer".to_string(),
        name => name.to_string(),
    }
}
