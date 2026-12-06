//! Standalone OpenAPI 3.1.0 specification builder and Axum route serving
//! `GET /openapi.json`.
//!
//! Documents the daemon's real route paths (no `/api/` prefix) using plain
//! `serde_json` values so no code-generation macros or external OpenAPI crates
//! are required.

use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};

/// Axum sub-router serving `GET /openapi.json`.
pub fn router() -> Router {
    Router::new().route("/openapi.json", get(serve_openapi))
}

async fn serve_openapi() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-store")], Json(spec_json()))
}

/// Build the OpenAPI 3.1.0 JSON specification for the OpenRemote daemon API.
pub fn spec_json() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "OpenRemote Daemon API",
            "version": env!("CARGO_PKG_VERSION"),
            "summary": "Local loopback HTTP and SSE API for supervising AI coding Apps, machines, bots, and guest pairing.",
            "license": {
                "name": "AGPL-3.0-only"
            }
        },
        "servers": [
            {
                "url": "http://127.0.0.1:{port}",
                "description": "Local loopback daemon instance (port published in <data_dir>/mcp-port)",
                "variables": {
                    "port": {
                        "default": "4096"
                    }
                }
            }
        ],
        "security": [
            { "bearerAuth": [] }
        ],
        "components": {
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "Local daemon bearer token stored in <data_dir>/token."
                },
                "webhookKey": {
                    "type": "apiKey",
                    "in": "header",
                    "name": "X-OpenRemote-Webhook-Key",
                    "description": "Per-automation webhook secret key for /hooks/{id}."
                }
            },
            "schemas": schemas()
        },
        "paths": paths()
    })
}

