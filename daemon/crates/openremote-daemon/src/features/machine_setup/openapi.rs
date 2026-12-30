//! Setting up machines over SSH, in `GET /openapi.json`.

use serde_json::{Value, json};

fn answer(description: &str, schema: Value) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": schema } }
    })
}

fn refusal(why: &str) -> Value {
    answer(why, json!({ "$ref": "#/components/schemas/ErrorResponse" }))
}

fn operation(id: &str, summary: &str, done: Value, refusals: Value) -> Value {
    let mut responses = refusals;
    responses["200"] = done;
    json!({
        "operationId": id,
        "tags": ["Machine setup"],
        "summary": summary,
        "responses": responses
    })
}

fn with_body(mut operation: Value, required: &[&str], properties: Value) -> Value {
    operation["requestBody"] = json!({
        "required": true,
        "content": { "application/json": { "schema": {
            "type": "object", "required": required, "properties": properties
        } } }
    });
    operation
}

pub(super) fn paths() -> Value {
    let done = || {
        answer(
            "Under way",
            json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } }),
        )
    };
    let on_a_run = |operation: Value| {
        json!({
            "parameters": [{
                "name": "id", "in": "path", "required": true,
                "schema": { "type": "string", "format": "uuid" }
            }],
            "post": operation
        })
    };
    let gone = || refusal("No longer being set up");
    let chat = || {
        json!({
            "name": "chat", "in": "path", "required": true,
            "schema": { "type": "string", "format": "uuid" }
        })
    };
    let of_a_chat = || {
        answer(
            "The run",
            json!({
                "type": "object", "required": ["id", "host", "state"],
                "properties": {
                    "id": { "type": "string", "format": "uuid" },
                    "host": { "type": "string" },
                    "state": { "type": "string" },
                    "problem": { "type": "string" },
                    "device_id": { "type": "string", "format": "uuid" }
                }
            }),
        )
    };
    json!({
        "/machine-setup": {
            "get": operation(
                "machineSetup",
                "The machines being set up over SSH from this computer",
                answer("The machines", json!({
                    "type": "object", "required": ["runs"],
                    "properties": { "runs": {
                        "type": "array",
                        "items": { "$ref": "#/components/schemas/MachineSetupRun" }
                    } }
                })),
                json!({})
            )
        },
        "/machine-setup/hosts": {
            "post": operation(
                "readSshHosts",
                "Read the host names, users and ports in this user's SSH config. Nothing \
                 else reads it, and the list is not kept",
                answer("The hosts", json!({
                    "type": "object", "required": ["hosts"],
                    "properties": { "hosts": { "type": "array", "items": {
                        "type": "object", "required": ["name", "address"],
                        "properties": {
                            "name": { "type": "string" },
                            "address": { "type": "string", "description": "user@host:port" }
                        }
                    } } }
                })),
                json!({ "422": refusal("The config could not be read") })
            )
        },
        "/machine-setup/runs": {
            "post": with_body(
                operation(
                    "startMachineSetup",
                    "Connect to these hosts, install RMA on them and add them to the account",
                    done(),
                    json!({
                        "400": refusal("Not SSH addresses or not Apps"),
                        "401": refusal("This computer is not signed in to the account")
                    })
                ),
                &["hosts"],
                json!({
                    "hosts": {
                        "type": "array", "minItems": 1, "maxItems": super::MAX_HOSTS,
                        "items": { "type": "string" },
                        "description": "Names from the SSH config, or user@host"
                    },
                    "apps": {
                        "type": "array", "maxItems": super::MAX_APPS,
                        "items": { "type": "string" },
                        "description": "The Apps to install on each"
                    }
                })
            )
        },
        "/machine-setup/agent/{chat}/available": {
            "parameters": [chat()],
            "get": operation(
                "chatMayAddServers",
                "Whether this chat may set up servers now (Settings > Context)",
                answer("It may", json!({
                    "type": "object", "properties": { "available": { "const": true } }
                })),
                json!({ "404": refusal("It may not") })
            )
        },
        "/machine-setup/agent/{chat}/runs": {
            "parameters": [chat()],
            "post": with_body(
                operation(
                    "startServerForChat",
                    "Set up one host for a chat. Asked again while it is under way, the same run",
                    of_a_chat(),
                    json!({
                        "400": refusal("Not an SSH address or not Apps"),
                        "401": refusal("This computer is not signed in to the account"),
                        "404": refusal("This chat may not"),
                        "409": refusal("Somebody else is setting that host up")
                    })
                ),
                &["host"],
                json!({
                    "host": { "type": "string" },
                    "apps": {
                        "type": "array", "maxItems": super::MAX_APPS,
                        "items": { "type": "string" }
                    }
                })
            )
        },
        "/machine-setup/agent/{chat}/runs/{id}": {
            "parameters": [chat(), {
                "name": "id", "in": "path", "required": true,
                "schema": { "type": "string", "format": "uuid" }
            }],
            "get": operation(
                "readServerForChat",
                "How the setup this chat started is going",
                of_a_chat(),
                json!({ "404": refusal("Gone, not this chat's, or this chat may not") })
            )
        },
        "/machine-setup/runs/{id}/trust": on_a_run(with_body(
            operation(
                "trustMachineKey",
                "Say that the key of a new host is right, keep it and go on",
                done(),
                json!({ "404": gone(), "409": refusal("Not the key it asked about") })
            ),
            &["fingerprint"],
            json!({ "fingerprint": { "type": "string" } })
        )),
        "/machine-setup/runs/{id}/retry": on_a_run(operation(
            "retryMachineSetup",
            "Try one that failed again",
            done(),
            json!({ "404": gone(), "409": refusal("Still under way") })
        )),
        "/machine-setup/runs/{id}/joined": on_a_run(with_body(
            operation(
                "machineJoinedByHand",
                "Go on with one that failed, once the user joined it with a command",
                done(),
                json!({ "404": gone(), "409": refusal("Still under way") })
            ),
            &["device_id"],
            json!({ "device_id": { "type": "string", "format": "uuid" } })
        )),
        "/machine-setup/runs/{id}/cancel": on_a_run(operation(
            "cancelMachineSetup",
            "Stop one, or take one that ended off the list",
            done(),
            json!({})
        ))
    })
}

pub(super) fn schemas() -> Value {
    let text = || json!({ "type": ["string", "null"] });
    json!({
        "MachineSetupRun": {
            "type": "object",
            "required": ["id", "host", "state", "apps"],
            "properties": {
                "id": { "type": "string", "format": "uuid" },
                "host": { "type": "string" },
                "state": {
                    "type": "string",
                    "enum": [
                        "connecting", "confirm_host", "installing", "joining", "apps", "ready",
                        "failed"
                    ]
                },
                "problem": {
                    "type": ["string", "null"],
                    "enum": [
                        "password", "refused", "unreachable", "unsupported", "sudo",
                        "not_running", "key_changed", null
                    ]
                },
                "message": text(),
                "detail": text(),
                "fingerprint": text(),
                "key_type": text(),
                "device_id": text(),
                "apps": { "type": "array", "items": { "type": "string" } },
                "app": text()
            }
        }
    })
}
