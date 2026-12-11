//! The HTTP API. Bearer-token loopback auth (`/healthz` open); every
//! mutating call carries a client `request_id` that lands in the receipt
//! table, so retries dedup and crashes surface as `unknown`, never resent.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::{DecisionId, MachineId, Receipt, ReceiptStatus, SessionId};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::app::App;
use crate::supervisor::SupervisorError;

mod automations;
mod endpoints;
mod local;
mod mcp_servers;
mod native_chats;
mod projects;

use automations::*;
use endpoints::*;
use local::*;
use mcp_servers::*;
use projects::*;

pub fn router(app: Arc<App>) -> Router {
    let authed = api_routes()
        .merge(native_chats::routes())
        .route("/cloud", get(crate::cloud_http::view))
        .route("/cloud/signin", post(crate::cloud_http::sign_in))
        .route(
            "/cloud/signin/cancel",
            post(crate::cloud_http::cancel_sign_in),
        )
        .route("/cloud/signout", post(crate::cloud_http::sign_out))
        .route(
            "/cloud/teams",
            get(crate::cloud_http::teams).post(crate::cloud_http::teams),
        )
        .route(
            "/cloud/teams/{*rest}",
            axum::routing::any(crate::cloud_http::teams),
        )
        .route("/cloud/devices", get(crate::cloud_http::devices))
        .route(
            "/cloud/devices/{id}",
            axum::routing::delete(crate::cloud_http::remove_device),
        )
        .route(
            "/cloud/devices/{id}/kind",
            post(crate::cloud_http::set_kind),
        )
        .route(
            "/cloud/enrollments",
            post(crate::cloud_http::create_enrollment),
        )
        // Local-only device trust policy: per-device remote-control consent,
        // browser-sync opt-out, command-plugin rerun opt-in, and SHA-256 pinning.
        .route("/cloud/trust", get(get_trust_policy).put(put_trust_policy))
        // Local-only daemon lifecycle status and graceful handoff/shutdown.
        .route("/daemon/status", get(get_daemon_status))
        .route("/daemon/shutdown", post(post_daemon_shutdown))
        // The third-party notices ride in the binary itself: the file is
        // the same one bundled beside the installers, but the standalone
        // Linux daemon has no install dir to read - so it serves what it
        // was built with. Console-only: a peer never needs it.
        .route("/notices", get(notices))
        // The chats' pictures, by hash: this device's console only. A peer
        // asks for one chat's picture through the chat's own route.
        .route("/blobs/{sha}", get(get_blob))
        // The built-in browser: this device's console and its chats' MCP
        // server only, never another device.
        .merge(crate::browser::routes::routes())
        // Agent teams: the user's limits, a chat's team tools, Stop all.
        // This device's console and its chats' MCP server only.
        .merge(crate::team::routes())
        // The installed plugins' settings, files, view requests and agent
        // tools: this device's console and its chats' MCP server only,
        // never another device (not in `api_routes`, so no peer reaches
        // them).
        .merge(crate::plugin_runtime::routes::routes())
        // Where each chat's folder stands in git (its branch, and whether it
        // is a linked worktree): this device's console only.
        .merge(crate::git_place::routes())
        // Per-turn shadow git snapshots, file revert, and local chat fork
        // (selected routes are also exposed on `peer_router` under `PEER_ROUTES`).
        .merge(crate::snapshots::routes())
        // Idle-sleep wake and recovery preflight (also on `peer_router` under `PEER_ROUTES`).
        .route("/sessions/{id}/wake", post(post_wake))
        .route("/sessions/{id}/recovery", get(get_recovery))
        .route("/sessions/{id}/history", get(get_session_history))
        // Local workspace revision SSE stream so consoles react to changes
        // immediately and back off full-list REST polling.
        .route("/stream", get(workspace_stream))
        // The console reaches another device's API through this one.
        .route(
            "/devices/{id}/{*rest}",
            axum::routing::any(crate::cloud_http::passthrough).layer(
                axum::extract::DefaultBodyLimit::max(openremote_cloud::rpc::MAX_REQUEST),
            ),
        )
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&app),
            crate::cloud_http::forward_remote,
        ))
        .with_state(Arc::clone(&app))
        // Console sub-routers (Bots, Push, GitHub CLI, Skills, and OpenAPI):
        // behind Bearer auth; peer-visible routes are governed by `PEER_ROUTES`
        // (OpenAPI stays local-only).
        .merge(crate::bots::router(app.bots.clone()))
        .merge(crate::push::router(app.push.clone()))
        .merge(crate::github::router(app.github.clone()))
        .merge(crate::skills::router(app.skills.clone()))
        .merge(crate::openapi::router())
        .layer(middleware::from_fn_with_state(Arc::clone(&app), auth));
    Router::new()
        .route("/healthz", get(healthz))
        // Webhooks arrive from outside the console's trust - the rule's
        // own key is the credential, not the daemon token. (The loopback
        // binding still keeps the surface local.)
        .route("/hooks/{id}", post(incoming_webhook))
        // The browser lands here after moreweb sign-in. No daemon token:
        // the single-use state and PKCE are what protect it.
        .route("/cloud/callback", get(crate::cloud_http::callback))
        .with_state(app)
        .merge(authed)
        .layer(console_cors())
}

/// The API as the user's other devices see it: the same handlers, behind
/// `peer_gate`. No daemon token: the mesh already proved the caller is one
/// of the account's devices.
pub fn peer_router(app: Arc<App>) -> Router {
    api_routes()
        .route("/notices", get(notices))
        .route("/sessions/{id}/wake", post(post_wake))
        .route("/sessions/{id}/recovery", get(get_recovery))
        .route("/sessions/{id}/history", get(get_session_history))
        // Local workspace revision SSE stream so consoles react to changes
        // immediately and back off full-list REST polling.
        .route("/stream", get(workspace_stream))
        .merge(crate::team::routes())
        .merge(crate::plugin_runtime::routes::routes())
        .merge(crate::git_place::routes())
        .merge(crate::snapshots::routes())
        .with_state(Arc::clone(&app))
        .merge(crate::bots::router(app.bots.clone()))
        .merge(crate::push::router(app.push.clone()))
        .merge(crate::github::router(app.github.clone()))
        .merge(crate::skills::router(app.skills.clone()))
        .route_layer(middleware::from_fn_with_state(app, peer_gate))
}

#[derive(Clone, Copy, PartialEq)]
enum Tier {
    /// Copying synced chats: any of the account's devices.
    Sync,
    /// Driving this computer: only when it is a machine.
    Machine,
    /// Acting on one chat: a machine, and the chat is synced and runs here.
    Chat,
    /// Reading one chat's pictures: any of the account's devices, as with
    /// copying the chat's events, and only a synced chat that runs here -
    /// the device that keeps its pictures.
    Read,
}

/// What another of the user's devices may ask of this one. Cloud, daemon
/// lifecycle, browser, OpenAPI, private chat listing, and internal MCP routes
/// stay local-only.
const PEER_ROUTES: &[(&str, &str, Tier)] = &[
    // Sync tier (5)
    ("GET", "/sync/summary", Tier::Sync),
    ("GET", "/sync/sessions/{id}/events", Tier::Sync),
    // The account's Global plugins: their records, and the files of one a
    // device lacks (only a copy that is exactly the one its record names).
    // What arrives is reviewed on that device before anything installs.
    ("GET", "/sync/plugins", Tier::Sync),
    ("GET", "/sync/plugins/{id}/archive", Tier::Sync),
    ("GET", "/notices", Tier::Sync),
    // Machine tier (99)
    ("GET", "/capabilities", Tier::Machine),
    ("GET", "/machines", Tier::Machine),
    ("GET", "/harnesses/{id}/models", Tier::Machine),
    ("POST", "/harnesses/{id}/catalog/refresh", Tier::Machine),
    ("GET", "/fs/dirs", Tier::Machine),
    // What a composer's / and @ menus offer for a chat on this machine.
    ("GET", "/commands", Tier::Machine),
    ("GET", "/files", Tier::Machine),
    ("GET", "/acp/harnesses", Tier::Machine),
    ("PUT", "/acp/harnesses", Tier::Machine),
    ("POST", "/harnesses/{id}/signin", Tier::Machine),
    ("GET", "/harnesses/{id}/signin", Tier::Machine),
    ("POST", "/harnesses/{id}/signin/input", Tier::Machine),
    ("POST", "/harnesses/{id}/signin/stop", Tier::Machine),
    ("GET", "/harnesses/{id}/accounts", Tier::Machine),
    ("POST", "/harnesses/{id}/accounts", Tier::Machine),
    ("PATCH", "/harnesses/{id}/accounts/{account}", Tier::Machine),
    (
        "POST",
        "/harnesses/{id}/accounts/{account}/signin",
        Tier::Machine,
    ),
    (
        "GET",
        "/harnesses/{id}/accounts/{account}/signin/{run}",
        Tier::Machine,
    ),
    (
        "POST",
        "/harnesses/{id}/accounts/{account}/signin/{run}/stop",
        Tier::Machine,
    ),
    ("POST", "/machines/{id}/harnesses", Tier::Machine),
    ("POST", "/sessions", Tier::Machine),
    ("POST", "/sessions/with-app-account", Tier::Machine),
    // A project lives on the machine that owns its folder, so the phone
    // and every other device manage them there.
    ("GET", "/projects", Tier::Machine),
    ("POST", "/projects", Tier::Machine),
    ("DELETE", "/projects/{id}", Tier::Machine),
    // Model endpoints
    ("GET", "/model-endpoints", Tier::Machine),
    ("POST", "/model-endpoints", Tier::Machine),
    ("POST", "/model-endpoints/default", Tier::Machine),
    ("DELETE", "/model-endpoints/{id}", Tier::Machine),
    ("POST", "/model-endpoints/{id}/enabled", Tier::Machine),
    ("GET", "/model-endpoints/{id}/models", Tier::Machine),
    // Plugins and marketplaces
    ("GET", "/plugins", Tier::Machine),
    ("POST", "/plugins/stage", Tier::Machine),
    ("POST", "/plugins/stage/{id}/install", Tier::Machine),
    ("POST", "/plugins/stage/{id}/cancel", Tier::Machine),
    ("POST", "/plugins/{id}/enabled", Tier::Machine),
    ("POST", "/plugins/{id}/remove", Tier::Machine),
    ("GET", "/marketplaces", Tier::Machine),
    ("POST", "/marketplaces", Tier::Machine),
    ("GET", "/marketplaces/catalog", Tier::Machine),
    ("POST", "/marketplaces/{name}/refresh", Tier::Machine),
    ("POST", "/marketplaces/{name}/enabled", Tier::Machine),
    ("POST", "/marketplaces/{name}/remove", Tier::Machine),
    // Plugin runtime (settings, sandboxed frame assets, view RPC, JS bridge)
    ("GET", "/plugins/{id}/settings", Tier::Machine),
    ("POST", "/plugins/{id}/settings", Tier::Machine),
    ("GET", "/plugins/{id}/files/{*path}", Tier::Machine),
    ("POST", "/plugins/{id}/request", Tier::Machine),
    ("POST", "/plugins/{id}/fetch", Tier::Machine),
    ("POST", "/plugins/{id}/call", Tier::Machine),
    // MCP servers
    ("GET", "/mcp-servers", Tier::Machine),
    ("POST", "/mcp-servers", Tier::Machine),
    ("DELETE", "/mcp-servers/{id}", Tier::Machine),
    ("POST", "/mcp-servers/{id}/enabled", Tier::Machine),
    ("POST", "/mcp-servers/{id}/key", Tier::Machine),
    // Automations
    ("GET", "/automations", Tier::Machine),
    ("POST", "/automations", Tier::Machine),
    ("DELETE", "/automations/{id}", Tier::Machine),
    ("POST", "/automations/{id}/enabled", Tier::Machine),
    ("POST", "/automations/{id}/run", Tier::Machine),
    // Agent delegation and git place indicators
    ("GET", "/agents/settings", Tier::Machine),
    ("POST", "/agents/settings", Tier::Machine),
    ("POST", "/git/places", Tier::Machine),
    // Bots
    ("GET", "/bots", Tier::Machine),
    ("POST", "/bots", Tier::Machine),
    ("GET", "/bots/templates", Tier::Machine),
    ("POST", "/bots/import", Tier::Machine),
    ("GET", "/bots/{id}", Tier::Machine),
    ("PATCH", "/bots/{id}", Tier::Machine),
    ("PUT", "/bots/{id}", Tier::Machine),
    ("DELETE", "/bots/{id}", Tier::Machine),
    ("GET", "/bots/{id}/soul", Tier::Machine),
    ("PUT", "/bots/{id}/soul", Tier::Machine),
    ("GET", "/bots/{id}/memory", Tier::Machine),
    ("PUT", "/bots/{id}/memory", Tier::Machine),
    ("GET", "/bots/{id}/memory/history", Tier::Machine),
    ("POST", "/bots/{id}/memory/undo", Tier::Machine),
    ("GET", "/bots/{id}/acl", Tier::Machine),
    ("PUT", "/bots/{id}/acl", Tier::Machine),
    ("POST", "/bots/{id}/acl/check", Tier::Machine),
    ("GET", "/bots/{id}/connectors", Tier::Machine),
    ("PUT", "/bots/{id}/connectors", Tier::Machine),
    ("POST", "/bots/{id}/guard/check", Tier::Machine),
    ("GET", "/bots/{id}/activity", Tier::Machine),
    // Skills
    ("GET", "/skills", Tier::Machine),
    ("POST", "/skills/toggle", Tier::Machine),
    // GitHub issues and pull requests
    ("GET", "/github/issues", Tier::Machine),
    ("GET", "/github/prs", Tier::Machine),
    ("GET", "/github/prs/{number}/checks", Tier::Machine),
    ("GET", "/github/prs/{number}/comments", Tier::Machine),
    ("POST", "/github/prs/{number}/fix-prompt", Tier::Machine),
    // Push notifications
    ("GET", "/push/subscriptions", Tier::Machine),
    ("POST", "/push/subscriptions", Tier::Machine),
    ("DELETE", "/push/subscriptions/{id}", Tier::Machine),
    ("GET", "/push/policy", Tier::Machine),
    ("PUT", "/push/policy", Tier::Machine),
    ("POST", "/push/test", Tier::Machine),
    // Receipts, diagnostics, and backups
    ("GET", "/receipts/{request_id}", Tier::Machine),
    ("GET", "/diagnostics", Tier::Machine),
    ("POST", "/state/backup", Tier::Machine),
    // Chat tier (23)
    ("DELETE", "/sessions/{id}", Tier::Chat),
    ("GET", "/sessions/{id}/decisions", Tier::Chat),
    ("POST", "/sessions/{id}/prompts", Tier::Chat),
    ("POST", "/sessions/{id}/queue", Tier::Chat),
    ("POST", "/sessions/{id}/queue/resume", Tier::Chat),
    ("POST", "/sessions/{id}/queue/{item}/remove", Tier::Chat),
    ("POST", "/sessions/{id}/queue/{item}/steer", Tier::Chat),
    ("POST", "/sessions/{id}/steer", Tier::Chat),
    ("POST", "/sessions/{id}/settings", Tier::Chat),
    ("POST", "/sessions/{id}/endpoint", Tier::Chat),
    ("POST", "/sessions/{id}/interrupt", Tier::Chat),
    ("POST", "/sessions/{id}/stop", Tier::Chat),
    ("POST", "/sessions/{id}/resume", Tier::Chat),
    ("POST", "/sessions/{id}/title", Tier::Chat),
    // Moving a chat between the projects of the machine that runs it. The
    // Chat tier keeps it to a machine and to a synced chat that runs here;
    // the body names one of this machine's projects by id (a path never
    // parses as one), so the chat can only land in a folder this machine
    // already registered.
    ("POST", "/sessions/{id}/workspace", Tier::Chat),
    ("POST", "/sessions/{id}/app", Tier::Chat),
    ("POST", "/sessions/{id}/team/stop", Tier::Chat),
    ("GET", "/sessions/{id}/snapshots", Tier::Chat),
    ("POST", "/sessions/{id}/turns/{turn_id}/revert", Tier::Chat),
    ("POST", "/sessions/{id}/fork", Tier::Chat),
    ("POST", "/sessions/{id}/wake", Tier::Chat),
    ("GET", "/sessions/{id}/recovery", Tier::Chat),
    ("GET", "/sessions/{id}/history", Tier::Chat),
    ("POST", "/decisions/{id}/answer", Tier::Chat),
    // Read tier (1)
    // A synced chat's pictures, for the devices that show it.
    ("GET", "/sessions/{id}/blobs/{sha}", Tier::Read),
];