fn schemas() -> Value {
    json!({
        "ErrorResponse": {
            "type": "object",
            "required": ["error"],
            "properties": {
                "error": { "type": "string" },
                "code": { "type": "string" }
            }
        },
        "HealthResponse": {
            "type": "object",
            "required": ["ok"],
            "properties": {
                "ok": { "type": "boolean" }
            }
        },
        "CapabilitiesResponse": {
            "type": "object",
            "required": ["daemon", "harnesses"],
            "properties": {
                "daemon": { "type": "string" },
                "harnesses": {
                    "type": "array",
                    "items": { "$ref": "#/components/schemas/Harness" }
                },
                "commands_rev": { "type": "integer", "minimum": 0 }
            }
        },
        "Harness": {
            "type": "object",
            "required": ["id", "name", "available", "enabled"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "path": { "type": ["string", "null"] },
                "version": { "type": ["string", "null"] },
                "available": { "type": "boolean" },
                "enabled": { "type": "boolean" },
                "fast_supported": { "type": "boolean" },
                "signed_in": { "type": ["boolean", "null"] },
                "default_model": { "type": ["string", "null"] }
            }
        },
        "Session": {
            "type": "object",
            "required": ["id", "harness", "status"],
            "properties": {
                "id": { "type": "string" },
                "harness": { "type": "string" },
                "status": {
                    "type": "string",
                    "enum": ["starting", "working", "waiting", "idle", "stopped", "failed"]
                },
                "title": { "type": ["string", "null"] },
                "workspace": { "type": ["string", "null"] },
                "model": { "type": ["string", "null"] },
                "effort": { "type": ["string", "null"] },
                "permission_mode": { "type": ["string", "null"] },
                "harness_session_ref": { "type": ["string", "null"] }
            }
        },
        "CreateSessionRequest": {
            "type": "object",
            "required": ["request_id", "harness"],
            "properties": {
                "request_id": { "type": "string" },
                "harness": { "type": "string", "description": "App id (e.g. claude, codex, grok, pi, opencode, agy, or a configured ACP id)." },
                "workspace": { "type": ["string", "null"] },
                "model": { "type": ["string", "null"] },
                "effort": { "type": ["string", "null"] },
                "permission_mode": { "type": ["string", "null"] },
                "fast": { "type": "boolean", "default": false }
            }
        },
        "PromptRequest": {
            "type": "object",
            "required": ["request_id"],
            "properties": {
                "request_id": { "type": "string" },
                "text": { "type": "string", "default": "" },
                "mentioned_chats": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            }
        },
        "RequestIdBody": {
            "type": "object",
            "required": ["request_id"],
            "properties": {
                "request_id": { "type": "string" }
            }
        },
        "TurnSnapshot": {
            "type": "object",
            "required": ["turn_id", "pre_turn_tree_sha"],
            "properties": {
                "turn_id": { "type": "string" },
                "pre_turn_tree_sha": { "type": "string" },
                "post_turn_tree_sha": { "type": ["string", "null"] },
                "created_at": { "type": "integer" }
            }
        },
        "RevertRequest": {
            "type": "object",
            "properties": {
                "request_id": { "type": "string" },
                "mode": {
                    "type": "string",
                    "enum": ["files_only", "files_and_rewind"],
                    "default": "files_only"
                },
                "force": { "type": "boolean", "default": false }
            }
        },
        "RevertConflict": {
            "type": "object",
            "required": ["error", "code", "modified_paths"],
            "properties": {
                "error": { "type": "string" },
                "code": { "type": "string", "const": "dirty_since_turn" },
                "modified_paths": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            }
        },
        "ForkRequest": {
            "type": "object",
            "required": ["before_message_id"],
            "properties": {
                "request_id": { "type": "string" },
                "before_message_id": { "type": "string" },
                "exclusive": { "type": "boolean", "default": true }
            }
        },
        "WakeResponse": {
            "type": "object",
            "required": ["session_id", "state"],
            "properties": {
                "session_id": { "type": "string" },
                "state": {
                    "type": "string",
                    "enum": ["running", "busy", "waking", "sleeping"]
                },
                "resume_id": { "type": ["string", "null"] }
            }
        },
        "RecoveryPreflight": {
            "type": "object",
            "required": ["status", "action"],
            "properties": {
                "status": {
                    "type": "string",
                    "enum": ["ready", "empty", "missing", "unavailable"]
                },
                "action": {
                    "type": "string",
                    "enum": ["retry_resume", "fork_fresh"]
                },
                "truncated_tail": { "type": "boolean" }
            }
        },
        "MachineView": {
            "type": "object",
            "required": ["id", "name", "status"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "status": { "type": "string" }
            }
        },
        "InstalledPlugin": {
            "type": "object",
            "required": ["name", "marketplace", "enabled"],
            "properties": {
                "name": { "type": "string" },
                "marketplace": { "type": "string" },
                "enabled": { "type": "boolean" }
            }
        },
        "AutomationRule": {
            "type": "object",
            "required": ["id", "name", "enabled"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "enabled": { "type": "boolean" }
            }
        },
        "EnabledBody": {
            "type": "object",
            "required": ["request_id", "enabled"],
            "properties": {
                "request_id": { "type": "string" },
                "enabled": { "type": "boolean" }
            }
        },
        "BotSummary": {
            "type": "object",
            "required": ["id", "name", "harness_id"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "handle": { "type": ["string", "null"] },
                "harness_id": { "type": "string" },
                "memory_mode": {
                    "type": "string",
                    "enum": ["openremote", "harness_native"]
                },
                "enabled": { "type": "boolean" }
            }
        },
        "BotTemplate": {
            "type": "object",
            "required": ["id", "name", "description"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "description": { "type": "string" },
                "category": { "type": "string" }
            }
        },
        "GuestPairingView": {
            "type": "object",
            "required": ["phones", "relay_online", "invite_active"],
            "properties": {
                "phones": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["id", "name", "paired_at", "workspace"],
                        "properties": {
                            "id": { "type": "string", "format": "uuid" },
                            "name": { "type": "string" },
                            "paired_at": { "type": "integer" },
                            "workspace": { "type": "boolean" }
                        }
                    }
                },
                "relay_online": { "type": "boolean" },
                "invite_active": { "type": "boolean" },
                "notice": { "type": ["string", "null"] }
            }
        },
        "GuestInviteResponse": {
            "type": "object",
            "required": ["url", "expires_at", "phones", "relay_online", "invite_active"],
            "properties": {
                "url": {
                    "type": "string",
                    "description": "Pairing URL carrying the one-time invite secret exclusively in its # fragment."
                },
                "expires_at": { "type": "integer" },
                "phones": {
                    "type": "array",
                    "items": { "type": "object" }
                },
                "relay_online": { "type": "boolean" },
                "invite_active": { "type": "boolean" }
            }
        },
        "Receipt": {
            "type": "object",
            "required": ["request_id", "status"],
            "properties": {
                "request_id": { "type": "string" },
                "session_id": { "type": ["string", "null"] },
                "status": {
                    "type": "string",
                    "enum": ["accepted", "completed", "failed", "unknown"]
                },
                "result": {},
                "error": { "type": ["string", "null"] }
            }
        }
    })
}

