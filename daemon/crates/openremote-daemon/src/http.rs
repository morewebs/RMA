//! The HTTP API. Bearer-token loopback auth (`/healthz` open); every
//! mutating call carries a client `request_id` that lands in the receipt
//! table, so retries dedup and crashes surface as `unknown`, never resent.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::extract::{Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use openremote_core::{DecisionId, MachineId, Receipt, ReceiptStatus, SessionId};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::app::App;
use crate::signin::CodexSignInMethod;
use crate::supervisor::SupervisorError;

mod automations;
mod endpoints;
mod history;
mod limits;
mod local;
mod mcp_servers;
mod media;
mod native_chats;
mod projects;

use automations::*;
use endpoints::*;
use history::*;
use limits::*;
use local::*;
use mcp_servers::*;
use media::{link_picture, link_preview, session_file, show};
use projects::*;

pub fn router(app: Arc<App>) -> Router {
    let authed = api_routes()
        .merge(native_chats::routes())
        .route("/cloud", get(crate::cloud_http::view))
        .route("/cloud/signin", post(crate::cloud_http::sign_in))
        .route(
            "/cloud/signin/email/start",
            post(crate::cloud_http::email_start),
        )
        .route(
            "/cloud/signin/email/verify",
            post(crate::cloud_http::email_verify),
        )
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
        // A chat's own git: status, the real diff, commit, push, a pull
        // request, and removing the worktree it started in (also on
        // `peer_router` under `PEER_ROUTES`, Chat tier).
        .merge(crate::chat_git::routes())
        // How much RMA has added to a chat (its GET is also on
        // `peer_router` under `PEER_ROUTES`, Chat tier).
        .merge(crate::ledger::routes::routes())
        .merge(crate::chat_context::routes())
        .merge(crate::chat_tasks::routes())
        // Per-turn shadow git snapshots, file revert, and local chat fork
        // (selected routes are also exposed on `peer_router` under `PEER_ROUTES`).
        .merge(crate::snapshots::routes())
        // Idle-sleep wake and recovery preflight (also on `peer_router` under `PEER_ROUTES`).
        .route("/sessions/{id}/wake", post(post_wake))
        // The App of a chat the user is about to begin: this device's console
        // only.
        .route("/sessions/early", post(start_early))
        .route("/sessions/{id}/recovery", get(get_recovery))
        .route("/sessions/{id}/history", get(get_session_history))
        // Local workspace revision SSE stream so consoles react to changes
        // immediately and back off full-list REST polling.
        .route("/stream", get(workspace_stream))
        .route("/chat-events", get(chat_events))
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
        // Every feature module's routes and `GET /features` (features/mod.rs).
        .merge(app.features.router(&app))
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
        .merge(crate::chat_git::routes())
        .merge(crate::ledger::routes::routes())
        .merge(crate::chat_context::routes())
        .merge(crate::chat_tasks::routes())
        .merge(crate::snapshots::routes())
        .with_state(Arc::clone(&app))
        .merge(crate::bots::router(app.bots.clone()))
        .merge(crate::push::router(app.push.clone()))
        .merge(crate::github::router(app.github.clone()))
        .merge(crate::skills::router(app.skills.clone()))
        // Feature routes: refused to peers unless `PEER_ROUTES` has a row.
        .merge(app.features.router(&app))
        .route_layer(Extension(PeerRequest))
        .route_layer(middleware::from_fn_with_state(app, peer_gate))
}

/// Marks all requests on the mesh router, even when no PeerOrigin is attached.
#[derive(Clone, Copy)]
pub(crate) struct PeerRequest;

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
    /// Tool calls from an agent on this computer's own MCP link: only the
    /// gateway's device, only while the owner has Machine MCP on here. It
    /// opens none of the other rows, and this computer need not be a machine.
    MachineMcp,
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
    // Machine tier (268)
    ("GET", "/capabilities", Tier::Machine),
    ("GET", "/app-usage", Tier::Machine),
    ("GET", "/machines", Tier::Machine),
    // This computer itself: how it does, its name, its log, and RMA's release.
    ("GET", "/machine/status", Tier::Machine),
    ("POST", "/machine/update", Tier::Machine),
    ("DELETE", "/machine/update", Tier::Machine),
    ("POST", "/machine/restart", Tier::Machine),
    ("GET", "/machine/log", Tier::Machine),
    ("PUT", "/machine/name", Tier::Machine),
    // Its files, as the account RMA runs in may use them.
    ("GET", "/machine/files/places", Tier::Machine),
    ("GET", "/machine/files/list", Tier::Machine),
    ("GET", "/machine/files/about", Tier::Machine),
    ("GET", "/machine/files/read", Tier::Machine),
    ("GET", "/machine/files/text", Tier::Machine),
    ("PUT", "/machine/files/text", Tier::Machine),
    ("GET", "/machine/files/find", Tier::Machine),
    ("GET", "/machine/files/changes", Tier::Machine),
    ("POST", "/machine/files/create", Tier::Machine),
    ("POST", "/machine/files/rename", Tier::Machine),
    ("POST", "/machine/files/copy", Tier::Machine),
    ("POST", "/machine/files/move", Tier::Machine),
    ("POST", "/machine/files/delete", Tier::Machine),
    ("GET", "/machine/files/work/{id}", Tier::Machine),
    ("DELETE", "/machine/files/work/{id}", Tier::Machine),
    ("GET", "/machine/files/bin", Tier::Machine),
    ("DELETE", "/machine/files/bin", Tier::Machine),
    ("POST", "/machine/files/bin/{id}/restore", Tier::Machine),
    ("GET", "/machine/files/upload", Tier::Machine),
    ("PUT", "/machine/files/upload", Tier::Machine),
    ("DELETE", "/machine/files/upload", Tier::Machine),
    // Its shells, as the same account.
    ("GET", "/machine/terminals", Tier::Machine),
    ("POST", "/machine/terminals", Tier::Machine),
    ("DELETE", "/machine/terminals/{id}", Tier::Machine),
    ("GET", "/machine/terminals/{id}/output", Tier::Machine),
    ("POST", "/machine/terminals/{id}/input", Tier::Machine),
    ("PUT", "/machine/terminals/{id}/size", Tier::Machine),
    // What listens there, for the sites the owner may open.
    ("GET", "/machine/ports", Tier::Machine),
    ("GET", "/harnesses/{id}/models", Tier::Machine),
    ("POST", "/harnesses/{id}/catalog/refresh", Tier::Machine),
    ("GET", "/harnesses/{id}/settings", Tier::Machine),
    ("PUT", "/harnesses/{id}/settings", Tier::Machine),
    ("PATCH", "/harnesses/{id}/preferences", Tier::Machine),
    ("POST", "/harnesses/{id}/provider-auth", Tier::Machine),
    ("GET", "/fs/dirs", Tier::Machine),
    // What a composer's / and @ menus offer for a chat on this machine.
    ("GET", "/commands", Tier::Machine),
    ("GET", "/files", Tier::Machine),
    // What a reply points at on the web.
    ("GET", "/link-preview", Tier::Machine),
    ("GET", "/link-picture", Tier::Machine),
    ("GET", "/acp/harnesses", Tier::Machine),
    ("PUT", "/acp/harnesses", Tier::Machine),
    ("POST", "/harnesses/{id}/signin", Tier::Machine),
    ("GET", "/harnesses/{id}/signin", Tier::Machine),
    ("POST", "/harnesses/{id}/signin/input", Tier::Machine),
    ("POST", "/harnesses/{id}/signin/stop", Tier::Machine),
    ("GET", "/harnesses/{id}/accounts", Tier::Machine),
    ("POST", "/harnesses/{id}/accounts", Tier::Machine),
    ("PATCH", "/harnesses/{id}/accounts/{account}", Tier::Machine),
    ("POST", "/harnesses/{id}/accounts/order", Tier::Machine),
    (
        "GET",
        "/harnesses/{id}/accounts/{account}/models",
        Tier::Machine,
    ),
    (
        "POST",
        "/harnesses/{id}/accounts/{account}/remove",
        Tier::Machine,
    ),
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
    (
        "POST",
        "/harnesses/{id}/accounts/{account}/signin/{run}/input",
        Tier::Machine,
    ),
    ("POST", "/machines/{id}/harnesses", Tier::Machine),
    (
        "POST",
        "/machines/{id}/harnesses/{harness}/update",
        Tier::Machine,
    ),
    ("POST", "/harnesses/updates/check", Tier::Machine),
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
    // Model connections. Trying an address, looking for local servers, saving
    // a new server and everything about ChatGPT stay on this computer.
    ("GET", "/connections", Tier::Machine),
    ("POST", "/connections/checks", Tier::Machine),
    ("GET", "/connections/checks/{id}", Tier::Machine),
    ("PATCH", "/connections/{id}", Tier::Machine),
    ("POST", "/connections/{id}/key", Tier::Machine),
    ("DELETE", "/connections/{id}", Tier::Machine),
    ("GET", "/model-defaults", Tier::Machine),
    ("PUT", "/model-defaults", Tier::Machine),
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
    ("GET", "/plugins/{id}/voice/{kind}", Tier::Machine),
    ("POST", "/plugins/{id}/transcribe", Tier::Machine),
    ("POST", "/plugins/{id}/speak", Tier::Machine),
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
    ("GET", "/limits/rules", Tier::Machine),
    ("POST", "/limits/rules", Tier::Machine),
    ("POST", "/limits/rules/test", Tier::Machine),
    ("DELETE", "/limits/rules/{id}", Tier::Machine),
    ("POST", "/limits/rules/{id}/enabled", Tier::Machine),
    ("PUT", "/limits/switches/{app}", Tier::Machine),
    // Agent delegation and git place indicators
    ("GET", "/agents/settings", Tier::Machine),
    ("POST", "/agents/settings", Tier::Machine),
    // The apps that use this computer through rma-mcp: the user may answer
    // one from any signed-in device. Speaking for an app stays local.
    ("GET", "/mcp-apps", Tier::Machine),
    ("PUT", "/mcp-apps/{id}", Tier::Machine),
    ("DELETE", "/mcp-apps/{id}", Tier::Machine),
    ("POST", "/git/places", Tier::Machine),
    ("GET", "/git/diff", Tier::Machine),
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
    // Bot parity sub-resources (secrets, vault, callback tokens/callbacks, and webhooks stay local-only)
    ("GET", "/bots/{id}/automations", Tier::Machine),
    ("PUT", "/bots/{id}/automations", Tier::Machine),
    ("GET", "/bots/{id}/guard", Tier::Machine),
    ("PUT", "/bots/{id}/guard", Tier::Machine),
    ("GET", "/bots/{id}/questions", Tier::Machine),
    ("POST", "/bots/{id}/questions/{qid}/respond", Tier::Machine),
    ("POST", "/bots/{id}/questions/{qid}/dismiss", Tier::Machine),
    ("GET", "/bots/attention", Tier::Machine),
    ("GET", "/bots/groups", Tier::Machine),
    ("POST", "/bots/groups", Tier::Machine),
    ("DELETE", "/bots/groups/{group_id}", Tier::Machine),
    ("POST", "/bots/{id}/duplicate", Tier::Machine),
    ("GET", "/bots/{id}/preferences", Tier::Machine),
    ("POST", "/bots/{id}/preferences", Tier::Machine),
    ("POST", "/bots/{id}/reset", Tier::Machine),
    ("GET", "/bots/{id}/delegation", Tier::Machine),
    ("PUT", "/bots/{id}/delegation", Tier::Machine),
    ("POST", "/bots/test-connection", Tier::Machine),
    ("POST", "/bots/{id}/stop-handoff", Tier::Machine),
    // Routines, Goals, Check-ins, and Chief of Staff
    ("GET", "/routines", Tier::Machine),
    ("POST", "/routines", Tier::Machine),
    ("POST", "/routines/read", Tier::Machine),
    ("PATCH", "/routines/{id}", Tier::Machine),
    ("DELETE", "/routines/{id}", Tier::Machine),
    ("POST", "/routines/{id}/pause", Tier::Machine),
    ("POST", "/routines/{id}/resume", Tier::Machine),
    ("POST", "/routines/{id}/run", Tier::Machine),
    ("GET", "/routines/{id}/runs", Tier::Machine),
    ("GET", "/event-routines", Tier::Machine),
    ("POST", "/event-routines", Tier::Machine),
    ("GET", "/goals", Tier::Machine),
    ("POST", "/goals", Tier::Machine),
    ("POST", "/goals/{id}/pause", Tier::Machine),
    ("POST", "/goals/{id}/resume", Tier::Machine),
    ("POST", "/goals/{id}/complete", Tier::Machine),
    ("POST", "/goals/{id}/progress", Tier::Machine),
    ("POST", "/goals/{id}/triggers", Tier::Machine),
    ("GET", "/check-ins", Tier::Machine),
    ("POST", "/check-ins", Tier::Machine),
    ("GET", "/check-in-items", Tier::Machine),
    ("POST", "/check-in-items/{id}/dismiss", Tier::Machine),
    ("POST", "/check-in-items/{id}/feedback", Tier::Machine),
    ("GET", "/bots/{id}/check-in-note", Tier::Machine),
    ("PUT", "/bots/{id}/check-in-note", Tier::Machine),
    ("GET", "/chief-of-staff", Tier::Machine),
    ("POST", "/chief-of-staff/set-up", Tier::Machine),
    ("PUT", "/chief-of-staff/instructions", Tier::Machine),
    ("POST", "/chief-of-staff/instructions/reset", Tier::Machine),
    ("GET", "/chief-of-staff/closed-items", Tier::Machine),
    ("POST", "/chief-of-staff/sweep", Tier::Machine),
    // Reviewed Memories, Sources, and Cross-Assistant Memory Import
    ("GET", "/memories", Tier::Machine),
    ("POST", "/memories", Tier::Machine),
    ("POST", "/memories/batch-decide", Tier::Machine),
    ("PATCH", "/memories/{id}", Tier::Machine),
    ("DELETE", "/memories/{id}", Tier::Machine),
    ("GET", "/memory-sources", Tier::Machine),
    ("POST", "/memory-sources", Tier::Machine),
    ("DELETE", "/memory-sources/{id}", Tier::Machine),
    ("GET", "/memory-imports/prompt", Tier::Machine),
    ("POST", "/memory-imports", Tier::Machine),
    // Approvals, Boundaries, What-If, and Audit Trail
    ("GET", "/approvals", Tier::Machine),
    ("POST", "/approvals", Tier::Machine),
    ("POST", "/approvals/{id}/decide", Tier::Machine),
    ("GET", "/approval-preferences", Tier::Machine),
    ("PATCH", "/approval-preferences", Tier::Machine),
    ("PUT", "/approval-preferences", Tier::Machine),
    ("GET", "/conversation-grants", Tier::Machine),
    ("DELETE", "/conversation-grants/{id}", Tier::Machine),
    ("GET", "/boundaries", Tier::Machine),
    ("PUT", "/boundaries", Tier::Machine),
    ("POST", "/boundaries/translate", Tier::Machine),
    ("POST", "/boundaries/replay", Tier::Machine),
    ("POST", "/what-if/check", Tier::Machine),
    ("GET", "/what-if/explanations/{id}", Tier::Machine),
    ("GET", "/audit-events", Tier::Machine),
    ("GET", "/audit-events/export", Tier::Machine),
    // Typed Versioned Artifacts
    ("GET", "/artifacts", Tier::Machine),
    ("POST", "/artifacts", Tier::Machine),
    ("GET", "/artifacts/{id}", Tier::Machine),
    ("PATCH", "/artifacts/{id}", Tier::Machine),
    ("DELETE", "/artifacts/{id}", Tier::Machine),
    ("PUT", "/artifacts/{id}/content", Tier::Machine),
    ("POST", "/artifacts/{id}/edits", Tier::Machine),
    ("POST", "/artifacts/{id}/patches", Tier::Machine),
    ("GET", "/artifacts/{id}/versions", Tier::Machine),
    (
        "POST",
        "/artifacts/{id}/versions/{v}/restore",
        Tier::Machine,
    ),
    ("POST", "/artifacts/{id}/comment-threads", Tier::Machine),
    ("PUT", "/artifacts/{id}/sharing", Tier::Machine),
    ("GET", "/artifacts/{id}/export", Tier::Machine),
    // Teach-a-Bot Recordings and Automatic Learning
    ("GET", "/recordings", Tier::Machine),
    ("POST", "/recordings", Tier::Machine),
    ("GET", "/learning/settings", Tier::Machine),
    ("PATCH", "/learning/settings", Tier::Machine),
    ("GET", "/learning/proposals", Tier::Machine),
    ("POST", "/learning/proposals", Tier::Machine),
    ("POST", "/learning/proposals/{id}/approve", Tier::Machine),
    ("POST", "/learning/proposals/{id}/reject", Tier::Machine),
    ("POST", "/learning/runs", Tier::Machine),
    // Intent Routing and Unified Search
    ("POST", "/sessions/route", Tier::Machine),
    ("GET", "/search", Tier::Machine),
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
    // A chat that starts with what a teammate's shared chat said. It names no
    // folder and runs nothing until a message is sent to it.
    ("POST", "/sessions/from-shared", Tier::Machine),
    // Chat tier (55)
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
    ("POST", "/sessions/{id}/title/generate", Tier::Chat),
    // Letting one of the account's teams read the chat, and ending that.
    ("GET", "/sessions/{id}/share", Tier::Chat),
    ("POST", "/sessions/{id}/share", Tier::Chat),
    ("DELETE", "/sessions/{id}/share", Tier::Chat),
    // Moving a chat between the projects of the machine that runs it. The
    // Chat tier keeps it to a machine and to a synced chat that runs here;
    // the body names one of this machine's projects by id (a path never
    // parses as one), so the chat can only land in a folder this machine
    // already registered.
    ("POST", "/sessions/{id}/workspace", Tier::Chat),
    ("POST", "/sessions/{id}/app", Tier::Chat),
    ("POST", "/sessions/{id}/next-app", Tier::Chat),
    ("GET", "/sessions/{id}/limit", Tier::Chat),
    ("POST", "/sessions/{id}/limit", Tier::Chat),
    ("POST", "/sessions/{id}/app/with-app-account", Tier::Chat),
    (
        "POST",
        "/sessions/{id}/next-app/with-app-account",
        Tier::Chat,
    ),
    ("POST", "/sessions/{id}/team/stop", Tier::Chat),
    ("GET", "/sessions/{id}/snapshots", Tier::Chat),
    ("POST", "/sessions/{id}/turns/{turn_id}/revert", Tier::Chat),
    ("POST", "/sessions/{id}/fork", Tier::Chat),
    // To another of the owner's machines.
    ("POST", "/sessions/{id}/move/look", Tier::Chat),
    ("POST", "/sessions/{id}/move", Tier::Chat),
    ("GET", "/sessions/{id}/move", Tier::Chat),
    ("DELETE", "/sessions/{id}/move", Tier::Chat),
    ("POST", "/sessions/{id}/move/stay", Tier::Chat),
    // What a worker's lead on another machine has it do.
    ("POST", "/sessions/{id}/as-lead", Tier::Chat),
    // A chat's own git, where the chat runs.
    ("GET", "/sessions/{id}/git", Tier::Chat),
    // A file of the chat's folder, for the preview its link opens.
    ("GET", "/sessions/{id}/file", Tier::Chat),
    ("GET", "/sessions/{id}/git/diff", Tier::Chat),
    ("POST", "/sessions/{id}/git/commit", Tier::Chat),
    ("POST", "/sessions/{id}/git/push", Tier::Chat),
    ("POST", "/sessions/{id}/git/pr", Tier::Chat),
    ("POST", "/sessions/{id}/git/worktree/remove", Tier::Chat),
    ("POST", "/sessions/{id}/wake", Tier::Chat),
    ("GET", "/sessions/{id}/recovery", Tier::Chat),
    ("GET", "/sessions/{id}/history", Tier::Chat),
    // Sizes and part names. Only the chat's own computer reports them.
    ("GET", "/sessions/{id}/added-context", Tier::Chat),
    // The App's own context figures, and when it summarizes.
    ("GET", "/sessions/{id}/context", Tier::Chat),
    ("POST", "/sessions/{id}/context", Tier::Chat),
    // The commands the App has running, and the stop of one.
    ("GET", "/sessions/{id}/tasks", Tier::Chat),
    ("POST", "/sessions/{id}/tasks/{task}/stop", Tier::Chat),
    ("PATCH", "/sessions/{id}/bot", Tier::Chat),
    ("POST", "/sessions/{id}/carry-on", Tier::Chat),
    ("POST", "/sessions/{id}/members", Tier::Chat),
    ("DELETE", "/sessions/{id}/members/{bot_id}", Tier::Chat),
    ("POST", "/decisions/{id}/answer", Tier::Chat),
    // Read tier (1)
    // A synced chat's pictures, for the devices that show it.
    ("GET", "/sessions/{id}/blobs/{sha}", Tier::Read),
    // Machine MCP tier (3)
    ("POST", "/machine-mcp/describe", Tier::MachineMcp),
    ("POST", "/machine-mcp/call", Tier::MachineMcp),
    ("POST", "/machine-mcp/cancel", Tier::MachineMcp),
];