async fn peer_gate(
    State(app): State<Arc<App>>,
    matched: Option<axum::extract::MatchedPath>,
    request: Request,
    next: Next,
) -> Response {
    let path = matched.as_ref().map(|m| m.as_str()).unwrap_or_default();
    let method = request.method().as_str();
    let Some((_, _, tier)) = PEER_ROUTES
        .iter()
        .find(|(m, p, _)| *m == method && *p == path)
    else {
        return error(StatusCode::FORBIDDEN, "not available to your other devices");
    };
    if *tier == Tier::Sync {
        return next.run(request).await;
    }
    if *tier == Tier::Read {
        if !synced_here(&app, request.uri().path(), path) {
            return error(StatusCode::NOT_FOUND, "no such chat here");
        }
        return next.run(request).await;
    }
    // A desktop that isn't a machine only ever syncs; nobody else drives it.
    if !app.cloud.mesh().is_some_and(|m| m.kind() == "machine") {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "this computer isn't a machine", "code": "not_a_machine"})),
        )
            .into_response();
    }
    // Per-device remote-control consent policy: a machine can disable remote
    // control globally, allowlist specific peer devices, or deny specific peers.
    if let Some(origin) = request.extensions().get::<crate::host::PeerOrigin>() {
        let allowed = crate::supervisor::lock_recovering(&app.store)
            .trust_policy()
            .peer_may_drive(&origin.0.device_id);
        if !allowed {
            return error(
                StatusCode::FORBIDDEN,
                "this computer has not consented to remote control from that device",
            );
        }
    }
    // Private chats are invisible to peers: the same answer as none.
    if *tier == Tier::Chat && !synced_here(&app, request.uri().path(), path) {
        return error(StatusCode::NOT_FOUND, "no such chat here");
    }
    next.run(request).await
}

/// Whether the chat a peer's request names (by its own id, or by one of
/// its decisions) is synced and runs on this device.
fn synced_here(app: &App, uri_path: &str, matched: &str) -> bool {
    let id = uri_path.split('/').nth(2).unwrap_or_default();
    let store = crate::supervisor::lock_recovering(&app.store);
    let session = if matched.starts_with("/decisions/") {
        DecisionId::parse(id)
            .and_then(|d| store.decision(&d).ok().map(|d| d.session_id))
            .and_then(|s| store.session(&s).ok())
    } else {
        SessionId::parse(id).and_then(|s| store.session(&s).ok())
    };
    session.is_some_and(|s| s.executor.is_some() && store.executes_here(s))
}

/// Every route the console and (through the gate) peers share.
fn api_routes() -> Router<Arc<App>> {
    Router::new()
        .route("/capabilities", get(capabilities))
        .route("/fs/dirs", get(fs_dirs))
        .route("/commands", get(get_commands))
        .route("/files", get(get_files))
        .route("/sessions/{id}/mentions/{chat}", get(get_mentioned_chat))
        .route("/sessions/{id}/tools/gates", get(get_tool_gates))
        .route("/sessions/{id}/tools/gates/wait", get(wait_tool_gates))
        .route(
            "/acp/harnesses",
            get(get_acp_harnesses).put(put_acp_harnesses),
        )
        .route("/sessions/{id}/bots/tools", get(get_session_bot_tools))
        .route("/sessions/{id}/bots/call", post(call_session_bot_tool))
        .route("/diagnostics", get(get_diagnostics))
        .route("/state/backup", post(post_state_backup))
        .route("/sessions/{id}/title", post(post_title))
        .route("/sync/summary", get(sync_summary))
        .route("/sync/sessions/{id}/events", get(sync_range))
        .route("/harnesses/{id}/models", get(harness_models))
        .route(
            "/harnesses/{id}/catalog/refresh",
            post(refresh_harness_catalog),
        )
        .route(
            "/harnesses/{id}/signin",
            post(start_sign_in).get(sign_in_view),
        )
        .route("/harnesses/{id}/signin/input", post(sign_in_input))
        .route("/harnesses/{id}/signin/stop", post(stop_sign_in))
        .route(
            "/harnesses/{id}/accounts",
            get(list_app_accounts).post(create_app_account),
        )
        .route(
            "/harnesses/{id}/accounts/{account}",
            axum::routing::patch(update_app_account),
        )
        .route(
            "/harnesses/{id}/accounts/{account}/signin",
            post(start_app_account_sign_in),
        )
        .route(
            "/harnesses/{id}/accounts/{account}/signin/{run}",
            get(app_account_sign_in),
        )
        .route(
            "/harnesses/{id}/accounts/{account}/signin/{run}/stop",
            post(stop_app_account_sign_in),
        )
        .route("/machines", get(list_machines).post(create_machine))
        .route("/machines/{id}", get(get_machine).delete(remove_machine))
        .route("/machines/{id}/harnesses", post(install_harness))
        .route(
            "/mcp-servers",
            get(list_mcp_servers).post(create_mcp_server),
        )
        .route("/plugins", get(list_plugins))
        .route("/plugins/stage", post(stage_plugin))
        .route("/plugins/stage/{id}/install", post(install_staged))
        .route("/plugins/stage/{id}/cancel", post(cancel_staged))
        .route("/plugins/{id}/enabled", post(set_plugin_enabled))
        .route("/plugins/{id}/remove", post(remove_plugin))
        .route(
            "/marketplaces",
            get(list_marketplaces).post(add_marketplace),
        )
        .route("/marketplaces/catalog", get(marketplace_catalog))
        .route("/marketplaces/{name}/refresh", post(refresh_marketplace))
        .route(
            "/marketplaces/{name}/enabled",
            post(set_marketplace_enabled),
        )
        .route("/marketplaces/{name}/remove", post(remove_marketplace))
        .route(
            "/mcp-servers/{id}",
            axum::routing::delete(remove_mcp_server),
        )
        .route("/mcp-servers/{id}/enabled", post(set_mcp_server_enabled))
        .route("/mcp-servers/{id}/key", post(acknowledge_mcp_server_key))
        .route("/automations", get(list_rules).post(save_rule))
        .route("/automations/{id}", axum::routing::delete(remove_rule))
        .route("/automations/{id}/enabled", post(set_rule_enabled))
        .route("/automations/{id}/run", post(run_rule))
        .route(
            "/model-endpoints",
            get(list_model_endpoints).post(save_model_endpoint),
        )
        .route("/model-endpoints/default", post(set_default_model_endpoint))
        .route(
            "/model-endpoints/{id}",
            axum::routing::delete(remove_model_endpoint),
        )
        .route(
            "/model-endpoints/{id}/enabled",
            post(set_model_endpoint_enabled),
        )
        .route("/model-endpoints/{id}/models", get(model_endpoint_models))
        .route("/projects", get(list_projects).post(save_project))
        .route("/projects/{id}", axum::routing::delete(remove_project))
        .route("/sessions", get(list_sessions).post(create_session))
        .route("/sessions/with-app-account", post(create_account_session))
        .route("/sessions/{id}", get(get_session).delete(delete_session))
        .route("/sessions/{id}/events", get(session_events))
        .route("/sessions/{id}/decisions", get(list_decisions))
        // A message can carry pictures: past axum's 2 MB default.
        .route(
            "/sessions/{id}/prompts",
            post(post_prompt).layer(message_body_limit()),
        )
        .route(
            "/sessions/{id}/queue",
            post(post_queue).layer(message_body_limit()),
        )
        .route("/sessions/{id}/queue/resume", post(post_queue_resume))
        .route(
            "/sessions/{id}/queue/{item}/remove",
            post(post_queue_remove),
        )
        .route("/sessions/{id}/queue/{item}/steer", post(post_queue_steer))
        .route(
            "/sessions/{id}/steer",
            post(post_steer).layer(message_body_limit()),
        )
        .route("/sessions/{id}/blobs/{sha}", get(get_session_blob))
        .route("/sessions/{id}/settings", post(post_settings))
        .route("/sessions/{id}/endpoint", post(post_session_endpoint))
        .route("/sessions/{id}/workspace", post(post_workspace))
        .route("/sessions/{id}/app", post(post_session_app))
        .route("/sessions/{id}/interrupt", post(post_interrupt))
        .route("/sessions/{id}/stop", post(post_stop))
        .route("/sessions/{id}/resume", post(post_resume))
        .route("/sessions/{id}/sync", post(post_sync))
        .route("/decisions/{id}/answer", post(post_answer))
        .route("/receipts/{request_id}", get(get_receipt))
        .merge(crate::plugin_runtime::global::peer_routes())
}

