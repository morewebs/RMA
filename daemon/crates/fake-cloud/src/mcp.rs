//! The hosted MCP links as the real gateway serves them to a device: the
//! account's links, the one kind that names a computer, and the agents that
//! signed in to each. No MCP protocol runs here; a test that needs the
//! gateway's side of a call joins as its bridge ([`FakeCloud::bridge_code`]).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{FakeCloud, error, now_epoch, token};

/// One hosted MCP link.
#[derive(Clone, Debug)]
pub struct McpEndpoint {
    pub id: String,
    pub account: String,
    pub name: String,
    pub slug: String,
    /// `cloud` or `machine`.
    pub kind: String,
    pub device_id: Option<String>,
    pub enabled: bool,
    pub clients: Vec<McpClient>,
}

/// An agent that signed in to a link.
#[derive(Clone, Debug)]
pub struct McpClient {
    pub client_id: String,
    pub name: String,
}

/// How a gateway that predates links to one computer takes a request for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldGateway {
    /// Makes an ordinary link, without a `kind` in the answer.
    IgnoresKind,
    /// Refuses the body, in plain text, for a field it wants.
    RefusesBody,
}

impl McpEndpoint {
    pub fn path(&self) -> String {
        format!("/v1/openremote/mcp/{}", self.slug)
    }

    fn json(&self, with_kind: bool) -> Value {
        let mut row = json!({
            "id": self.id, "name": self.name, "slug": self.slug, "path": self.path(),
            "enabled": self.enabled,
        });
        if with_kind {
            row["kind"] = json!(self.kind);
            row["device_id"] = json!(self.device_id);
        }
        row
    }
}

impl FakeCloud {
    /// Every hosted link, of every account.
    pub fn mcp_endpoints(&self) -> Vec<McpEndpoint> {
        self.world().endpoints.clone()
    }

    /// An agent signs in to a link.
    pub fn add_mcp_client(&self, endpoint: &str, client_id: &str, name: &str) {
        for e in &mut self.world().endpoints {
            if e.id == endpoint {
                e.clients.push(McpClient {
                    client_id: client_id.into(),
                    name: name.into(),
                });
            }
        }
    }

    /// Answers link requests as a gateway from before machine links did.
    pub fn set_old_gateway(&self, how: Option<OldGateway>) {
        self.world().old_gateway = how;
    }

    /// While on, links and preferences answer 503.
    pub fn set_mcp_down(&self, down: bool) {
        self.world().mcp_down = down;
    }

    /// `e2ee` (the default) or `cloud_features`.
    pub fn privacy_mode(&self, account: &str) -> &'static str {
        if self.world().cloud_features.contains(account) {
            "cloud_features"
        } else {
            "e2ee"
        }
    }

    /// Going back to end-to-end only disables every link and removes the
    /// gateway's own device.
    pub fn set_privacy_mode(&self, account: &str, mode: &str) {
        let bridges: Vec<String> = {
            let mut world = self.world();
            if mode == "cloud_features" {
                world.cloud_features.insert(account.to_string());
                return;
            }
            world.cloud_features.remove(account);
            for e in &mut world.endpoints {
                if e.account == account {
                    e.enabled = false;
                }
            }
            world
                .devices
                .values()
                .filter(|d| d.account == account && d.kind == "web" && !d.revoked)
                .filter(|d| d.created_via == "enrollment")
                .map(|d| d.id.clone())
                .collect()
        };
        for id in bridges {
            self.remove_device(&id);
        }
    }
}

pub(crate) fn router() -> Router<FakeCloud> {
    Router::new()
        .route("/v1/openremote/mcp/endpoints", get(list).post(create))
        .route(
            "/v1/openremote/mcp/endpoints/{id}",
            patch(update).delete(remove),
        )
        .route(
            "/v1/openremote/mcp/endpoints/{id}/clients",
            get(clients).delete(disconnect),
        )
}

/// Links take the account's own token; a device credential is refused.
fn account(cloud: &FakeCloud, headers: &HeaderMap) -> Result<String, (StatusCode, &'static str)> {
    if cloud.world().mcp_down {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "unavailable"));
    }
    cloud
        .account_of_token(headers)
        .ok_or((StatusCode::UNAUTHORIZED, "invalid_token"))
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "endpoint_not_found")
}

