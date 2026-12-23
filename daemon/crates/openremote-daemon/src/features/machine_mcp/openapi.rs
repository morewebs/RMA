//! Machine MCP's part of `GET /openapi.json`.

use serde_json::{Value, json};

use crate::features::OpenApiPart;

fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn answer(description: &str, schema: Value) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": schema } }
    })
}

fn refusal(description: &str) -> Value {
    answer(description, reference("MachineMcpRefusal"))
}

fn body(schema: Value) -> Value {
    json!({ "required": true, "content": { "application/json": { "schema": schema } } })
}

fn operation(id: &str, summary: &str, responses: Value) -> Value {
    json!({
        "operationId": id,
        "tags": ["Machine MCP"],
        "summary": summary,
        "responses": responses
    })
}

fn with_body(mut operation: Value, schema: Value) -> Value {
    operation["requestBody"] = body(schema);
    operation
}

fn object(required: &[&str], properties: Value) -> Value {
    json!({ "type": "object", "required": required, "properties": properties })
}

pub(super) fn part() -> OpenApiPart {
    let page = || answer("The page", reference("MachineMcpPage"));
    let text = || json!({ "type": "string" });
    let id = |what: &str| {
        json!([{
            "name": "id", "in": "path", "required": true,
            "description": what, "schema": { "type": "string" }
        }])
    };
    let gateway = "Answers only the account's hosted gateway, over the encrypted link between \
                   devices, and only while Machine MCP is on.";
    let limit = json!([{
        "name": "activity_limit", "in": "query", "required": false,
        "description": "How many activity entries to list, at most 200",
        "schema": { "type": "integer", "default": 50, "maximum": 200 }
    }]);
    let mut view = operation(
        "getMachineMcp",
        "The switch, the link, connected agents, running commands and recent activity. Answers with what this computer knows when RMA Cloud cannot be reached.",
        json!({ "200": page() }),
    );
    view["parameters"] = limit;
    let agent = || {
        object(
            &["id"],
            json!({ "id": { "type": "string" }, "name": { "type": "string" } }),
        )
    };
    OpenApiPart {
        paths: json!({
            "/machine-mcp": { "get": view },
            "/machine-mcp/turn-on": { "post": with_body(
                operation(
                    "turnOnMachineMcp",
                    "Make or get back this computer's link, then switch on. Safe to repeat.",
                    json!({
                        "200": page(),
                        "401": refusal("Signed out"),
                        "409": refusal("cloud_features_required: the account is end-to-end encrypted only"),
                        "502": refusal("The gateway could not be reached, or is too old")
                    }),
                ),
                object(&[], json!({ "allow_cloud_features": { "type": "boolean", "default": false } })),
            ) },
            "/machine-mcp/turn-off": { "post": operation(
                "turnOffMachineMcp",
                "Switch off here first, stop every running command and call, then pause the link.",
                json!({ "200": page() }),
            ) },
            "/machine-mcp/settings": { "put": with_body(
                operation(
                    "updateMachineMcpSettings",
                    "Change what agents may do, or where commands start. Taking commands away stops the ones running.",
                    json!({ "200": page(), "400": refusal("Unknown access level or folder") }),
                ),
                object(&[], json!({
                    "access": reference("MachineMcpAccess"),
                    "start_in": { "type": ["string", "null"], "description": "null goes back to the default folder" }
                })),
            ) },
            "/machine-mcp/new-link": { "post": operation(
                "renewMachineMcpLink",
                "Replace the link. The old one stops at once, with the commands it started. If a new one cannot be made, Machine MCP is left off.",
                json!({ "200": page(), "403": refusal("Machine MCP is off") }),
            ) },
            "/machine-mcp/agents/disconnect": { "post": with_body(
                operation(
                    "disconnectMachineMcpAgent",
                    "End one agent's sign-in to the link, and stop the commands it started.",
                    json!({
                        "200": answer("Disconnected", object(&["disconnected"], json!({ "disconnected": { "type": "boolean" } }))),
                        "403": refusal("There is no link")
                    }),
                ),
                object(&["client_id"], json!({ "client_id": text() })),
            ) },
            "/machine-mcp/tasks/{id}/stop": { "parameters": id("Command id"), "post": operation(
                "stopMachineMcpTask",
                "Stop one running command and everything it started.",
                json!({
                    "200": answer("Stopped", reference("MachineMcpStopped")),
                    "404": refusal("Not running"),
                    "409": refusal("still_running: some of it would not end")
                }),
            ) },
            "/machine-mcp/stop-all": { "post": operation(
                "stopAllMachineMcpWork",
                "Stop every running command and call, and what finished commands left running. Machine MCP stays on.",
                json!({ "200": answer("Whether all of it ended", reference("MachineMcpStopped")) }),
            ) },
            "/machine-mcp/activity/{id}": { "parameters": id("Activity entry id"), "get": operation(
                "getMachineMcpActivity",
                "One entry with its command, output and diff. The output of a command that still runs is what it has printed so far.",
                json!({
                    "200": answer("The entry", reference("MachineMcpActivityDetail")),
                    "404": refusal("No longer listed")
                }),
            ) },
            "/machine-mcp/activity/{id}/undo": { "parameters": id("Activity entry id"), "post": operation(
                "undoMachineMcpEdit",
                "Put a file back as it was before an agent's edit, if nothing has changed it since.",
                json!({
                    "200": answer("The entry", reference("MachineMcpActivityDetail")),
                    "404": refusal("No longer listed"),
                    "409": refusal("changed_since, already_undone or cannot_undo")
                }),
            ) },
            "/machine-mcp/describe": { "post": with_body(
                operation(
                    "describeMachineMcpTools",
                    &format!("The tools this computer offers now. {gateway}"),
                    json!({
                        "200": answer("Tools", object(
                            &["computer", "platform", "instructions", "tools"],
                            json!({
                                "computer": text(), "platform": text(), "instructions": text(),
                                "tools": { "type": "array", "items": { "type": "object" } }
                            }),
                        )),
                        "403": refusal("machine_mcp_off, wrong_endpoint, or not the gateway")
                    }),
                ),
                object(&["endpoint_id"], json!({ "endpoint_id": text() })),
            ) },
            "/machine-mcp/call": { "post": with_body(
                operation(
                    "callMachineMcpTool",
                    &format!("Run one tool call. Repeating a call_id joins the first call. {gateway}"),
                    json!({
                        "200": answer("An MCP tool result", object(
                            &["call_id", "result"],
                            json!({ "call_id": text(), "result": { "type": "object" } }),
                        )),
                        "403": refusal("machine_mcp_off, wrong_endpoint, or not the gateway")
                    }),
                ),
                object(&["endpoint_id", "call_id", "agent", "tool"], json!({
                    "endpoint_id": text(), "call_id": text(), "agent": agent(),
                    "tool": text(), "arguments": { "type": "object" }
                })),
            ) },
            "/machine-mcp/cancel": { "post": with_body(
                operation(
                    "cancelMachineMcpCall",
                    &format!("Stop a running call, if this agent made it. {gateway}"),
                    json!({
                        "200": answer("Whether it was running", object(
                            &["cancelled"], json!({ "cancelled": { "type": "boolean" } }),
                        )),
                        "403": refusal("machine_mcp_off, wrong_endpoint, or not the gateway")
                    }),
                ),
                object(&["endpoint_id", "call_id", "agent"], json!({
                    "endpoint_id": text(), "call_id": text(), "agent": agent()
                })),
            ) }
        }),
        schemas: schemas(),
    }
}