/// The console is a webview on a different origin than the daemon
/// (vite dev `http://localhost:5175`, Tauri production
/// `http://tauri.localhost` / `tauri://localhost`), and webviews enforce
/// same-origin on fetch - without these headers the console can never
/// reach the daemon. Loopback-only console origins; everything else
/// stays blocked (the bearer token still guards every real route).
fn console_cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin, _| {
            let Ok(s) = origin.to_str() else {
                return false;
            };
            let rest = s
                .strip_prefix("http://")
                .or_else(|| s.strip_prefix("https://"))
                .or_else(|| s.strip_prefix("tauri://"))
                .or_else(|| s.strip_prefix("ios://"))
                .unwrap_or("");
            let host = rest.split([':', '/']).next().unwrap_or("");
            matches!(
                host,
                "localhost" | "127.0.0.1" | "[::1]" | "tauri.localhost"
            )
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
}

async fn healthz() -> impl IntoResponse {
    Json(json!({"ok": true}))
}

/// The third-party notices, embedded at build time from the repo's
/// THIRD-PARTY_NOTICES.md (the repo root, three dirs above this crate's
/// src). Served as text so the console can show it verbatim; the token
/// guards it like every other console route.
async fn notices() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        include_str!("../../../../THIRD-PARTY_NOTICES.md"),
    )
}

async fn auth(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let presented = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if openremote_core::same_secret(presented, &app.token) {
        return next.run(request).await;
    }
    (StatusCode::UNAUTHORIZED, "unauthorized").into_response()
}

async fn capabilities(State(app): State<Arc<App>>) -> Response {
    Json(json!({
        "daemon": env!("CARGO_PKG_VERSION"),
        "harnesses": app.supervisor.harnesses(),
        "chat_app_switch": true,
        // The / menu's lists changed when this moves (composer.rs).
        "commands_rev": app.supervisor.commands_rev(),
    }))
    .into_response()
}

/// The models a harness advertises, in its own words. An empty list is a
/// real answer - the harness advertises nothing, and the console's model
/// slot stays reserved for it. A probe that failed (the CLI not signed
/// in, slow to boot, or a spawn failure) is not an answer: 503, the same
/// transient signal the cloud routes give, so no caller can hold a
/// failed probe as the harness's empty advertisement.
async fn harness_models(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    match app.supervisor.models(&id).await {
        // A harness that doesn't advertise through us answers [] on the
        // wire: the genuine-empty shape, byte-identical to a harness
        // that advertises no models.
        Ok(models) => Json(models.unwrap_or_default()).into_response(),
        Err(SupervisorError::Driver(err)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("could not ask '{id}' for its models: {err}"),
        ),
        Err(err) => supervisor_error(err),
    }
}

/// Capture this harness's model catalog again through its driver's own
/// `--catalog`. The driver writes the catalog file the next probe reads, so
/// the answer is the harness row as it now reads, not the file itself; the
/// console asks `/harnesses/{id}/models` for the list.
///
/// A chat on the harness refuses first: the capture drives the same CLI in
/// the plugin's folder, so a running chat and a capture cannot share it.
async fn refresh_harness_catalog(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let row = app
                .supervisor
                .harnesses()
                .into_iter()
                .find(|harness| harness.id == id)
                .ok_or_else(|| (StatusCode::NOT_FOUND, format!("no such harness '{id}'")))?;
            let Some(plugin) = row.plugin.clone() else {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!(
                        "'{}' ships its model list with OpenRemote; there is nothing to capture",
                        row.name
                    ),
                ));
            };
            let chats = app.supervisor.plugin_chats(&plugin).await;
            if !chats.is_empty() {
                return Err((
                    StatusCode::CONFLICT,
                    format!("a {} chat is running; refresh when it stops", row.name),
                ));
            }
            let spec = app.supervisor.plugin_spec(&id).ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    format!("'{}' has no driver to capture a catalog with", row.name),
                )
            })?;
            crate::plugin_driver::capture_catalog(&spec)
                .await
                .map_err(|sentence| (StatusCode::SERVICE_UNAVAILABLE, sentence))?;
            // The new file and its capture time are the row's, so the probe
            // is what the answer reads, never the driver's own line.
            app.supervisor.reprobe_harnesses().await;
            let row = app
                .supervisor
                .harnesses()
                .into_iter()
                .find(|harness| harness.id == id)
                .ok_or_else(|| (StatusCode::NOT_FOUND, format!("no such harness '{id}'")))?;
            Ok(json!({ "harness": row }))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

#[derive(Deserialize)]
struct WorkspaceBody {
    request_id: String,
    /// One of this machine's projects; null (or absent) moves the chat out of
    /// every project, into the home folder.
    #[serde(default)]
    project_id: Option<String>,
}

/// Move a chat to another project: from its next message its agent works in
/// that project's folder. A chat with a turn in flight is refused with the
/// words the console shows; a chat whose harness is up and idle restarts in
/// the new folder.
async fn post_workspace(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<WorkspaceBody>,
) -> Response {
    let project = match body.project_id.as_deref().filter(|p| !p.is_empty()) {
        None => None,
        Some(raw) => match openremote_core::ProjectId::parse(raw) {
            Some(project) => Some(project),
            None => return error(StatusCode::BAD_REQUEST, "bad project id"),
        },
    };
    let payload_hash = crate::receipts::hash_payload(
        format!(
            "move_workspace:{}",
            project
                .as_ref()
                .map(|p| p.to_string())
                .unwrap_or_else(|| "none".into())
        )
        .as_bytes(),
    );
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup.move_chat(&sid, project.as_ref()).await?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

#[derive(Deserialize)]
struct SessionAppBody {
    request_id: String,
    expected_harness: String,
    harness: String,
}

async fn post_session_app(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SessionAppBody>,
) -> Response {
    let payload_hash = crate::receipts::hash_payload(
        &serde_json::to_vec(&("switch_app", &body.expected_harness, &body.harness))
            .expect("string tuple serializes"),
    );
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup
                .switch_harness(&sid, &body.expected_harness, &body.harness)
                .await?;
            Ok(serde_json::to_value(session).unwrap_or(Value::Null))
        },
    )
    .await
}

// ---- harness sign-in ----

#[derive(Deserialize)]
struct SignInBody {
    request_id: String,
}

