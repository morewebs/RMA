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
                "name": "Mozilla Public License 2.0",
                "identifier": env!("CARGO_PKG_LICENSE")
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

fn merge_objects(parts: Vec<Value>) -> Value {
    let mut map = serde_json::Map::new();
    for part in parts {
        if let Value::Object(entries) = part {
            map.extend(entries);
        }
    }
    Value::Object(map)
}

fn schemas() -> Value {
    merge_objects(vec![
        core_schemas(),
        extension_schemas(),
        crate::features::openapi_schemas(),
    ])
}

fn core_schemas() -> Value {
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
                "commands_rev": { "type": "integer", "minimum": 0 },
                "plugins_rev": { "type": "integer", "minimum": 0 },
                "chat_app_switch": { "type": "boolean" },
                "chat_next_app": { "type": "boolean" },
                "app_account_choice": {
                    "type": "boolean",
                    "description": "App switches, bots and automations on this machine take app_account_id. Absent on versions that would ignore it"
                },
                "integration_level": {
                    "type": "string",
                    "enum": ["direct", "standard"]
                }
            }
        },
        "CodexKind": {
            "type": "string",
            "enum": ["desktop_app", "cli"],
            "description": "The Codex in the ChatGPT desktop app, or the Codex CLI."
        },
        "Harness": {
            "type": "object",
            "required": ["id", "name", "available", "enabled"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "icon_data_url": {
                    "type": "string",
                    "description": "A plugin App's own mark as a data URL (image/svg+xml or image/png), shown as an image. Absent when the plugin ships none that can be used."
                },
                "path": { "type": ["string", "null"] },
                "version": { "type": ["string", "null"] },
                "available": { "type": "boolean" },
                "enabled": { "type": "boolean" },
                "fast_supported": { "type": "boolean" },
                "prompt_suggestions": {
                    "type": "boolean",
                    "description": "Whether the App's suggestions for the next message are on. Absent when it has none."
                },
                "codex_installs": {
                    "type": "object",
                    "description": "Codex where the ChatGPT app has one: which there are, and the kind the user chose. Absent when there is nothing to choose.",
                    "required": ["chosen", "found"],
                    "properties": {
                        "chosen": { "type": ["string", "null"], "enum": ["desktop_app", "cli", null] },
                        "found": { "type": "array", "items": {
                            "type": "object",
                            "required": ["kind", "version", "in_use"],
                            "properties": {
                                "kind": ref_schema("CodexKind"),
                                "version": { "type": ["string", "null"] },
                                "in_use": { "type": "boolean" },
                                "problem": { "type": "string" }
                            }
                        }}
                    }
                },
                "signed_in": { "type": ["boolean", "null"] },
                "sign_in_methods": {
                    "type": "array",
                    "description": "Codex sign-in methods available through this connection.",
                    "items": { "type": "string", "enum": ["device_code", "browser_oauth", "chatgpt_plan"] }
                },
                "default_model": { "type": ["string", "null"] },
                "latest_version": { "type": ["string", "null"] },
                "update_available": { "type": "boolean" },
                "updating": { "type": "boolean" },
                "update_command": { "type": ["string", "null"] }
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
                "limit": { "type": "object", "description": "The App limit that stopped this chat: harness, since, reset when known, and next when RMA goes on by itself. Absent when there is none" },
                "moved_to": { "type": "object", "description": "The `device` and `chat` this chat goes on in, after it moved to another machine. Prompts are refused while it is there" },
                "moving_to": { "type": "object", "description": "The `device` this chat is moving to, until that ends. It has a `chat` too from the moment the new chat may exist there" },
                "title": { "type": ["string", "null"] },
                "last_prompt_at": { "type": ["integer", "null"], "description": "When the user last sent this chat a message (ms). Absent: not since the daemon began to keep it." },
                "workspace": { "type": ["string", "null"] },
                "model": { "type": ["string", "null"] },
                "effort": { "type": ["string", "null"] },
                "permission_mode": { "type": ["string", "null"] },
                "harness_session_ref": { "type": ["string", "null"] },
                "bot_id": { "type": ["string", "null"] },
                "participant_bot_ids": {
                    "type": "array",
                    "items": { "type": "string" }
                },
                "brief_mode": {
                    "type": ["string", "null"],
                    "enum": ["interactive", "look_around", "memory_upkeep", null]
                },
                "started_by": { "type": ["string", "null"], "description": "What started a chat when no person did: routine, handoff or webhook for a bot's, automation for a run of a rule. Absent when a person started it, and on chats made before this was kept." },
                "rule_id": { "type": ["string", "null"], "description": "The automation rule, when started_by is automation" },
                "imported_from": { "type": ["string", "null"] },
                "pinned": { "type": "boolean" }
            }
        },
        "CreateSessionRequest": {
            "type": "object",
            "required": ["request_id", "harness"],
            "properties": {
                "request_id": { "type": "string" },
                "harness": { "type": "string", "description": "App id (e.g. claude, codex, grok, pi, opencode, agy, kilo, muse, freehand, or a configured ACP id)." },
                "workspace": { "type": ["string", "null"] },
                "model": { "type": ["string", "null"] },
                "effort": { "type": ["string", "null"] },
                "permission_mode": { "type": ["string", "null"] },
                "fast": { "type": "boolean", "default": false },
                "bot_id": { "type": ["string", "null"] },
                "participant_bot_ids": {
                    "type": "array",
                    "items": { "type": "string" }
                }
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
        }
    })
}