/// What another device is told of a route that is not in [`PEER_ROUTES`].
pub(crate) const NOT_FOR_PEERS: &str = "not available to your other devices";

/// Why `peer` may not drive this computer, or none when it may.
pub(crate) fn not_driven_by(
    app: &App,
    peer: Option<&openremote_core::DeviceId>,
) -> Option<(StatusCode, Value)> {
    // A desktop that isn't a machine only ever syncs; nobody else drives it.
    if !app.cloud.mesh().is_some_and(|m| m.kind() == "machine") {
        return Some((
            StatusCode::CONFLICT,
            json!({"error": "this computer isn't a machine", "code": "not_a_machine"}),
        ));
    }
    // Per-device remote-control consent policy: a machine can disable remote
    // control globally, allowlist specific peer devices, or deny specific peers.
    let allowed = peer.is_none_or(|peer| {
        crate::supervisor::lock_recovering(&app.store)
            .trust_policy()
            .peer_may_drive(peer)
    });
    (!allowed).then(|| {
        (
            StatusCode::FORBIDDEN,
            json!({"error": "this computer has not consented to remote control from that device"}),
        )
    })
}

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
        return error(StatusCode::FORBIDDEN, NOT_FOR_PEERS);
    };
    if *tier == Tier::Sync {
        return next.run(request).await;
    }
    if *tier == Tier::MachineMcp {
        let origin = request.extensions().get::<crate::host::PeerOrigin>();
        return match crate::features::machine_mcp::peer::refusal(&app, origin) {
            Some(refusal) => refusal.into_response(),
            None => next.run(request).await,
        };
    }
    if *tier == Tier::Read {
        if !synced_here(&app, request.uri().path(), path) {
            return error(StatusCode::NOT_FOUND, "no such chat here");
        }
        return next.run(request).await;
    }
    let origin = request.extensions().get::<crate::host::PeerOrigin>();
    if let Some((status, why)) = not_driven_by(&app, origin.map(|o| &o.0.device_id)) {
        return (status, Json(why)).into_response();
    }
    // Private chats are invisible to peers: the same answer as none.
    if *tier == Tier::Chat && !synced_here(&app, request.uri().path(), path) {
        return error(StatusCode::NOT_FOUND, "no such chat here");
    }
    // What a plugin answers is its own, in its own words.
    if *tier == Tier::Machine && !path.starts_with("/plugins") {
        let in_words = NAME_CHATS_IN_WORDS.contains(&path);
        return without_private_chats(&app, in_words, next.run(request).await).await;
    }
    next.run(request).await
}

/// The routes that read what RMA itself wrote down (its logs, the cards of
/// calls and questions, what became of a request): their words name chats too.
const NAME_CHATS_IN_WORDS: &[&str] = &[
    "/bots/{id}/activity",
    "/bots/{id}/questions",
    "/bots/{id}/questions/{qid}/respond",
    "/bots/{id}/questions/{qid}/dismiss",
    "/bots/attention",
    "/approvals",
    "/approvals/{id}/decide",
    "/audit-events",
    "/audit-events/export",
    "/what-if/explanations/{id}",
    "/boundaries/replay",
    "/receipts/{request_id}",
    "/machine/log",
];

/// What an id a peer would read is, to that peer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    /// A synced chat that runs here.
    Shown,
    /// A chat that never leaves this computer.
    Private,
    /// A chat's id could look like this, but it is none a peer finds here: a
    /// deleted chat, or something else altogether.
    Unknown,
    /// Not of an id's form.
    Other,
}

/// What a peer reads of this computer, without the chats it may not know of.
/// A bot's question, an approval, an automation's run names the chat it is
/// from, private or not. `in_words`: the text names chats as well.
async fn without_private_chats(app: &App, in_words: bool, response: Response) -> Response {
    let kind = response.headers().get(header::CONTENT_TYPE);
    let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let is_json = kind.starts_with("application/json");
    if !is_json && !(in_words && kind.starts_with("text/csv")) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "the answer was cut off");
    };
    let Ok(text) = String::from_utf8(bytes.to_vec()) else {
        return Response::from_parts(parts, axum::body::Body::from(bytes));
    };
    let text = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let chat = |id: &str| match SessionId::parse(id) {
            None => Named::Other,
            Some(id) => match store.session(&id) {
                Ok(s) if s.executor.is_none() => Named::Private,
                Ok(s) if store.executes_here(s) => Named::Shown,
                _ => Named::Unknown,
            },
        };
        if is_json {
            let Ok(mut answer) = serde_json::from_str::<Value>(&text) else {
                return Response::from_parts(parts, axum::body::Body::from(bytes));
            };
            if is_private(&answer, &chat) {
                // The chat itself: that it was made is all a peer learns.
                answer = json!({});
            }
            hide_chats(&mut answer, in_words, &chat);
            answer.to_string()
        } else {
            without_ids(&text, &|id: &str| chat(id) == Named::Private)
        }
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::Body::from(text))
}

/// The text with "private" for every id in it that is `private`.
fn without_ids(text: &str, private: &impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut from, mut at) = (0, 0);
    while let Some(dash) = text[at..].find('-').map(|found| at + found) {
        // An id is 36 long, and its first dash comes after eight.
        let start = dash.checked_sub(8).filter(|start| *start >= from);
        match start.filter(|s| text.get(*s..*s + 36).is_some_and(private)) {
            Some(start) => {
                out.push_str(&text[from..start]);
                out.push_str("private");
                from = start + 36;
                at = from;
            }
            None => at = dash + 1,
        }
    }
    out.push_str(&text[from..]);
    out
}

/// Take the chats a peer may not know of out of an answer. A private chat's
/// id is known by what it is, so it goes from any field, list or key, and a
/// private chat's own record goes whole. The id of a chat that is no longer
/// here is known only by the name of its field. A document's `content` stays
/// as it was written.
fn hide_chats(value: &mut Value, in_words: bool, chat: &impl Fn(&str) -> Named) {
    let unknown = |value: &Value| value.as_str().is_some_and(|id| chat(id) == Named::Unknown);
    match value {
        Value::Object(fields) => {
            fields.retain(|name, value| {
                if name == "content" {
                    return true;
                }
                if names_a_chat(name) {
                    if let Value::Array(items) = value {
                        items.retain(|item| !unknown(item));
                    } else if unknown(value) {
                        return false;
                    }
                }
                chat(name) != Named::Private && !is_private(value, chat)
            });
            for (name, value) in fields.iter_mut().filter(|(name, _)| *name != "content") {
                // Why something failed is in RMA's words on every route.
                let in_words = in_words || name == "error" || name == "last_error";
                hide_chats(value, in_words, chat);
            }
        }
        Value::Array(items) => {
            items.retain(|item| !is_private(item, chat));
            for item in items {
                hide_chats(item, in_words, chat);
            }
        }
        Value::String(text) if in_words => {
            *text = without_ids(text, &|id: &str| chat(id) == Named::Private);
        }
        _ => {}
    }
}

/// Whether this is a private chat's id, or its record.
fn is_private(value: &Value, chat: &impl Fn(&str) -> Named) -> bool {
    let id = value.as_str().or_else(|| value.get("id")?.as_str());
    id.is_some_and(|id| chat(id) == Named::Private)
}