/// Start the harness's own login command, relayed. The CLI's words arrive
/// through the view; a human's answers ride `/signin/input`. The receipt
/// contract dedups the start itself - the relay continues after it.
async fn start_sign_in(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SignInBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.start_sign_in(&id).await {
        Ok(view) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&view).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

/// The current beat of a harness's sign-in relay - the console polls it.
async fn sign_in_view(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    match app.supervisor.sign_in_view(&id) {
        Some(view) => Json(view).into_response(),
        None => error(StatusCode::NOT_FOUND, "no sign-in has been started"),
    }
}

#[derive(Deserialize)]
struct SignInInputBody {
    request_id: String,
    text: String,
}

/// Feed one line to the harness's own login prompt (claude's pasted
/// code). The CLI's words in answer arrive through the view.
async fn sign_in_input(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SignInInputBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.feed_sign_in(&id, &body.text) {
        Ok(()) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(json!({"delivered": true})),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => supervisor_error(err),
    }
}

/// Stop a running sign-in relay - the abandoned-browser-flow answer. The
/// settled view (`done: stopped`) arrives through the poll.
async fn stop_sign_in(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SignInBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    app.supervisor.stop_sign_in(&id);
    let receipt = Receipt {
        request_id: body.request_id,
        session_id: None,
        status: ReceiptStatus::Completed,
        result: Some(json!({"stopped": true})),
        error: None,
        updated_at: openremote_core::now_ms(),
    };
    app.supervisor.record_receipt(receipt.clone());
    receipt_response(&receipt)
}

// ---- App accounts ----

async fn list_app_accounts(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match app.supervisor.app_accounts(&id) {
        Ok(accounts) => Json(json!({ "accounts": accounts })).into_response(),
        Err(err) => supervisor_error(err),
    }
}

#[derive(Deserialize)]
struct CreateAppAccountBody {
    request_id: String,
    label: String,
}

async fn create_app_account(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CreateAppAccountBody>,
) -> Response {
    app_account_mutation(&app, body.request_id, || {
        app.supervisor.create_app_account(&id, &body.label)
    })
}

#[derive(Deserialize)]
struct UpdateAppAccountBody {
    request_id: String,
    label: Option<String>,
    #[serde(default)]
    disconnect: bool,
}

async fn update_app_account(
    State(app): State<Arc<App>>,
    AxumPath((id, account)): AxumPath<(String, String)>,
    Json(body): Json<UpdateAppAccountBody>,
) -> Response {
    app_account_mutation(&app, body.request_id, || {
        app.supervisor
            .update_app_account(&id, &account, body.label.as_deref(), body.disconnect)
    })
}

fn app_account_mutation(
    app: &App,
    request_id: String,
    perform: impl FnOnce() -> Result<crate::app_accounts::AppAccountView, SupervisorError>,
) -> Response {
    let _guard = crate::supervisor::lock_recovering(&app.supervisor.account_mutations);
    if let Some(receipt) = app.supervisor.receipt(&request_id) {
        return receipt_response(&receipt);
    }
    match perform() {
        Ok(account) => {
            let receipt = Receipt {
                request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(json!(account)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => supervisor_error(err),
    }
}

async fn start_app_account_sign_in(
    State(app): State<Arc<App>>,
    AxumPath((id, account)): AxumPath<(String, String)>,
    Json(body): Json<SignInBody>,
) -> Response {
    match app
        .supervisor
        .start_app_account_sign_in(&id, &account, body.request_id)
    {
        Ok(view) => Json(view).into_response(),
        Err(err) => supervisor_error(err),
    }
}

async fn app_account_sign_in(
    State(app): State<Arc<App>>,
    AxumPath((id, account, run)): AxumPath<(String, String, String)>,
) -> Response {
    account_sign_in_response(&app, &id, &account, &run, false)
}

async fn stop_app_account_sign_in(
    State(app): State<Arc<App>>,
    AxumPath((id, account, run)): AxumPath<(String, String, String)>,
) -> Response {
    account_sign_in_response(&app, &id, &account, &run, true)
}

fn account_sign_in_response(app: &App, id: &str, account: &str, run: &str, stop: bool) -> Response {
    match app.supervisor.app_account_sign_in(id, account, run, stop) {
        Ok(view) => Json(view).into_response(),
        Err(err) => supervisor_error(err),
    }
}

// ---- machines ----

/// A peer sees only the chats this machine runs for the account; private
/// chats never leave the computer.
fn for_peer(app: &App, view: &mut Value) {
    let me = crate::supervisor::lock_recovering(&app.store).this_device();
    if let Some(sessions) = view.get_mut("sessions").and_then(Value::as_array_mut) {
        sessions.retain(|s| {
            me.is_some_and(|me| s["executor"].as_str() == Some(me.to_string().as_str()))
        });
    }
}

async fn list_machines(
    State(app): State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
) -> Response {
    let mut views = serde_json::to_value(app.supervisor.machines()).unwrap_or(Value::Null);
    if peer.is_some() {
        for view in views.as_array_mut().into_iter().flatten() {
            for_peer(&app, view);
        }
    }
    Json(views).into_response()
}

async fn get_machine(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
) -> Response {
    match MachineId::parse(&id) {
        Some(id) => match app.supervisor.machine(&id) {
            Ok(view) => {
                let mut view = serde_json::to_value(view).unwrap_or(Value::Null);
                if peer.is_some() {
                    for_peer(&app, &mut view);
                }
                Json(view).into_response()
            }
            Err(err) => supervisor_error(err),
        },
        None => error(StatusCode::BAD_REQUEST, "bad machine id"),
    }
}

#[derive(Deserialize)]
struct FsQuery {
    path: Option<String>,
}

async fn fs_dirs(axum::extract::Query(q): axum::extract::Query<FsQuery>) -> Response {
    match tokio::task::spawn_blocking(move || crate::fsdirs::list(q.path.as_deref())).await {
        Ok(Ok(listing)) => Json(listing).into_response(),
        Ok(Err(e)) => error(StatusCode::BAD_REQUEST, &e),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "folder listing failed"),
    }
}

#[derive(Deserialize)]
struct CreateMachineBody {
    request_id: String,
    name: String,
    /// `windows` / `macos` / `linux` - picks the install command shown.
    platform: String,
}

async fn create_machine(
    State(app): State<Arc<App>>,
    Json(body): Json<CreateMachineBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.create_machine(&body.name, &body.platform) {
        Ok(machine) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&machine).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(machine)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

// DELETE carries no body - the request_id rides as a query param.
#[derive(Deserialize)]
struct MachineActionQuery {
    request_id: String,
}

async fn remove_machine(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<MachineActionQuery>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&query.request_id) {
        return receipt_response(&receipt);
    }
    let Some(machine_id) = MachineId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad machine id");
    };
    match app.supervisor.remove_machine(&machine_id) {
        Ok(()) => {
            let receipt = Receipt {
                request_id: query.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(json!({"removed": true})),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: query.request_id,
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

#[derive(Deserialize)]
struct InstallHarnessBody {
    request_id: String,
    harness: String,
    /// The human's go-ahead to set up a runtime the harness needs (pi's
    /// Node.js) - never assumed.
    #[serde(default)]
    with_runtime: bool,
}

// ---- plugins (Plugins): this machine's own - never a peer's ----

/// The receipt flow for an action that belongs to no chat: a replayed
/// request answers from its receipt; a new one is recorded, run, settled.
async fn receipted_plain<Fut>(app: &Arc<App>, request_id: String, run: Fut) -> Response
where
    Fut: std::future::Future<Output = Result<Value, PluginFailure>>,
{
    if let Some(reply) = begin_receipt_or_reply(
        app,
        &request_id,
        crate::receipts::MutationKind::Other,
        None,
        None,
    ) {
        return reply;
    }
    match run.await {
        Ok(result) => match app
            .supervisor
            .complete_receipt(&request_id, Some(result.clone()))
        {
            Some(receipt) => receipt_response(&receipt),
            None => receipt_response(&Receipt {
                request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(result),
                error: None,
                updated_at: openremote_core::now_ms(),
            }),
        },
        Err(failure) => {
            app.supervisor.fail_receipt(&request_id, failure.1.clone());
            error(failure.0, &failure.1)
        }
    }
}

/// A plugin action's failure: the status it answers with, and its words.
type PluginFailure = (StatusCode, String);

fn plugin_failure(err: crate::plugins::PluginError) -> PluginFailure {
    use crate::plugins::PluginError;
    let status = match &err {
        PluginError::Invalid(_) | PluginError::Source(_) => StatusCode::BAD_REQUEST,
        PluginError::NotFound(_) => StatusCode::NOT_FOUND,
        PluginError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, err.to_string())
}

fn store_failure(err: openremote_core::store::StoreError) -> PluginFailure {
    match err {
        openremote_core::store::StoreError::NotFound(what) => {
            (StatusCode::NOT_FOUND, format!("{what} is not installed"))
        }
        other => (StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

/// The harness ids OpenRemote itself carries: the six built-ins, never one an
/// installed plugin provides.
///
/// This list is what a plugin may not take as its name or its harness id. It
/// has to be the built-ins alone: an installed plugin's own harness is in the
/// registry too, and reading it back as "taken by OpenRemote" refused the
/// plugin its own name - so a harness plugin could be installed once and never
/// staged again for an update, and Discover showed it as uninstallable.
fn builtin_ids(app: &App) -> Vec<String> {
    app.supervisor
        .harnesses()
        .into_iter()
        .filter(|h| h.plugin.is_none())
        .map(|h| h.id)
        .collect()
}

/// The six built-in harness plugins and what the user installed, each
/// installed one with its id (`name@marketplace`).
async fn list_plugins(State(app): State<Arc<App>>) -> Response {
    // The built-in section is the six the daemon carries. A plugin-provided
    // harness is listed under Installed, with the plugin that provides it,
    // so the same harness never appears twice on the page.
    let builtin: Vec<Value> = app
        .supervisor
        .harnesses()
        .into_iter()
        .filter(|h| h.plugin.is_none())
        .map(|h| {
            json!({
                "id": h.id,
                "name": h.name,
                "kind": "harness",
                "available": h.available,
                "enabled": h.enabled,
                "version": h.version,
            })
        })
        .collect();
    let (installed, found, global_pending) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let installed: Vec<openremote_core::InstalledPlugin> =
            store.installed_plugins().into_iter().cloned().collect();
        (
            installed,
            crate::plugin_runtime::scope::found(&store),
            crate::plugin_runtime::global::pending(&store, &app.data_dir),
        )
    };
    let installed: Vec<Value> = installed.iter().map(|p| installed_json(&app, p)).collect();
    Json(json!({
        "builtin": builtin,
        "installed": installed,
        // Plugins a project's repo carries that wait for this machine's
        // review: new ones, and ones whose files changed.
        "found": found,
        // The account's Global plugins not on this device yet (or a newer
        // copy of one), each waiting for this device's own review.
        "global_pending": global_pending,
    }))
    .into_response()
}

/// An installed plugin as the console reads it: its record, its id, and
/// for a process plugin how its program stands.
fn installed_json(app: &App, plugin: &openremote_core::InstalledPlugin) -> Value {
    let mut value = serde_json::to_value(plugin).unwrap_or(Value::Null);
    if let Some(fields) = value.as_object_mut() {
        fields.insert("id".into(), Value::String(plugin.id()));
        // A JavaScript plugin's page, which the console builds in a frame
        // for its composer buttons (its views name their own).
        if let Some(page) = app.plugin_runtime.page(plugin) {
            fields.insert("entry".into(), Value::String(page));
        }
        if plugin.runtime == openremote_core::PluginRuntime::Process {
            fields.insert(
                "process".into(),
                serde_json::to_value(app.plugin_runtime.processes.status(&plugin.id()))
                    .unwrap_or(Value::Null),
            );
        }
    }
    value
}

#[derive(Deserialize)]
struct StageBody {
    request_id: String,
    source: crate::plugins::SourceRequest,
}

/// What a stage request names, resolved: a fetch to stage, or - for a
/// `command` entry whose exact command the user has not approved yet - the
/// command to show them first.
enum Resolved {
    Fetch(Box<crate::plugins::StageRequest>),
    NeedsCommand(Value),
}

/// A direct source stages as it is; a marketplace entry through its
/// catalog, as the entry names it.
fn resolve_stage(
    app: &App,
    source: crate::plugins::SourceRequest,
) -> Result<Resolved, PluginFailure> {
    use crate::marketplace::{EntrySource, entry_source, read_catalog};
    if let crate::plugins::SourceRequest::Project { project, name } = &source {
        return crate::plugin_runtime::install::project_source(app, project, name)
            .map(|request| Resolved::Fetch(Box::new(request)));
    }
    if let Some(direct) = source.direct() {
        return Ok(Resolved::Fetch(Box::new(direct)));
    }
    let crate::plugins::SourceRequest::Marketplace {
        marketplace,
        plugin,
        approve_command,
    } = source
    else {
        unreachable!("direct() answers every other source, and an account's copy is fetched first");
    };
    let record = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store.marketplace(&marketplace).cloned()
    }
    .map_err(|_| {
        (
            StatusCode::NOT_FOUND,
            format!("no marketplace named {marketplace}"),
        )
    })?;
    let catalog = read_catalog(&app.marketplaces.catalog_dir(&record)).map_err(|_| {
        (
            StatusCode::CONFLICT,
            format!("{marketplace} has not been fetched yet - refresh it first"),
        )
    })?;
    let entry = catalog.entry(&plugin).cloned().ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("{marketplace} lists no plugin named {plugin}"),
        )
    })?;
    let cannot = |why: String| {
        (
            StatusCode::BAD_REQUEST,
            format!("{plugin} can't be installed: {why}"),
        )
    };
    let source = entry_source(&entry, catalog.plugin_root.as_deref()).map_err(cannot)?;
    if let EntrySource::Command {
        command,
        timeout_secs,
    } = &source
    {
        if approve_command.as_deref() != Some(command.as_str()) {
            return Ok(Resolved::NeedsCommand(json!({
                "id": format!("{plugin}@{marketplace}"),
                "command": command,
                "timeout_secs": timeout_secs,
            })));
        }
    }
    let fetch = source
        .fetch(app.marketplaces.files(&record).as_deref())
        .map_err(cannot)?;
    Ok(Resolved::Fetch(Box::new(crate::plugins::StageRequest {
        fetch,
        recorded: openremote_core::PluginSource::Marketplace {
            marketplace: marketplace.clone(),
            plugin: plugin.clone(),
            from: source.describe(),
        },
        marketplace,
        entry_name: Some(plugin),
        entry: Some(entry),
    })))
}

/// Fetch a plugin and read what it is - nothing is installed until the
/// user approves what the answer shows (name, runtime, powers).
async fn stage_plugin(State(app): State<Arc<App>>, Json(body): Json<StageBody>) -> Response {
    let ids = builtin_ids(&app);
    // A repo's plugin read for review belongs to its project; an account's
    // Global plugin is reviewed here as any other is.
    let for_project = match &body.source {
        crate::plugins::SourceRequest::Project { project, .. } => {
            openremote_core::ProjectId::parse(project)
        }
        _ => None,
    };
    let for_account = matches!(body.source, crate::plugins::SourceRequest::Account { .. });
    let task = {
        let app = Arc::clone(&app);
        async move {
            let request = match body.source {
                crate::plugins::SourceRequest::Account { id } => {
                    crate::plugin_runtime::global::fetch_for_review(&app, &id).await?
                }
                source => match resolve_stage(&app, source)? {
                    Resolved::NeedsCommand(command) => {
                        return Ok(json!({"needs_command": command}));
                    }
                    Resolved::Fetch(request) => *request,
                },
            };
            // An account's copy was unpacked for this review only.
            let unpacked = match (&request.fetch, for_account) {
                (crate::plugins::Fetch::Folder(folder), true) => Some(folder.clone()),
                _ => None,
            };
            let command = match &request.fetch {
                crate::plugins::Fetch::Command(approved) => Some(approved.clone()),
                _ => None,
            };
            if matches!(
                request.recorded,
                openremote_core::PluginSource::Marketplace { .. }
            ) {
                let require_pin = crate::supervisor::lock_recovering(&app.store)
                    .trust_policy()
                    .require_plugin_sha256;
                if require_pin {
                    let has_archive_pin = matches!(
                        request.fetch,
                        crate::plugins::Fetch::Archive {
                            sha256: Some(_),
                            ..
                        }
                    );
                    let has_content_pin = request
                        .entry
                        .as_ref()
                        .and_then(|e| e.get("content_sha256"))
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
                    if !has_archive_pin && !has_content_pin {
                        return Err((
                            StatusCode::FORBIDDEN,
                            "this computer requires SHA-256 pinning for marketplace plugins"
                                .to_string(),
                        ));
                    }
                }
            }
            let marketplace = request.marketplace.clone();
            let staged = app.plugins.stage(request, ids).await;
            if let Some(folder) = unpacked {
                let _ = std::fs::remove_dir_all(folder);
            }
            let (stage_id, manifest, name) = staged.map_err(plugin_failure)?;
            let id = match for_project {
                Some(project) => openremote_core::plugin_id(
                    &name,
                    &marketplace,
                    openremote_core::PluginScope::Project,
                    Some(project),
                ),
                None => format!("{name}@{marketplace}"),
            };
            let installed = {
                let store = crate::supervisor::lock_recovering(&app.store);
                store.installed_plugin(&id).ok().cloned()
            };
            let scopes =
                crate::plugin_runtime::install::allowed_scopes(&manifest, command.is_some());
            let new_powers: Vec<openremote_core::PluginPower> = match &installed {
                Some(have) => manifest
                    .powers
                    .iter()
                    .filter(|p| !have.powers.contains(p))
                    .copied()
                    .collect(),
                None => Vec::new(),
            };
            Ok(json!({
                // Who it may be for (global, machine, project_local,
                // project), and where the copy it would replace is.
                "scopes": scopes,
                "installed_scope": installed.as_ref().map(|p| p.scope),
                "installed_project": installed.as_ref().and_then(|p| p.project),
                // Read from a project's repo: it installs for that project.
                "for_project": for_project,
                // The account's Global plugin, offered for every device.
                "for_account": for_account,
                "stage_id": stage_id,
                "id": id,
                "name": name,
                "marketplace": marketplace,
                "manifest": manifest,
                // An install of an id already here replaces it - the
                // approval screen says so, and calls out any power the
                // new version adds.
                "replaces": installed.as_ref().map(|p| p.version.clone().unwrap_or_default()),
                "new_powers": new_powers,
                "command": command,
            }))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

#[derive(Deserialize)]
struct InstallBody {
    request_id: String,
    /// Who it is for: `global`, `machine` (the default), `project_local` or
    /// `project`. Who it is for never adds to what it may do: the powers
    /// are the reviewed manifest's, and nothing here can name one.
    #[serde(default)]
    scope: Option<openremote_core::PluginScope>,
    /// The project, for the two project scopes.
    #[serde(default)]
    project: Option<String>,
}

/// The user approved: place the staged plugin where its scope keeps it and
/// record it. An update keeps the plugin on or off as it was.
async fn install_staged(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<InstallBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let project = match body.project.as_deref() {
                Some(raw) => Some(
                    openremote_core::ProjectId::parse(raw)
                        .ok_or((StatusCode::BAD_REQUEST, "bad project id".to_string()))?,
                ),
                None => None,
            };
            let staged = app.plugins.take_staged(&id).ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    "that install is no longer waiting - stage it again".to_string(),
                )
            })?;
            let scope = body.scope.unwrap_or(openremote_core::PluginScope::Machine);
            let plugin =
                crate::plugin_runtime::install::install(&app, staged, scope, project).await?;
            Ok(installed_json(&app, &plugin))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

async fn cancel_staged(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let cancelled = app.plugins.cancel(&id);
    receipted_plain(&app, body.request_id, async move {
        Ok(json!({"cancelled": cancelled}))
    })
    .await
}

#[derive(Deserialize)]
struct PluginEnabledBody {
    request_id: String,
    enabled: bool,
}

/// A built-in harness's id has no `@`; an installed plugin's always does.
fn is_builtin(app: &App, id: &str) -> bool {
    !id.contains('@') && builtin_ids(app).iter().any(|b| b == id)
}

/// On or off. A built-in harness plugin that is off hides its harness from
/// every picker; its chats keep working.
async fn set_plugin_enabled(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PluginEnabledBody>,
) -> Response {
    let builtin = is_builtin(&app, &id);
    let task = {
        let app = Arc::clone(&app);
        async move {
            if builtin {
                crate::supervisor::lock_recovering(&app.store)
                    .set_builtin_enabled(&id, body.enabled)
                    .map_err(store_failure)?;
                Ok(json!({"id": id, "enabled": body.enabled}))
            } else {
                let plugin = crate::supervisor::lock_recovering(&app.store)
                    .set_installed_plugin_enabled(&id, body.enabled)
                    .map_err(store_failure)?;
                // Off stops its program; on, the next need starts it.
                app.plugin_runtime.changed(&id).await;
                Ok(installed_json(&app, &plugin))
            }
        }
    };
    let response = receipted_plain(&app, body.request_id, task).await;
    // A plugin's harness follows its plugin's on/off switch without a
    // restart. The store moved first; the probe reads it fresh.
    app.supervisor.reprobe_harnesses().await;
    response
}

/// Uninstall: its folder and its record go. A built-in can only be off.
async fn remove_plugin(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let builtin = is_builtin(&app, &id);
    let task = {
        let app = Arc::clone(&app);
        async move {
            if builtin {
                return Err((
                    StatusCode::CONFLICT,
                    format!("{id} is built in - turn it off instead"),
                ));
            }
            // Its files, record and settings go; a Global plugin goes from
            // every device.
            crate::plugin_runtime::install::remove(&app, &id, true).await?;
            Ok(json!({"removed": id}))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

// ---- marketplaces (Plugins > Discover, Marketplaces): this machine's own ----

async fn list_marketplaces(State(app): State<Arc<App>>) -> Response {
    let records: Vec<openremote_core::MarketplaceRecord> = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store.marketplaces().into_iter().cloned().collect()
    };
    Json(records).into_response()
}

#[derive(Deserialize)]
struct AddMarketplaceBody {
    request_id: String,
    /// As typed: `owner/repo`, a git URL, a folder, or a marketplace.json
    /// link.
    source: String,
}

/// Add a marketplace: fetch its catalog, check the name it gives itself,
/// keep both.
async fn add_marketplace(
    State(app): State<Arc<App>>,
    Json(body): Json<AddMarketplaceBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let source = crate::marketplace::parse_source(&body.source).map_err(plugin_failure)?;
            let fetched = app
                .marketplaces
                .fetch(&source)
                .await
                .map_err(plugin_failure)?;
            let name = fetched.catalog.name.clone();
            crate::marketplace::check_name(&name, &source).map_err(plugin_failure)?;
            {
                let store = crate::supervisor::lock_recovering(&app.store);
                if store.marketplace(&name).is_ok() {
                    return Err((
                        StatusCode::CONFLICT,
                        format!("a marketplace named {name} is already added"),
                    ));
                }
            }
            let catalog = app
                .marketplaces
                .settle(&name, fetched)
                .map_err(plugin_failure)?;
            let now = openremote_core::now_ms();
            let record = openremote_core::MarketplaceRecord {
                name,
                source,
                enabled: true,
                removable: true,
                owner: catalog.owner,
                description: catalog.description,
                plugin_count: catalog.entries.len(),
                added_at: now,
                refreshed_at: Some(now),
                error: None,
                heads: Default::default(),
            };
            let mut store = crate::supervisor::lock_recovering(&app.store);
            store
                .put_marketplace(record.clone())
                .map_err(store_failure)?;
            Ok(serde_json::to_value(&record).unwrap_or(Value::Null))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

/// Fetch a marketplace's catalog again. A failed fetch keeps the cached
/// copy serving Discover and says why on the record.
async fn refresh_marketplace(
    State(app): State<Arc<App>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let (mut record, installed) = {
                let store = crate::supervisor::lock_recovering(&app.store);
                let record = store.marketplace(&name).cloned().map_err(store_failure)?;
                let installed: Vec<openremote_core::InstalledPlugin> = store
                    .installed_plugins()
                    .into_iter()
                    .filter(|p| p.marketplace == name)
                    .cloned()
                    .collect();
                (record, installed)
            };
            record.refreshed_at = Some(openremote_core::now_ms());
            match app.marketplaces.fetch(&record.source).await {
                Ok(fetched) if fetched.catalog.name != record.name => {
                    record.error = Some(format!(
                        "its catalog now calls itself {}",
                        fetched.catalog.name
                    ));
                }
                Ok(fetched) => {
                    let catalog = app
                        .marketplaces
                        .settle(&name, fetched)
                        .map_err(plugin_failure)?;
                    record.heads = crate::marketplace::followed_heads(&catalog, &installed).await;
                    record.owner = catalog.owner;
                    record.description = catalog.description;
                    record.plugin_count = catalog.entries.len();
                    record.error = None;
                }
                Err(e) => record.error = Some(e.to_string()),
            }
            let mut store = crate::supervisor::lock_recovering(&app.store);
            // Removed while it fetched: stays removed.
            if store.marketplace(&name).is_ok() {
                store
                    .put_marketplace(record.clone())
                    .map_err(store_failure)?;
            }
            Ok(serde_json::to_value(&record).unwrap_or(Value::Null))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

/// Off hides a marketplace from Discover; what was installed from it stays.
async fn set_marketplace_enabled(
    State(app): State<Arc<App>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<PluginEnabledBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let mut store = crate::supervisor::lock_recovering(&app.store);
            let mut record = store.marketplace(&name).cloned().map_err(store_failure)?;
            record.enabled = body.enabled;
            store
                .put_marketplace(record.clone())
                .map_err(store_failure)?;
            Ok(serde_json::to_value(&record).unwrap_or(Value::Null))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

/// Remove a marketplace. The plugins installed from it stay installed and
/// keep working; they just get no more updates. OpenRemote's own can only
/// be turned off.
async fn remove_marketplace(
    State(app): State<Arc<App>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let record = {
                let store = crate::supervisor::lock_recovering(&app.store);
                store.marketplace(&name).cloned().map_err(store_failure)?
            };
            if !record.removable {
                return Err((
                    StatusCode::CONFLICT,
                    format!("{name} is OpenRemote's own marketplace - turn it off instead"),
                ));
            }
            app.marketplaces.forget(&record);
            let mut store = crate::supervisor::lock_recovering(&app.store);
            store.remove_marketplace(&name).map_err(store_failure)?;
            Ok(json!({"removed": name}))
        }
    };
    receipted_plain(&app, body.request_id, task).await
}

/// Every enabled marketplace's entries, as Discover shows them, from the
/// cached catalogs - no network.
async fn marketplace_catalog(State(app): State<Arc<App>>) -> Response {
    let (records, installed) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let records: Vec<openremote_core::MarketplaceRecord> = store
            .marketplaces()
            .into_iter()
            .filter(|r| r.enabled)
            .cloned()
            .collect();
        let installed: Vec<openremote_core::InstalledPlugin> =
            store.installed_plugins().into_iter().cloned().collect();
        (records, installed)
    };
    let ids = builtin_ids(&app);
    let reader = Arc::clone(&app);
    let entries = tokio::task::spawn_blocking(move || {
        let mut entries = Vec::new();
        for record in &records {
            let Ok(catalog) =
                crate::marketplace::read_catalog(&reader.marketplaces.catalog_dir(record))
            else {
                continue;
            };
            entries.extend(crate::marketplace::entry_views(
                record,
                &catalog,
                reader.marketplaces.files(record).as_deref(),
                &installed,
                &ids,
            ));
        }
        entries
    })
    .await
    .unwrap_or_default();
    Json(json!({"entries": entries})).into_response()
}

// ---- the composer's menus (/ and @) ----

#[derive(Deserialize)]
struct ComposerQuery {
    #[serde(default)]
    harness: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
    /// A chat: its harness and workspace stand in for the two above.
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    q: Option<String>,
}

/// The harness and workspace a composer query is about: the chat's own,
/// or the ones it names (a chat not started yet - the home screen).
fn composer_target(
    app: &App,
    query: &ComposerQuery,
) -> Result<(Option<String>, Option<std::path::PathBuf>), Box<Response>> {
    if let Some(raw) = &query.session {
        let Some(id) = SessionId::parse(raw) else {
            return Err(Box::new(error(StatusCode::BAD_REQUEST, "bad session id")));
        };
        let session = app
            .supervisor
            .session(&id)
            .map_err(|e| Box::new(supervisor_error(e)))?;
        return Ok((Some(session.harness), session.workspace));
    }
    Ok((
        query.harness.clone(),
        query
            .workspace
            .as_deref()
            .filter(|w| !w.is_empty())
            .map(std::path::PathBuf::from),
    ))
}

/// What `/` and `@` offer: the harness's commands and agents, the
/// plugins' (dimmed where the harness can't run them), the MCP servers.
async fn get_commands(
    State(app): State<Arc<App>>,
    axum::extract::Query(query): axum::extract::Query<ComposerQuery>,
) -> Response {
    let (harness, workspace) = match composer_target(&app, &query) {
        Ok(target) => target,
        Err(response) => return *response,
    };
    let Some(harness) = harness else {
        return error(StatusCode::BAD_REQUEST, "name a harness or a chat");
    };
    match app.supervisor.commands(&harness, workspace).await {
        Ok(view) => Json(view).into_response(),
        Err(err) => supervisor_error(err),
    }
}

/// @ file suggestions in a chat's workspace (or a named one), ranked for
/// the query.
async fn get_files(
    State(app): State<Arc<App>>,
    axum::extract::Query(query): axum::extract::Query<ComposerQuery>,
) -> Response {
    let (_, workspace) = match composer_target(&app, &query) {
        Ok(target) => target,
        Err(response) => return *response,
    };
    let root = workspace.unwrap_or_else(|| {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
    });
    match app
        .files
        .search(&root, query.q.as_deref().unwrap_or(""))
        .await
    {
        Ok((entries, truncated)) => {
            Json(json!({"entries": entries, "truncated": truncated})).into_response()
        }
        Err(message) => error(StatusCode::BAD_REQUEST, &message),
    }
}

#[derive(Deserialize)]
struct TitleBody {
    request_id: String,
    title: String,
}

/// Rename a chat (the composer's /rename): the name every device shows.
async fn post_title(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<TitleBody>,
) -> Response {
    let payload_hash = crate::receipts::hash_payload(format!("rename:{}", body.title).as_bytes());
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup.rename(&sid, &body.title)?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

/// The read-a-chat tool's call: a chat this one was pointed at, condensed.
/// Local only - the MCP server runs on this machine.
async fn get_mentioned_chat(
    State(app): State<Arc<App>>,
    AxumPath((id, chat)): AxumPath<(String, String)>,
) -> Response {
    let Some(reader) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app.supervisor.read_mentioned(&reader, &chat) {
        Ok(text) => Json(json!({"text": text})).into_response(),
        Err(err) => supervisor_error(err),
    }
}

/// What a chat's MCP server lists beyond the tools every chat gets (see
fn tool_gates_snapshot(app: &App, chat: &SessionId) -> (bool, bool, bool) {
    let (team, sideways) = app.supervisor.team_gates(chat);
    (app.browser_in_play(chat), team, sideways)
}

fn tool_gates_json(browser: bool, team: bool, sideways: bool) -> Value {
    let mut gates = json!({
        "browser": browser,
        "team": team,
    });
    if sideways {
        gates["sideways"] = json!(true);
    }
    gates
}

/// What gates are open for this chat (read by its staged MCP server,
/// `mcp_chat`): every browser tool once the chat has the browser in play,
/// and the tools that manage workers once it has some. Both only ever turn
/// on. Local only, like the tools themselves.
async fn get_tool_gates(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let (browser, team, sideways) = tool_gates_snapshot(&app, &chat);
    Json(tool_gates_json(browser, team, sideways)).into_response()
}

#[derive(Deserialize, Default)]
struct WaitGatesQuery {
    #[serde(default)]
    browser: bool,
    #[serde(default)]
    team: bool,
    #[serde(default)]
    sideways: bool,
}

/// Long-poll for staged `mcp-chat`: returns immediately when any gate opened
/// past the client's last snapshot, otherwise waits on `gate_notify` (bounded
/// at 25s) so sharing a browser tab or toggling `agent_tabs` reaches a running
/// chat without timer polling.
async fn wait_tool_gates(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(seen): axum::extract::Query<WaitGatesQuery>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        let notified = app.gate_notify.notified();
        let (browser, team, sideways) = tool_gates_snapshot(&app, &chat);
        let changed =
            (browser && !seen.browser) || (team && !seen.team) || (sideways && !seen.sideways);
        if changed {
            return Json(tool_gates_json(browser, team, sideways)).into_response();
        }
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            return Json(tool_gates_json(browser, team, sideways)).into_response();
        };
        if tokio::time::timeout(remaining, notified).await.is_err() {
            let (browser, team, sideways) = tool_gates_snapshot(&app, &chat);
            return Json(tool_gates_json(browser, team, sideways)).into_response();
        }
    }
}

async fn install_harness(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<InstallHarnessBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(machine_id) = MachineId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad machine id");
    };
    // Installers run minutes, not milliseconds - accepted first, terminal state
    // when the install settles (a crash between surfaces as unknown work).
    let accepted = Receipt {
        request_id: body.request_id.clone(),
        session_id: None,
        status: ReceiptStatus::Accepted,
        result: None,
        error: None,
        updated_at: openremote_core::now_ms(),
    };
    if !app.supervisor.record_receipt(accepted.clone()) {
        return receipt_response(&app.supervisor.receipt(&body.request_id).unwrap_or(accepted));
    }
    match app
        .supervisor
        .install_harness(&machine_id, &body.harness, body.with_runtime)
        .await
    {
        Ok(view) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&view).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

#[derive(Deserialize)]
struct CreateSessionBody {
    request_id: String,
    harness: String,
    /// Absent for a project-less chat - it runs in the home folder.
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    model: Option<String>,
    /// The harness's own effort tier word (claude/codex high, grok's
    /// answer effort), verbatim - an unknown word surfaces as the
    /// harness's own spawn error, not ours.
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    /// Run the harness's own fast mode (claude `fastMode`, codex service
    /// tier `fast`).
    #[serde(default)]
    fast: bool,
    /// A machine-local custom model endpoint this chat runs through.
    /// Absent (or blank) means the harness's own provider or its
    /// machine default.
    #[serde(default)]
    endpoint_id: Option<String>,
    #[serde(default)]
    app_account_id: Option<String>,
    /// Cloud: run the chat on another of the user's devices.
    #[serde(default)]
    pub(crate) device_id: Option<String>,
    /// Cloud: sync the chat to the user's other devices.
    #[serde(default)]
    synced: bool,
    /// Local RMA Bot id to bind this chat to (never accepted over Cloud peer routes).
    #[serde(default)]
    bot_id: Option<String>,
}

/// Older daemons cannot understand a selected App account, so an account-bearing
/// create has its own route and cannot be mistaken for a legacy request.
async fn create_account_session(
    state: State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    body: Json<CreateSessionBody>,
) -> Response {
    if body
        .app_account_id
        .as_deref()
        .is_none_or(|id| id.trim().is_empty())
    {
        return error(StatusCode::BAD_REQUEST, "choose an App account");
    }
    create_session(state, peer, body).await
}

async fn create_session(
    State(app): State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    Json(body): Json<CreateSessionBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let me = app.cloud.device_id();
    // A `device_id` that is present but unparseable is a broken client
    // (a truncated UUID, a stale cache), not "no device named": the old
    // parse folded it into absent and silently created the chat on this
    // machine, ignoring the user's intent to run it elsewhere.
    let target = match device_target(body.device_id.as_deref()) {
        DeviceTarget::Invalid => {
            return error(
                StatusCode::BAD_REQUEST,
                "device_id must be a device id - name none to run here",
            );
        }
        DeviceTarget::Here => None,
        DeviceTarget::There(device) => Some(device),
    };
    if let Some(device) = target.filter(|d| Some(*d) != me) {
        if peer.is_some() {
            return error(StatusCode::BAD_REQUEST, "a chat runs where it is created");
        }
        return crate::cloud_http::create_remote(&app, device, &body.request_id, &body.raw()).await;
    }
    if openremote_cloud::config::is_phone(&app.cloud.config().platform) {
        return error(
            StatusCode::CONFLICT,
            "a phone can't run chats - start this one on one of your machines",
        );
    }
    // A chat a peer asks for, or one made in Cloud, syncs to every device.
    let executor = if body.synced || target.is_some() || peer.is_some() {
        match me {
            Some(me) => Some(me),
            None => {
                return error(
                    StatusCode::CONFLICT,
                    "sign in to OpenRemote Cloud to sync chats",
                );
            }
        }
    } else {
        None
    };

    let workspace = body
        .workspace
        .as_deref()
        .filter(|w| !w.trim().is_empty())
        .map(std::path::PathBuf::from);
    // Workspace-root containment: absolute, existing, a directory. A
    // project-less chat names none and runs in the home folder.
    if let Some(workspace) = &workspace {
        if !workspace.is_absolute() || !workspace.is_dir() {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "workspace must be an absolute path to an existing directory",
            );
        }
    }
    let bot_id = body
        .bot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref bid) = bot_id {
        if peer.is_some() || body.synced || target.is_some() {
            return error(
                StatusCode::BAD_REQUEST,
                "bot chats are local-only on this machine",
            );
        }
        if let Err(err) = app.bots.store.get_bot(bid) {
            return error(StatusCode::NOT_FOUND, &format!("bot not found: {err}"));
        }
    }
    let created = if let Some(bid) = bot_id.clone() {
        app.supervisor
            .create_bot_session(
                &body.harness,
                workspace,
                body.model.clone(),
                body.effort.clone(),
                body.permission_mode.clone(),
                body.fast,
                body.endpoint_id.clone(),
                body.app_account_id.clone(),
                bid,
            )
            .await
    } else {
        app.supervisor
            .create_session(
                &body.harness,
                workspace,
                body.model.clone(),
                body.effort.clone(),
                body.permission_mode.clone(),
                body.fast,
                executor,
                body.endpoint_id.clone(),
                body.app_account_id.clone(),
            )
            .await
    };
    match created {
        Ok(session) => {
            if let Some(bid) = bot_id {
                let _ = app
                    .bots
                    .record_activity(&crate::bots::BotActivityEntry::new(
                        &bid,
                        "session.started",
                        format!("Started chat {} on {}", session.id, session.harness),
                    ));
            }
            let receipt = Receipt {
                request_id: body.request_id.clone(),
                session_id: Some(session.id),
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&session).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(session)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id.clone(),
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

impl CreateSessionBody {
    /// The request as the other device should receive it.
    fn raw(&self) -> Value {
        let mut body = json!({
            "request_id": self.request_id,
            "harness": self.harness,
            "model": self.model,
            "effort": self.effort,
            "permission_mode": self.permission_mode,
            "fast": self.fast,
            "endpoint_id": self.endpoint_id,
            "app_account_id": self.app_account_id,
        });
        // An absent workspace is omitted, never named null - the peer's
        // own deserializer treats missing and null alike, and a named null
        // would read as an empty workspace string on older builds.
        if let Some(workspace) = &self.workspace {
            body["workspace"] = json!(workspace);
        }
        body
    }
}

/// The `device_id` a create names: absent (a local chat, the default),
/// a device to run it on, or present-but-garbage. The third state is
/// the whole point of the enum: the old parse folded it into absent and
/// silently ran the chat here when the user had named their machine.
enum DeviceTarget {
    Here,
    There(openremote_core::DeviceId),
    Invalid,
}

fn device_target(named: Option<&str>) -> DeviceTarget {
    match named {
        None => DeviceTarget::Here,
        Some(raw) => match openremote_core::DeviceId::parse(raw) {
            Some(id) => DeviceTarget::There(id),
            None => DeviceTarget::Invalid,
        },
    }
}

/// Syncs a private chat to the user's other devices (it keeps running here).
async fn post_sync(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    let Some(me) = app.cloud.device_id() else {
        return error(StatusCode::CONFLICT, "sign in to OpenRemote Cloud first");
    };
    match app.supervisor.sync_session(&id, me) {
        Ok(session) => Json(session).into_response(),
        Err(err) => supervisor_error(err),
    }
}

async fn sync_summary(State(app): State<Arc<App>>) -> Response {
    Json(crate::sync::summary(&app)).into_response()
}

#[derive(Deserialize)]
struct RangeQuery {
    #[serde(default)]
    from: u64,
}

async fn sync_range(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(q): axum::extract::Query<RangeQuery>,
) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    match crate::sync::range(&app, id, q.from) {
        Ok(range) => Json(range).into_response(),
        Err((status, message)) => error(
            StatusCode::from_u16(status).unwrap_or(StatusCode::NOT_FOUND),
            message,
        ),
    }
}

/// Deletes a synced chat everywhere: stopped if it runs here, removed from
/// this device, and a tombstone for every other device.
async fn delete_session(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    let synced = crate::supervisor::lock_recovering(&app.store)
        .session(&id)
        .map(|s| s.executor.is_some());
    match synced {
        Err(_) => return error(StatusCode::NOT_FOUND, "no such chat"),
        Ok(false) => return error(StatusCode::CONFLICT, "only synced chats can be deleted"),
        Ok(true) => {}
    }
    let Some(me) = app.cloud.device_id() else {
        return error(StatusCode::CONFLICT, "sign in to OpenRemote Cloud first");
    };
    let stone = openremote_core::store::Tombstone {
        at: openremote_core::now_ms(),
        by: me,
    };
    crate::sync::apply_tombstone(&app, id, stone).await;
    crate::sync::announce_tombstone(&app, id, stone).await;
    StatusCode::NO_CONTENT.into_response()
}

async fn list_sessions(State(app): State<Arc<App>>) -> Response {
    Json(app.supervisor.session_index()).into_response()
}

async fn get_session(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    match SessionId::parse(&id) {
        Some(id) => match app.supervisor.session(&id) {
            Ok(session) => Json(session).into_response(),
            Err(err) => supervisor_error(err),
        },
        None => error(StatusCode::BAD_REQUEST, "bad session id"),
    }
}

async fn list_decisions(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    match SessionId::parse(&id) {
        Some(id) => Json(app.supervisor.decisions(&id)).into_response(),
        None => error(StatusCode::BAD_REQUEST, "bad session id"),
    }
}

#[derive(Deserialize)]
struct RequestBody {
    request_id: String,
}

#[derive(Deserialize)]
struct PromptBody {
    request_id: String,
    /// The words; empty for a message of pictures alone.
    #[serde(default)]
    text: String,
    /// The chats this message points at with @: from now on this chat's
    /// agent may read them, and only them.
    #[serde(default)]
    mentioned_chats: Vec<String>,
    /// Pictures riding the message: what was pasted or dropped, a page's
    /// screenshot, a picked element's picture.
    #[serde(default)]
    attachments: Vec<crate::images::Attachment>,
    /// A composer send may replace a turn that is waiting for user input.
    #[serde(default)]
    dismiss_questions: bool,
}

fn mentioned(body: &PromptBody) -> Vec<SessionId> {
    body.mentioned_chats
        .iter()
        .filter_map(|id| SessionId::parse(id))
        .collect()
}

/// A message's pictures refused before anything is written for it, where
/// the chat's harness reads none. An id that is no chat id at all is left
/// to the route's own answer.
fn refused_pictures(app: &App, id: &str, images: &[crate::images::NewImage]) -> Option<Response> {
    let chat = SessionId::parse(id)?;
    app.supervisor
        .refuse_pictures(&chat, images)
        .err()
        .map(supervisor_error)
}

/// The body limit of the routes a message takes: its pictures ride as
/// base64.
fn message_body_limit() -> axum::extract::DefaultBodyLimit {
    axum::extract::DefaultBodyLimit::max(crate::images::MESSAGE_BODY_LIMIT)
}

/// A picture from the blob store, for this device's console: an `<img>`
/// can't send the token, so the console fetches it into an object URL.
async fn get_blob(State(app): State<Arc<App>>, AxumPath(sha): AxumPath<String>) -> Response {
    blob_response(&app, sha, None).await
}

/// One chat's picture - how another device showing a synced chat asks the
/// device that runs it. Only a picture that chat keeps answers.
async fn get_session_blob(
    State(app): State<Arc<App>>,
    AxumPath((id, sha)): AxumPath<(String, String)>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    blob_response(&app, sha, Some(chat)).await
}

async fn blob_response(app: &App, sha: String, chat: Option<SessionId>) -> Response {
    let blobs = app.supervisor.blobs();
    let found = tokio::task::spawn_blocking(move || {
        if !openremote_core::blobs::Blobs::is_name(&sha) {
            return Ok(None);
        }
        if chat.is_some_and(|chat| !blobs.held_by(&sha, chat)) {
            return Ok(None);
        }
        blobs.get(&sha)
    })
    .await;
    match found {
        Ok(Ok(Some((mime, bytes)))) => (
            [
                (header::CONTENT_TYPE, mime),
                // Named by its hash, so it never changes.
                (
                    header::CACHE_CONTROL,
                    "private, max-age=31536000, immutable".to_string(),
                ),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Ok(Ok(None)) => error(StatusCode::NOT_FOUND, "no such picture"),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Deserialize)]
struct SettingsBody {
    request_id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    fast: Option<bool>,
    #[serde(default)]
    permission_mode: Option<String>,
}

/// Change a chat's model, effort, fast or permission. A permission change
/// is saved immediately and applies at the next turn boundary.
async fn post_settings(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SettingsBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let settings = openremote_harness::SessionSettings {
        model: body.model.filter(|m| !m.trim().is_empty()),
        effort: body.effort.filter(|e| !e.trim().is_empty()),
        fast: body.fast,
        permission_mode: body.permission_mode.filter(|p| !p.trim().is_empty()),
    };
    match app.supervisor.update_settings(&session_id, settings).await {
        Ok(session) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: Some(session_id),
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&session).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::OK, Json(session)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: Some(session_id),
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

fn begin_receipt_or_reply(
    app: &App,
    request_id: &str,
    kind: crate::receipts::MutationKind,
    session_id: Option<SessionId>,
    payload_hash: Option<String>,
) -> Option<Response> {
    match app
        .supervisor
        .begin_receipt(request_id, kind, session_id, payload_hash)
    {
        Ok(crate::receipts::ReceiptOutcome::Recorded(_)) => None,
        Ok(crate::receipts::ReceiptOutcome::Duplicate(entry)) => {
            Some(receipt_response(&entry.receipt))
        }
        Ok(crate::receipts::ReceiptOutcome::Conflict { reason, .. }) => {
            Some(error(StatusCode::CONFLICT, &reason))
        }
        Err(crate::receipts::ReceiptError::InvalidRequestId(why)) => Some(error(
            StatusCode::BAD_REQUEST,
            &format!("invalid request_id: {why}"),
        )),
        Err(err) => Some(error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string())),
    }
}

fn hash_prompt_payload(
    text: &str,
    mentioned_chats: &[String],
    images: &[crate::images::NewImage],
    dismiss_questions: bool,
) -> String {
    let mut buf = Vec::with_capacity(text.len() + 64);
    buf.extend_from_slice(&(text.len() as u64).to_le_bytes());
    buf.extend_from_slice(text.as_bytes());
    buf.push(u8::from(dismiss_questions));
    buf.extend_from_slice(&(mentioned_chats.len() as u64).to_le_bytes());
    for m in mentioned_chats {
        buf.extend_from_slice(&(m.len() as u64).to_le_bytes());
        buf.extend_from_slice(m.as_bytes());
    }
    buf.extend_from_slice(&(images.len() as u64).to_le_bytes());
    for img in images {
        buf.extend_from_slice(&(img.mime.len() as u64).to_le_bytes());
        buf.extend_from_slice(img.mime.as_bytes());
        buf.extend_from_slice(&(img.bytes.len() as u64).to_le_bytes());
        buf.extend_from_slice(&img.bytes);
    }
    crate::receipts::hash_payload(&buf)
}

async fn post_prompt(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PromptBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    // The pictures are checked before anything is recorded.
    let images = match crate::images::decode(&body.attachments) {
        Ok(images) => images,
        Err(why) => return error(StatusCode::BAD_REQUEST, &why),
    };
    if let Err(err) = app.supervisor.refuse_pictures(&session_id, &images) {
        return supervisor_error(err);
    }
    let payload_hash = hash_prompt_payload(
        &body.text,
        &body.mentioned_chats,
        &images,
        body.dismiss_questions,
    );
    // Atomically check dedup/conflict and fsync `Accepted` in `receipts.wal`.
    // Crash after this line, before the terminal write, leaves `accepted`
    // - surfaced to the console as unknown work, never resent.
    if let Some(reply) = begin_receipt_or_reply(
        &app,
        &body.request_id,
        crate::receipts::MutationKind::Prompt,
        Some(session_id),
        Some(payload_hash),
    ) {
        return reply;
    }
    let pointed = mentioned(&body);
    if let Err(err) = app.supervisor.note_mentions(&session_id, &pointed) {
        app.supervisor
            .fail_receipt(&body.request_id, err.to_string());
        return supervisor_error(err);
    }
    match app
        .supervisor
        .prompt_with(&session_id, &body.text, images)
        .await
    {
        Ok(()) => {
            let result = json!({"delivered": true});
            match app
                .supervisor
                .complete_receipt(&body.request_id, Some(result.clone()))
            {
                Some(receipt) => receipt_response(&receipt),
                None => receipt_response(&Receipt {
                    request_id: body.request_id,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Completed,
                    result: Some(result),
                    error: None,
                    updated_at: openremote_core::now_ms(),
                }),
            }
        }
        Err(err) => {
            app.supervisor
                .fail_receipt(&body.request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

/// The receipt flow every queue/steer action shares: a replayed request answers
/// from its receipt; a conflicting reuse returns 409; a new one is recorded as
/// accepted in `receipts.wal`, run, and settled.
async fn receipted<F, Fut>(
    app: &Arc<App>,
    request_id: String,
    id: &str,
    kind: crate::receipts::MutationKind,
    payload_hash: Option<String>,
    run: F,
) -> Response
where
    F: FnOnce(SessionId) -> Fut,
    Fut: std::future::Future<Output = Result<Value, crate::supervisor::SupervisorError>>,
{
    let Some(session_id) = SessionId::parse(id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    if let Some(reply) =
        begin_receipt_or_reply(app, &request_id, kind, Some(session_id), payload_hash)
    {
        return reply;
    }
    match run(session_id).await {
        Ok(result) => match app
            .supervisor
            .complete_receipt(&request_id, Some(result.clone()))
        {
            Some(receipt) => receipt_response(&receipt),
            None => receipt_response(&Receipt {
                request_id,
                session_id: Some(session_id),
                status: ReceiptStatus::Completed,
                result: Some(result),
                error: None,
                updated_at: openremote_core::now_ms(),
            }),
        },
        Err(err) => {
            app.supervisor.fail_receipt(&request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

/// Queue a message behind the running turn.
async fn post_queue(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PromptBody>,
) -> Response {
    // The pictures are checked before anything is recorded.
    let images = match crate::images::decode(&body.attachments) {
        Ok(images) => images,
        Err(why) => return error(StatusCode::BAD_REQUEST, &why),
    };
    if let Some(err) = refused_pictures(&app, &id, &images) {
        return err;
    }
    let payload_hash = hash_prompt_payload(
        &body.text,
        &body.mentioned_chats,
        &images,
        body.dismiss_questions,
    );
    let sup = Arc::clone(&app.supervisor);
    let pointed = mentioned(&body);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            sup.note_mentions(&sid, &pointed)?;
            let session = sup.queue_add_with(&sid, &body.text, images).await?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

async fn post_queue_remove(
    State(app): State<Arc<App>>,
    AxumPath((id, item)): AxumPath<(String, String)>,
    Json(body): Json<RequestBody>,
) -> Response {
    let payload_hash = crate::receipts::hash_payload(format!("queue_remove:{item}").as_bytes());
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup.queue_remove(&sid, &item).await?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

async fn post_queue_steer(
    State(app): State<Arc<App>>,
    AxumPath((id, item)): AxumPath<(String, String)>,
    Json(body): Json<RequestBody>,
) -> Response {
    let payload_hash = crate::receipts::hash_payload(format!("queue_steer:{item}").as_bytes());
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Steer,
        Some(payload_hash),
        |sid| async move {
            sup.queue_steer(&sid, &item).await?;
            Ok(json!({"steered": true}))
        },
    )
    .await
}

async fn post_queue_resume(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let payload_hash = crate::receipts::hash_payload(b"queue_resume");
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup.queue_resume(&sid).await?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

/// Steer a message straight into the running turn (the composer's
/// Ctrl+Enter), never through the queue.
async fn post_steer(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PromptBody>,
) -> Response {
    // The pictures are checked before anything is recorded.
    let images = match crate::images::decode(&body.attachments) {
        Ok(images) => images,
        Err(why) => return error(StatusCode::BAD_REQUEST, &why),
    };
    if let Some(err) = refused_pictures(&app, &id, &images) {
        return err;
    }
    let payload_hash = hash_prompt_payload(
        &body.text,
        &body.mentioned_chats,
        &images,
        body.dismiss_questions,
    );
    let sup = Arc::clone(&app.supervisor);
    let pointed = mentioned(&body);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Steer,
        Some(payload_hash),
        |sid| async move {
            sup.note_mentions(&sid, &pointed)?;
            sup.steer_with(&sid, &body.text, images, body.dismiss_questions)
                .await?;
            Ok(json!({"steered": true}))
        },
    )
    .await
}

async fn post_interrupt(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let payload_hash = crate::receipts::hash_payload(b"interrupt");
    if let Some(reply) = begin_receipt_or_reply(
        &app,
        &body.request_id,
        crate::receipts::MutationKind::Stop,
        Some(session_id),
        Some(payload_hash),
    ) {
        return reply;
    }
    match app.supervisor.interrupt(&session_id).await {
        Ok(()) => {
            let result = json!({"interrupted": true});
            match app
                .supervisor
                .complete_receipt(&body.request_id, Some(result.clone()))
            {
                Some(receipt) => receipt_response(&receipt),
                None => receipt_response(&Receipt {
                    request_id: body.request_id,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Completed,
                    result: Some(result),
                    error: None,
                    updated_at: openremote_core::now_ms(),
                }),
            }
        }
        Err(err) => {
            app.supervisor
                .fail_receipt(&body.request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

#[derive(Deserialize)]
struct StopBody {
    request_id: String,
    #[serde(default)]
    force: bool,
}

async fn post_stop(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<StopBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let payload_hash =
        crate::receipts::hash_payload(if body.force { b"force_stop" } else { b"stop" });
    if let Some(reply) = begin_receipt_or_reply(
        &app,
        &body.request_id,
        crate::receipts::MutationKind::Stop,
        Some(session_id),
        Some(payload_hash),
    ) {
        return reply;
    }
    let outcome = if body.force {
        app.supervisor.force_stop(&session_id).await
    } else {
        app.supervisor.stop(&session_id).await
    };
    match outcome {
        Ok(session) => {
            let result = serde_json::to_value(&session).unwrap_or(Value::Null);
            app.supervisor
                .complete_receipt(&body.request_id, Some(result));
            Json(session).into_response()
        }
        Err(err) => {
            app.supervisor
                .fail_receipt(&body.request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

async fn post_resume(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let payload_hash = crate::receipts::hash_payload(b"resume");
    if let Some(reply) = begin_receipt_or_reply(
        &app,
        &body.request_id,
        crate::receipts::MutationKind::Other,
        Some(session_id),
        Some(payload_hash),
    ) {
        return reply;
    }
    match app.supervisor.resume(&session_id).await {
        Ok(session) => {
            let result = serde_json::to_value(&session).unwrap_or(Value::Null);
            app.supervisor
                .complete_receipt(&body.request_id, Some(result));
            Json(session).into_response()
        }
        Err(err) => {
            app.supervisor
                .fail_receipt(&body.request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

/// Optimistically wake an idle-sleeping local chat process, coalescing
/// concurrent callers through [`crate::lifecycle::LifecycleTracker`].
async fn post_wake(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };
    let executes_here = crate::supervisor::lock_recovering(&app.store).executes_here(&session);
    if !executes_here {
        return error(
            StatusCode::CONFLICT,
            "cannot wake a chat that runs on another device",
        );
    }

    let now = openremote_core::now_ms();
    if session.status.is_alive() {
        let busy = matches!(
            session.status,
            openremote_core::SessionStatus::Starting
                | openremote_core::SessionStatus::Working
                | openremote_core::SessionStatus::Waiting
        );
        {
            let mut tracker = crate::supervisor::lock_recovering(&app.lifecycle);
            if tracker.get(session_id).is_none() {
                tracker.register_running(
                    session_id,
                    session.harness.clone(),
                    session.harness_session_ref.clone(),
                    now,
                );
            } else {
                tracker.record_activity(session_id, now);
            }
            tracker.set_busy(session_id, busy, now);
        }
        return Json(json!({
            "session_id": session_id.to_string(),
            "state": if busy { "busy" } else { "running" },
            "outcome": "already_active",
            "resume_id": session.harness_session_ref,
        }))
        .into_response();
    }

    let wake_outcome = {
        let mut tracker = crate::supervisor::lock_recovering(&app.lifecycle);
        if tracker.get(session_id).is_none() {
            tracker.register_running(
                session_id,
                session.harness.clone(),
                session.harness_session_ref.clone(),
                now,
            );
            tracker.mark_sleeping(session_id, session.harness_session_ref.clone(), now);
        }
        tracker.mark_wake(session_id, now)
    };

    match wake_outcome {
        crate::lifecycle::WakeOutcome::AlreadyActive => Json(json!({
            "session_id": session_id.to_string(),
            "state": "running",
            "outcome": "already_active",
            "resume_id": session.harness_session_ref,
        }))
        .into_response(),
        crate::lifecycle::WakeOutcome::AlreadyWaking => Json(json!({
            "session_id": session_id.to_string(),
            "state": "waking",
            "outcome": "already_waking",
            "resume_id": session.harness_session_ref,
        }))
        .into_response(),
        crate::lifecycle::WakeOutcome::ShouldSpawn { resume_id } => {
            match app.supervisor.resume(&session_id).await {
                Ok(resumed) => {
                    let mut tracker = crate::supervisor::lock_recovering(&app.lifecycle);
                    tracker.register_running(
                        session_id,
                        resumed.harness.clone(),
                        resumed.harness_session_ref.clone(),
                        openremote_core::now_ms(),
                    );
                    Json(json!({
                        "session_id": session_id.to_string(),
                        "state": "running",
                        "outcome": "woken",
                        "resume_id": resumed.harness_session_ref,
                    }))
                    .into_response()
                }
                Err(err) => {
                    let mut tracker = crate::supervisor::lock_recovering(&app.lifecycle);
                    tracker.mark_sleeping(session_id, resume_id, openremote_core::now_ms());
                    supervisor_error(err)
                }
            }
        }
        crate::lifecycle::WakeOutcome::Untracked => Json(json!({
            "session_id": session_id.to_string(),
            "state": "sleeping",
            "outcome": "untracked",
            "resume_id": session.harness_session_ref,
        }))
        .into_response(),
    }
}

/// Run a non-mutating recovery preflight check on a local chat's persisted
/// native session transcript.
async fn get_recovery(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };

    let format = match session.harness.as_str() {
        "claude" | "codex" | "pi" => crate::lifecycle::SessionFileFormat::JsonLines,
        _ => crate::lifecycle::SessionFileFormat::Opaque,
    };
    let native_path = session.harness_session_ref.as_deref().and_then(|raw| {
        let trimmed = raw.trim();
        let candidate = std::path::Path::new(trimmed);
        if candidate.is_absolute()
            && !candidate
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            Some(candidate.to_path_buf())
        } else if session.harness == "claude" {
            openremote_claude::conversations::config_dir().and_then(|cfg| {
                openremote_claude::conversations::find(&cfg, trimmed, session.workspace.as_deref())
            })
        } else {
            None
        }
    });
    let resume_id = session.harness_session_ref.clone();
    let preflight = match tokio::task::spawn_blocking(move || {
        crate::lifecycle::verify_session_file(resume_id.as_deref(), native_path.as_deref(), format)
    })
    .await
    {
        Ok(result) => result,
        Err(err) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("recovery preflight failed: {err}"),
            );
        }
    };

    let mut value = serde_json::to_value(&preflight).unwrap_or_else(|_| json!({}));
    if let Some(obj) = value.as_object_mut() {
        obj.insert("session_id".into(), json!(session_id.to_string()));
        obj.insert(
            "action".into(),
            serde_json::to_value(preflight.recommended_action).unwrap_or(Value::Null),
        );
    }
    Json(value).into_response()
}

#[derive(Deserialize)]
struct AnswerBody {
    request_id: String,
    choice: Option<String>,
    reply: Option<openremote_core::model::QuestionReply>,
}

async fn post_answer(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AnswerBody>,
) -> Response {
    let Some(decision_id) = DecisionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad decision id");
    };
    let answer = match (body.choice, body.reply) {
        (Some(choice), None) => crate::supervisor::DecisionReply::Choice(choice),
        (None, Some(reply)) => crate::supervisor::DecisionReply::Question(reply),
        _ => return error(StatusCode::BAD_REQUEST, "send exactly one decision reply"),
    };
    let session_id = app.supervisor.decision_session(&decision_id);
    let payload_hash = serde_json::to_vec(&json!({
        "decision_id": decision_id.to_string(),
        "answer": match &answer {
            crate::supervisor::DecisionReply::Choice(c) => json!({ "choice": c }),
            crate::supervisor::DecisionReply::Question(q) => serde_json::to_value(q).unwrap_or(Value::Null),
        },
    }))
    .ok()
    .map(|bytes| crate::receipts::hash_payload(&bytes));
    if let Some(reply) = begin_receipt_or_reply(
        &app,
        &body.request_id,
        crate::receipts::MutationKind::DecisionAnswer,
        session_id,
        payload_hash,
    ) {
        return reply;
    }
    match app.supervisor.answer_decision(&decision_id, answer).await {
        Ok(decision) => {
            let result = serde_json::to_value(&decision).unwrap_or(Value::Null);
            app.supervisor
                .complete_receipt(&body.request_id, Some(result));
            Json(decision).into_response()
        }
        Err(err) => {
            app.supervisor
                .fail_receipt(&body.request_id, err.to_string());
            supervisor_error(err)
        }
    }
}

async fn get_receipt(
    State(app): State<Arc<App>>,
    AxumPath(request_id): AxumPath<String>,
) -> Response {
    match app.supervisor.receipt(&request_id) {
        Some(receipt) => receipt_response(&receipt),
        // A request the daemon has no record of is unknown - that is the
        // crash window, and it is a legitimate answer, not an error.
        None => Json(json!({"request_id": request_id, "status": "unknown"})).into_response(),
    }
}

pub(crate) fn receipt_response(receipt: &Receipt) -> Response {
    let status = match receipt.status {
        ReceiptStatus::Accepted => StatusCode::ACCEPTED,
        ReceiptStatus::Completed => StatusCode::OK,
        ReceiptStatus::Failed => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(serde_json::to_value(receipt).unwrap_or(Value::Null)),
    )
        .into_response()
}

fn supervisor_error(err: SupervisorError) -> Response {
    let status = match &err {
        SupervisorError::NotFound(_) => StatusCode::NOT_FOUND,
        SupervisorError::Conflict(_) => StatusCode::CONFLICT,
        SupervisorError::Harness(_) => StatusCode::BAD_REQUEST,
        SupervisorError::Store(_) | SupervisorError::Driver(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, &err.to_string())
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

// ---- SSE ----

/// `GET /stream` - local workspace revision stream for adaptive beat backoff.
async fn workspace_stream(State(app): State<Arc<App>>) -> Response {
    let stream = crate::app::workspace_stream(Arc::clone(&app));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `GET /sessions/:id/events?after=<seq>` - replay from the store, then
/// live. SSE frames carry the event's `seq` as the id and its JSON as data.
async fn session_events(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    if app.supervisor.session(&session_id).is_err() {
        return error(StatusCode::NOT_FOUND, "no such session");
    }
    // A cursor that is present but unparseable is a broken client (a value
    // truncated by local storage, a mangled reconnect): answer 400 so the
    // bug surfaces, instead of treating it as a fresh connect and silently
    // replaying the whole history. Absent stays a full replay.
    let after = match query.as_deref().map(after_cursor) {
        Some(Cursor::Seq(seq)) => Some(seq),
        Some(Cursor::Invalid) => {
            return error(
                StatusCode::BAD_REQUEST,
                "the after cursor must be a seq number",
            );
        }
        Some(Cursor::Absent) | None => None,
    };
    let stream = crate::app::event_stream(Arc::clone(&app), session_id, after);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The `after` cursor: absent (a fresh connect - full replay), a valid seq,
/// or present-but-garbage. The third state is the whole point of the enum:
/// the old parser folded it into absent and silently replayed everything.
enum Cursor {
    Absent,
    Seq(u64),
    Invalid,
}

/// Minimal `after=<seq>` extraction without pulling a query-string crate
/// for one parameter. Present-but-unparseable is `Invalid`, not `Absent`.
fn after_cursor(query: &str) -> Cursor {
    let Some(pair) = query.split('&').find(|pair| {
        // The key is everything before the first `=`, present or not.
        pair.split('=').next().is_some_and(|key| key == "after")
    }) else {
        return Cursor::Absent;
    };
    match pair.split_once('=') {
        // `after` with no `=` at all: present but valueless, so invalid.
        None => Cursor::Invalid,
        Some((_, value)) => match value.parse() {
            Ok(seq) => Cursor::Seq(seq),
            Err(_) => Cursor::Invalid,
        },
    }
}

#[cfg(test)]
mod tests;