async fn list(State(cloud): State<FakeCloud>, headers: HeaderMap) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let mode = cloud.privacy_mode(&account);
    let world = cloud.world();
    let rows: Vec<Value> = world
        .endpoints
        .iter()
        .filter(|e| e.account == account)
        .map(|e| e.json(world.old_gateway.is_none()))
        .collect();
    Json(json!({"privacy_mode": mode, "endpoints": rows})).into_response()
}

async fn create(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let old = cloud.world().old_gateway;
    if old == Some(OldGateway::RefusesBody) && body.get("scopes").is_none() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Failed to deserialize the JSON body: missing field `scopes`",
        )
            .into_response();
    }
    if cloud.privacy_mode(&account) != "cloud_features" {
        return error(StatusCode::CONFLICT, "cloud_features_required");
    }
    let machine = old.is_none() && body["kind"] == "machine";
    let device_id = body["device_id"]
        .as_str()
        .filter(|_| machine)
        .map(String::from);
    let mut world = cloud.world();
    if machine {
        let live = world.devices.values().any(|d| {
            Some(&d.id) == device_id.as_ref()
                && d.account == account
                && !d.revoked
                && matches!(d.kind.as_str(), "desktop" | "machine")
        });
        if !live {
            return error(StatusCode::BAD_REQUEST, "invalid_machine");
        }
        // One link per computer: asking again gives it back, switched on.
        if let Some(e) = world
            .endpoints
            .iter_mut()
            .find(|e| e.account == account && e.device_id == device_id)
        {
            e.enabled = true;
            return Json(json!({"endpoint": e.json(true)})).into_response();
        }
    }
    let endpoint = McpEndpoint {
        id: uuid::Uuid::new_v4().to_string(),
        account,
        name: body["name"].as_str().unwrap_or_default().to_string(),
        slug: token("mcp_")[..28].to_string(),
        kind: if machine { "machine" } else { "cloud" }.into(),
        device_id,
        enabled: true,
        clients: Vec::new(),
    };
    let row = endpoint.json(old.is_none());
    world.endpoints.push(endpoint);
    (StatusCode::CREATED, Json(json!({"endpoint": row}))).into_response()
}

async fn update(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let enabled = body["enabled"].as_bool();
    if enabled == Some(true) && cloud.privacy_mode(&account) != "cloud_features" {
        return error(StatusCode::CONFLICT, "cloud_features_required");
    }
    let mut world = cloud.world();
    let Some(e) = world
        .endpoints
        .iter_mut()
        .find(|e| e.id == id && e.account == account)
    else {
        return not_found();
    };
    if let Some(enabled) = enabled {
        e.enabled = enabled;
    }
    Json(json!({"endpoint": e.json(true)})).into_response()
}

async fn remove(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let mut world = cloud.world();
    let before = world.endpoints.len();
    world
        .endpoints
        .retain(|e| !(e.id == id && e.account == account));
    if world.endpoints.len() == before {
        return not_found();
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn clients(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let world = cloud.world();
    let Some(e) = world
        .endpoints
        .iter()
        .find(|e| e.id == id && e.account == account)
    else {
        return not_found();
    };
    let now = now_epoch();
    let rows: Vec<Value> = e
        .clients
        .iter()
        .map(|c| {
            json!({"client_id": c.client_id, "name": c.name,
                   "first_seen_at": now, "last_seen_at": now})
        })
        .collect();
    Json(json!({"clients": rows})).into_response()
}

#[derive(Deserialize)]
struct DisconnectQuery {
    client_id: String,
}

async fn disconnect(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DisconnectQuery>,
) -> Response {
    let account = match account(&cloud, &headers) {
        Ok(account) => account,
        Err((status, code)) => return error(status, code),
    };
    let mut world = cloud.world();
    let Some(e) = world
        .endpoints
        .iter_mut()
        .find(|e| e.id == id && e.account == account)
    else {
        return not_found();
    };
    e.clients.retain(|c| c.client_id != q.client_id);
    StatusCode::NO_CONTENT.into_response()
}