/// Whether a field of this name holds a chat's id, or a list of them:
/// `session_id`, `last_chat`, `mentioned_chats`.
fn names_a_chat(field: &str) -> bool {
    let one = field.strip_suffix('s').unwrap_or(field);
    let one = one.strip_suffix("_id").unwrap_or(one);
    matches!(one.rsplit('_').next(), Some("chat" | "session"))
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
        .route(
            "/integration-mode",
            get(get_integration_mode).put(put_integration_mode),
        )
        .route(
            "/agent-context",
            get(get_agent_context).put(put_agent_context),
        )
        .route("/app-usage", get(app_usage))
        .route("/fs/dirs", get(fs_dirs))
        .route("/commands", get(get_commands))
        .route("/files", get(get_files))
        .route("/sessions/{id}/mentions/{chat}", get(get_mentioned_chat))
        .route("/sessions/{id}/tools/gates", get(get_tool_gates))
        .route(
            "/acp/harnesses",
            get(get_acp_harnesses).put(put_acp_harnesses),
        )
        .route("/sessions/{id}/bots/tools", get(get_session_bot_tools))
        .route("/sessions/{id}/bots/call", post(call_session_bot_tool))
        .route("/sessions/{id}/show/call", post(show))
        .route("/sessions/{id}/file", get(session_file))
        .route("/link-preview", get(link_preview))
        .route("/link-picture", get(link_picture))
        .route("/diagnostics", get(get_diagnostics))
        .route("/state/backup", post(post_state_backup))
        .route("/sessions/{id}/title", post(post_title))
        .route("/sessions/{id}/title/generate", post(post_new_title))
        .route("/sync/summary", get(sync_summary))
        .route("/sync/sessions/{id}/events", get(sync_range))
        .route("/harnesses/{id}/models", get(harness_models))
        .route("/harnesses/check", post(check_harnesses))
        .route(
            "/harnesses/{id}/catalog/refresh",
            post(refresh_harness_catalog),
        )
        .route(
            "/harnesses/{id}/settings",
            get(get_harness_settings).put(put_harness_settings),
        )
        .route(
            "/harnesses/{id}/preferences",
            patch(patch_harness_preferences),
        )
        .route(
            "/harnesses/{id}/provider-auth",
            post(post_harness_provider_auth),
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
        .route("/harnesses/{id}/accounts/order", post(reorder_app_accounts))
        .route(
            "/harnesses/{id}/accounts/{account}/remove",
            post(remove_app_account),
        )
        .route(
            "/harnesses/{id}/accounts/{account}/models",
            get(app_account_models),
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
        .route(
            "/harnesses/{id}/accounts/{account}/signin/{run}/input",
            post(app_account_sign_in_input),
        )
        .route(
            "/harnesses/{id}/accounts/{account}/key",
            axum::routing::put(put_app_account_key),
        )
        .route("/machines", get(list_machines).post(create_machine))
        .route("/machines/{id}", get(get_machine).delete(remove_machine))
        .route("/machines/{id}/harnesses", post(install_harness))
        .route(
            "/machines/{id}/harnesses/{harness}/update",
            post(update_harness),
        )
        .route("/harnesses/updates/check", post(check_app_updates))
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
        .route("/limits/rules", get(limit_rules).post(save_limit_rule))
        .route("/limits/rules/test", post(test_limit_rule))
        .route(
            "/limits/rules/{id}",
            axum::routing::delete(remove_limit_rule),
        )
        .route("/limits/rules/{id}/enabled", post(set_limit_rule_enabled))
        .route(
            "/limits/switches/{app}",
            axum::routing::put(put_limit_switch),
        )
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
        .route("/sessions/route", post(route_session_bot))
        .route("/search", get(unified_search))
        .route(
            "/assistant-imports",
            post(post_assistant_imports)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/sessions/{id}", get(get_session).delete(delete_session))
        .route(
            "/sessions/{id}/bot",
            axum::routing::patch(patch_session_bot),
        )
        .route("/sessions/{id}/carry-on", post(post_session_carry_on))
        .route("/sessions/{id}/members", post(post_session_member))
        .route(
            "/sessions/{id}/members/{bot_id}",
            axum::routing::delete(delete_session_member),
        )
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
        .route("/sessions/{id}/next-app", post(post_session_next_app))
        .route(
            "/sessions/{id}/limit",
            get(session_limit).post(post_session_limit),
        )
        .route(
            "/sessions/{id}/app/with-app-account",
            post(post_session_account_app),
        )
        .route(
            "/sessions/{id}/next-app/with-app-account",
            post(post_session_next_account_app),
        )
        .route("/sessions/{id}/interrupt", post(post_interrupt))
        .route("/sessions/{id}/stop", post(post_stop))
        .route("/sessions/{id}/resume", post(post_resume))
        .route("/sessions/{id}/sync", post(post_sync))
        .route("/decisions/{id}/answer", post(post_answer))
        .route("/receipts/{request_id}", get(get_receipt))
        .merge(crate::plugin_runtime::global::peer_routes())
        .merge(crate::models::routes::routes())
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

#[derive(Deserialize)]
struct AppUsageQuery {
    #[serde(default)]
    refresh: bool,
}

async fn app_usage(
    State(app): State<Arc<App>>,
    peer: Option<Extension<PeerRequest>>,
    Query(query): Query<AppUsageQuery>,
) -> Response {
    let usage = app.supervisor.app_usage(peer.is_none(), query.refresh);
    Json(usage.await).into_response()
}

async fn capabilities(
    State(app): State<Arc<App>>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    app.supervisor.look_for_new_apps();
    let integration_level = app.supervisor.integration_level();
    let mut harnesses = json!(app.supervisor.harnesses());
    advertise_sign_in_methods(&mut harnesses, peer.is_none());
    Json(json!({
        "daemon": env!("CARGO_PKG_VERSION"),
        "harnesses": harnesses,
        "chat_app_switch": integration_level.allows_app_switch(),
        // A chat keeps an App or model picked during a reply for its next message.
        "chat_next_app": true,
        // App switches, bots and automations take an `app_account_id`.
        "app_account_choice": true,
        "integration_level": integration_level,
        // The / menu's lists changed when this moves (composer.rs).
        "commands_rev": app.supervisor.commands_rev(),
        "plugins_rev": app.supervisor.plugins_rev(),
    }))
    .into_response()
}

/// Ask every App about itself again: the user signed in to one, or changed its
/// setup, outside RMA. The answer is in the next `/capabilities`.
async fn check_harnesses(State(app): State<Arc<App>>) -> StatusCode {
    app.supervisor.check_apps().await;
    StatusCode::NO_CONTENT
}

fn advertise_sign_in_methods(harnesses: &mut Value, allow_browser: bool) {
    for row in harnesses.as_array_mut().into_iter().flatten() {
        if row["id"] == "codex" && row["available"] == true {
            // The managed-account probe checks for the CLI's --device-auth flag.
            let mut methods = Vec::new();
            if row["app_accounts_supported"] == true {
                methods.push(CodexSignInMethod::DeviceCode);
            }
            if allow_browser {
                methods.push(CodexSignInMethod::BrowserOauth);
                if row["app_accounts_supported"] == true && desktop_plan_supported() {
                    methods.push(CodexSignInMethod::ChatgptPlan);
                }
            }
            row["sign_in_methods"] = json!(methods);
        }
    }
}

fn desktop_plan_supported() -> bool {
    cfg!(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux"
    ))
}

#[derive(Deserialize)]
struct IntegrationModeBody {
    integration_level: openremote_core::IntegrationLevel,
}

async fn get_integration_mode(State(app): State<Arc<App>>) -> Response {
    let level = app.supervisor.integration_level();
    Json(json!({
        "integration_level": level,
        "chat_app_switch": level.allows_app_switch(),
    }))
    .into_response()
}

async fn put_integration_mode(
    State(app): State<Arc<App>>,
    Json(body): Json<IntegrationModeBody>,
) -> Response {
    match app.supervisor.set_integration_level(body.integration_level) {
        Ok(level) => Json(json!({
            "integration_level": level,
            "chat_app_switch": level.allows_app_switch(),
        }))
        .into_response(),
        Err(err) => supervisor_error(err),
    }
}

/// The whole of `AgentContext`: a console says all three, so one it does not
/// know of is never changed behind the user's back.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentContextBody {
    tab_notes: bool,
    plugin_instructions: bool,
    add_servers: bool,
}

fn agent_context_view(app: &App) -> Response {
    Json(json!({
        "current": app.supervisor.agent_context(),
        "defaults": openremote_core::AgentContext::default(),
    }))
    .into_response()
}

async fn get_agent_context(State(app): State<Arc<App>>) -> Response {
    agent_context_view(&app)
}

async fn put_agent_context(
    State(app): State<Arc<App>>,
    Json(body): Json<AgentContextBody>,
) -> Response {
    let value = openremote_core::AgentContext {
        tab_notes: body.tab_notes,
        plugin_instructions: body.plugin_instructions,
        add_servers: body.add_servers,
    };
    match app.supervisor.set_agent_context(value) {
        Ok(()) => agent_context_view(&app),
        Err(err) => supervisor_error(err),
    }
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

/// What a chat goes on with after the running reply. No App forgets the pick.
#[derive(Deserialize)]
struct NextAppBody {
    request_id: String,
    #[serde(default)]
    harness: Option<String>,
    #[serde(default)]
    endpoint_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    app_account_id: Option<String>,
}

fn given(word: Option<String>) -> Option<String> {
    word.filter(|word| !word.trim().is_empty())
}

/// Refuses another device that puts a chat on a ChatGPT plan, in the words for
/// one that is not here: the plan is for the person at this computer to spend.
fn plan_for_peer(app: &App, source: Option<&str>, account: Option<&str>) -> Option<Response> {
    let plan = |id: Option<&str>| id.is_some_and(|id| app.supervisor.names_plan(id));
    if plan(source) {
        return Some(error(StatusCode::NOT_FOUND, "No such model connection."));
    }
    plan(account).then(|| {
        error(
            StatusCode::CONFLICT,
            "That App account is not on this machine. Choose another one.",
        )
    })
}

/// Older daemons drop an account they do not know of and would go on with the
/// existing sign-in, so a switch to an account has its own route there too.
async fn post_session_next_account_app(
    state: State<Arc<App>>,
    id: AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(mut body): Json<NextAppBody>,
) -> Response {
    body.app_account_id = given(body.app_account_id);
    if body.app_account_id.is_none() {
        return error(StatusCode::BAD_REQUEST, "choose an App account");
    }
    post_session_next_app(state, id, peer, Json(body)).await
}

async fn post_session_next_app(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<NextAppBody>,
) -> Response {
    if peer.is_some() {
        // A chat already on the plan may keep it and change its model.
        let kept = SessionId::parse(&id)
            .and_then(|id| app.supervisor.session(&id).ok())
            .filter(|chat| body.harness.as_deref() == Some(chat.harness.as_str()))
            .and_then(|chat| chat.endpoint_id);
        let source = body
            .endpoint_id
            .as_deref()
            .filter(|source| kept.as_deref() != Some(*source));
        if let Some(refused) = plan_for_peer(&app, source, body.app_account_id.as_deref()) {
            return refused;
        }
    }
    let payload_hash = crate::receipts::hash_payload(
        &serde_json::to_vec(&(
            "next_app",
            &body.harness,
            &body.endpoint_id,
            &body.model,
            &body.app_account_id,
        ))
        .expect("string tuple serializes"),
    );
    let next = given(body.harness).map(|harness| openremote_core::NextApp {
        harness,
        endpoint_id: given(body.endpoint_id),
        model: given(body.model),
        app_account_id: given(body.app_account_id),
    });
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            let session = sup.set_next_app(&sid, next).await?;
            Ok(serde_json::to_value(session).unwrap_or(Value::Null))
        },
    )
    .await
}

#[derive(Deserialize)]
struct SessionAppBody {
    request_id: String,
    expected_harness: String,
    harness: String,
    /// The added account to go on with. None is the App's existing sign-in.
    #[serde(default)]
    app_account_id: Option<String>,
}

async fn post_session_account_app(
    state: State<Arc<App>>,
    id: AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(mut body): Json<SessionAppBody>,
) -> Response {
    body.app_account_id = given(body.app_account_id);
    if body.app_account_id.is_none() {
        return error(StatusCode::BAD_REQUEST, "choose an App account");
    }
    post_session_app(state, id, peer, Json(body)).await
}

async fn post_session_app(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SessionAppBody>,
) -> Response {
    if peer.is_some() {
        if let Some(refused) = plan_for_peer(&app, None, body.app_account_id.as_deref()) {
            return refused;
        }
    }
    let payload_hash = crate::receipts::hash_payload(
        &serde_json::to_vec(&(
            "switch_app",
            &body.expected_harness,
            &body.harness,
            &body.app_account_id,
        ))
        .expect("string tuple serializes"),
    );
    let account = given(body.app_account_id);
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(payload_hash),
        |sid| async move {
            // This is the newer pick.
            sup.set_next_app(&sid, None).await?;
            let session = sup
                .switch_harness(
                    &sid,
                    &body.expected_harness,
                    &body.harness,
                    account.as_deref(),
                )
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
    method: Option<CodexSignInMethod>,
    run_id: Option<String>,
}

fn sign_in_method(
    id: &str,
    method: Option<CodexSignInMethod>,
    allow_browser: bool,
) -> Result<Option<CodexSignInMethod>, (StatusCode, &'static str)> {
    if id != "codex" {
        return if method.is_some() {
            Err((
                StatusCode::BAD_REQUEST,
                "Sign-in methods are only available for Codex.",
            ))
        } else {
            Ok(None)
        };
    }
    let method = method.unwrap_or(CodexSignInMethod::DeviceCode);
    if method == CodexSignInMethod::ChatgptPlan && (!allow_browser || !desktop_plan_supported()) {
        Err((
            StatusCode::FORBIDDEN,
            "Connect your ChatGPT plan on the machine running Codex.",
        ))
    } else if method == CodexSignInMethod::BrowserOauth && !allow_browser {
        Err((
            StatusCode::FORBIDDEN,
            "Browser sign-in must start on the machine running Codex. Use a device code here.",
        ))
    } else {
        Ok(Some(method))
    }
}

#[test]
fn signin_method_defaults_and_peer_policy() {
    assert_eq!(
        sign_in_method("codex", None, false),
        Ok(Some(CodexSignInMethod::DeviceCode))
    );
    assert_eq!(sign_in_method("claude", None, false), Ok(None));
    assert_eq!(
        sign_in_method("codex", Some(CodexSignInMethod::BrowserOauth), true),
        Ok(Some(CodexSignInMethod::BrowserOauth))
    );
    assert_eq!(
        sign_in_method("codex", Some(CodexSignInMethod::BrowserOauth), false)
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        sign_in_method("claude", Some(CodexSignInMethod::DeviceCode), true)
            .unwrap_err()
            .0,
        StatusCode::BAD_REQUEST
    );
}

/// Start the harness's own login command, relayed. The CLI's words arrive
/// through the view; a human's answers ride `/signin/input`. The receipt
/// contract dedups the start itself - the relay continues after it.
async fn start_sign_in(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SignInBody>,
) -> Response {
    let method = match sign_in_method(&id, body.method, peer.is_none()) {
        Ok(method) => method,
        Err((status, text)) => return error(status, text),
    };
    if method == Some(CodexSignInMethod::ChatgptPlan) {
        return error(
            StatusCode::BAD_REQUEST,
            "Use a named App account to connect a ChatGPT plan.",
        );
    }
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app
        .supervisor
        .start_sign_in(&id, method, &body.request_id)
        .await
    {
        Ok(mut view) => {
            // Codex links and challenges are only available on the live poll,
            // not persisted in the general receipt table.
            if view.method.is_some() {
                view.lines.clear();
            }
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
async fn sign_in_view(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    match app
        .supervisor
        .sign_in_view(&id)
        .filter(|v| v.visible_to(peer.is_none()))
    {
        Some(mut view) => {
            // This page returns to a server on this machine only.
            if peer.is_some() {
                view.page = None;
                view.takes_key = false;
            }
            Json(view).into_response()
        }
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
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SignInInputBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app
        .supervisor
        .feed_sign_in(&id, &body.text, peer.is_none())
        .await
    {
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
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SignInBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    app.supervisor
        .stop_sign_in(&id, peer.is_none(), body.run_id.as_deref());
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

// ---- Per-App native settings ----

fn settings_error_response(err: crate::app_settings::SettingsError) -> Response {
    use crate::app_settings::SettingsError;
    let status = match &err {
        SettingsError::Unsupported(_) | SettingsError::Invalid(_) => StatusCode::BAD_REQUEST,
        SettingsError::Conflict(_) => StatusCode::CONFLICT,
        SettingsError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, &err.to_string())
}

async fn settings_saved(
    app: &App,
    request_id: Option<String>,
    view: &crate::app_settings::AppSettingsView,
) -> Response {
    app.supervisor.refresh_registry().await;
    let Some(request_id) = request_id else {
        return Json(view).into_response();
    };
    let receipt = Receipt {
        request_id,
        session_id: None,
        status: ReceiptStatus::Completed,
        result: Some(serde_json::to_value(view).unwrap_or(Value::Null)),
        error: None,
        updated_at: openremote_core::now_ms(),
    };
    app.supervisor.record_receipt(receipt.clone());
    Json(crate::app_settings::SavedReceipt::new(receipt, view)).into_response()
}

async fn get_harness_settings(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    app.supervisor.app_confirmed(&id).await;
    let freehand = app.supervisor.freehand_target();
    let opencode = app.supervisor.opencode_resolution();
    match crate::app_settings::read_settings(&id, freehand.as_ref(), opencode.as_ref()).await {
        Ok(view) => Json(view).into_response(),
        Err(err) => settings_error_response(err),
    }
}

async fn put_harness_settings(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<crate::app_settings::SaveAppSettingsRequest>,
) -> Response {
    let req_id = body.request_id.clone();
    if let Some(ref rid) = req_id {
        if let Some(receipt) = app.supervisor.receipt(rid) {
            return receipt_response(&receipt);
        }
    }
    app.supervisor.app_confirmed(&id).await;
    let freehand = app.supervisor.freehand_target();
    let opencode = app.supervisor.opencode_resolution();
    match crate::app_settings::write_settings(&id, freehand.as_ref(), opencode.as_ref(), body).await
    {
        Ok(view) => settings_saved(&app, req_id, &view).await,
        Err(err) => settings_error_response(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HarnessPreferences {
    prompt_suggestions: bool,
}

/// What the user wants of an App in RMA only: its own files stay as they are.
/// `/capabilities` says what is chosen.
async fn patch_harness_preferences(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<HarnessPreferences>,
) -> Response {
    match app
        .supervisor
        .set_prompt_suggestions(&id, body.prompt_suggestions)
        .await
    {
        Ok(()) => Json(json!({ "prompt_suggestions": body.prompt_suggestions })).into_response(),
        Err(err) => error(StatusCode::BAD_REQUEST, &err.to_string()),
    }
}

async fn post_harness_provider_auth(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<crate::app_settings::ProviderAuthRequest>,
) -> Response {
    let req_id = body.request_id.clone();
    if let Some(ref rid) = req_id {
        if let Some(receipt) = app.supervisor.receipt(rid) {
            return receipt_response(&receipt);
        }
    }
    app.supervisor.app_confirmed(&id).await;
    let freehand = app.supervisor.freehand_target();
    let opencode = app.supervisor.opencode_resolution();
    match crate::app_settings::mutate_provider_auth(&id, freehand.as_ref(), opencode.as_ref(), body)
        .await
    {
        Ok(view) => settings_saved(&app, req_id, &view).await,
        Err(err) => settings_error_response(err),
    }
}

// ---- App accounts ----

async fn list_app_accounts(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    match app.supervisor.app_accounts(&id) {
        Ok(mut accounts) => {
            if peer.is_some() {
                accounts.retain(|account| account.auth_kind.is_none());
            }
            // What this machine can do with them: a console may be newer.
            Json(json!({ "accounts": accounts, "actions": ["delete", "reorder"] })).into_response()
        }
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
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<CreateAppAccountBody>,
) -> Response {
    app_account_mutation(&app, body.request_id, || {
        app.supervisor
            .account_name_free(&id, None, Some(&body.label), peer.is_some())?;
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
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<UpdateAppAccountBody>,
) -> Response {
    let name_free = || {
        app.supervisor
            .account_name_free(&id, Some(&account), body.label.as_deref(), peer.is_some())
    };
    if id == "codex" && app.supervisor.is_plan_account(&account) {
        if peer.is_some() {
            return error(StatusCode::NOT_FOUND, "App account does not exist.");
        }
        if body.disconnect {
            if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
                return receipt_response(&receipt);
            }
            if let Err(err) = name_free() {
                return supervisor_error(err);
            }
            let result = app
                .supervisor
                .disconnect_plan_account(&account, body.label.as_deref())
                .await;
            if result.is_ok() {
                crate::models::routes::plan_disconnected(&app, &account);
            }
            return app_account_mutation(&app, body.request_id, || result);
        }
    }
    if body.disconnect {
        if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
            return receipt_response(&receipt);
        }
        if let Err(err) = name_free() {
            return supervisor_error(err);
        }
        let result = app
            .supervisor
            .disconnect_app_account(&id, &account, body.label.as_deref())
            .await;
        return app_account_mutation(&app, body.request_id, || result);
    }
    app_account_mutation(&app, body.request_id, || {
        name_free()?;
        app.supervisor
            .rename_app_account(&id, &account, body.label.as_deref())
    })
}

#[derive(Deserialize)]
struct ReorderAppAccountsBody {
    request_id: String,
    /// Account IDs, first to last. One that is left out keeps its place.
    accounts: Vec<String>,
}

async fn reorder_app_accounts(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<ReorderAppAccountsBody>,
) -> Response {
    app_account_mutation(&app, body.request_id, || {
        let mut accounts = app.supervisor.reorder_app_accounts(&id, &body.accounts)?;
        if peer.is_some() {
            accounts.retain(|account| account.auth_kind.is_none());
        }
        Ok(accounts)
    })
}

#[derive(Deserialize)]
struct RemoveAppAccountBody {
    request_id: String,
}

/// Deletes an App account and its sign-in. Its chats stay readable.
async fn remove_app_account(
    State(app): State<Arc<App>>,
    AxumPath((id, account)): AxumPath<(String, String)>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<RemoveAppAccountBody>,
) -> Response {
    if peer.is_some() && app.supervisor.is_plan_account(&account) {
        return error(StatusCode::NOT_FOUND, "App account does not exist.");
    }
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let result = app.supervisor.delete_app_account(&id, &account).await;
    app_account_mutation(&app, body.request_id, || result)
}

/// The models of one account. A ChatGPT plan is this computer's alone.
async fn app_account_models(
    State(app): State<Arc<App>>,
    AxumPath((id, account)): AxumPath<(String, String)>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    if peer.is_some() && app.supervisor.is_plan_account(&account) {
        return error(StatusCode::NOT_FOUND, "App account does not exist.");
    }
    match app.supervisor.account_models(&id, &account).await {
        Ok(models) => Json(models).into_response(),
        Err(err) => supervisor_error(err),
    }
}

fn app_account_mutation<T: serde::Serialize>(
    app: &App,
    request_id: String,
    perform: impl FnOnce() -> Result<T, SupervisorError>,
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
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SignInBody>,
) -> Response {
    let method = match sign_in_method(&id, body.method, peer.is_none()) {
        Ok(method) => method,
        Err((status, text)) => return error(status, text),
    };
    match app.supervisor.start_app_account_sign_in(
        &id,
        &account,
        body.request_id,
        method,
        peer.is_none(),
    ) {
        Ok(view) => Json(view).into_response(),
        Err(err) => supervisor_error(err),
    }
}

async fn app_account_sign_in(
    State(app): State<Arc<App>>,
    AxumPath((id, account, run)): AxumPath<(String, String, String)>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    account_sign_in_response(&app, &id, &account, &run, false, peer.is_none())
}

async fn stop_app_account_sign_in(
    State(app): State<Arc<App>>,
    AxumPath((id, account, run)): AxumPath<(String, String, String)>,
    peer: Option<Extension<PeerRequest>>,
) -> Response {
    account_sign_in_response(&app, &id, &account, &run, true, peer.is_none())
}

#[derive(Deserialize)]
struct AccountInputBody {
    request_id: String,
    line: String,
}

/// Hands a pasted code to the App's login, or the address its page ended on.
/// The receipt only says that a line was delivered.
async fn app_account_sign_in_input(
    State(app): State<Arc<App>>,
    AxumPath((id, account, run)): AxumPath<(String, String, String)>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<AccountInputBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let fed = app
        .supervisor
        .feed_app_account_sign_in(&id, &account, &run, &body.line, peer.is_none())
        .await;
    app_account_mutation(&app, body.request_id, || {
        fed.map(|()| json!({ "delivered": true }))
    })
}

#[derive(Deserialize)]
struct AccountKeyBody {
    request_id: String,
    key: String,
    extra: Option<String>,
}

/// Saves the key an account runs on. For this machine's own console only: no
/// peer route leads here. The receipt holds the account's row.
async fn put_app_account_key(
    State(app): State<Arc<App>>,
    AxumPath((id, account)): AxumPath<(String, String)>,
    Json(body): Json<AccountKeyBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let result = app
        .supervisor
        .save_app_account_key(&id, &account, &body.key, body.extra.as_deref())
        .await;
    app_account_mutation(&app, body.request_id, || result)
}

fn account_sign_in_response(
    app: &App,
    id: &str,
    account: &str,
    run: &str,
    stop: bool,
    allow_browser: bool,
) -> Response {
    match app
        .supervisor
        .app_account_sign_in(id, account, run, stop, allow_browser)
    {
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
    peer_request: Option<Extension<PeerRequest>>,
) -> Response {
    let mut views = serde_json::to_value(app.supervisor.machines()).unwrap_or(Value::Null);
    for view in views.as_array_mut().into_iter().flatten() {
        if peer.is_some() {
            for_peer(&app, view);
        }
        if view["machine"]["this_machine"] == true {
            advertise_sign_in_methods(&mut view["harnesses"], peer_request.is_none());
        }
    }
    Json(views).into_response()
}

async fn get_machine(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    peer_request: Option<Extension<PeerRequest>>,
) -> Response {
    match MachineId::parse(&id) {
        Some(id) => match app.supervisor.machine(&id) {
            Ok(view) => {
                let mut view = serde_json::to_value(view).unwrap_or(Value::Null);
                if peer.is_some() {
                    for_peer(&app, &mut view);
                }
                if view["machine"]["this_machine"] == true {
                    advertise_sign_in_methods(&mut view["harnesses"], peer_request.is_none());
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

#[derive(Deserialize)]
struct UpdateHarnessBody {
    request_id: String,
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
pub(crate) type PluginFailure = (StatusCode, String);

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
pub(crate) fn builtin_ids(app: &App) -> Vec<String> {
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
    let global_pending: Vec<_> = global_pending
        .into_iter()
        .filter(|p| !crate::plugin_runtime::updates::applies_itself(&app, p))
        .collect();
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
pub(crate) enum Resolved {
    Fetch(Box<crate::plugins::StageRequest>),
    NeedsCommand(Value),
}

/// A direct source stages as it is; a marketplace entry through its
/// catalog, as the entry names it.
pub(crate) fn resolve_stage(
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

/// A marketplace install this computer's policy refuses: it names no
/// SHA-256 to check the plugin against.
pub(crate) fn unpinned(app: &App, request: &crate::plugins::StageRequest) -> bool {
    if !matches!(
        request.recorded,
        openremote_core::PluginSource::Marketplace { .. }
    ) || !crate::supervisor::lock_recovering(&app.store)
        .trust_policy()
        .require_plugin_sha256
    {
        return false;
    }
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
    !has_archive_pin && !has_content_pin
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
            if unpinned(&app, &request) {
                return Err((
                    StatusCode::FORBIDDEN,
                    "this computer requires SHA-256 pinning for marketplace plugins".to_string(),
                ));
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
            let new_hooks: Vec<String> = match &installed {
                Some(have) => manifest
                    .contributes
                    .hooks
                    .iter()
                    .filter(|h| !have.contributes.hooks.contains(h))
                    .cloned()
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
                "new_hooks": new_hooks,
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
                if store
                    .marketplaces()
                    .iter()
                    .any(|m| crate::marketplace::same_name(&m.name, &name))
                {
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
                plugin_count: catalog.count(),
                owner: catalog.owner,
                description: catalog.description,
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
pub(crate) async fn refresh_record(
    app: &App,
    name: &str,
) -> Result<openremote_core::MarketplaceRecord, PluginFailure> {
    let (mut record, installed) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let record = store.marketplace(name).cloned().map_err(store_failure)?;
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
                .settle(name, fetched)
                .map_err(plugin_failure)?;
            record.heads = crate::marketplace::followed_heads(&catalog, &installed).await;
            record.plugin_count = catalog.count();
            record.owner = catalog.owner;
            record.description = catalog.description;
            record.error = None;
        }
        Err(e) => record.error = Some(e.to_string()),
    }
    let mut store = crate::supervisor::lock_recovering(&app.store);
    // Removed while it fetched: stays removed.
    if store.marketplace(name).is_ok() {
        store
            .put_marketplace(record.clone())
            .map_err(store_failure)?;
    }
    Ok(record)
}

async fn refresh_marketplace(
    State(app): State<Arc<App>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    let task = {
        let app = Arc::clone(&app);
        async move {
            let record = refresh_record(&app, &name).await?;
            // What it offers now is looked at without waiting for the next
            // round.
            app.plugin_updates.wake();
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
            app.plugin_updates.wake();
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
        crate::plugin_runtime::updates::annotate(&reader, &mut entries);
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

#[derive(Deserialize)]
struct NewTitleBody {
    request_id: String,
}

/// Have the chat's App write a new title for it, from what was said by now.
async fn post_new_title(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<NewTitleBody>,
) -> Response {
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        Some(crate::receipts::hash_payload(b"generate-title")),
        |sid| async move {
            let session = sup.regenerate_title(&sid).await?;
            Ok(serde_json::to_value(&session).unwrap_or(Value::Null))
        },
    )
    .await
}

/// Which messages a read of a chat is for; all that fit when it says nothing.
#[derive(Deserialize, Default)]
struct MentionQuery {
    #[serde(default)]
    tail: Option<usize>,
    #[serde(default)]
    before: Option<usize>,
}

/// The read-a-chat tool's call: a chat this one was pointed at, condensed.
/// Local only - the MCP server runs on this machine.
async fn get_mentioned_chat(
    State(app): State<Arc<App>>,
    AxumPath((id, chat)): AxumPath<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<MentionQuery>,
) -> Response {
    let Some(reader) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    if app.supervisor.integration_level().is_direct() {
        return error(
            StatusCode::FORBIDDEN,
            "Reading other chats is disabled in Direct mode.",
        );
    }
    let page = crate::supervisor::ReadPage {
        tail: query.tail,
        before: query.before,
    };
    match app.supervisor.read_mentioned(&reader, &chat, page) {
        Ok(text) => Json(json!({"text": text})).into_response(),
        Err(err) => supervisor_error(err),
    }
}

/// What gates are open for this chat (read by its staged MCP server,
/// `mcp_chat`): every browser tool once the chat has the browser in play,
/// and the tools that manage workers once it has some. Both only ever turn
/// on. The server reads them after each tool call, so a gate the user opens
/// reaches a running chat then. `short` says that this chat's App sends every
/// listed tool with every request, so the browser's are listed in short.
/// Local only, like the tools themselves.
async fn get_tool_gates(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let (team, sideways) = app.supervisor.team_gates(&chat);
    let browser = app.browser_in_play(&chat);
    let mut gates = json!({
        "browser": browser,
        "team": team,
    });
    if browser
        && app
            .supervisor
            .session(&chat)
            // Not before the App's version is found, soon after a start: a
            // chat keeps the short list once it has it.
            .is_ok_and(|session| {
                app.supervisor.harness_version(&session.harness).is_some()
                    && !app.plugin_runtime.loads_tools_on_demand(&session)
            })
    {
        gates["short"] = json!(true);
    }
    if sideways {
        gates["sideways"] = json!(true);
    }
    Json(gates).into_response()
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

async fn check_app_updates(State(app): State<Arc<App>>) -> Response {
    let (checked_at_ms, harnesses) = app.supervisor.check_app_updates(true).await;
    Json(json!({
        "checked_at_ms": checked_at_ms,
        "harnesses": harnesses,
    }))
    .into_response()
}

async fn update_harness(
    State(app): State<Arc<App>>,
    AxumPath((id, harness)): AxumPath<(String, String)>,
    Json(body): Json<UpdateHarnessBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(machine_id) = MachineId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad machine id");
    };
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
    match app.supervisor.update_harness(&machine_id, &harness).await {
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
    /// RMA Bot id to bind this chat to (supported on both local and consented synced machines).
    #[serde(default)]
    bot_id: Option<String>,
    /// Additional participating Bot ids for multi-Bot Group Conversations.
    #[serde(default)]
    participant_bot_ids: Vec<String>,
    /// Start the chat in a new git worktree of its folder, on a branch of
    /// its own (`chat_git`).
    #[serde(default)]
    worktree: bool,
}

/// Older daemons cannot understand a selected App account, so an account-bearing
/// create has its own route and cannot be mistaken for a legacy request.
async fn create_account_session(
    state: State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    asked_by_peer: Option<Extension<PeerRequest>>,
    body: Json<CreateSessionBody>,
) -> Response {
    if body
        .app_account_id
        .as_deref()
        .is_none_or(|id| id.trim().is_empty())
    {
        return error(StatusCode::BAD_REQUEST, "choose an App account");
    }
    create_session(state, peer, asked_by_peer, body).await
}

/// Start the App of a chat the user is about to begin, asked for in the words
/// `create_session` will get. It answers at once, and nothing depends on it:
/// a chat with no App ready starts its own.
async fn start_early(State(app): State<Arc<App>>, Json(body): Json<CreateSessionBody>) -> Response {
    let me = app.cloud.device_id();
    let target = match device_target(body.device_id.as_deref()) {
        DeviceTarget::Invalid => {
            return error(StatusCode::BAD_REQUEST, "device_id must be a device id");
        }
        DeviceTarget::Here => None,
        DeviceTarget::There(device) => Some(device),
    };
    let workspace = body
        .workspace
        .as_deref()
        .filter(|w| !w.trim().is_empty())
        .map(std::path::PathBuf::from);
    let synced = body.synced || target.is_some();
    let ready = target.is_none_or(|device| Some(device) == me)
        && (!synced || me.is_some())
        && !openremote_cloud::config::is_phone(&app.cloud.config().platform)
        && !body.worktree
        && body.bot_id.is_none()
        && body.participant_bot_ids.is_empty()
        && workspace
            .as_ref()
            .is_none_or(|w| w.is_absolute() && w.is_dir());
    let started = ready
        && app.supervisor.start_early(crate::supervisor::Wanted {
            harness: body.harness,
            workspace,
            model: body.model,
            effort: body.effort,
            permission_mode: body.permission_mode,
            fast: body.fast,
            executor: me.filter(|_| synced),
            endpoint_id: body.endpoint_id,
            app_account_id: body.app_account_id,
        });
    Json(json!({ "started": started })).into_response()
}

/// Where a bot's chat works when nobody named a folder: the project the bot is
/// set to work in, else the bot's own workspace. None, when neither is there,
/// is the home folder, as for any chat without a project.
fn bot_workspace(
    store: &openremote_bots::BotStore,
    config: &openremote_bots::BotConfig,
) -> Option<std::path::PathBuf> {
    let project = config
        .works_in
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
        .map(std::path::PathBuf::from)
        .filter(|folder| folder.is_absolute() && folder.is_dir());
    project.or_else(|| {
        let own = store.workspace_dir(&config.id).ok()?;
        let _ = std::fs::create_dir_all(&own);
        own.is_dir().then_some(own)
    })
}

async fn create_session(
    State(app): State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    asked_by_peer: Option<Extension<PeerRequest>>,
    Json(body): Json<CreateSessionBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let asked_by_peer = asked_by_peer.is_some() || peer.is_some();
    if asked_by_peer {
        let (source, account) = (body.endpoint_id.as_deref(), body.app_account_id.as_deref());
        if let Some(refused) = plan_for_peer(&app, source, account) {
            return refused;
        }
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
    if body.worktree {
        if workspace.is_none() {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "choose a project folder to start a chat in its own worktree",
            );
        }
        if body.bot_id.as_deref().is_some_and(|b| !b.trim().is_empty())
            || !body.participant_bot_ids.is_empty()
        {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "a Bot chat can't start in a worktree of its own",
            );
        }
    }
    let mut participant_bot_ids = Vec::new();
    let mut seen_participants = std::collections::BTreeSet::new();
    for raw_pid in &body.participant_bot_ids {
        let trimmed = raw_pid.trim();
        if !trimmed.is_empty() && seen_participants.insert(trimmed.to_string()) {
            participant_bot_ids.push(trimmed.to_string());
        }
    }
    let bot_id = body
        .bot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| participant_bot_ids.first().cloned());

    let bot_cfg = if let Some(ref bid) = bot_id {
        let cfg = match app.bots.store.get_bot(bid) {
            Ok(c) => c,
            Err(err) => return error(StatusCode::NOT_FOUND, &format!("bot not found: {err}")),
        };
        if cfg.is_deleted() {
            return error(
                StatusCode::CONFLICT,
                &format!("bot '{bid}' has been deleted"),
            );
        }
        Some(cfg)
    } else {
        None
    };

    for pid in &participant_bot_ids {
        let p_cfg = match app.bots.store.get_bot(pid) {
            Ok(c) => c,
            Err(err) => {
                return error(
                    StatusCode::NOT_FOUND,
                    &format!("participant bot not found: {err}"),
                );
            }
        };
        if p_cfg.is_deleted() {
            return error(
                StatusCode::CONFLICT,
                &format!("participant bot '{pid}' has been deleted"),
            );
        }
    }

    let created = if let (Some(bid), Some(cfg)) = (bot_id.clone(), bot_cfg) {
        let caller_perm = body
            .permission_mode
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if cfg.permission_mode == openremote_bots::PermissionMode::ReadOnly {
            if let Some(ref pm) = caller_perm {
                if openremote_core::model::normalize_canonical_permission(pm)
                    == Some(openremote_core::model::PERMISSION_BYPASS)
                {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "read-only bot cannot run with bypass_permissions",
                    );
                }
            }
        }
        let workspace = workspace.or_else(|| bot_workspace(&app.bots.store, &cfg));
        // The bot's own account, unless the chat names another or a model
        // source that takes its place.
        let own_source = body
            .endpoint_id
            .as_deref()
            .map(str::trim)
            .is_none_or(|source| source.is_empty() || source == openremote_core::APP_SOURCE);
        let bots_account = cfg
            .app_account_id
            .filter(|_| own_source && cfg.harness_id == body.harness);
        let account = given(body.app_account_id.clone()).or(bots_account);
        if asked_by_peer {
            if let Some(refused) = plan_for_peer(&app, None, account.as_deref()) {
                return refused;
            }
        }
        let effective_perm = caller_perm
            .or_else(|| Some(cfg.permission_mode.to_canonical_session_word().to_string()));
        app.supervisor
            .create_bot_session_with_options(crate::supervisor::BotSessionOptions {
                harness: body.harness.clone(),
                workspace,
                model: body.model.clone().or(cfg.model),
                effort: body.effort.clone().or(cfg.effort),
                permission_mode: effective_perm,
                fast: body.fast,
                executor,
                endpoint_id: body.endpoint_id.clone(),
                app_account_id: account,
                bot_id: bid,
                participant_bot_ids,
                brief_mode: Some(openremote_bots::BriefMode::Interactive.as_str().to_string()),
                started_by: None,
                title: None,
            })
            .await
    } else {
        // A worktree chat starts in a fresh worktree of its folder; one that
        // then fails to start takes its worktree back with it.
        let mut made = None;
        let workspace = match (body.worktree, workspace) {
            (true, Some(folder)) => {
                match crate::chat_git::create_worktree(&app.data_dir, &folder).await {
                    Ok(created) => {
                        let start = created.start.clone();
                        made = Some(created);
                        Some(start)
                    }
                    Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, &e),
                }
            }
            (_, workspace) => workspace,
        };
        let created = app
            .supervisor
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
            .await;
        if let Some(made) = made {
            match &created {
                Ok(session) => {
                    if let Err(e) =
                        crate::chat_git::put_record(&app.data_dir, &session.id, made.record)
                    {
                        eprintln!("chat worktree record: {e}");
                    }
                    for note in made.notes {
                        let _ = app.supervisor.append_note(&session.id, note);
                    }
                }
                Err(_) => crate::chat_git::discard_worktree(&made.record).await,
            }
        }
        created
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
        if let Some(bot_id) = &self.bot_id {
            body["bot_id"] = json!(bot_id);
        }
        if self.worktree {
            body["worktree"] = json!(true);
        }
        if !self.participant_bot_ids.is_empty() {
            body["participant_bot_ids"] = json!(self.participant_bot_ids);
        }
        body
    }
}

// ---- Bot conversation parity routes (route, search, move bot, carry-on, members, imports) ----

#[derive(Deserialize)]
struct RouteSessionBody {
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    bot_handle: Option<String>,
    #[serde(default)]
    actor_id: Option<String>,
}

fn active_visible_bots(app: &App, actor: &str) -> Vec<openremote_bots::BotConfig> {
    let prefs = app
        .bots
        .preferences
        .list_for_actor(actor)
        .unwrap_or_default();
    app.bots
        .store
        .list_bots()
        .unwrap_or_default()
        .into_iter()
        .filter(|b| b.is_active())
        .filter(|b| !prefs.get(&b.id).is_some_and(|p| p.hidden))
        .collect()
}

fn bot_route_candidate_json(b: &openremote_bots::BotConfig) -> Value {
    json!({
        "bot_id": b.id,
        "handle": b.handle,
        "name": b.name,
    })
}

fn detect_prompt_connector_intents(prompt_lower: &str) -> Vec<openremote_bots::ConnectorKind> {
    use openremote_bots::ConnectorKind;
    let mut kinds = Vec::new();
    let checks: &[(ConnectorKind, &[&str])] = &[
        (
            ConnectorKind::Github,
            &["github", "pull request", "pr #", "git repo", "github issue"],
        ),
        (ConnectorKind::Linear, &["linear", "linear issue", "sprint"]),
        (ConnectorKind::Slack, &["slack", "slack channel"]),
        (
            ConnectorKind::Google,
            &[
                "gmail",
                "google calendar",
                "google drive",
                "google docs",
                "google sheets",
                "inbox",
                "email",
            ],
        ),
        (ConnectorKind::Telegram, &["telegram"]),
        (ConnectorKind::Discord, &["discord"]),
        (ConnectorKind::Webhook, &["webhook"]),
    ];
    for (kind, phrases) in checks {
        if phrases.iter().any(|p| prompt_lower.contains(p)) {
            kinds.push(*kind);
        }
    }
    kinds
}

/// `POST /sessions/route` - deterministic `@handle` or unique connected-App
/// holder intent router over active non-hidden Bots.
async fn route_session_bot(
    State(app): State<Arc<App>>,
    Json(body): Json<RouteSessionBody>,
) -> Response {
    let actor = body.actor_id.as_deref().unwrap_or("local");
    let candidates = active_visible_bots(&app, actor);

    // 1. Explicit `bot_handle` override.
    if let Some(raw_handle) = body
        .bot_handle
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let norm = raw_handle.trim_start_matches('@').to_ascii_lowercase();
        if let Some(bot) = candidates
            .iter()
            .find(|b| b.handle == norm || b.id == norm || b.id == raw_handle)
        {
            return Json(json!({
                "bot_id": bot.id,
                "handle": bot.handle,
                "name": bot.name,
                "reason": "explicit_handle",
            }))
            .into_response();
        }
        return error(
            StatusCode::NOT_FOUND,
            &format!("no active visible bot matches '@{norm}'"),
        );
    }

    // 2. `@handle` mentions embedded in the prompt.
    let mut mentioned_ids = Vec::new();
    let mut mentioned_bots: Vec<&openremote_bots::BotConfig> = Vec::new();
    for token in body.prompt.split_whitespace() {
        if let Some(after_at) = token.strip_prefix('@') {
            let clean = after_at
                .trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .to_ascii_lowercase();
            if clean.is_empty() {
                continue;
            }
            if let Some(bot) = candidates
                .iter()
                .find(|b| b.handle == clean || b.id == clean)
            {
                if !mentioned_ids.contains(&bot.id) {
                    mentioned_ids.push(bot.id.clone());
                    mentioned_bots.push(bot);
                }
            }
        }
    }
    if mentioned_bots.len() == 1 {
        let bot = mentioned_bots[0];
        return Json(json!({
            "bot_id": bot.id,
            "handle": bot.handle,
            "name": bot.name,
            "reason": "at_mention",
        }))
        .into_response();
    }
    if mentioned_bots.len() > 1 {
        let ambiguous: Vec<Value> = mentioned_bots
            .iter()
            .map(|b| bot_route_candidate_json(b))
            .collect();
        return Json(json!({
            "bot_id": Value::Null,
            "handle": Value::Null,
            "name": Value::Null,
            "reason": "ambiguous_mentions",
            "ambiguous": ambiguous,
        }))
        .into_response();
    }

    // 3. Unique connected-App holder intent matching.
    let prompt_lower = body.prompt.to_ascii_lowercase();
    let detected_apps = detect_prompt_connector_intents(&prompt_lower);
    for kind in detected_apps {
        let holders: Vec<&openremote_bots::BotConfig> = candidates
            .iter()
            .filter(|b| {
                app.bots
                    .store
                    .read_connectors(&b.id)
                    .map(|c| c.enabled_kinds().contains(&kind))
                    .unwrap_or(false)
            })
            .collect();
        if holders.len() == 1 {
            let bot = holders[0];
            return Json(json!({
                "bot_id": bot.id,
                "handle": bot.handle,
                "name": bot.name,
                "reason": format!("unique_app_holder:{}", kind.as_str()),
            }))
            .into_response();
        }
        if holders.len() > 1 {
            let ambiguous: Vec<Value> = holders
                .iter()
                .map(|b| bot_route_candidate_json(b))
                .collect();
            return Json(json!({
                "bot_id": Value::Null,
                "handle": Value::Null,
                "name": Value::Null,
                "reason": format!("ambiguous_app_holder:{}", kind.as_str()),
                "ambiguous": ambiguous,
            }))
            .into_response();
        }
    }

    // 4. Single active visible bot fallback, otherwise return candidates as ambiguous.
    if candidates.len() == 1 {
        let bot = &candidates[0];
        return Json(json!({
            "bot_id": bot.id,
            "handle": bot.handle,
            "name": bot.name,
            "reason": "single_active_bot",
        }))
        .into_response();
    }
    let ambiguous: Vec<Value> = candidates.iter().map(bot_route_candidate_json).collect();
    Json(json!({
        "bot_id": Value::Null,
        "handle": Value::Null,
        "name": Value::Null,
        "reason": if ambiguous.is_empty() { "no_active_bots" } else { "no_unique_match" },
        "ambiguous": ambiguous,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct UnifiedSearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    actor_id: Option<String>,
    /// Only the messages that match, at most this many.
    #[serde(default)]
    messages: Option<usize>,
}

/// A chat that is searched, as its record says.
struct SearchedChat {
    session: openremote_core::Session,
    place: crate::chat_search::Place,
}

/// `GET /search?q=...&limit=...` - unified search over active non-hidden Bots
/// and conversations. Conversations match strictly on session title or message
/// content (never merely because the bound Bot's name matched `q`).
///
/// `messages=...` asks for the messages alone, for a search that is typed: it
/// answers soon with what is read so far, and `complete` says whether that is
/// everything (`chat_search`).
async fn unified_search(
    State(app): State<Arc<App>>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    axum::extract::Query(query): axum::extract::Query<UnifiedSearchQuery>,
) -> Response {
    let is_peer = peer.is_some();
    // Another device finds only the synced chats that run here.
    let chats: Vec<SearchedChat> = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let mut sessions = store.sessions();
        if !is_peer {
            app.chat_search
                .keep_only(&sessions.iter().map(|s| s.id.to_string()).collect());
        }
        sessions.retain(|s| !is_peer || (s.executor.is_some() && store.executes_here(s)));
        sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        sessions
            .into_iter()
            .map(|s| SearchedChat {
                session: s.clone(),
                place: crate::chat_search::Place {
                    id: s.id.to_string(),
                    log: crate::chat_search::Source::Events(
                        openremote_core::store::session_dir(store.dir(), &s.id)
                            .join("events.jsonl"),
                    ),
                    head: store.head(&s.id),
                    rewinds: store.rewinds(&s.id),
                },
            })
            .collect()
    };
    forget_words_when_idle(&app);
    let answered = tokio::task::spawn_blocking(move || match query.messages {
        Some(limit) => search_messages(&app, &chats, &query.q, limit.clamp(1, 100)),
        None => search_everything(&app, &chats, &query),
    })
    .await;
    match answered {
        Ok(answer) => Json(answer).into_response(),
        Err(err) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the search stopped: {err}"),
        ),
    }
}

/// The words are given back once nobody searches any more.
fn forget_words_when_idle(app: &Arc<App>) {
    use std::sync::atomic::Ordering::SeqCst;
    // One waits for all the searches.
    if app.chat_search.resting.swap(true, SeqCst) {
        return;
    }
    let idle = Arc::downgrade(app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(crate::chat_search::IDLE).await;
            let Some(app) = idle.upgrade() else {
                return;
            };
            // Said first: a search from here on starts a wait of its own.
            app.chat_search.resting.store(false, SeqCst);
            let held = app.chat_search.rest() | app.outside_search.rest();
            if !held || app.chat_search.resting.swap(true, SeqCst) {
                return;
            }
        }
    });
}

/// How long a typed search reads logs before it answers with what it has.
const SEARCH_READS_FOR: std::time::Duration = std::time::Duration::from_millis(250);

fn search_messages(app: &App, chats: &[SearchedChat], typed: &str, limit: usize) -> Value {
    let places: Vec<_> = chats.iter().map(|chat| chat.place.clone()).collect();
    let until = std::time::Instant::now() + SEARCH_READS_FOR;
    let unread = app.chat_search.read(&places, until);
    let found = crate::chat_search::Query::new(typed)
        .map(|wanted| {
            let per_chat = crate::chat_search::PER_CHAT;
            app.chat_search.find(&places, &wanted, limit, per_chat)
        })
        .unwrap_or_default();
    let messages: Vec<Value> = found
        .hits
        .into_iter()
        .map(|hit| {
            let session = &chats[hit.place].session;
            json!({
                "session_id": session.id,
                "message_id": hit.message,
                "role": hit.role,
                "at": hit.at.unwrap_or(session.updated_at),
                "rank": hit.rank,
                "excerpt": hit.excerpt,
                "title": session.title,
                "harness": session.harness,
                "bot_id": session.bot_id,
                "participant_bot_ids": session.participant_bot_ids,
            })
        })
        .collect();
    json!({
        "query": typed,
        "messages": messages,
        "found": found.count,
        "chats": chats.len(),
        "unread": unread.waiting,
        "left_out": unread.left_out,
        "complete": unread.waiting == 0,
    })
}

fn search_everything(app: &App, chats: &[SearchedChat], query: &UnifiedSearchQuery) -> Value {
    use crate::chat_search::fold;
    let needle = fold(query.q.trim());
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let actor = query.actor_id.as_deref().unwrap_or("local");
    let named = |name: &str| fold(name).contains(&needle);

    let mut bots: Vec<openremote_bots::BotConfig> = active_visible_bots(app, actor)
        .into_iter()
        .filter(|b| {
            needle.is_empty()
                || named(&b.id)
                || named(&b.name)
                || named(&b.handle)
                || b.title.as_deref().is_some_and(named)
        })
        .collect();
    bots.truncate(limit);

    let mut complete = true;
    let mut said: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    if let Some(wanted) = crate::chat_search::Query::new(&query.q) {
        let places: Vec<_> = chats.iter().map(|chat| chat.place.clone()).collect();
        // This answer is asked for once, so it waits for the first reading.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        complete = app.chat_search.read(&places, until).waiting == 0;
        for hit in app.chat_search.find(&places, &wanted, usize::MAX, 1).hits {
            said.insert(hit.place, hit.excerpt.concat());
        }
    }
    let conversations: Vec<Value> = chats
        .iter()
        .enumerate()
        .filter_map(|(at, chat)| {
            let s = &chat.session;
            let (matched_in, snippet) = if needle.is_empty() {
                ("recent", None)
            } else if s.title.as_deref().is_some_and(named) {
                ("title", s.title.clone())
            } else {
                ("message", Some(said.remove(&at)?))
            };
            let mut row = json!({
                "id": s.id,
                "title": s.title,
                "harness": s.harness,
                "status": s.status,
                "bot_id": s.bot_id,
                "participant_bot_ids": s.participant_bot_ids,
                "pinned": s.pinned,
                "updated_at": s.updated_at,
                "matched_in": matched_in,
            });
            if let Some(snippet) = snippet {
                row["snippet"] = json!(snippet);
            }
            Some(row)
        })
        .take(limit)
        .collect();
    json!({
        "query": query.q,
        "bots": bots,
        "conversations": conversations,
        "complete": complete,
    })
}

#[derive(Deserialize)]
struct PatchSessionBotBody {
    bot_id: String,
    #[serde(default)]
    actor_id: Option<String>,
}

/// `PATCH /sessions/{id}/bot` - Move Chat to Another Bot: refuses streaming
/// turns and multi-Bot Group chats, rebinds `session.bot_id`, migrates ONLY
/// chat-bound Routines (leaving Goals and Proactive Checks on the original Bot),
/// and records a `conversation.bot_changed` audit event.
async fn patch_session_bot(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PatchSessionBotBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    if matches!(
        session.status,
        openremote_core::SessionStatus::Starting
            | openremote_core::SessionStatus::Working
            | openremote_core::SessionStatus::Waiting
    ) {
        return error(
            StatusCode::CONFLICT,
            "cannot move a chat to another bot while a turn is streaming",
        );
    }
    if !session.participant_bot_ids.is_empty() {
        return error(
            StatusCode::CONFLICT,
            "cannot move a multi-bot group conversation to a single bot",
        );
    }
    let new_bot_id = body.bot_id.trim().to_string();
    if new_bot_id.is_empty() {
        return error(StatusCode::BAD_REQUEST, "bot_id cannot be empty");
    }
    let target_cfg = match app.bots.store.get_bot(&new_bot_id) {
        Ok(cfg) => cfg,
        Err(err) => return error(StatusCode::NOT_FOUND, &format!("bot not found: {err}")),
    };
    if target_cfg.is_deleted() {
        return error(
            StatusCode::CONFLICT,
            &format!("bot '{new_bot_id}' has been deleted"),
        );
    }
    let previous_bot_id = session.bot_id.clone();
    let updated = match app
        .supervisor
        .set_session_bot(&session_id, Some(new_bot_id.clone()))
    {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let migrated_routine_ids = match app.bots.routines.migrate_session_routines(
        &session_id.to_string(),
        previous_bot_id.as_deref(),
        &new_bot_id,
    ) {
        Ok(ids) => ids,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };

    let actor_id = body
        .actor_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("local")
        .to_string();
    let summary = format!(
        "Moved conversation {} from {} to '{}' (migrated {} routine(s))",
        session_id,
        previous_bot_id.as_deref().unwrap_or("none"),
        new_bot_id,
        migrated_routine_ids.len()
    );
    let _ = app.bots.policy.record_audit(&openremote_bots::AuditEvent {
        id: format!("aud-{}", uuid::Uuid::new_v4().simple()),
        timestamp_ms: openremote_bots::now_ms(),
        outcome: "allowed".to_string(),
        dry_run: false,
        actor_id,
        bot_id: Some(new_bot_id.clone()),
        session_id: Some(session_id.to_string()),
        run_id: None,
        initiator_kind: openremote_bots::InitiatorKind::Person,
        initiator_id: None,
        credential_kind: openremote_bots::CredentialKind::Session,
        surface: "governance".to_string(),
        action: "conversation.bot_changed".to_string(),
        target_summary: summary.clone(),
        matched_rule_id: None,
    });
    let _ = app
        .bots
        .record_activity(&crate::bots::BotActivityEntry::new(
            &new_bot_id,
            "conversation.bot_changed",
            summary,
        ));
    app.notify_data_changed("sessions", Some(new_bot_id.clone()));
    if !migrated_routine_ids.is_empty() {
        app.notify_data_changed("routines", Some(new_bot_id));
    }

    Json(json!({
        "session": updated,
        "migrated_routine_ids": migrated_routine_ids,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct CarryOnBody {
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// `POST /sessions/{id}/carry-on` - resumes a waiting, idle, or stopped session
/// cleanly after an approval decision or app connection finishes.
async fn post_session_carry_on(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let parsed: CarryOnBody = if body.trim_ascii().is_empty() {
        CarryOnBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(err) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid JSON body: {err}"),
                );
            }
        }
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let text = parsed
        .prompt
        .or(parsed.note)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Carry on with the approved action.".to_string());

    let mut resumed = false;
    if matches!(
        session.status,
        openremote_core::SessionStatus::Stopped | openremote_core::SessionStatus::Failed
    ) {
        if let Err(err) = app.supervisor.resume(&session_id).await {
            return supervisor_error(err);
        }
        resumed = true;
    }

    let action = if matches!(
        session.status,
        openremote_core::SessionStatus::Working | openremote_core::SessionStatus::Waiting
    ) {
        if session.queue_paused {
            let _ = app.supervisor.queue_resume(&session_id).await;
        }
        if let Err(err) = app.supervisor.queue_add(&session_id, &text).await {
            return supervisor_error(err);
        }
        "queued"
    } else {
        if let Err(err) = app.supervisor.prompt(&session_id, &text).await {
            return supervisor_error(err);
        }
        if resumed {
            "resumed_and_prompted"
        } else {
            "prompted"
        }
    };

    let current = app.supervisor.session(&session_id).unwrap_or(session);
    app.notify_data_changed("sessions", current.bot_id.clone());
    Json(json!({
        "ok": true,
        "action": action,
        "session": current,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct AddSessionMemberBody {
    bot_id: String,
}

/// `POST /sessions/{id}/members` - add a participant Bot to a Group Conversation.
async fn post_session_member(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AddSessionMemberBody>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let member_id = body.bot_id.trim().to_string();
    if member_id.is_empty() {
        return error(StatusCode::BAD_REQUEST, "bot_id cannot be empty");
    }
    let member_cfg = match app.bots.store.get_bot(&member_id) {
        Ok(cfg) => cfg,
        Err(err) => return error(StatusCode::NOT_FOUND, &format!("bot not found: {err}")),
    };
    if member_cfg.is_deleted() {
        return error(
            StatusCode::CONFLICT,
            &format!("bot '{member_id}' has been deleted"),
        );
    }

    let mut members = session.participant_bot_ids.clone();
    if !members.iter().any(|m| m == &member_id) {
        members.push(member_id.clone());
    }
    let updated = match app
        .supervisor
        .set_session_participants(&session_id, members)
    {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let _ = app
        .bots
        .record_activity(&crate::bots::BotActivityEntry::new(
            &member_id,
            "conversation.member_added",
            format!("Added to group conversation {session_id}"),
        ));
    app.notify_data_changed("sessions", Some(member_id));
    Json(json!({
        "session": updated,
        "participant_bot_ids": updated.participant_bot_ids,
    }))
    .into_response()
}

/// `DELETE /sessions/{id}/members/{bot_id}` - remove a participant Bot from a
/// Group Conversation.
async fn delete_session_member(
    State(app): State<Arc<App>>,
    AxumPath((id, bot_id)): AxumPath<(String, String)>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let mut members = session.participant_bot_ids.clone();
    let before = members.len();
    members.retain(|m| m != &bot_id);
    if members.len() == before {
        return error(
            StatusCode::NOT_FOUND,
            &format!("bot '{bot_id}' is not a participant in session {session_id}"),
        );
    }
    let updated = match app
        .supervisor
        .set_session_participants(&session_id, members)
    {
        Ok(s) => s,
        Err(err) => return supervisor_error(err),
    };
    let _ = app
        .bots
        .record_activity(&crate::bots::BotActivityEntry::new(
            &bot_id,
            "conversation.member_removed",
            format!("Removed from group conversation {session_id}"),
        ));
    app.notify_data_changed("sessions", Some(bot_id));
    Json(json!({
        "session": updated,
        "participant_bot_ids": updated.participant_bot_ids,
    }))
    .into_response()
}

// ---- Assistant History & Project Imports (`POST /assistant-imports`) ----

const MAX_IMPORT_ZIP_ENTRIES: usize = 512;
const MAX_IMPORT_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IMPORT_TOTAL_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize, Default)]
struct AssistantImportBody {
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    zip_base64: Option<String>,
    #[serde(default)]
    conversations: Option<Value>,
    #[serde(default)]
    projects: Option<Value>,
    #[serde(default)]
    harness_id: Option<String>,
}

struct ParsedImportConversation {
    external_id: String,
    title: Option<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
    messages: Vec<(openremote_core::MessageRole, String)>,
}

struct ParsedImportProject {
    external_id: String,
    name: String,
    description: Option<String>,
    instructions: String,
}

fn deterministic_import_session_id(source: &str, external_id: &str) -> SessionId {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"openremote:assistant-import:v1:");
    hasher.update(source.as_bytes());
    hasher.update(b":");
    hasher.update(external_id.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let id = uuid::Uuid::from_bytes(bytes);
    SessionId::parse(&id.to_string()).expect("canonical uuid parses as SessionId")
}

fn deterministic_import_bot_id(source: &str, external_id: &str, name: &str) -> String {
    let hash = openremote_bots::sha256_hex(
        format!("openremote:assistant-import-bot:v1:{source}:{external_id}").as_bytes(),
    );
    let short_hash = &hash[..8];
    let slug = openremote_bots::slugify_bot_id(name);
    let prefix: String = slug.chars().take(24).collect();
    let candidate = format!("imp-{source}-{prefix}-{short_hash}");
    let out = openremote_bots::slugify_bot_id(&candidate);
    out.chars().take(openremote_bots::MAX_HANDLE_LEN).collect()
}

fn parse_timestamp_ms(val: Option<&Value>, fallback: i64) -> i64 {
    let Some(v) = val else {
        return fallback;
    };
    if let Some(n) = v.as_f64() {
        if !n.is_finite() || n <= 0.0 {
            return fallback;
        }
        return if n < 10_000_000_000.0 {
            (n * 1000.0) as i64
        } else {
            n as i64
        };
    }
    if let Some(s) = v.as_str() {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s.trim()) {
            return dt.timestamp_millis();
        }
        if let Ok(n) = s.trim().parse::<f64>() {
            if n.is_finite() && n > 0.0 {
                return if n < 10_000_000_000.0 {
                    (n * 1000.0) as i64
                } else {
                    n as i64
                };
            }
        }
    }
    fallback
}

fn extract_zip_import_json(bytes: &[u8]) -> Result<(Option<Value>, Option<Value>), String> {
    use std::io::Read as _;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("invalid ZIP archive: {e}"))?;
    if archive.len() > MAX_IMPORT_ZIP_ENTRIES {
        return Err(format!(
            "ZIP archive has {} entries (limit {MAX_IMPORT_ZIP_ENTRIES})",
            archive.len()
        ));
    }
    let mut total_read: u64 = 0;
    let mut conversations_json: Option<Value> = None;
    let mut projects_json: Option<Value> = None;

    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("failed reading ZIP entry {idx}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if name.starts_with('/') || name.split('/').any(|seg| seg == "..") {
            return Err(format!("unsafe path '{name}' inside ZIP archive"));
        }
        let base = name.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        let is_conv = matches!(
            base.as_str(),
            "conversations.json" | "prod-grok-backend.json" | "chats.json"
        );
        let is_proj = matches!(base.as_str(), "projects.json" | "gpts.json");
        if !is_conv && !is_proj {
            continue;
        }
        if entry.size() > MAX_IMPORT_ENTRY_BYTES {
            return Err(format!(
                "ZIP entry '{name}' exceeds {MAX_IMPORT_ENTRY_BYTES}-byte limit"
            ));
        }
        let mut buf = Vec::new();
        entry
            .take(MAX_IMPORT_ENTRY_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed decompressing '{name}': {e}"))?;
        if buf.len() as u64 > MAX_IMPORT_ENTRY_BYTES {
            return Err(format!(
                "ZIP entry '{name}' decompressed past {MAX_IMPORT_ENTRY_BYTES}-byte limit"
            ));
        }
        total_read = total_read.saturating_add(buf.len() as u64);
        if total_read > MAX_IMPORT_TOTAL_BYTES {
            return Err(format!(
                "ZIP archive decompressed total exceeds {MAX_IMPORT_TOTAL_BYTES}-byte limit"
            ));
        }
        let parsed: Value =
            serde_json::from_slice(&buf).map_err(|e| format!("invalid JSON in '{name}': {e}"))?;
        if is_conv && conversations_json.is_none() {
            conversations_json = Some(parsed);
        } else if is_proj && projects_json.is_none() {
            projects_json = Some(parsed);
        }
    }
    Ok((conversations_json, projects_json))
}

fn detect_import_source(
    hint: Option<&str>,
    conversations: Option<&Value>,
    projects: Option<&Value>,
) -> String {
    if let Some(h) = hint.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = h.to_ascii_lowercase();
        if matches!(lower.as_str(), "chatgpt" | "claude" | "grok") {
            return lower;
        }
    }
    if let Some(conv) = conversations {
        if conv
            .get("conversations")
            .and_then(Value::as_array)
            .is_some()
        {
            return "grok".to_string();
        }
        if let Some(first) = conv.as_array().and_then(|a| a.first()) {
            if first.get("mapping").is_some() {
                return "chatgpt".to_string();
            }
            if first.get("chat_messages").is_some() {
                return "claude".to_string();
            }
            if first.get("responses").is_some() || first.get("conversation").is_some() {
                return "grok".to_string();
            }
        }
    }
    if projects.is_some() {
        return "claude".to_string();
    }
    "chatgpt".to_string()
}

fn parse_chatgpt_conversations(raw: &Value, now: i64) -> Vec<ParsedImportConversation> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let ext_id = item
            .get("id")
            .or_else(|| item.get("conversation_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("chatgpt-conv-{idx}"));
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let created_at_ms = parse_timestamp_ms(item.get("create_time"), now);
        let updated_at_ms = parse_timestamp_ms(item.get("update_time"), created_at_ms);

        let mut messages = Vec::new();
        if let Some(mapping) = item.get("mapping").and_then(Value::as_object) {
            let mut chain: Vec<&Value> = Vec::new();
            let mut visited = std::collections::HashSet::new();
            if let Some(current_node) = item.get("current_node").and_then(Value::as_str) {
                let mut cur = Some(current_node);
                while let Some(nid) = cur {
                    if !visited.insert(nid.to_string()) {
                        break;
                    }
                    let Some(node) = mapping.get(nid) else {
                        break;
                    };
                    chain.push(node);
                    cur = node.get("parent").and_then(Value::as_str);
                }
                chain.reverse();
            } else if let Some((root_id, _)) = mapping
                .iter()
                .find(|(_, v)| v.get("parent").is_none_or(Value::is_null))
            {
                let mut cur = Some(root_id.as_str());
                while let Some(nid) = cur {
                    if !visited.insert(nid.to_string()) {
                        break;
                    }
                    let Some(node) = mapping.get(nid) else {
                        break;
                    };
                    chain.push(node);
                    cur = node
                        .get("children")
                        .and_then(Value::as_array)
                        .and_then(|c| c.first())
                        .and_then(Value::as_str);
                }
            }
            for node in chain {
                let Some(msg) = node.get("message").filter(|v| !v.is_null()) else {
                    continue;
                };
                let role_str = msg
                    .pointer("/author/role")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let role = match role_str {
                    "user" => openremote_core::MessageRole::User,
                    "assistant" => openremote_core::MessageRole::Assistant,
                    _ => continue,
                };
                let text = extract_chatgpt_message_text(msg);
                if !text.is_empty() {
                    messages.push((role, text));
                }
            }
        }
        out.push(ParsedImportConversation {
            external_id: ext_id,
            title,
            created_at_ms,
            updated_at_ms,
            messages,
        });
    }
    out
}

fn extract_chatgpt_message_text(msg: &Value) -> String {
    if let Some(parts) = msg.pointer("/content/parts").and_then(Value::as_array) {
        let mut chunks = Vec::new();
        for p in parts {
            if let Some(s) = p.as_str() {
                if !s.trim().is_empty() {
                    chunks.push(s.to_string());
                }
            } else if let Some(s) = p.get("text").and_then(Value::as_str) {
                if !s.trim().is_empty() {
                    chunks.push(s.to_string());
                }
            }
        }
        if !chunks.is_empty() {
            return chunks.join("\n");
        }
    }
    msg.pointer("/content/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn parse_claude_conversations(raw: &Value, now: i64) -> Vec<ParsedImportConversation> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let ext_id = item
            .get("uuid")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("claude-conv-{idx}"));
        let title = item
            .get("name")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let created_at_ms = parse_timestamp_ms(item.get("created_at"), now);
        let updated_at_ms = parse_timestamp_ms(item.get("updated_at"), created_at_ms);

        let mut messages = Vec::new();
        let raw_msgs = item
            .get("chat_messages")
            .or_else(|| item.get("messages"))
            .and_then(Value::as_array);
        if let Some(arr) = raw_msgs {
            for m in arr {
                let sender = m
                    .get("sender")
                    .or_else(|| m.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let role = match sender.as_str() {
                    "human" | "user" => openremote_core::MessageRole::User,
                    "assistant" => openremote_core::MessageRole::Assistant,
                    _ => continue,
                };
                let text = m
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        m.get("content").and_then(|c| {
                            if let Some(s) = c.as_str() {
                                let t = s.trim();
                                (!t.is_empty()).then(|| t.to_string())
                            } else if let Some(blocks) = c.as_array() {
                                let joined: Vec<&str> = blocks
                                    .iter()
                                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                (!joined.is_empty()).then(|| joined.join("\n"))
                            } else {
                                None
                            }
                        })
                    })
                    .unwrap_or_default();
                if !text.is_empty() {
                    messages.push((role, text));
                }
            }
        }
        out.push(ParsedImportConversation {
            external_id: ext_id,
            title,
            created_at_ms,
            updated_at_ms,
            messages,
        });
    }
    out
}

fn parse_grok_conversations(raw: &Value, now: i64) -> Vec<ParsedImportConversation> {
    let items = raw
        .get("conversations")
        .and_then(Value::as_array)
        .or_else(|| raw.as_array());
    let Some(items) = items else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let meta = item.get("conversation").unwrap_or(item);
        let ext_id = meta
            .get("id")
            .or_else(|| meta.get("uuid"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("grok-conv-{idx}"));
        let title = meta
            .get("title")
            .or_else(|| meta.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let created_at_ms = parse_timestamp_ms(
            meta.get("create_time").or_else(|| meta.get("created_at")),
            now,
        );
        let updated_at_ms = parse_timestamp_ms(
            meta.get("modify_time").or_else(|| meta.get("updated_at")),
            created_at_ms,
        );

        let mut messages = Vec::new();
        let arr = item
            .get("responses")
            .or_else(|| item.get("messages"))
            .and_then(Value::as_array);
        if let Some(arr) = arr {
            for entry in arr {
                let msg = entry.get("response").unwrap_or(entry);
                let sender = msg
                    .get("sender")
                    .or_else(|| msg.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let role = match sender.as_str() {
                    "human" | "user" => openremote_core::MessageRole::User,
                    "assistant" | "grok" => openremote_core::MessageRole::Assistant,
                    _ => continue,
                };
                let text = msg
                    .get("message")
                    .or_else(|| msg.get("text"))
                    .or_else(|| msg.get("content"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if !text.is_empty() {
                    messages.push((role, text));
                }
            }
        }
        out.push(ParsedImportConversation {
            external_id: ext_id,
            title,
            created_at_ms,
            updated_at_ms,
            messages,
        });
    }
    out
}

fn parse_import_projects(raw: &Value) -> Vec<ParsedImportProject> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let ext_id = item
            .get("uuid")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("proj-{idx}"));
        let name = item
            .get("name")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Imported Project")
            .to_string();
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut soul = format!("# {name}\n");
        if let Some(ref desc) = description {
            soul.push('\n');
            soul.push_str(desc);
            soul.push('\n');
        }
        if let Some(prompt) = item
            .get("prompt_template")
            .or_else(|| item.get("custom_instructions"))
            .or_else(|| item.get("instructions"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            soul.push_str("\n## Instructions\n\n");
            soul.push_str(prompt);
            soul.push('\n');
        }
        if let Some(docs) = item.get("docs").and_then(Value::as_array) {
            for doc in docs.iter().take(10) {
                if let Some(content) = doc
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let fname = doc
                        .get("filename")
                        .and_then(Value::as_str)
                        .unwrap_or("note");
                    let excerpt: String = content.chars().take(1000).collect();
                    soul.push_str(&format!("\n### {fname}\n\n{excerpt}\n"));
                }
            }
        }
        out.push(ParsedImportProject {
            external_id: ext_id,
            name,
            description,
            instructions: soul,
        });
    }
    out
}

/// `POST /assistant-imports` - idempotently imports ChatGPT, Claude, or Grok
/// history JSON or ZIP archives into RMA sessions and private Bots.
async fn post_assistant_imports(
    State(app): State<Arc<App>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    use base64::Engine as _;

    if body.is_empty() {
        return error(StatusCode::BAD_REQUEST, "empty import payload");
    }

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let looks_like_zip =
        content_type.contains("application/zip") || body.starts_with(b"PK\x03\x04");

    let (source_hint, harness_id, conversations_val, projects_val) = if looks_like_zip {
        match extract_zip_import_json(&body) {
            Ok((convs, projs)) => (None, "claude".to_string(), convs, projs),
            Err(msg) => return error(StatusCode::BAD_REQUEST, &msg),
        }
    } else {
        let parsed: AssistantImportBody = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(err) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid import JSON payload: {err}"),
                );
            }
        };
        let harness = parsed
            .harness_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("claude")
            .to_string();
        if let Some(ref b64) = parsed.zip_base64 {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(b64.trim()));
            let zip_bytes = match decoded {
                Ok(b) => b,
                Err(err) => {
                    return error(
                        StatusCode::BAD_REQUEST,
                        &format!("invalid zip_base64 payload: {err}"),
                    );
                }
            };
            match extract_zip_import_json(&zip_bytes) {
                Ok((z_convs, z_projs)) => (
                    parsed.source,
                    harness,
                    parsed.conversations.or(z_convs),
                    parsed.projects.or(z_projs),
                ),
                Err(msg) => return error(StatusCode::BAD_REQUEST, &msg),
            }
        } else {
            (
                parsed.source,
                harness,
                parsed.conversations,
                parsed.projects,
            )
        }
    };

    if conversations_val.is_none() && projects_val.is_none() {
        return error(
            StatusCode::BAD_REQUEST,
            "import payload contains neither conversations nor projects",
        );
    }

    let source = detect_import_source(
        source_hint.as_deref(),
        conversations_val.as_ref(),
        projects_val.as_ref(),
    );
    let now = openremote_core::now_ms();

    let parsed_convs = match conversations_val.as_ref() {
        Some(raw) => match source.as_str() {
            "claude" => parse_claude_conversations(raw, now),
            "grok" => parse_grok_conversations(raw, now),
            _ => parse_chatgpt_conversations(raw, now),
        },
        None => Vec::new(),
    };
    let parsed_projects = projects_val
        .as_ref()
        .map(parse_import_projects)
        .unwrap_or_default();

    let mut imported_conversations = 0usize;
    let mut skipped_conversations = 0usize;
    let mut session_ids = Vec::new();

    for conv in parsed_convs {
        let sid = deterministic_import_session_id(&source, &conv.external_id);
        let already_present = {
            let store = crate::supervisor::lock_recovering(&app.store);
            store.session(&sid).is_ok() || store.tombstoned(&sid)
        };
        if already_present {
            skipped_conversations += 1;
            continue;
        }
        let mut messages = Vec::with_capacity(conv.messages.len());
        let mut turn: u64 = 0;
        for (idx, (role, text)) in conv.messages.into_iter().enumerate() {
            if idx > 0 && role == openremote_core::MessageRole::User {
                turn = turn.saturating_add(1);
            }
            messages.push(openremote_core::ChatMessage {
                id: format!("imp-{idx}"),
                turn,
                role,
                text,
                origin: None,
                by: None,
                images: Vec::new(),
                media: Vec::new(),
            });
        }
        let msg_count = messages.len();
        let next_turn = messages
            .last()
            .map(|m| m.turn.saturating_add(1))
            .unwrap_or(0);
        let carry_seq = (msg_count > 0).then_some(1_u64.saturating_add(msg_count as u64));
        let title_source = conv
            .title
            .as_ref()
            .map(|_| openremote_core::TitleSource::User);
        let session = openremote_core::Session {
            id: sid,
            harness: harness_id.clone(),
            app_account_id: None,
            workspace: None,
            status: openremote_core::SessionStatus::Stopped,
            model: None,
            endpoint_id: None,
            effort: None,
            permission_mode: None,
            harness_session_ref: None,
            created_at: conv.created_at_ms,
            updated_at: conv.updated_at_ms,
            last_prompt_at: None,
            last_error: None,
            next_turn,
            fast: false,
            approved_tools: Vec::new(),
            executor: None,
            title: conv.title,
            title_source,
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: carry_seq,
            next_app: None,
            bot_id: None,
            participant_bot_ids: Vec::new(),
            brief_mode: None,
            started_by: None,
            rule_id: None,
            imported_from: Some(source.clone()),
            pinned: false,
            limit: None,
            moved_to: None,
            moving_to: None,
        };
        if app.supervisor.import_session(session, messages).is_ok() {
            imported_conversations += 1;
            session_ids.push(sid.to_string());
        }
    }

    let mut imported_bots = 0usize;
    let mut skipped_bots = 0usize;
    let mut bot_ids = Vec::new();
    for proj in parsed_projects {
        let bot_id = deterministic_import_bot_id(&source, &proj.external_id, &proj.name);
        if app.bots.store.get_bot(&bot_id).is_ok() {
            skipped_bots += 1;
            continue;
        }
        let Ok(mut cfg) = openremote_bots::BotConfig::new(
            bot_id.clone(),
            proj.name.clone(),
            bot_id.clone(),
            harness_id.clone(),
        ) else {
            continue;
        };
        cfg.visibility = openremote_bots::BotVisibility::Private;
        cfg.title = proj.description;
        if app
            .bots
            .store
            .create_bot(&cfg, &proj.instructions, "")
            .is_ok()
        {
            let _ = app
                .bots
                .record_activity(&crate::bots::BotActivityEntry::new(
                    &bot_id,
                    "bot.imported_project",
                    format!("Imported private bot '{}' from {source}", proj.name),
                ));
            imported_bots += 1;
            bot_ids.push(bot_id);
        }
    }

    if imported_conversations > 0 || imported_bots > 0 {
        app.notify_data_changed("imports", None);
    }

    Json(json!({
        "source": source,
        "imported_conversations": imported_conversations,
        "skipped_conversations": skipped_conversations,
        "imported_bots": imported_bots,
        "skipped_bots": skipped_bots,
        "session_ids": session_ids,
        "bot_ids": bot_ids,
    }))
    .into_response()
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

/// Deletes a chat, stopping it first if it runs here. A private one goes from
/// this computer; a synced one also leaves a tombstone for every other device.
async fn delete_session(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    if let Err(why) = crate::features::moves::before_delete(&app, id) {
        return error(StatusCode::CONFLICT, &why);
    }
    let runner = crate::supervisor::lock_recovering(&app.store)
        .session(&id)
        .map(|s| s.executor);
    let runner = match runner {
        Err(_) => return error(StatusCode::NOT_FOUND, "no such chat"),
        Ok(None) => {
            return match crate::sync::delete_private(&app, id).await {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(reason) => error(StatusCode::CONFLICT, &reason),
            };
        }
        Ok(Some(runner)) => runner,
    };
    let Some(me) = app.cloud.device_id() else {
        return error(StatusCode::CONFLICT, "sign in to OpenRemote Cloud first");
    };
    // The computer it runs on deletes it first: only that one can stop its App,
    // and a delete it learns of later loses to the work done since.
    if runner != me {
        if let Some(refused) = crate::cloud_http::delete_there(&app, runner, id).await {
            return refused;
        }
    }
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
async fn get_blob(
    State(app): State<Arc<App>>,
    AxumPath(sha): AxumPath<String>,
    Query(part): Query<BlobPart>,
) -> Response {
    blob_response(&app, sha, None, part).await
}

/// Which stretch of a blob is asked for: all of it unless `length` is given.
#[derive(Deserialize, Clone, Copy)]
struct BlobPart {
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    length: Option<u64>,
}

/// One chat's picture - how another device showing a synced chat asks the
/// device that runs it. Only a picture that chat keeps answers.
async fn get_session_blob(
    State(app): State<Arc<App>>,
    AxumPath((id, sha)): AxumPath<(String, String)>,
    Query(part): Query<BlobPart>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    blob_response(&app, sha, Some(chat), part).await
}

async fn blob_response(
    app: &App,
    sha: String,
    chat: Option<SessionId>,
    part: BlobPart,
) -> Response {
    let blobs = app.supervisor.blobs();
    let found = tokio::task::spawn_blocking(move || {
        if !openremote_core::blobs::Blobs::is_name(&sha) {
            return Ok(None);
        }
        if chat.is_some_and(|chat| !blobs.held_by(&sha, chat)) {
            return Ok(None);
        }
        match part.length {
            Some(length) => Ok(blobs
                .get_part(&sha, part.offset, length)?
                .map(|(mime, bytes, _)| (mime, bytes))),
            None => blobs.get(&sha),
        }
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

/// Run a send on its own task. A console that reloads or loses its line
/// while hooks hold the message must not leave the turn open and unsent.
async fn to_the_end(
    work: impl std::future::Future<Output = Response> + Send + 'static,
) -> Response {
    tokio::spawn(work).await.unwrap_or_else(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the message stopped early",
        )
    })
}

async fn post_prompt(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PromptBody>,
) -> Response {
    to_the_end(post_prompt_now(State(app), AxumPath(id), Json(body))).await
}

async fn post_prompt_now(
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
    to_the_end(post_queue_now(State(app), AxumPath(id), Json(body))).await
}

async fn post_queue_now(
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
    to_the_end(post_queue_steer_now(
        State(app),
        AxumPath((id, item)),
        Json(body),
    ))
    .await
}

async fn post_queue_steer_now(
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
    to_the_end(post_queue_resume_now(State(app), AxumPath(id), Json(body))).await
}

async fn post_queue_resume_now(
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
    to_the_end(post_steer_now(State(app), AxumPath(id), Json(body))).await
}

async fn post_steer_now(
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
        // Someone is still writing: an App woken for that stays up.
        let _ = app.supervisor.wake(&session_id, false).await;
        return Json(json!({
            "session_id": session_id.to_string(),
            "state": if busy { "busy" } else { "running" },
            "outcome": "already_active",
            "resume_id": session.harness_session_ref,
        }))
        .into_response();
    }

    // Before `mark_wake`, which makes it awake.
    let slept = app.supervisor.sleeps(&session_id);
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
            match app.supervisor.wake(&session_id, slept).await {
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
            let config = match app.supervisor.chat_home(&session) {
                Ok(None) => openremote_claude::conversations::config_dir(),
                account => account.ok().flatten(),
            };
            config.and_then(|cfg| {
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

pub(crate) fn supervisor_error(err: SupervisorError) -> Response {
    let status = match &err {
        SupervisorError::NotFound(_) => StatusCode::NOT_FOUND,
        SupervisorError::Conflict(_) => StatusCode::CONFLICT,
        SupervisorError::Harness(_) => StatusCode::BAD_REQUEST,
        SupervisorError::Store(_) | SupervisorError::Driver(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, &err.to_string())
}

pub(crate) fn error(status: StatusCode, message: &str) -> Response {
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

/// The most chats one stream carries: more than a window can show.
const CHATS_PER_STREAM: usize = 32;

/// `GET /chat-events?watch=<id>:<seq>,<id>` - the events of several chats on
/// one connection, each from its own cursor.
async fn chat_events(
    State(app): State<Arc<App>>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let Some(chats) = query.as_deref().and_then(watched_chats) else {
        return error(
            StatusCode::BAD_REQUEST,
            "watch must list chat ids, each with an optional :seq",
        );
    };
    let stream = crate::app::chats_stream(&app, chats);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn watched_chats(query: &str) -> Option<Vec<(SessionId, Option<u64>)>> {
    let list = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("watch="))?;
    let chats = list
        .split(',')
        .map(|chat| match chat.split_once(':') {
            Some((id, seq)) => Some((SessionId::parse(id)?, Some(seq.parse().ok()?))),
            None => Some((SessionId::parse(chat)?, None)),
        })
        .collect::<Option<Vec<_>>>()?;
    (chats.len() <= CHATS_PER_STREAM).then_some(chats)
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

#[cfg(test)]
mod bot_parity_http_tests {
    use std::io::Write as _;

    use axum::body::to_bytes;
    use tower::ServiceExt;

    use super::*;

    fn test_app(dir: &std::path::Path) -> Arc<App> {
        let store = Arc::new(std::sync::Mutex::new(
            openremote_core::Store::open(dir.to_path_buf()).expect("store"),
        ));
        let supervisor = crate::supervisor::Supervisor::new(
            Arc::clone(&store),
            crate::registry::HarnessRegistry::none(),
        );
        App::assemble(
            crate::app::AppOptions {
                data_dir: dir.to_path_buf(),
                token: "parity-token".into(),
                cloud: openremote_cloud::CloudConfig::from_env(),
            },
            store,
            supervisor,
        )
    }

    #[tokio::test]
    async fn a_typed_search_finds_messages_and_keeps_private_chats_from_other_devices() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        let id = insert_session(
            &app,
            openremote_core::SessionStatus::Idle,
            Some("scout"),
            Vec::new(),
            Some("Books"),
            &["Something else", "این كتاب را بخوان"],
        );
        let ask = |messages: Option<usize>, peer: bool| {
            let peer = peer.then(|| {
                Extension(crate::host::PeerOrigin(openremote_cloud::PeerContext {
                    device_id: openremote_core::DeviceId::new(),
                    name: "Laptop".into(),
                    kind: "machine".into(),
                    created_via: None,
                }))
            });
            let query = UnifiedSearchQuery {
                q: "کتاب".into(),
                messages,
                ..Default::default()
            };
            let answer = unified_search(State(Arc::clone(&app)), peer, Query(query));
            async move {
                let body = to_bytes(answer.await.into_body(), 1 << 20).await.unwrap();
                serde_json::from_slice::<Value>(&body).unwrap()
            }
        };
        let own = ask(Some(10), false).await;
        assert_eq!(own["complete"], true, "{own}");
        assert_eq!(own["found"], 1, "{own}");
        let hit = &own["messages"][0];
        assert_eq!(hit["session_id"], id.to_string());
        assert_eq!(hit["message_id"], "m-1");
        assert_eq!(hit["bot_id"], "scout");
        assert_eq!(hit["excerpt"], json!(["این ", "كتاب", " را بخوان"]));
        assert!(own.get("bots").is_none(), "{own}");
        let all = ask(None, false).await;
        assert_eq!(all["conversations"][0]["snippet"], "این كتاب را بخوان");
        // The chat was never synced: not a word of it, nor that it is there.
        let theirs = ask(Some(10), true).await;
        assert_eq!(theirs["messages"], json!([]), "{theirs}");
        assert_eq!(theirs["found"], 0, "{theirs}");
        assert_eq!(theirs["chats"], 0, "{theirs}");
    }

    fn insert_session(
        app: &App,
        status: openremote_core::SessionStatus,
        bot_id: Option<&str>,
        participants: Vec<String>,
        title: Option<&str>,
        messages: &[&str],
    ) -> SessionId {
        let sid = SessionId::new();
        let session = openremote_core::Session {
            id: sid,
            harness: "claude".into(),
            app_account_id: None,
            workspace: None,
            status,
            model: None,
            endpoint_id: None,
            effort: None,
            permission_mode: None,
            harness_session_ref: None,
            created_at: 100,
            updated_at: 100,
            last_prompt_at: None,
            last_error: None,
            next_turn: 1,
            fast: false,
            approved_tools: Vec::new(),
            executor: None,
            title: title.map(str::to_string),
            title_source: title.map(|_| openremote_core::TitleSource::User),
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: None,
            next_app: None,
            bot_id: bot_id.map(str::to_string),
            participant_bot_ids: participants,
            brief_mode: None,
            started_by: None,
            rule_id: None,
            imported_from: None,
            pinned: false,
            limit: None,
            moved_to: None,
            moving_to: None,
        };
        let mut payloads = vec![openremote_core::EventPayload::SessionCreated { session }];
        for (idx, text) in messages.iter().enumerate() {
            payloads.push(openremote_core::EventPayload::MessageAdded {
                message: openremote_core::ChatMessage {
                    id: format!("m-{idx}"),
                    turn: idx as u64,
                    role: openremote_core::MessageRole::User,
                    text: (*text).to_string(),
                    origin: None,
                    by: None,
                    images: Vec::new(),
                    media: Vec::new(),
                },
            });
        }
        let mut store = crate::supervisor::lock_recovering(&app.store);
        store.append_batch(sid, payloads).unwrap();
        sid
    }

    #[test]
    fn secret_vault_callback_and_import_routes_never_appear_in_peer_routes() {
        for (method, path, _) in PEER_ROUTES {
            assert!(
                !path.starts_with("/bots/secrets")
                    && !path.starts_with("/vault/")
                    && !path.contains("/callback-token")
                    && !path.starts_with("/bots/callbacks/")
                    && !path.contains("/webhooks/")
                    && !path.contains("/event-routines/")
                    && *path != "/assistant-imports",
                "{method} {path} must stay strictly local-only"
            );
        }
    }

    #[tokio::test]
    async fn post_sessions_enforces_deleted_readonly_bypass_and_group_validation() {
        let dir = tempfile::TempDir::new().unwrap();
        let app = test_app(dir.path());
        let auth = "Bearer parity-token";
        let console = router(Arc::clone(&app));

        let mut ro_bot =
            openremote_bots::BotConfig::new("ro-bot", "Read Only", "ro", "claude").unwrap();
        ro_bot.permission_mode = openremote_bots::PermissionMode::ReadOnly;
        app.bots.store.create_bot(&ro_bot, "# RO", "").unwrap();

        let del_bot =
            openremote_bots::BotConfig::new("del-bot", "Deleted", "del", "claude").unwrap();
        app.bots.store.create_bot(&del_bot, "# Del", "").unwrap();
        app.bots.store.soft_delete_bot("del-bot").unwrap();

        // 1. Deleted bot -> 409 Conflict.
        let r1 = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "request_id": "req-del-1",
                            "harness": "claude",
                            "bot_id": "del-bot"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::CONFLICT);

        // 2. ReadOnly bot with bypass_permissions -> 400 Bad Request.
        let r2 = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "request_id": "req-ro-bypass",
                            "harness": "claude",
                            "bot_id": "ro-bot",
                            "permission_mode": "bypass_permissions"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::BAD_REQUEST);

        // 3. Deleted participant bot -> 409 Conflict.
        let r3 = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "request_id": "req-group-del",
                            "harness": "claude",
                            "bot_id": "ro-bot",
                            "participant_bot_ids": ["del-bot"]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r3.status(), StatusCode::CONFLICT);

        // 4. Synced bot chat is no longer rejected with "bot chats are local-only".
        let r4 = console
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "request_id": "req-synced-bot",
                            "harness": "claude",
                            "bot_id": "ro-bot",
                            "synced": true
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body4 = String::from_utf8(
            to_bytes(r4.into_body(), 1024 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!body4.contains("local-only"), "got: {body4}");
    }

    /// The person at this computer may put a Cloud chat on their ChatGPT plan.
    /// Another device may not, on any route that takes a source or an account.
    #[tokio::test]
    async fn another_device_never_puts_a_chat_on_a_chatgpt_plan() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        let plan = "3f2b0c0e-1111-4222-8333-444455556666";
        let plans = dir.path().join("app-accounts/codex/chatgpt-plan");
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::write(plans.join(format!("{plan}.session")), "{}").unwrap();
        assert!(app.supervisor.names_plan(plan));
        let create = |source: Option<&str>, account: Option<&str>| CreateSessionBody {
            endpoint_id: source.map(String::from),
            app_account_id: account.map(String::from),
            ..serde_json::from_value(json!({"request_id": "new", "harness": "codex"})).unwrap()
        };
        for (source, account, status) in [
            (Some(plan), None, StatusCode::NOT_FOUND),
            (None, Some(plan), StatusCode::CONFLICT),
        ] {
            let peer = Some(Extension(PeerRequest));
            let body = Json(create(source, account));
            let refused = create_session(State(Arc::clone(&app)), None, peer, body).await;
            assert_eq!(refused.status(), status);
        }
        assert!(app.supervisor.sessions().is_empty());

        let status = openremote_core::SessionStatus::Stopped;
        let chat = insert_session(&app, status, None, Vec::new(), None, &[]).to_string();
        for (harness, source, account, status) in [
            ("codex", Some(plan), None, StatusCode::NOT_FOUND),
            ("claude", Some(plan), None, StatusCode::NOT_FOUND),
            ("codex", None, Some(plan), StatusCode::CONFLICT),
        ] {
            let body = json!({"request_id": "next", "harness": harness, "model": "gpt",
                "endpoint_id": source, "app_account_id": account});
            let refused = post_session_next_app(
                State(Arc::clone(&app)),
                AxumPath(chat.clone()),
                Some(Extension(PeerRequest)),
                Json(serde_json::from_value(body).unwrap()),
            )
            .await;
            assert_eq!(refused.status(), status);
        }
        let body = json!({"request_id": "switch", "expected_harness": "claude",
            "harness": "codex", "app_account_id": plan});
        let refused = post_session_app(
            State(Arc::clone(&app)),
            AxumPath(chat),
            Some(Extension(PeerRequest)),
            Json(serde_json::from_value(body).unwrap()),
        )
        .await;
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        // Refused by the route itself, before anything was tried.
        assert!(app.supervisor.receipt("switch").is_none());
    }

    #[tokio::test]
    async fn route_search_move_bot_and_members_enforce_parity_invariants() {
        let dir = tempfile::TempDir::new().unwrap();
        let app = test_app(dir.path());
        let auth = "Bearer parity-token";
        let console = router(Arc::clone(&app));

        let bot_a =
            openremote_bots::BotConfig::new("bot-a", "Zephyr Ops", "zephyr", "claude").unwrap();
        let bot_b = openremote_bots::BotConfig::new("bot-b", "Finance Helper", "finance", "claude")
            .unwrap();
        app.bots.store.create_bot(&bot_a, "# A", "").unwrap();
        app.bots.store.create_bot(&bot_b, "# B", "").unwrap();
        app.bots
            .store
            .write_connectors(
                "bot-a",
                &openremote_bots::ConnectorsConfig {
                    version: 1,
                    connectors: vec![openremote_bots::ConnectorConfig::Github(
                        openremote_bots::GithubConnector {
                            enabled: true,
                            app_credential_ref: "keychain/gh-token".into(),
                            webhook_secret_ref: None,
                            installation_id: None,
                            repositories: vec!["org/repo".into()],
                            mention_handle: None,
                            events: Vec::new(),
                        },
                    )],
                },
            )
            .unwrap();

        // 1. POST /sessions/route: @mention and unique GitHub app holder.
        let r_at = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions/route")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "prompt": "Hey @finance summarize invoices" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let j_at: Value =
            serde_json::from_slice(&to_bytes(r_at.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_at["bot_id"], "bot-b");
        assert_eq!(j_at["reason"], "at_mention");

        let r_gh = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/sessions/route")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "prompt": "Check my open GitHub pull request" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let j_gh: Value =
            serde_json::from_slice(&to_bytes(r_gh.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_gh["bot_id"], "bot-a");
        assert_eq!(j_gh["reason"], "unique_app_holder:github");

        // 2. GET /search: never matches conversation merely because bound Bot's name matched!
        let idle_sid = insert_session(
            &app,
            openremote_core::SessionStatus::Idle,
            Some("bot-a"),
            Vec::new(),
            Some("Quarterly Budget"),
            &["Review Q4 revenue numbers"],
        );
        let s_bot = console
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/search?q=zephyr")
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let j_s_bot: Value =
            serde_json::from_slice(&to_bytes(s_bot.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_s_bot["bots"].as_array().unwrap().len(), 1);
        assert!(
            j_s_bot["conversations"].as_array().unwrap().is_empty(),
            "conversation must not match solely on bot name: {j_s_bot}"
        );

        let s_msg = console
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/search?q=revenue")
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let j_s_msg: Value =
            serde_json::from_slice(&to_bytes(s_msg.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_s_msg["conversations"].as_array().unwrap().len(), 1);
        assert_eq!(j_s_msg["conversations"][0]["matched_in"], "message");

        // 3. PATCH /sessions/{id}/bot rejects streaming sessions and group chats,
        //    and on idle 1:1 chats migrates ONLY chat-bound routines.
        let streaming_sid = insert_session(
            &app,
            openremote_core::SessionStatus::Working,
            Some("bot-a"),
            Vec::new(),
            Some("Busy"),
            &[],
        );
        let r_busy = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PATCH)
                    .uri(format!("/sessions/{streaming_sid}/bot"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "bot_id": "bot-b" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_busy.status(), StatusCode::CONFLICT);

        let group_sid = insert_session(
            &app,
            openremote_core::SessionStatus::Idle,
            Some("bot-a"),
            vec!["bot-b".into()],
            Some("Group"),
            &[],
        );
        let r_grp = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PATCH)
                    .uri(format!("/sessions/{group_sid}/bot"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "bot_id": "bot-b" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_grp.status(), StatusCode::CONFLICT);

        // Attach a chat-bound Routine, an unrelated Routine, a Goal, and a CheckIn on bot-a.
        let bound_rt = app
            .bots
            .routines
            .create_routine(
                "bot-a",
                "local",
                "Bound routine",
                "Check budget",
                "0 9 * * *",
                "UTC",
                Some(idle_sid.to_string()),
                None,
                true,
            )
            .unwrap();
        let other_rt = app
            .bots
            .routines
            .create_routine(
                "bot-a",
                "local",
                "Other routine",
                "Check alerts",
                "0 10 * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();
        // Another bot's routine that names this chat.
        let foreign_rt = app
            .bots
            .routines
            .create_routine(
                "bot-c",
                "local",
                "Foreign routine",
                "Check prices",
                "0 11 * * *",
                "UTC",
                Some(idle_sid.to_string()),
                None,
                true,
            )
            .unwrap();
        let goal = app
            .bots
            .routines
            .create_goal(
                "bot-a",
                "local",
                "Close Q4",
                "Track close",
                None,
                true,
                false,
                Some(idle_sid.to_string()),
            )
            .unwrap();

        let r_move = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PATCH)
                    .uri(format!("/sessions/{idle_sid}/bot"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "bot_id": "bot-b" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_move.status(), StatusCode::OK);
        let j_move: Value =
            serde_json::from_slice(&to_bytes(r_move.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_move["session"]["bot_id"], "bot-b");
        assert_eq!(j_move["migrated_routine_ids"], json!([bound_rt.id]));

        // Verify unbound routine & goal stayed on bot-a!
        let all_routines = app.bots.routines.list_routines().unwrap();
        let foreign = all_routines.iter().find(|r| r.id == foreign_rt.id);
        assert_eq!(foreign.unwrap().bot_id, "bot-c");
        assert_eq!(
            all_routines
                .iter()
                .find(|r| r.id == bound_rt.id)
                .unwrap()
                .bot_id,
            "bot-b"
        );
        assert_eq!(
            all_routines
                .iter()
                .find(|r| r.id == other_rt.id)
                .unwrap()
                .bot_id,
            "bot-a"
        );
        assert_eq!(
            app.bots
                .routines
                .list_goals()
                .unwrap()
                .iter()
                .find(|g| g.id == goal.id)
                .unwrap()
                .bot_id,
            "bot-a"
        );
        let audits = app
            .bots
            .policy
            .query_audit(&openremote_bots::AuditQuery::default())
            .unwrap();
        assert!(
            audits
                .iter()
                .any(|a| a.action == "conversation.bot_changed")
        );

        // 4. POST /sessions/{id}/members & DELETE /sessions/{id}/members/{bot_id}.
        let r_add = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/sessions/{idle_sid}/members"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "bot_id": "bot-a" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_add.status(), StatusCode::OK);
        let j_add: Value =
            serde_json::from_slice(&to_bytes(r_add.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_add["participant_bot_ids"], json!(["bot-a"]));

        let r_rem = console
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri(format!("/sessions/{idle_sid}/members/bot-a"))
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_rem.status(), StatusCode::OK);
        let j_rem: Value =
            serde_json::from_slice(&to_bytes(r_rem.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j_rem["participant_bot_ids"], json!([]));
    }

    #[tokio::test]
    async fn assistant_imports_handle_chatgpt_dag_claude_zip_and_grok_idempotently() {
        let dir = tempfile::TempDir::new().unwrap();
        let app = test_app(dir.path());
        let auth = "Bearer parity-token";
        let console = router(Arc::clone(&app));

        // 1. ChatGPT mapping DAG (with an abandoned sibling branch that must be ignored).
        let chatgpt_payload = json!({
            "source": "chatgpt",
            "conversations": [{
                "id": "gpt-conv-1",
                "title": "Rust lifetimes",
                "create_time": 1700000000.0,
                "current_node": "n3",
                "mapping": {
                    "root": { "id": "root", "parent": null, "children": ["n1"], "message": null },
                    "n1": {
                        "id": "n1",
                        "parent": "root",
                        "children": ["n2", "n3"],
                        "message": { "author": { "role": "user" }, "content": { "parts": ["Explain borrows"] } }
                    },
                    "n2": {
                        "id": "n2",
                        "parent": "n1",
                        "children": [],
                        "message": { "author": { "role": "assistant" }, "content": { "parts": ["ABANDONED_BRANCH"] } }
                    },
                    "n3": {
                        "id": "n3",
                        "parent": "n1",
                        "children": [],
                        "message": { "author": { "role": "assistant" }, "content": { "parts": ["Active answer"] } }
                    }
                }
            }]
        });
        let r1 = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/assistant-imports")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(chatgpt_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::OK);
        let j1: Value =
            serde_json::from_slice(&to_bytes(r1.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(j1["imported_conversations"], 1);
        assert_eq!(j1["skipped_conversations"], 0);
        let sid = SessionId::parse(j1["session_ids"][0].as_str().unwrap()).unwrap();
        {
            let store = crate::supervisor::lock_recovering(&app.store);
            let s = store.session(&sid).unwrap();
            assert_eq!(s.imported_from.as_deref(), Some("chatgpt"));
            let evs = store.events_after(&sid, None).unwrap();
            let texts: Vec<String> = evs
                .into_iter()
                .filter_map(|e| match e.payload {
                    openremote_core::EventPayload::MessageAdded { message } => Some(message.text),
                    _ => None,
                })
                .collect();
            assert_eq!(texts, vec!["Explain borrows", "Active answer"]);
        }

        // Re-importing same ChatGPT payload is strictly idempotent.
        let r1_dup = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/assistant-imports")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(chatgpt_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let j1_dup: Value =
            serde_json::from_slice(&to_bytes(r1_dup.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j1_dup["imported_conversations"], 0);
        assert_eq!(j1_dup["skipped_conversations"], 1);

        // 2. Claude ZIP export containing conversations.json + projects.json -> private Bot.
        let mut zip_buf = Vec::new();
        {
            let cursor = std::io::Cursor::new(&mut zip_buf);
            let mut writer = zip::ZipWriter::new(cursor);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("conversations.json", opts).unwrap();
            writer
                .write_all(
                    json!([{
                        "uuid": "claude-c-1",
                        "name": "Design review",
                        "created_at": "2026-01-02T03:04:05Z",
                        "chat_messages": [
                            { "sender": "human", "text": "Critique this API" },
                            { "sender": "assistant", "text": "Looks solid" }
                        ]
                    }])
                    .to_string()
                    .as_bytes(),
                )
                .unwrap();
            writer.start_file("projects.json", opts).unwrap();
            writer
                .write_all(
                    json!([{
                        "uuid": "claude-p-1",
                        "name": "Launch Writer",
                        "description": "Writes crisp release notes",
                        "prompt_template": "Always be concise and factual."
                    }])
                    .to_string()
                    .as_bytes(),
                )
                .unwrap();
            writer.finish().unwrap();
        }
        let r2 = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/assistant-imports")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/zip")
                    .body(Body::from(zip_buf.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::OK);
        let j2: Value =
            serde_json::from_slice(&to_bytes(r2.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(j2["source"], "claude");
        assert_eq!(j2["imported_conversations"], 1);
        assert_eq!(j2["imported_bots"], 1);
        let imported_bot_id = j2["bot_ids"][0].as_str().unwrap();
        let imported_bot = app.bots.store.load_bot(imported_bot_id).unwrap();
        assert_eq!(
            imported_bot.config.visibility,
            openremote_bots::BotVisibility::Private
        );
        assert!(imported_bot.soul_md.contains("Always be concise"));

        // Re-importing same ZIP produces zero duplicates.
        let r2_dup = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/assistant-imports")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/zip")
                    .body(Body::from(zip_buf))
                    .unwrap(),
            )
            .await
            .unwrap();
        let j2_dup: Value =
            serde_json::from_slice(&to_bytes(r2_dup.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(j2_dup["imported_conversations"], 0);
        assert_eq!(j2_dup["skipped_conversations"], 1);
        assert_eq!(j2_dup["imported_bots"], 0);
        assert_eq!(j2_dup["skipped_bots"], 1);

        // 3. Grok nested export.
        let grok_payload = json!({
            "source": "grok",
            "conversations": {
                "conversations": [{
                    "conversation": { "id": "grok-1", "title": "SpaceX telemetry" },
                    "responses": [
                        { "response": { "sender": "human", "message": "Max-Q altitude?" } },
                        { "response": { "sender": "assistant", "message": "About 12 km." } }
                    ]
                }]
            }
        });
        let r3 = console
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/assistant-imports")
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(grok_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r3.status(), StatusCode::OK);
        let j3: Value =
            serde_json::from_slice(&to_bytes(r3.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(j3["source"], "grok");
        assert_eq!(j3["imported_conversations"], 1);
    }
}
