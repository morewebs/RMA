//! This computer's part of `GET /openapi.json`.

use serde_json::{Value, json};

fn answer(description: &str, schema: Value) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": schema } }
    })
}

fn operation(id: &str, summary: &str, code: &str, done: Value, refusals: Value) -> Value {
    let mut responses = refusals;
    responses[code] = done;
    json!({
        "operationId": id,
        "tags": ["Machine"],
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
    let refusal = |why: &str| answer(why, json!({ "$ref": "#/components/schemas/ErrorResponse" }));
    let done = || {
        answer(
            "Done, or under way",
            json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } }),
        )
    };
    json!({
        "/machine/status": {
            "get": operation(
                "machineStatus",
                "What this computer says about itself: its system, release, disk and update",
                "200",
                answer("The status", json!({ "$ref": "#/components/schemas/MachineStatus" })),
                json!({})
            )
        },
        "/machine/update": {
            "post": with_body(
                operation(
                    "updateMachine",
                    "Move RMA on this computer to a newer signed release. A release that does \
                     not come online is taken back by itself",
                    "202",
                    done(),
                    json!({
                        "400": refusal("Not a release"),
                        "409": refusal("Not newer, already restarting, or nothing here can update it")
                    })
                ),
                &["version"],
                json!({
                    "version": { "type": "string", "description": "The release, such as 0.6.29" },
                    "when": {
                        "type": "string", "enum": ["now", "idle"], "default": "now",
                        "description": "At once, which stops the chats that work here, or once none does"
                    }
                })
            ),
            "delete": operation(
                "cancelMachineUpdate",
                "Drop the update that waits or downloads, or the word of one that failed",
                "200",
                done(),
                json!({ "409": refusal("Already restarting") })
            )
        },
        "/machine/restart": {
            "post": operation(
                "restartMachine",
                "Start RMA on this computer again, which stops the chats that work here",
                "202",
                done(),
                json!({ "409": refusal("Nothing here would start it again") })
            )
        },
        "/machine/log": {
            "get": operation(
                "machineLog",
                "The end of what RMA wrote down on this computer, without its secrets",
                "200",
                answer(
                    "The log",
                    json!({
                        "type": "object", "required": ["text"],
                        "properties": { "text": { "type": "string" } }
                    })
                ),
                json!({ "409": refusal("This computer keeps no log of its own") })
            )
        },
        "/machine/name": {
            "put": with_body(
                operation(
                    "renameMachine",
                    "Change this computer's name in the account",
                    "200",
                    answer(
                        "The new name",
                        json!({ "type": "object", "properties": { "name": { "type": "string" } } })
                    ),
                    json!({
                        "400": refusal("Not 1 to 64 characters"),
                        "409": refusal("This computer is not in a Cloud"),
                        "502": refusal("The account could not be reached")
                    })
                ),
                &["name"],
                json!({ "name": { "type": "string", "minLength": 1, "maxLength": 64 } })
            )
        }
    })
}

pub(super) fn schemas() -> Value {
    let text = || json!({ "type": "string" });
    json!({
        "MachineStatus": {
            "type": "object",
            "required": ["name", "system", "arch", "release", "updates", "keeps", "risks"],
            "properties": {
                "name": text(),
                "system": { "type": "string", "enum": ["linux", "macos", "windows"] },
                "system_name": { "type": ["string", "null"], "description": "Such as Ubuntu 24.04" },
                "arch": text(),
                "release": { "type": "string", "description": "The release of RMA that runs" },
                "started_at_ms": { "type": "integer", "description": "When RMA last started here" },
                "latest": { "type": ["string", "null"], "description": "A newer one, if there is" },
                "updates": {
                    "type": "string", "enum": ["here", "hand", "app"],
                    "description": "Through this API, once by hand on the computer, or with the app"
                },
                "update": {
                    "type": ["object", "null"],
                    "required": ["state", "version"],
                    "properties": {
                        "state": {
                            "type": "string",
                            "enum": ["waiting", "downloading", "restarting", "failed"]
                        },
                        "version": text(),
                        "back_on": { "type": "string", "description": "What runs after a failure" },
                        "reason": {
                            "type": "string", "enum": ["download", "check", "space", "start"]
                        }
                    }
                },
                "terminals": {
                    "type": "integer",
                    "description": "How many terminals run here. Restarting RMA ends them"
                },
                "keeps": {
                    "type": "string", "enum": ["always", "login", "app"],
                    "description": "Whether RMA runs all the time, while its user is signed in, \
                                    or while the app is open"
                },
                "disk": {
                    "type": ["object", "null"],
                    "properties": {
                        "free": { "type": "integer" },
                        "total": { "type": "integer" }
                    }
                },
                "pressure": { "type": ["string", "null"], "enum": ["memory", "processor", null] },
                "risks": {
                    "type": "array",
                    "description": "What would take this computer offline",
                    "items": { "type": "string", "enum": ["sleep", "login", "filevault"] }
                }
            }
        }
    })
}
