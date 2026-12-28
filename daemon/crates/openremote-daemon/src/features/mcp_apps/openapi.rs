//! The connected apps' part of `GET /openapi.json`.

use serde_json::{Value, json};

use crate::features::OpenApiPart;

fn answer(description: &str, schema: &str) -> Value {
    json!({
        "description": description,
        "content": { "application/json": {
            "schema": { "$ref": format!("#/components/schemas/{schema}") }
        } }
    })
}

fn operation(id: &str, summary: &str, responses: Value) -> Value {
    json!({
        "operationId": id,
        "tags": ["Connected apps"],
        "summary": summary,
        "responses": responses
    })
}

fn with_body(mut operation: Value, schema: Value) -> Value {
    operation["requestBody"] =
        json!({ "required": true, "content": { "application/json": { "schema": schema } } });
    operation
}

pub(super) fn part() -> OpenApiPart {
    let words = json!({ "type": "array", "items": { "type": "string" } });
    let refusal = |what: &str| answer(what, "McpAppRefusal");
    let id = json!([{
        "name": "id", "in": "path", "required": true, "schema": { "type": "string" }
    }]);
    OpenApiPart {
        paths: json!({
            "/mcp-apps": { "get": operation(
                "listMcpApps",
                "The apps that use RMA through rma-mcp, and what each may do.",
                json!({ "200": answer("The apps", "McpApps") }),
            ) },
            "/mcp-apps/ask": { "post": with_body(
                operation(
                    "askMcpApp",
                    "rma-mcp names the app that started it and reads what it may do. An app that is not listed is added and waits for the user.",
                    json!({
                        "200": answer("The app", "McpApp"),
                        "409": refusal("The list is full"),
                    }),
                ),
                json!({
                    "type": "object",
                    "required": ["permissions"],
                    "properties": { "name": { "type": "string" }, "permissions": words }
                }),
            ) },
            "/mcp-apps/{id}": {
                "parameters": id,
                "put": with_body(
                    operation(
                        "decideMcpApp",
                        "Allow an app some of what it asked for, or refuse it.",
                        json!({
                            "200": answer("The app", "McpApp"),
                            "400": refusal("Nothing was granted, or something the app did not ask for"),
                            "404": refusal("No such app"),
                        }),
                    ),
                    json!({
                        "type": "object",
                        "required": ["state"],
                        "properties": {
                            "state": { "type": "string", "enum": ["allowed", "refused"] },
                            "granted": words
                        }
                    }),
                ),
                "delete": operation(
                    "removeMcpApp",
                    "Forget an app. It has to ask again.",
                    json!({
                        "204": { "description": "Removed" },
                        "404": refusal("No such app"),
                    }),
                )
            }
        }),
        schemas: json!({
            "McpApp": {
                "type": "object",
                "required": ["id", "name", "state", "asked", "granted", "first_seen", "last_seen"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string", "description": "What the app calls itself" },
                    "state": { "type": "string", "enum": ["waiting", "allowed", "refused"] },
                    "asked": words,
                    "granted": words,
                    "first_seen": { "type": "integer" },
                    "last_seen": { "type": "integer" }
                }
            },
            "McpApps": {
                "type": "object",
                "required": ["permissions", "apps"],
                "properties": {
                    "permissions": { "type": "array", "items": {
                        "type": "object",
                        "required": ["id", "label"],
                        "properties": { "id": { "type": "string" }, "label": { "type": "string" } }
                    } },
                    "apps": { "type": "array", "items": { "$ref": "#/components/schemas/McpApp" } }
                }
            },
            "McpAppRefusal": {
                "type": "object",
                "required": ["error", "code"],
                "properties": { "error": { "type": "string" }, "code": { "type": "string" } }
            }
        }),
    }
}