fn path_id_param(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "in": "path",
        "required": true,
        "description": description,
        "schema": { "type": "string" }
    })
}

fn json_body(schema_ref: &str) -> Value {
    json!({
        "required": true,
        "content": {
            "application/json": {
                "schema": { "$ref": schema_ref }
            }
        }
    })
}

fn json_response(description: &str, schema: Value) -> Value {
    json!({
        "description": description,
        "content": {
            "application/json": {
                "schema": schema
            }
        }
    })
}

fn ref_schema(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn array_of(name: &str) -> Value {
    json!({ "type": "array", "items": ref_schema(name) })
}

fn paths() -> Value {
    json!({
        "/healthz": {
            "get": {
                "operationId": "getHealth",
                "summary": "Check local daemon liveness",
                "security": [],
                "responses": {
                    "200": json_response("Daemon is reachable", ref_schema("HealthResponse"))
                }
            }
        },
        "/openapi.json": {
            "get": {
                "operationId": "getOpenApiSpec",
                "summary": "Return this OpenAPI 3.1.0 document",
                "security": [],
                "responses": {
                    "200": json_response("OpenAPI 3.1.0 specification", json!({ "type": "object" }))
                }
            }
        },
        "/capabilities": {
            "get": {
                "operationId": "getCapabilities",
                "summary": "Report daemon version and probed App availability",
                "responses": {
                    "200": json_response("Daemon capabilities", ref_schema("CapabilitiesResponse"))
                }
            }
        },
        "/sessions": {
            "get": {
                "operationId": "listSessions",
                "summary": "List local and synced chats",
                "responses": {
                    "200": json_response("Chat list", array_of("Session"))
                }
            },
            "post": {
                "operationId": "createSession",
                "summary": "Create a new chat on an App",
                "requestBody": json_body("#/components/schemas/CreateSessionRequest"),
                "responses": {
                    "200": json_response("Created chat", ref_schema("Session")),
                    "400": json_response("Invalid request", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}": {
            "parameters": [path_id_param("id", "Session UUID")],
            "get": {
                "operationId": "getSession",
                "summary": "Fetch one chat by id",
                "responses": {
                    "200": json_response("Chat details", ref_schema("Session")),
                    "404": json_response("Chat not found", ref_schema("ErrorResponse"))
                }
            },
            "delete": {
                "operationId": "deleteSession",
                "summary": "Delete a stopped chat",
                "responses": {
                    "200": json_response("Deleted", json!({ "type": "object" })),
                    "404": json_response("Chat not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/prompts": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "sendPrompt",
                "summary": "Send a user prompt to a chat",
                "requestBody": json_body("#/components/schemas/PromptRequest"),
                "responses": {
                    "200": json_response("Prompt accepted", ref_schema("Receipt")),
                    "409": json_response("Turn already active", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/events": {
            "parameters": [
                path_id_param("id", "Session UUID"),
                {
                    "name": "after",
                    "in": "query",
                    "required": false,
                    "description": "Replay events strictly after this monotonic sequence number.",
                    "schema": { "type": "integer", "minimum": 0 }
                }
            ],
            "get": {
                "operationId": "streamSessionEvents",
                "summary": "Stream chat events as Server-Sent Events",
                "responses": {
                    "200": {
                        "description": "SSE event stream",
                        "content": {
                            "text/event-stream": {
                                "schema": { "type": "string" }
                            }
                        }
                    },
                    "404": json_response("Chat not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/stop": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "stopSession",
                "summary": "Stop a running chat process",
                "requestBody": json_body("#/components/schemas/RequestIdBody"),
                "responses": {
                    "200": json_response("Stopped chat", ref_schema("Session"))
                }
            }
        },
        "/sessions/{id}/interrupt": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "interruptSession",
                "summary": "Interrupt the active turn of a chat",
                "requestBody": json_body("#/components/schemas/RequestIdBody"),
                "responses": {
                    "200": json_response("Interrupt sent", ref_schema("Receipt"))
                }
            }
        },
        "/sessions/{id}/resume": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "resumeSession",
                "summary": "Resume a stopped chat",
                "requestBody": json_body("#/components/schemas/RequestIdBody"),
                "responses": {
                    "200": json_response("Resumed chat", ref_schema("Session"))
                }
            }
        },
        "/sessions/{id}/snapshots": {
            "parameters": [path_id_param("id", "Session UUID")],
            "get": {
                "operationId": "listSessionSnapshots",
                "summary": "List per-turn shadow git snapshots for a local chat",
                "responses": {
                    "200": json_response("Turn snapshots", array_of("TurnSnapshot"))
                }
            }
        },
        "/sessions/{id}/turns/{turn_id}/revert": {
            "parameters": [
                path_id_param("id", "Session UUID"),
                path_id_param("turn_id", "Turn identifier")
            ],
            "post": {
                "operationId": "revertSessionTurn",
                "summary": "Restore workspace files (and optionally rewind transcript) to before a turn",
                "requestBody": json_body("#/components/schemas/RevertRequest"),
                "responses": {
                    "200": json_response("Reverted cleanly", json!({ "type": "object" })),
                    "409": json_response("Working tree changed since the turn ended", ref_schema("RevertConflict"))
                }
            }
        },
        "/sessions/{id}/fork": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "forkSession",
                "summary": "Fork a local chat before a chosen message without mutating the original",
                "requestBody": json_body("#/components/schemas/ForkRequest"),
                "responses": {
                    "200": json_response("Forked chat", ref_schema("Session")),
                    "404": json_response("Chat or message not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/wake": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "wakeSession",
                "summary": "Wake an idle-sleeping chat process",
                "responses": {
                    "200": json_response("Wake state", ref_schema("WakeResponse"))
                }
            }
        },
        "/sessions/{id}/recovery": {
            "parameters": [path_id_param("id", "Session UUID")],
            "get": {
                "operationId": "getSessionRecovery",
                "summary": "Run recovery preflight checks on a chat's persisted session state",
                "responses": {
                    "200": json_response("Recovery preflight result", ref_schema("RecoveryPreflight"))
                }
            }
        },
        "/harnesses": {
            "get": {
                "operationId": "listHarnesses",
                "summary": "List available Apps (native, plugin, and ACP)",
                "responses": {
                    "200": json_response("Probed Apps", array_of("Harness"))
                }
            }
        },
        "/harnesses/{id}/models": {
            "parameters": [path_id_param("id", "App id")],
            "get": {
                "operationId": "listHarnessModels",
                "summary": "List models advertised by an App in its own vocabulary",
                "responses": {
                    "200": json_response("Model catalog", json!({ "type": "array", "items": { "type": "object" } }))
                }
            }
        },
        "/machines": {
            "get": {
                "operationId": "listMachines",
                "summary": "List local and Cloud-linked machines",
                "responses": {
                    "200": json_response("Machines", array_of("MachineView"))
                }
            },
            "post": {
                "operationId": "createMachine",
                "summary": "Register a machine entry",
                "responses": {
                    "200": json_response("Created machine", ref_schema("MachineView"))
                }
            }
        },
        "/machines/{id}": {
            "parameters": [path_id_param("id", "Machine UUID")],
            "get": {
                "operationId": "getMachine",
                "summary": "Fetch status and details for one machine",
                "responses": {
                    "200": json_response("Machine details", ref_schema("MachineView")),
                    "404": json_response("Machine not found", ref_schema("ErrorResponse"))
                }
            },
            "delete": {
                "operationId": "deleteMachine",
                "summary": "Remove a machine entry",
                "responses": {
                    "200": json_response("Removed", json!({ "type": "object" }))
                }
            }
        },
        "/plugins": {
            "get": {
                "operationId": "listPlugins",
                "summary": "List installed plugins",
                "responses": {
                    "200": json_response("Installed plugins", array_of("InstalledPlugin"))
                }
            }
        },
        "/automations": {
            "get": {
                "operationId": "listAutomations",
                "summary": "List configured automation rules",
                "responses": {
                    "200": json_response("Automation rules", array_of("AutomationRule"))
                }
            }
        },
        "/automations/{id}/run": {
            "parameters": [path_id_param("id", "Automation rule UUID")],
            "post": {
                "operationId": "runAutomation",
                "summary": "Trigger an automation rule immediately",
                "requestBody": json_body("#/components/schemas/RequestIdBody"),
                "responses": {
                    "200": json_response("Automation run started", ref_schema("Session"))
                }
            }
        },
        "/automations/{id}/enabled": {
            "parameters": [path_id_param("id", "Automation rule UUID")],
            "post": {
                "operationId": "setAutomationEnabled",
                "summary": "Pause or resume an automation rule",
                "requestBody": json_body("#/components/schemas/EnabledBody"),
                "responses": {
                    "200": json_response("Updated rule", ref_schema("AutomationRule"))
                }
            }
        },
        "/bots": {
            "get": {
                "operationId": "listBots",
                "summary": "List configured local bots",
                "responses": {
                    "200": json_response("Bots", array_of("BotSummary"))
                }
            },
            "post": {
                "operationId": "createBot",
                "summary": "Create a new persistent bot",
                "responses": {
                    "200": json_response("Created bot", ref_schema("BotSummary"))
                }
            }
        },
        "/bots/templates": {
            "get": {
                "operationId": "listBotTemplates",
                "summary": "List curated starter bot templates",
                "responses": {
                    "200": json_response("Bot starter templates", array_of("BotTemplate"))
                }
            }
        },
        "/hooks/{id}": {
            "parameters": [path_id_param("id", "Automation webhook id")],
            "post": {
                "operationId": "invokeWebhook",
                "summary": "Trigger a webhook-backed automation rule using its per-rule secret",
                "security": [{ "webhookKey": [] }],
                "responses": {
                    "200": json_response("Webhook accepted", json!({ "type": "object" })),
                    "401": json_response("Invalid webhook key", ref_schema("ErrorResponse"))
                }
            }
        },
        "/pairing/code": {
            "post": {
                "operationId": "mintGuestPairingCode",
                "summary": "Mint a short-lived read-only guest QR invite over the outbound relay",
                "responses": {
                    "200": json_response("Guest invite URL", ref_schema("GuestInviteResponse"))
                }
            }
        },
        "/pairing/workspace-code": {
            "post": {
                "operationId": "mintGuestWorkspacePairingCode",
                "summary": "Mint a short-lived remote workspace guest QR invite over the outbound relay",
                "responses": {
                    "200": json_response("Workspace guest invite URL", ref_schema("GuestInviteResponse"))
                }
            }
        },
        "/pairing/cancel": {
            "post": {
                "operationId": "cancelGuestPairingInvite",
                "summary": "Cancel the currently active guest pairing invite",
                "responses": {
                    "200": json_response("Current pairing state", ref_schema("GuestPairingView"))
                }
            }
        },
        "/pairing/phones": {
            "get": {
                "operationId": "listGuestPhones",
                "summary": "List paired guest devices and relay connectivity state",
                "responses": {
                    "200": json_response("Paired guest devices", ref_schema("GuestPairingView"))
                }
            }
        },
        "/pairing/phones/{id}/revoke": {
            "parameters": [path_id_param("id", "Guest device UUID")],
            "post": {
                "operationId": "revokeGuestPhone",
                "summary": "Revoke one paired guest device",
                "responses": {
                    "200": json_response("Updated guest device list", ref_schema("GuestPairingView")),
                    "404": json_response("Guest device not found", ref_schema("ErrorResponse"))
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use super::*;

    fn collect_refs<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
        match value {
            Value::Object(map) => {
                if let Some(r) = map.get("$ref").and_then(Value::as_str) {
                    out.push(r);
                }
                for v in map.values() {
                    collect_refs(v, out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    collect_refs(item, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn spec_is_valid_openapi_3_1_0_with_required_paths_and_resolvable_refs() {
        let doc = spec_json();
        assert_eq!(doc["openapi"], "3.1.0");
        assert_eq!(doc["info"]["license"]["name"], "AGPL-3.0-only");
        assert_eq!(
            doc["components"]["securitySchemes"]["bearerAuth"]["scheme"],
            "bearer"
        );

        let paths = doc["paths"].as_object().expect("paths object");
        let required_paths = [
            "/healthz",
            "/sessions",
            "/sessions/{id}",
            "/sessions/{id}/snapshots",
            "/sessions/{id}/turns/{turn_id}/revert",
            "/sessions/{id}/fork",
            "/sessions/{id}/wake",
            "/sessions/{id}/recovery",
            "/harnesses",
            "/machines",
            "/plugins",
            "/bots",
            "/hooks/{id}",
            "/pairing/code",
            "/pairing/workspace-code",
            "/pairing/cancel",
            "/pairing/phones",
            "/pairing/phones/{id}/revoke",
            "/openapi.json",
        ];
        for path in required_paths {
            assert!(paths.contains_key(path), "missing OpenAPI path {path}");
        }
        // Real daemon routes never use an `/api/` prefix.
        for path in paths.keys() {
            assert!(
                !path.starts_with("/api/"),
                "unexpected /api/ prefix on OpenAPI path {path}"
            );
        }

        // Every `$ref` must resolve to an existing component schema.
        let schemas = doc["components"]["schemas"]
            .as_object()
            .expect("schemas object");
        let mut refs = Vec::new();
        collect_refs(&doc, &mut refs);
        assert!(!refs.is_empty());
        for target in refs {
            let name = target
                .strip_prefix("#/components/schemas/")
                .unwrap_or_else(|| panic!("unexpected $ref target: {target}"));
            assert!(
                schemas.contains_key(name),
                "unresolved $ref schema '{name}'"
            );
        }

        // Every operationId must be unique and serialized spec contains zero em dashes.
        let mut op_ids = HashSet::new();
        for item in paths.values() {
            for (method, op) in item.as_object().into_iter().flatten() {
                if matches!(method.as_str(), "get" | "post" | "put" | "patch" | "delete") {
                    let op_id = op["operationId"].as_str().expect("operationId must be set");
                    assert!(op_ids.insert(op_id), "duplicate operationId {op_id}");
                }
            }
        }
        let serialized = serde_json::to_string(&doc).unwrap();
        assert!(!serialized.contains('\u{2014}'));
    }

    #[tokio::test]
    async fn openapi_router_serves_spec_over_get_openapi_json() {
        let resp = router()
            .oneshot(
                Request::builder()
                    .uri("/openapi.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let parsed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed["openapi"], "3.1.0");
    }
}