fn extension_schemas() -> Value {
    json!({
        "AutomationRule": {
            "type": "object",
            "required": ["id", "name", "enabled"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "app_account_id": { "type": "string", "description": "The added account its chats run on. Absent for the App's existing sign-in" },
                "enabled": { "type": "boolean" },
                "quiet_minutes": { "type": "integer", "minimum": 5, "maximum": 1440, "description": "A run in which nothing happens for so long is stopped. Absent is 120. Every run is stopped after a day" },
                "trigger": {
                    "type": "object",
                    "required": ["kind"],
                    "description": "A webhook, or a schedule with exactly one of time, cron, every_minutes and once_at. Times are on the clock of the machine the rule runs on",
                    "properties": {
                        "kind": { "type": "string", "enum": ["schedule", "webhook"] },
                        "time": { "type": "string", "description": "HH:MM, every day" },
                        "cron": { "type": "string", "description": "One time on chosen days of the week: 0 18 * * 1-5 is every weekday at 18:00, 30 9 * * 1,4 is Monday and Thursday at 09:30. Sunday is 0" },
                        "every_minutes": { "type": "integer", "minimum": 1, "maximum": 1440 },
                        "once_at": { "type": "integer", "description": "One time only, as Unix milliseconds" },
                        "key": { "type": "string", "description": "The webhook's secret" }
                    }
                },
                "runs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "status": { "type": "string", "enum": ["running", "completed", "failed", "interrupted", "unknown"] },
                            "error": { "type": "string", "description": "Why the run failed, when RMA knows" }
                        }
                    }
                }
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
                "app_account_id": { "type": "string", "description": "The added account the bot runs on. Absent for the App's existing sign-in" },
                "memory_mode": {
                    "type": "string",
                    "enum": ["openremote", "harness_native"]
                },
                "enabled": { "type": "boolean" }
            }
        },
        "BotListResponse": {
            "type": "object",
            "required": ["bots"],
            "properties": {
                "bots": {
                    "type": "array",
                    "items": { "$ref": "#/components/schemas/BotSummary" }
                }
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
        "BotTemplateListResponse": {
            "type": "object",
            "required": ["templates"],
            "properties": {
                "templates": {
                    "type": "array",
                    "items": { "$ref": "#/components/schemas/BotTemplate" }
                }
            }
        },
        "MarketplaceSummary": {
            "type": "object",
            "required": ["name"],
            "properties": {
                "name": { "type": "string" },
                "enabled": { "type": "boolean" },
                "source": { "type": "string" }
            }
        },
        "McpServer": {
            "type": "object",
            "required": ["id", "name"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "enabled": { "type": "boolean" }
            }
        },
        "Project": {
            "type": "object",
            "required": ["id", "name"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "folders": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            }
        },
        "SkillEntry": {
            "type": "object",
            "required": ["name", "enabled"],
            "properties": {
                "name": { "type": "string" },
                "description": { "type": ["string", "null"] },
                "enabled": { "type": "boolean" }
            }
        },
        "ModelEndpoint": {
            "type": "object",
            "required": ["id", "name", "base_url"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "base_url": { "type": "string" },
                "enabled": { "type": "boolean" }
            }
        },
        "ModelConnection": {
            "type": "object",
            "required": ["id", "name", "kind", "auth_kind", "has_key", "enabled", "formats", "models", "apps"],
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "kind": { "type": "string", "enum": ["server", "chatgpt"] },
                "base_url": { "type": "string" },
                "auth_kind": { "type": "string", "enum": ["bearer", "api_key", "none"] },
                "has_key": { "type": "boolean" },
                "account_label": { "type": "string" },
                "enabled": { "type": "boolean" },
                "formats": { "type": "array", "items": { "type": "string" } },
                "models": { "type": "array", "items": { "type": "object" } },
                "apps": { "type": "object" },
                "last_check": { "type": "object" },
                "created_at": { "type": "integer" },
                "updated_at": { "type": "integer" }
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
        "AppSettingsView": {
            "type": "object",
            "required": ["app_id", "primary_path", "settings", "parse_errors", "auth"],
            "properties": {
                "app_id": { "type": "string" },
                "primary_path": { "type": "string" },
                "secondary_path": { "type": ["string", "null"] },
                "auth_path": { "type": ["string", "null"] },
                "settings": { "type": "object" },
                "models_config": { "type": ["object", "null"] },
                "parse_errors": { "type": "object" },
                "auth": { "type": "object" }
            }
        },
        "SaveAppSettingsRequest": {
            "type": "object",
            "properties": {
                "request_id": { "type": "string" },
                "settings": { "type": "object" },
                "models_config": { "type": "object" },
                "mode": { "type": "string", "enum": ["merge", "replace"] },
                "force_overwrite_invalid": { "type": "boolean" }
            }
        },
        "ProviderAuthRequest": {
            "type": "object",
            "required": ["action"],
            "properties": {
                "request_id": { "type": "string" },
                "action": { "type": "string", "enum": ["set_api_key", "remove_api_key", "sign_out_chatgpt", "switch_credential"] },
                "provider": { "type": "string" },
                "api_key": { "type": "string" },
                "credential_id": { "type": "string" }
            }
        },
        "UpdateHarnessRequest": {
            "type": "object",
            "required": ["request_id"],
            "properties": {
                "request_id": { "type": "string" }
            }
        },
        "AppUpdatesCheckResponse": {
            "type": "object",
            "required": ["harnesses"],
            "properties": {
                "checked_at_ms": { "type": ["integer", "null"] },
                "harnesses": {
                    "type": "array",
                    "items": { "$ref": "#/components/schemas/Harness" }
                }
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

/// A JSON object body with these fields required. The others are described
/// where the route is.
fn object_body(required: &[&str]) -> Value {
    let mut schema = json!({ "type": "object" });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    json!({
        "required": true,
        "content": { "application/json": { "schema": schema } }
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
    merge_objects(vec![
        session_paths(),
        session_account_paths(),
        harness_settings_paths(),
        harness_update_paths(),
        extension_paths(),
        automation_and_bot_paths(),
        bot_parity_paths(),
        crate::features::openapi_paths(),
    ])
}

fn harness_settings_paths() -> Value {
    json!({
        "/app-usage": {
            "get": {
                "operationId": "appUsage",
                "summary": "Read App account plan limits and reset times on this machine",
                "description": "Limits a check could not renew stay, with `status` (`offline`, `stale` or `rate_limited`) and the `checked_at` they are from. Each limit in `windows` has a `label`, what is `left` in percent, when it will `reset`, the model `group` it is for (null for every model) and its `period` (`5h`, `daily`, `weekly`, `monthly`, or null). `refresh=true` checks now.",
                "parameters": [{ "name": "refresh", "in": "query", "schema": { "type": "boolean" } }],
                "responses": {
                    "200": json_response("App usage", json!({ "type": "object", "properties": {
                        "accounts": { "type": "array", "items": { "type": "object" } }
                    }}))
                }
            }
        },
        "/harnesses/{id}/settings": {
            "parameters": [path_id_param("id", "App id (pi, opencode, freehand)")],
            "get": {
                "operationId": "getHarnessSettings",
                "summary": "Read native configuration and write-only auth metadata for an App",
                "responses": {
                    "200": json_response("App native settings view", ref_schema("AppSettingsView")),
                    "400": json_response("Unsupported App id", ref_schema("ErrorResponse"))
                }
            },
            "put": {
                "operationId": "saveHarnessSettings",
                "summary": "Save native configuration for an App while preserving redacted secrets",
                "requestBody": json_body("#/components/schemas/SaveAppSettingsRequest"),
                "responses": {
                    "200": json_response("Updated App native settings view", ref_schema("Receipt")),
                    "400": json_response("Invalid settings payload", ref_schema("ErrorResponse")),
                    "409": json_response("Invalid existing JSON on disk without force overwrite", ref_schema("ErrorResponse"))
                }
            }
        },
        "/harnesses/{id}/preferences": {
            "parameters": [path_id_param("id", "App id")],
            "patch": {
                "operationId": "changeHarnessPreferences",
                "summary": "Change what the user wants of an App in RMA: its suggestions for the next message, or which Codex to use",
                "requestBody": { "required": true, "content": { "application/json": { "schema": {
                    "type": "object",
                    "minProperties": 1,
                    "properties": {
                        "prompt_suggestions": { "type": "boolean" },
                        "codex": ref_schema("CodexKind")
                    }
                }}}},
                "responses": {
                    "200": json_response("The choice as kept", json!({ "type": "object", "properties": {
                        "prompt_suggestions": { "type": "boolean" },
                        "codex": ref_schema("CodexKind")
                    }})),
                    "400": json_response("The App does not have what was asked for", ref_schema("ErrorResponse"))
                }
            }
        },
        "/harnesses/{id}/provider-auth": {
            "parameters": [path_id_param("id", "App id (pi, opencode, freehand)")],
            "post": {
                "operationId": "mutateHarnessProviderAuth",
                "summary": "Manage write-only provider API keys or ChatGPT account state for an App",
                "requestBody": json_body("#/components/schemas/ProviderAuthRequest"),
                "responses": {
                    "200": json_response("Updated App native settings view", ref_schema("Receipt")),
                    "400": json_response("Invalid auth action", ref_schema("ErrorResponse"))
                }
            }
        }
    })
}

fn harness_update_paths() -> Value {
    json!({
        "/harnesses/updates/check": {
            "post": {
                "operationId": "checkAppUpdates",
                "summary": "Check upstream stable releases for installed built-in Apps",
                "responses": {
                    "200": json_response("Updated App inventory", ref_schema("AppUpdatesCheckResponse"))
                }
            }
        },
        "/machines/{id}/harnesses/{harness}/update": {
            "parameters": [
                path_id_param("id", "Machine id"),
                path_id_param("harness", "Built-in App id")
            ],
            "post": {
                "operationId": "updateHarness",
                "summary": "Update an installed built-in App on this machine using its native updater",
                "requestBody": json_body("#/components/schemas/UpdateHarnessRequest"),
                "responses": {
                    "200": json_response("Refreshed machine view receipt", ref_schema("Receipt")),
                    "400": json_response("Bad machine id or unknown App", ref_schema("ErrorResponse")),
                    "409": json_response("App not installed, already updating, or update unsupported", ref_schema("ErrorResponse"))
                }
            }
        }
    })
}

fn bot_parity_paths() -> Value {
    json!({
        "/sessions/route": {
            "post": {
                "operationId": "routeSessionBot",
                "summary": "Deterministically route a prompt to an active visible Bot by @handle or unique connected App",
                "responses": {
                    "200": json_response("Routing decision or ambiguous candidate list", json!({ "type": "object" })),
                    "404": json_response("Explicit handle did not match an active Bot", ref_schema("ErrorResponse"))
                }
            }
        },
        "/search": {
            "get": {
                "operationId": "unifiedSearch",
                "summary": "Search active visible Bots and conversations (strictly by title or message content)",
                "parameters": [
                    { "name": "q", "in": "query", "required": false, "schema": { "type": "string" } },
                    { "name": "limit", "in": "query", "required": false, "schema": { "type": "integer", "minimum": 1, "maximum": 100 } },
                    { "name": "messages", "in": "query", "required": false, "description": "Only the matching messages, at most this many, with the words around each match. Answers soon with what is read so far; ask again while `complete` is false", "schema": { "type": "integer", "minimum": 1, "maximum": 100 } }
                ],
                "responses": {
                    "200": json_response("Matching Bots and conversations, or the matching messages", json!({ "type": "object" }))
                }
            }
        },
        "/assistant-imports": {
            "post": {
                "operationId": "importAssistantHistory",
                "summary": "Idempotently import ChatGPT, Claude, or Grok history JSON/ZIP archives into sessions and private Bots",
                "responses": {
                    "200": json_response("Import summary counts and created IDs", json!({ "type": "object" })),
                    "400": json_response("Invalid or oversized archive payload", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/bot": {
            "parameters": [path_id_param("id", "Session UUID")],
            "patch": {
                "operationId": "moveSessionBot",
                "summary": "Move an idle 1:1 conversation to another Bot and migrate chat-bound routines",
                "responses": {
                    "200": json_response("Updated session and migrated routine IDs", json!({ "type": "object" })),
                    "404": json_response("Session or target Bot not found", ref_schema("ErrorResponse")),
                    "409": json_response("Session is streaming, is a Group chat, or target Bot is deleted", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/carry-on": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "carryOnSession",
                "summary": "Resume or continue a waiting/idle session after an approval or app connection completes",
                "responses": {
                    "200": json_response("Continuation status and session", json!({ "type": "object" })),
                    "404": json_response("Session not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/members": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "addSessionMember",
                "summary": "Add a participant Bot to a Group Conversation",
                "responses": {
                    "200": json_response("Updated session and participant Bot IDs", json!({ "type": "object" })),
                    "404": json_response("Session or Bot not found", ref_schema("ErrorResponse")),
                    "409": json_response("Bot has been deleted", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/members/{bot_id}": {
            "parameters": [
                path_id_param("id", "Session UUID"),
                path_id_param("bot_id", "Participant Bot id")
            ],
            "delete": {
                "operationId": "removeSessionMember",
                "summary": "Remove a participant Bot from a Group Conversation",
                "responses": {
                    "200": json_response("Updated session and participant Bot IDs", json!({ "type": "object" })),
                    "404": json_response("Session or participant Bot not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/routines": {
            "get": {
                "operationId": "listRoutines",
                "summary": "List repeating routines and unified schedule bands",
                "responses": {
                    "200": json_response("Routines list", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createRoutine",
                "summary": "Create a repeating routine (15-minute minimum cadence)",
                "responses": {
                    "201": json_response("Created routine", json!({ "type": "object" }))
                }
            }
        },
        "/routines/{id}": {
            "parameters": [path_id_param("id", "Routine, goal or proactive check id")],
            "patch": {
                "operationId": "editRoutine",
                "summary": "Change a routine, goal or proactive check in place",
                "responses": {
                    "200": json_response("The changed row", json!({ "type": "object" })),
                    "400": json_response("A field this row does not have, or a schedule that is refused", ref_schema("ErrorResponse")),
                    "404": json_response("Routine not found", ref_schema("ErrorResponse"))
                }
            },
            "delete": {
                "operationId": "deleteRoutine",
                "summary": "Delete a routine, goal or proactive check",
                "responses": {
                    "200": json_response("Deleted routine id", json!({ "type": "object" })),
                    "404": json_response("Routine not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/event-routines": {
            "get": {
                "operationId": "listRoutineEvents",
                "summary": "List what can start a routine besides the clock, what each needs, and the GitHub repositories of this computer's projects",
                "responses": {
                    "200": json_response("Events and repositories", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createEventRoutine",
                "summary": "Create a routine that starts when something happens",
                "responses": {
                    "201": json_response("Created routine", json!({ "type": "object" })),
                    "400": json_response("An event that is not known or lacks its repository", ref_schema("ErrorResponse"))
                }
            }
        },
        "/event-routines/{id}/address": {
            "parameters": [path_id_param("id", "Routine id")],
            "get": {
                "operationId": "getRoutineAddress",
                "summary": "Read the web address that starts a routine, its secret included (this computer only)",
                "responses": {
                    "200": json_response("The address", json!({ "type": "object" })),
                    "404": json_response("Routine without an address", ref_schema("ErrorResponse"))
                }
            },
            "post": {
                "operationId": "renewRoutineAddress",
                "summary": "Make a new web address for a routine and end the old one (this computer only)",
                "responses": {
                    "200": json_response("The new address", json!({ "type": "object" })),
                    "404": json_response("Routine without an address", ref_schema("ErrorResponse"))
                }
            }
        },
        "/goals": {
            "get": {
                "operationId": "listGoals",
                "summary": "List Bot outcome goals",
                "responses": {
                    "200": json_response("Goals list", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createGoal",
                "summary": "Create an outcome goal for a Bot",
                "responses": {
                    "201": json_response("Created goal", json!({ "type": "object" }))
                }
            }
        },
        "/memories": {
            "get": {
                "operationId": "listMemories",
                "summary": "List structured personal and Bot-scoped memory records",
                "responses": {
                    "200": json_response("Memory records", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createMemory",
                "summary": "Create a structured memory record",
                "responses": {
                    "201": json_response("Created memory record", json!({ "type": "object" }))
                }
            }
        },
        "/approvals": {
            "get": {
                "operationId": "listApprovals",
                "summary": "List pending policy approval cards",
                "responses": {
                    "200": json_response("Pending approvals", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createApproval",
                "summary": "Create a pending policy approval card",
                "responses": {
                    "201": json_response("Created approval card", json!({ "type": "object" }))
                }
            }
        },
        "/boundaries": {
            "get": {
                "operationId": "listBoundaries",
                "summary": "List Cedar-style action boundary rules",
                "responses": {
                    "200": json_response("Boundary rules", json!({ "type": "object" }))
                }
            },
            "put": {
                "operationId": "saveBoundaries",
                "summary": "Validate and replace Cedar-style action boundary rules",
                "responses": {
                    "200": json_response("Saved boundary rules", json!({ "type": "object" }))
                }
            }
        },
        "/what-if/check": {
            "post": {
                "operationId": "checkWhatIfPolicy",
                "summary": "Simulate layered policy evaluation for a hypothetical Bot action",
                "responses": {
                    "200": json_response("Layered What-If evaluation result", json!({ "type": "object" }))
                }
            }
        },
        "/audit-events": {
            "get": {
                "operationId": "listAuditEvents",
                "summary": "Query immutable policy and Bot audit events",
                "responses": {
                    "200": json_response("Matching audit events", json!({ "type": "object" }))
                }
            }
        },
        "/artifacts": {
            "get": {
                "operationId": "listArtifacts",
                "summary": "List typed versioned Artifacts",
                "responses": {
                    "200": json_response("Artifacts list", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "createArtifact",
                "summary": "Create a strict typed Artifact",
                "responses": {
                    "201": json_response("Created Artifact", json!({ "type": "object" }))
                }
            }
        }
    })
}

fn session_account_paths() -> Value {
    json!({
        "/sessions/{id}/app/with-app-account": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "switchSessionAppAccount",
                "summary": "Switch the App on an added account. Takes the body of /sessions/{id}/app and requires app_account_id, so a machine that does not know of accounts answers 404 instead of ignoring it",
                "responses": {
                    "200": json_response("Switch recorded", ref_schema("Receipt")),
                    "409": { "description": "The chat, App or account is not ready" }
                }
            }
        },
        "/sessions/{id}/next-app/with-app-account": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "setSessionNextAppAccount",
                "summary": "Pick the App and added account the chat goes on with after the running reply. Takes the body of /sessions/{id}/next-app and requires app_account_id",
                "responses": {
                    "200": json_response("Pick kept", ref_schema("Receipt")),
                    "409": { "description": "The App or account is not ready" }
                }
            }
        }
    })
}

fn session_paths() -> Value {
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
                "responses": {
                    "200": json_response("OpenAPI 3.1.0 specification", json!({ "type": "object" }))
                }
            }
        },
        "/receipts/{request_id}": {
            "parameters": [path_id_param("request_id", "Idempotency request identifier")],
            "get": {
                "operationId": "getReceipt",
                "summary": "Fetch idempotency status for an earlier mutating request",
                "responses": {
                    "200": json_response("Request receipt", ref_schema("Receipt"))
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
        "/native-chats": {
            "get": {
                "operationId": "listNativeChats",
                "summary": "List App chats discovered on this device (local console only)",
                "parameters": [
                    {"in": "query", "name": "q", "schema": {"type": "string"}},
                    {"in": "query", "name": "app", "schema": {"type": "string", "enum": ["claude", "codex"]}},
                    {"in": "query", "name": "archived", "schema": {"type": "boolean", "default": false}},
                    {"in": "query", "name": "cursor", "schema": {"type": "string"}}
                ],
                "responses": {
                    "200": json_response("Catalog page with sources, rows, revision and next cursor", json!({"type":"object"})),
                    "409": json_response("The catalog changed; request the first page again", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/sources": {
            "put": {
                "operationId": "configureNativeChatSources",
                "summary": "Enable or disable source IDs returned by the local chat catalog",
                "requestBody": {
                    "required": true,
                    "content": {"application/json": {"schema": {
                        "type": "object",
                        "required": ["ids", "enabled"],
                        "properties": {"ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "enabled": {"type": "boolean"}}
                    }}}
                },
                "responses": {
                    "204": {"description": "Preferences saved"},
                    "400": json_response("Unknown or missing source ID", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/search": {
            "get": {
                "operationId": "searchNativeChats",
                "summary": "Find messages in the listed App chats (local console only)",
                "description": "Answers soon with what is read so far; complete is false while there is more to read, and the same request asked again goes on. left_out counts the chats that cannot be searched.",
                "parameters": [
                    {"in": "query", "name": "q", "schema": {"type": "string"}},
                    {"in": "query", "name": "limit", "schema": {"type": "integer", "minimum": 1, "maximum": 100, "default": 40}}
                ],
                "responses": {
                    "200": json_response("Messages, the best first, with the words around each match", json!({"type":"object"}))
                }
            }
        },
        "/native-chats/{id}/history": {
            "parameters": [path_id_param("id", "Local catalog chat ID")],
            "get": {
                "operationId": "readNativeChatHistory",
                "summary": "Read a page of an App chat without resuming it",
                "parameters": [
                    {"in": "query", "name": "before", "schema": {"type": "string"}},
                    {"in": "query", "name": "after", "schema": {"type": "string"}},
                    {"in": "query", "name": "from", "schema": {"type": "integer"}, "description": "The record a found message is in: everything from there on, and a page ahead of it"}
                ],
                "responses": {
                    "200": json_response("Most recent page, or page before or after the supplied cursor", json!({"type":"object"})),
                    "404": json_response("Chat unavailable on this device", ref_schema("ErrorResponse")),
                    "409": json_response("The source changed; open the latest page again", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/{id}/state": {
            "parameters": [path_id_param("id", "Local catalog chat ID")],
            "get": {
                "operationId": "readNativeChatState",
                "summary": "Whether another program has this App chat open now",
                "responses": {
                    "200": json_response("open is no, elsewhere (with place and busy) or unknown", json!({"type":"object"})),
                    "404": json_response("Chat unavailable on this device", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/{id}/settings": {
            "parameters": [path_id_param("id", "Local catalog chat ID")],
            "get": {
                "operationId": "readNativeChatSettings",
                "summary": "What an App chat last ran with, in RMA's words; what its log never says is left out",
                "responses": {
                    "200": json_response("model, effort and permission_mode", json!({"type":"object","properties":{
                        "model":{"type":"string"},"effort":{"type":"string"},"permission_mode":{"type":"string"}}})),
                    "404": json_response("Chat unavailable on this device", ref_schema("ErrorResponse")),
                    "503": json_response("The log could not tell which permission the chat ran with", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/{id}/pictures/{offset}/{number}": {
            "parameters": [
                path_id_param("id", "Local catalog chat ID"),
                {"in": "path", "name": "offset", "required": true, "schema": {"type": "integer"}},
                {"in": "path", "name": "number", "required": true, "schema": {"type": "integer"}}
            ],
            "get": {
                "operationId": "readNativeChatPicture",
                "summary": "A picture named by an event of the chat's history",
                "responses": {
                    "200": {"description": "The picture", "content": {"image/*": {"schema": {"type": "string", "format": "binary"}}}},
                    "404": json_response("The picture is no longer on this device", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/{id}/continue": {
            "parameters": [path_id_param("id", "Local catalog chat ID")],
            "post": {
                "operationId": "continueNativeChat",
                "summary": "Make an App chat an RMA chat with its history; the next message goes on in the App's own conversation, or in a copy",
                "requestBody": {
                    "required": true,
                    "content": {"application/json": {"schema": {
                        "type": "object",
                        "properties": {
                            "copy": {"type": "boolean", "default": false},
                            "model": {"type": "string"},
                            "effort": {"type": "string"},
                            "permission_mode": {"type": "string"},
                            "fast": {"type": "boolean", "default": false},
                            "picked": {
                                "type": "array",
                                "items": {"type": "string", "enum": ["model", "effort", "permission_mode", "fast"]},
                                "description": "The settings a person chose. For the others the App's log is read again now, and the value given counts only where the log says none."
                            }
                        }
                    }}}
                },
                "responses": {
                    "200": json_response("The RMA chat, stopped until its next message", ref_schema("Session")),
                    "404": json_response("Chat unavailable on this device", ref_schema("ErrorResponse")),
                    "409": json_response("Open elsewhere, archived, in two copies, its folder is gone, or its permission can't be read", ref_schema("ErrorResponse"))
                }
            }
        },
        "/native-chats/stream": {
            "get": {
                "operationId": "watchNativeChatCatalog",
                "summary": "Watch local catalog revision changes without streaming chat content",
                "responses": {
                    "200": {"description": "Event stream with daemon epoch and catalog revision",
                        "content": {"text/event-stream": {"schema": {"type": "string"}}}}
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
                "summary": "Create a new chat on an App (optionally bound to a Bot or multi-Bot Group)",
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
                "summary": "Delete a chat, stopping it first",
                "responses": {
                    "200": json_response("Deleted", json!({ "type": "object" })),
                    "404": json_response("Chat not found", ref_schema("ErrorResponse"))
                }
            }
        },
        "/sessions/{id}/file": {
            "parameters": [
                path_id_param("id", "Session UUID"),
                {"in": "query", "name": "path", "required": true, "schema": {"type": "string"}}
            ],
            "get": {
                "operationId": "readSessionFile",
                "summary": "Read one file inside the chat's folder, for a preview",
                "responses": {
                    "200": {"description": "The file", "content": {"*/*": {"schema": {"type": "string", "format": "binary"}}}},
                    "404": json_response("No such file in the chat's folder", ref_schema("ErrorResponse"))
                }
            }
        },
        "/link-preview": {
            "parameters": [
                {"in": "query", "name": "url", "required": true, "schema": {"type": "string"}},
                {"in": "query", "name": "chat", "description": "The chat the link stands in. Without it, or where a bot is limited to its folder, nothing is fetched and only the address comes back", "schema": {"type": "string"}}
            ],
            "get": {
                "operationId": "previewLink",
                "summary": "Fetch a public web page's title, description and site name",
                "responses": {
                    "200": json_response("What the page says about itself", json!({"type": "object"}))
                }
            }
        },
        "/link-picture": {
            "parameters": [{"in": "query", "name": "url", "required": true, "schema": {"type": "string"}}],
            "get": {
                "operationId": "fetchLinkPicture",
                "summary": "Fetch a public web picture",
                "responses": {
                    "200": {"description": "The picture", "content": {"image/*": {"schema": {"type": "string", "format": "binary"}}}}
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
        "/sessions/{id}/queue": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "queuePrompt",
                "summary": "Queue a follow-up prompt to run after the active turn",
                "requestBody": json_body("#/components/schemas/PromptRequest"),
                "responses": {
                    "200": json_response("Prompt queued", json!({ "type": "object" }))
                }
            }
        },
        "/sessions/{id}/steer": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "steerSession",
                "summary": "Send a mid-turn steering prompt to a chat",
                "requestBody": json_body("#/components/schemas/PromptRequest"),
                "responses": {
                    "200": json_response("Steer accepted", json!({ "type": "object" }))
                }
            }
        },
        "/sessions/{id}/settings": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "updateSessionSettings",
                "summary": "Change model, effort, fast mode, or permission mode on a chat",
                "responses": {
                    "200": json_response("Updated chat", ref_schema("Session"))
                }
            }
        },
        "/sessions/{id}/app": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "switchSessionApp",
                "summary": "Switch the App in the same chat between turns",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object",
                        "required": ["request_id", "expected_harness", "harness"],
                        "properties": {
                            "request_id": { "type": "string" },
                            "expected_harness": { "type": "string", "description": "The chat's current App ID" },
                            "harness": { "type": "string", "description": "The new App ID" },
                            "app_account_id": { "type": "string", "description": "An added account of the new App. Leave it out for the App's existing sign-in" }
                        }
                    } } }
                },
                "responses": {
                    "200": json_response("Switch recorded; the receipt result contains the same chat with the new App", ref_schema("Receipt")),
                    "409": { "description": "The chat or App is not ready to switch" }
                }
            }
        },
        "/sessions/{id}/next-app": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "setSessionNextApp",
                "summary": "Pick the App and model the chat goes on with after the running reply",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object",
                        "required": ["request_id"],
                        "properties": {
                            "request_id": { "type": "string" },
                            "harness": { "type": "string", "description": "The App ID. Leave it out to forget the pick" },
                            "endpoint_id": { "type": "string", "description": "The model connection. Leave it out for the App's own models" },
                            "model": { "type": "string" },
                            "app_account_id": { "type": "string", "description": "An added account of that App. Leave it out for the App's existing sign-in" }
                        }
                    } } }
                },
                "responses": {
                    "200": json_response("Pick kept; the receipt result contains the chat", ref_schema("Receipt")),
                    "409": { "description": "The App is not available" }
                }
            }
        },
        "/sessions/{id}/limit": {
            "parameters": [path_id_param("id", "Session UUID")],
            "get": {
                "operationId": "getSessionLimit",
                "summary": "The App limit that stopped a chat, and the Apps it could go on in",
                "responses": {
                    "200": json_response("The limit, the other Apps with the share left of each, and the App chosen for every limit of this one", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "actOnSessionLimit",
                "summary": "Go on after a limit: now in another App, or by itself when the limit resets",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object",
                        "required": ["request_id", "action"],
                        "properties": {
                            "request_id": { "type": "string" },
                            "action": { "type": "string", "enum": ["switch", "later", "cancel"] },
                            "app": { "type": "string", "description": "The App ID to go on in, for switch" }
                        }
                    } } }
                },
                "responses": {
                    "200": json_response("Done; the receipt result contains the chat", ref_schema("Receipt")),
                    "409": { "description": "The limit is over, its reset is not known, or the App is not available" }
                }
            }
        },
        "/sessions/{id}/title": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "renameSession",
                "summary": "Rename a chat",
                "responses": {
                    "200": json_response("Renamed chat", ref_schema("Session"))
                }
            }
        },
        "/sessions/{id}/title/generate": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "regenerateSessionTitle",
                "summary": "Have the chat's App write a new title for it",
                "responses": {
                    "200": json_response("Done; the receipt result contains the chat", ref_schema("Receipt")),
                    "409": { "description": "The App cannot write titles, did not write one, or the chat has no messages" }
                }
            }
        },
        "/sessions/{id}/decisions": {
            "parameters": [path_id_param("id", "Session UUID")],
            "get": {
                "operationId": "listSessionDecisions",
                "summary": "List pending approval or question decisions for a chat",
                "responses": {
                    "200": json_response("Pending decisions", json!({ "type": "array", "items": { "type": "object" } }))
                }
            }
        },
        "/decisions/{id}/answer": {
            "parameters": [path_id_param("id", "Decision UUID")],
            "post": {
                "operationId": "answerDecision",
                "summary": "Answer a pending approval or question decision",
                "responses": {
                    "200": json_response("Decision answered", json!({ "type": "object" }))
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
        "/chat-events": {
            "parameters": [
                {
                    "name": "watch",
                    "in": "query",
                    "required": true,
                    "description": "Comma-separated Session UUIDs, at most 32. Add `:seq` to one to replay strictly after that sequence number.",
                    "schema": { "type": "string" }
                }
            ],
            "get": {
                "operationId": "streamChatEvents",
                "summary": "Stream the events of several chats on one connection; each frame's event name is the chat's id",
                "responses": {
                    "200": {
                        "description": "SSE event stream",
                        "content": {
                            "text/event-stream": {
                                "schema": { "type": "string" }
                            }
                        }
                    },
                    "400": json_response("Unreadable list of chats", ref_schema("ErrorResponse"))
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
        "/sessions/early": {
            "post": {
                "operationId": "startEarly",
                "summary": "Start the App of a new chat before its first message",
                "requestBody": json_body("#/components/schemas/CreateSessionRequest"),
                "responses": {
                    "200": json_response("Whether an App is up or on its way", json!({
                        "type": "object",
                        "properties": { "started": { "type": "boolean" } }
                    }))
                }
            }
        },
        "/sessions/{id}/wake": {
            "parameters": [path_id_param("id", "Session UUID")],
            "post": {
                "operationId": "wakeSession",
                "summary": "Start a stopped chat's App before its next message",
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
        "/harnesses/check": {
            "post": {
                "operationId": "checkHarnesses",
                "summary": "Ask every App on this computer about itself again",
                "responses": {
                    "204": { "description": "Asked; the answers are in /capabilities" }
                }
            }
        },
        "/harnesses/{id}/catalog/refresh": {
            "parameters": [path_id_param("id", "App id")],
            "post": {
                "operationId": "refreshHarnessCatalog",
                "summary": "Re-probe a plugin harness's model catalog",
                "responses": {
                    "200": json_response("Refreshed model catalog", json!({ "type": "object" }))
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
        }
    })
}

fn extension_paths() -> Value {
    json!({
        "/plugins": {
            "get": {
                "operationId": "listPlugins",
                "summary": "List installed plugins",
                "responses": {
                    "200": json_response("Installed plugins", array_of("InstalledPlugin"))
                }
            }
        },
        "/plugins/stage": {
            "post": {
                "operationId": "stagePlugin",
                "summary": "Stage a plugin from a local folder, git repo, archive, or marketplace for review",
                "responses": {
                    "200": json_response("Staged plugin manifest and powers", json!({ "type": "object" }))
                }
            }
        },
        "/plugins/stage/{id}/install": {
            "parameters": [path_id_param("id", "Staging UUID")],
            "post": {
                "operationId": "installStagedPlugin",
                "summary": "Approve and install a staged plugin into a chosen scope",
                "responses": {
                    "200": json_response("Installed plugin record", ref_schema("InstalledPlugin"))
                }
            }
        },
        "/plugins/stage/{id}/cancel": {
            "parameters": [path_id_param("id", "Staging UUID")],
            "post": {
                "operationId": "cancelStagedPlugin",
                "summary": "Discard a staged plugin review",
                "responses": {
                    "200": json_response("Cancelled", json!({ "type": "object" }))
                }
            }
        },
        "/plugins/{id}/enabled": {
            "parameters": [path_id_param("id", "Plugin id")],
            "post": {
                "operationId": "setPluginEnabled",
                "summary": "Enable or disable an installed plugin",
                "responses": {
                    "200": json_response("Updated plugin", ref_schema("InstalledPlugin"))
                }
            }
        },
        "/plugins/{id}/remove": {
            "parameters": [path_id_param("id", "Plugin id")],
            "post": {
                "operationId": "removePlugin",
                "summary": "Remove an installed plugin",
                "responses": {
                    "200": json_response("Removed", json!({ "type": "object" }))
                }
            }
        },
        "/plugins/{id}/settings": {
            "parameters": [path_id_param("id", "Plugin id")],
            "get": {
                "operationId": "getPluginSettings",
                "summary": "Read non-secret values and secret presence flags for a plugin",
                "responses": {
                    "200": json_response("Plugin settings view", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "savePluginSettings",
                "summary": "Save setting values and write-only secrets for a plugin",
                "responses": {
                    "200": json_response("Updated plugin settings view", json!({ "type": "object" }))
                }
            }
        },
        "/plugins/{id}/request": {
            "parameters": [path_id_param("id", "Plugin id")],
            "post": {
                "operationId": "pluginProgramRequest",
                "summary": "Send a ui/request RPC to a process plugin's program",
                "responses": {
                    "200": json_response("Program response", json!({ "type": "object" }))
                }
            }
        },
        "/marketplaces": {
            "get": {
                "operationId": "listMarketplaces",
                "summary": "List configured plugin marketplaces",
                "responses": {
                    "200": json_response("Marketplaces", array_of("MarketplaceSummary"))
                }
            },
            "post": {
                "operationId": "addMarketplace",
                "summary": "Register a plugin marketplace repository or URL",
                "responses": {
                    "200": json_response("Added marketplace", ref_schema("MarketplaceSummary"))
                }
            }
        },
        "/marketplaces/catalog": {
            "get": {
                "operationId": "getMarketplaceCatalog",
                "summary": "Fetch the merged catalog from all enabled marketplaces",
                "responses": {
                    "200": json_response("Discoverable plugins", json!({ "type": "object" }))
                }
            }
        },
        "/mcp-servers": {
            "get": {
                "operationId": "listMcpServers",
                "summary": "List configured external MCP servers",
                "responses": {
                    "200": json_response("MCP servers", array_of("McpServer"))
                }
            },
            "post": {
                "operationId": "addMcpServer",
                "summary": "Register an external MCP server",
                "responses": {
                    "200": json_response("Created MCP server", ref_schema("McpServer"))
                }
            }
        },
        "/projects": {
            "get": {
                "operationId": "listProjects",
                "summary": "List registered local projects",
                "responses": {
                    "200": json_response("Projects", array_of("Project"))
                }
            },
            "post": {
                "operationId": "createProject",
                "summary": "Register a local project folder",
                "responses": {
                    "200": json_response("Created project", ref_schema("Project"))
                }
            }
        },
        "/skills": {
            "get": {
                "operationId": "listSkills",
                "summary": "List discovered SKILL.md agent skills and enabled flags",
                "responses": {
                    "200": json_response("Discovered skills", array_of("SkillEntry"))
                }
            }
        },
        "/skills/toggle": {
            "post": {
                "operationId": "toggleSkill",
                "summary": "Enable or disable a discovered agent skill",
                "responses": {
                    "200": json_response("Updated skill state", json!({ "type": "object" }))
                }
            }
        },
        "/connections": {
            "get": {
                "operationId": "listConnections",
                "summary": "List the model servers and ChatGPT plans connected on this machine",
                "responses": {
                    "200": json_response("Connections and whether ChatGPT may be shared across Apps", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "saveConnection",
                "summary": "Save the server a finished check found (this computer only)",
                "requestBody": object_body(&["request_id", "check_id", "name"]),
                "responses": {
                    "200": json_response("Saved connection", ref_schema("ModelConnection"))
                }
            }
        },
        "/connections/detect": {
            "post": {
                "operationId": "detectConnections",
                "summary": "Look for model servers on their usual ports (this computer only)",
                "responses": {
                    "200": json_response("Servers found", json!({ "type": "object" }))
                }
            }
        },
        "/connections/checks": {
            "post": {
                "operationId": "startConnectionCheck",
                "summary": "Check a new address or a saved connection. Sends up to two short test messages",
                "requestBody": object_body(&[]),
                "responses": {
                    "200": json_response("The check's id", json!({ "type": "object" }))
                }
            }
        },
        "/connections/checks/{id}": {
            "parameters": [path_id_param("id", "Check id")],
            "get": {
                "operationId": "getConnectionCheck",
                "summary": "Follow a check. It is kept for ten minutes",
                "responses": {
                    "200": json_response("Steps, whether it is done, and what it found", json!({ "type": "object" }))
                }
            }
        },
        "/connections/{id}": {
            "parameters": [path_id_param("id", "Connection id")],
            "patch": {
                "operationId": "updateConnection",
                "summary": "Rename a connection, or change its Apps and model types",
                "requestBody": object_body(&["request_id"]),
                "responses": {
                    "200": json_response("Updated connection", ref_schema("ModelConnection"))
                }
            },
            "delete": {
                "operationId": "removeConnection",
                "summary": "Remove a connection and its key. Takes request_id as a query parameter",
                "responses": {
                    "200": json_response("Removed", json!({ "type": "object" }))
                }
            }
        },
        "/connections/{id}/key": {
            "parameters": [path_id_param("id", "Connection id")],
            "post": {
                "operationId": "setConnectionKey",
                "summary": "Replace a server's key. The key is never returned",
                "requestBody": object_body(&["request_id", "key"]),
                "responses": {
                    "200": json_response("Updated connection", ref_schema("ModelConnection"))
                }
            }
        },
        "/model-defaults": {
            "get": {
                "operationId": "getModelDefaults",
                "summary": "Read which models speak and listen",
                "responses": {
                    "200": json_response("Voice models", json!({ "type": "object" }))
                }
            },
            "put": {
                "operationId": "setModelDefault",
                "summary": "Choose or clear a voice model, for this machine or one plugin",
                "requestBody": object_body(&["request_id", "kind"]),
                "responses": {
                    "200": json_response("Voice models", json!({ "type": "object" }))
                }
            }
        },
        "/model-defaults/moves": {
            "get": {
                "operationId": "listVoiceMoves",
                "summary": "Voice servers saved in Dictation's own settings that can move to Models (this computer only)",
                "responses": {
                    "200": json_response("What can move, by plugin", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "moveVoiceServer",
                "summary": "Make a connection of a plugin's saved voice server and choose it for that plugin (this computer only)",
                "requestBody": object_body(&["request_id", "plugin"]),
                "responses": {
                    "200": json_response("The connection and the voice models", json!({ "type": "object" }))
                }
            }
        },
        "/model-endpoints": {
            "get": {
                "operationId": "listModelEndpoints",
                "summary": "List configured custom OpenAI-compatible model endpoints",
                "responses": {
                    "200": json_response("Model endpoints", array_of("ModelEndpoint"))
                }
            },
            "post": {
                "operationId": "createModelEndpoint",
                "summary": "Register a custom model endpoint",
                "responses": {
                    "200": json_response("Created model endpoint", ref_schema("ModelEndpoint"))
                }
            }
        }
    })
}

fn automation_and_bot_paths() -> Value {
    json!({
        "/automations": {
            "get": {
                "operationId": "listAutomations",
                "summary": "List configured automation rules",
                "responses": {
                    "200": json_response("Automation rules", array_of("AutomationRule"))
                }
            },
            "post": {
                "operationId": "createAutomation",
                "summary": "Create a scheduled or webhook-backed automation rule",
                "responses": {
                    "200": json_response("Created rule", ref_schema("AutomationRule"))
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
        "/limits/rules": {
            "get": {
                "operationId": "listLimitRules",
                "summary": "What is done by itself when an App hits a limit: the rules, and the App chosen for all limits of another",
                "responses": {
                    "200": json_response("Rules, with their header names and never the values, and switches", json!({ "type": "object" }))
                }
            },
            "post": {
                "operationId": "saveLimitRule",
                "summary": "Create or change a rule: send a request, wait, then go on in the same chat",
                "requestBody": object_body(&["request_id", "harness", "method", "url", "wait_seconds"]),
                "responses": {
                    "200": json_response("Saved; the receipt result contains the rule", ref_schema("Receipt"))
                }
            }
        },
        "/limits/rules/test": {
            "post": {
                "operationId": "testLimitRule",
                "summary": "Send a rule's request alone and answer with its status",
                "requestBody": object_body(&["request_id", "harness", "method", "url", "wait_seconds"]),
                "responses": {
                    "200": json_response("The receipt result has ok, and status or error", ref_schema("Receipt"))
                }
            }
        },
        "/limits/rules/{id}": {
            "parameters": [path_id_param("id", "Limit rule UUID")],
            "delete": {
                "operationId": "deleteLimitRule",
                "summary": "Delete a limit rule and its header values",
                "responses": {
                    "200": json_response("Deleted", ref_schema("Receipt"))
                }
            }
        },
        "/limits/rules/{id}/enabled": {
            "parameters": [path_id_param("id", "Limit rule UUID")],
            "post": {
                "operationId": "setLimitRuleEnabled",
                "summary": "Pause or resume a limit rule",
                "requestBody": json_body("#/components/schemas/EnabledBody"),
                "responses": {
                    "200": json_response("Changed; the receipt result contains the rule", ref_schema("Receipt"))
                }
            }
        },
        "/limits/switches/{app}": {
            "parameters": [path_id_param("app", "App ID")],
            "put": {
                "operationId": "setLimitSwitch",
                "summary": "Choose the App chats go on in at every limit of this one, or none",
                "requestBody": object_body(&["request_id"]),
                "responses": {
                    "200": json_response("Saved; the receipt result contains rules and switches", ref_schema("Receipt"))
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
                    "200": json_response("Bots", ref_schema("BotListResponse"))
                }
            },
            "post": {
                "operationId": "createBot",
                "summary": "Create a new persistent bot",
                "responses": {
                    "200": json_response("Created bot", json!({ "type": "object" }))
                }
            }
        },
        "/bots/templates": {
            "get": {
                "operationId": "listBotTemplates",
                "summary": "List curated starter bot templates",
                "responses": {
                    "200": json_response("Bot starter templates", ref_schema("BotTemplateListResponse"))
                }
            }
        },
        "/bots/import": {
            "post": {
                "operationId": "importBot",
                "summary": "Scan or import a persistent bot folder",
                "responses": {
                    "200": json_response("Import preview or created bot", json!({ "type": "object" }))
                }
            }
        },
        "/bots/{id}": {
            "parameters": [path_id_param("id", "Bot id")],
            "get": {
                "operationId": "getBot",
                "summary": "Fetch one local bot record",
                "responses": {
                    "200": json_response("Bot details", json!({ "type": "object" })),
                    "404": json_response("Bot not found", ref_schema("ErrorResponse"))
                }
            },
            "patch": {
                "operationId": "updateBot",
                "summary": "Update a local bot's settings",
                "responses": {
                    "200": json_response("Updated bot", json!({ "type": "object" }))
                }
            },
            "delete": {
                "operationId": "deleteBot",
                "summary": "Delete a local bot",
                "responses": {
                    "200": json_response("Deleted bot", json!({ "type": "object" }))
                }
            }
        },
        "/bots/{id}/soul": {
            "parameters": [path_id_param("id", "Bot id")],
            "get": {
                "operationId": "getBotSoul",
                "summary": "Read a bot's SOUL.md document",
                "responses": {
                    "200": json_response("Bot soul markdown", json!({ "type": "object" }))
                }
            },
            "put": {
                "operationId": "putBotSoul",
                "summary": "Replace a bot's SOUL.md document",
                "responses": {
                    "200": json_response("Updated soul markdown", json!({ "type": "object" }))
                }
            }
        },
        "/bots/{id}/memory": {
            "parameters": [path_id_param("id", "Bot id")],
            "get": {
                "operationId": "getBotMemory",
                "summary": "Read a bot's MEMORY.md document",
                "responses": {
                    "200": json_response("Bot memory markdown", json!({ "type": "object" }))
                }
            },
            "put": {
                "operationId": "putBotMemory",
                "summary": "Replace a bot's MEMORY.md document (saving a snapshot for undo)",
                "responses": {
                    "200": json_response("Updated memory markdown", json!({ "type": "object" }))
                }
            }
        },
        "/bots/{id}/activity": {
            "parameters": [path_id_param("id", "Bot id")],
            "get": {
                "operationId": "listBotActivity",
                "summary": "Read a bot's audit log entries",
                "responses": {
                    "200": json_response("Bot activity entries", json!({ "type": "object" }))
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
        assert_eq!(doc["info"]["license"]["name"], "Mozilla Public License 2.0");
        assert_eq!(doc["info"]["license"]["identifier"], "MPL-2.0");
        assert_eq!(
            doc["components"]["securitySchemes"]["bearerAuth"]["scheme"],
            "bearer"
        );

        let paths = doc["paths"].as_object().expect("paths object");
        let required_paths = [
            "/healthz",
            "/capabilities",
            "/sessions",
            "/native-chats",
            "/native-chats/sources",
            "/native-chats/search",
            "/native-chats/{id}/history",
            "/native-chats/{id}/state",
            "/native-chats/{id}/settings",
            "/native-chats/{id}/pictures/{offset}/{number}",
            "/native-chats/{id}/continue",
            "/native-chats/stream",
            "/sessions/{id}",
            "/sessions/{id}/snapshots",
            "/sessions/{id}/turns/{turn_id}/revert",
            "/sessions/{id}/fork",
            "/sessions/{id}/wake",
            "/sessions/{id}/recovery",
            "/harnesses/{id}/models",
            "/harnesses/check",
            "/harnesses/{id}/catalog/refresh",
            "/machines",
            "/plugins",
            "/plugins/stage",
            "/marketplaces",
            "/mcp-servers",
            "/projects",
            "/skills",
            "/bots",
            "/bots/templates",
            "/hooks/{id}",
            "/pairing/code",
            "/pairing/workspace-code",
            "/pairing/cancel",
            "/pairing/phones",
            "/pairing/phones/{id}/revoke",
            "/openapi.json",
            "/features",
        ];
        for path in required_paths {
            assert!(paths.contains_key(path), "missing OpenAPI path {path}");
        }
        assert!(
            !paths.contains_key("/harnesses"),
            "nonexistent /harnesses route must not be advertised"
        );
        assert!(
            paths["/openapi.json"]["get"].get("security").is_none(),
            "/openapi.json inherits Bearer auth from top-level security"
        );
        assert_eq!(
            paths["/bots"]["get"]["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/BotListResponse"
        );
        assert_eq!(
            paths["/bots/templates"]["get"]["responses"]["200"]["content"]["application/json"]["schema"]
                ["$ref"],
            "#/components/schemas/BotTemplateListResponse"
        );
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