fn schemas() -> Value {
    let entry = json!({
        "id": { "type": "string" },
        "at": { "type": "integer", "description": "Unix milliseconds" },
        "agent": object(&["id", "name"], json!({
            "id": { "type": "string" }, "name": { "type": "string" }
        })),
        "tool": { "type": "string" },
        "summary": { "type": "string" },
        "path": { "type": "string" },
        "status": { "type": "string", "enum": ["running", "done", "failed", "stopped"] },
        "duration_ms": { "type": "integer" },
        "exit_code": { "type": "integer" },
        "task_id": { "type": "string" },
        "added": { "type": "integer" },
        "removed": { "type": "integer" },
        "undo": { "type": "string", "enum": ["available", "undone", "none"] }
    });
    let mut detail = entry.clone();
    for (name, kind) in [
        ("command", "string"),
        ("output", "string"),
        ("output_truncated", "boolean"),
        ("diff", "string"),
        ("diff_truncated", "boolean"),
    ] {
        detail[name] = json!({ "type": kind });
    }
    let required = ["id", "at", "agent", "tool", "summary", "status", "undo"];
    json!({
        "MachineMcpAccess": { "type": "string", "enum": ["read", "edit", "full"] },
        "MachineMcpRefusal": object(&["error", "code"], json!({
            "error": { "type": "string" }, "code": { "type": "string" }
        })),
        "MachineMcpStopped": object(&["stopped"], json!({ "stopped": { "type": "boolean" } })),
        "MachineMcpActivity": object(&required, entry),
        "MachineMcpActivityDetail": object(&required, detail),
        "MachineMcpAgent": object(&["client_id"], json!({
            "client_id": { "type": "string" },
            "name": { "type": ["string", "null"] },
            "first_seen_at": { "type": ["integer", "null"], "description": "Unix milliseconds" },
            "last_seen_at": { "type": ["integer", "null"], "description": "Unix milliseconds" }
        })),
        "MachineMcpTask": object(
            &["id", "agent_id", "client_id", "agent_name", "command", "cwd", "started_at_ms", "running"],
            json!({
                "id": { "type": "string" },
                "agent_id": { "type": "string" },
                "client_id": { "type": "string", "description": "The app, the same in all its conversations" },
                "agent_name": { "type": "string" },
                "command": { "type": "string" },
                "cwd": { "type": "string" },
                "started_at_ms": { "type": "integer" },
                "running": { "type": "boolean" },
                "exit_code": { "type": ["integer", "null"] }
            }),
        ),
        "MachineMcpPage": object(
            &["enabled", "access", "start_in", "default_start_in", "computer", "shell", "cloud", "agents", "tasks", "activity"],
            json!({
                "enabled": { "type": "boolean" },
                "access": reference("MachineMcpAccess"),
                "start_in": { "type": ["string", "null"] },
                "default_start_in": { "type": "string" },
                "computer": { "type": "string" },
                "shell": { "type": "string" },
                "cloud": object(&["state", "can_manage"], json!({
                    "state": { "type": "string" },
                    "can_manage": { "type": "boolean", "description": "Whether this computer holds the account's sign-in" },
                    "privacy_mode": { "type": "string", "enum": ["e2ee", "cloud_features"] }
                })),
                "endpoint": object(&["id", "url"], json!({
                    "id": { "type": "string" },
                    "url": { "type": "string" },
                    "state": { "type": "string", "enum": ["on", "paused", "gone"], "description": "What the gateway last said of the link" }
                })),
                "agents": { "type": "array", "items": reference("MachineMcpAgent") },
                "agents_error": object(&["code", "message"], json!({
                    "code": { "type": "string", "description": "signed_out: the account's sign-in here has ended and only signing in again helps. Others include gateway_too_old and cloud_unreachable" },
                    "message": { "type": "string" }
                })),
                "tasks": { "type": "array", "items": reference("MachineMcpTask") },
                "activity": { "type": "array", "items": reference("MachineMcpActivity") }
            }),
        )
    })
}
