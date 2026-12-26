//! What the hosted gateway asks of this computer: which tools there are, one
//! tool call, and to stop one.

use std::path::Path;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use openremote_machine::{Call, Computer};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::activity::sha256_hex;
use super::{MachineMcp, Refusal, computer_name, off, projects};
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
    let access = MachineMcp::allowed(&app, &body.endpoint_id)?;
    let feature = &app.machine_mcp;
    let (start_in, projects) = tokio::join!(feature.start_in(), projects(&app));
    let computer = Computer {
        name: computer_name(&app),
        // A folder that is away is still where work starts once it is back.
        start_in: start_in.unwrap_or_else(|chosen| chosen),
        projects,
    };
    let described = feature.engine().describe(&computer, access).await;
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
    /// The app, as [`client_key`] names it. Missing from a gateway that does
    /// not send it yet.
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
    let feature = &app.machine_mcp;
    let admission = feature.engine().admit();
    MachineMcp::allowed(&app, &body.endpoint_id)?;
    // A repeat gets the answer of the first run, also when the folder has gone
    // away since.
    let (agent_id, call_id) = (&body.agent.id, &body.call_id);
    if let Some(result) = feature.engine().join(agent_id, call_id).await {
        feature.activity().forget_command(call_id);
        return Ok(answered(call_id, &result));
    }
    let start_in = match feature.start_in().await {
        Ok(folder) => folder,
        Err(chosen) => {
            let why = no_start_folder(&chosen);
            let result = feature.engine().refuse(agent_id, call_id, &why).await;
            return Ok(answered(call_id, &result));
        }
    };
    // Asked last, because the answer may have changed while the folder was
    // looked for.
    let access = MachineMcp::allowed(&app, &body.endpoint_id)?;
    let computer = Computer {
        name: computer_name(&app),
        start_in,
        // Only a description names them.
        projects: Vec::new(),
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
    // A gateway that does not name the app gives its name at least.
    let app_key = body.agent.client.as_deref().unwrap_or(&agent_name);
    MachineMcp::meet(&app, app_key);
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
                admission: Some(admission),
            },
        )
        .await;
    feature.activity().forget_command(&body.call_id);
    Ok(answered(&body.call_id, &result))
}

fn answered(call_id: &str, result: &Value) -> Response {
    Json(json!({"call_id": call_id, "result": result})).into_response()
}

/// What an agent is told when a call cannot start for want of a folder to
/// start in.
fn no_start_folder(folder: &Path) -> String {
    format!(
        "Nothing was done, because the folder work starts in is not there right now: {}. It may \
         have been moved, or be on a drive that is not connected. Ask the user to bring it back, \
         or to choose another start folder in RMA on that computer, under Settings, Other assistants, \
         then try again.",
        folder.display()
    )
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
    MachineMcp::allowed(&app, &body.endpoint_id)?;
    let cancelled = app
        .machine_mcp
        .engine()
        .cancel(&body.agent.id, &body.call_id)
        .await;
    Ok(Json(json!({ "cancelled": cancelled })))
}

/// How the gateway names an app in its calls: a hash of the client id that
/// [`super::link`] lists and disconnects it by, the same in all of the app's
/// conversations. The gateway's `agent_id` without a session.
pub(super) fn client_key(client_id: &str) -> String {
    let mut named = b"machine-mcp-agent\0".to_vec();
    named.extend_from_slice(client_id.as_bytes());
    named.push(0);
    sha256_hex(&named)[..32].to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The gateway computes the same, so this value is part of the contract.
    #[test]
    fn an_app_has_the_name_the_gateway_gives_it() {
        assert_eq!(client_key("mcp_dcr_1"), "d1d29be5c00cc474419bab36e4e1f522");
    }
}
