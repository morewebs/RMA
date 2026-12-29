//! The sites' part of `GET /openapi.json`.

use serde_json::{Value, json};

fn answer(description: &str, schema: &str) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{schema}") } } }
    })
}

pub(super) fn paths() -> Value {
    json!({
        "/sites": {
            "get": {
                "operationId": "listSites",
                "tags": ["Sites"],
                "summary": "The other machines' sites that are open on this computer",
                "responses": { "200": answer("The open sites", "Sites") }
            },
            "post": {
                "operationId": "openSite",
                "tags": ["Sites"],
                "summary": "Open a port of another machine on this computer's loopback address",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object", "required": ["machine", "port"],
                        "properties": {
                            "machine": { "type": "string", "format": "uuid" },
                            "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                            "at": { "type": "integer", "description": "Only this port here will do" }
                        }
                    } } }
                },
                "responses": {
                    "200": answer("Open, or already was", "Site"),
                    "403": answer("The machine does not let this device in", "SiteTrouble"),
                    "404": answer("Not one of the account's machines", "SiteTrouble"),
                    "409": answer("The machine's RMA is too old, or the port is in use here", "SiteTrouble"),
                    "502": answer("Nothing answers on that port", "SiteTrouble"),
                    "503": answer("The machine is offline", "SiteTrouble")
                }
            }
        },
        "/sites/{id}": {
            "delete": {
                "operationId": "closeSite",
                "tags": ["Sites"],
                "summary": "Stop listening for a site",
                "parameters": [{
                    "name": "id", "in": "path", "required": true,
                    "description": "The site", "schema": { "type": "string", "format": "uuid" }
                }],
                "responses": { "200": {
                    "description": "Closed; `ok` is false when it was not open",
                    "content": { "application/json": { "schema": {
                        "type": "object", "properties": { "ok": { "type": "boolean" } }
                    } } }
                } }
            }
        },
        "/machine/ports": {
            "get": {
                "operationId": "listMachinePorts",
                "tags": ["Sites"],
                "summary": "The ports programs on this computer listen on, without RMA's own",
                "responses": { "200": answer("The ports", "MachinePorts") }
            }
        }
    })
}

pub(super) fn schemas() -> Value {
    json!({
        "Site": {
            "type": "object",
            "required": ["id", "machine", "port", "at"],
            "properties": {
                "id": { "type": "string", "format": "uuid" },
                "machine": { "type": "string", "format": "uuid" },
                "port": { "type": "integer", "description": "The port on the machine" },
                "at": { "type": "integer", "description": "The port here" }
            }
        },
        "Sites": {
            "type": "object",
            "required": ["sites"],
            "properties": { "sites": { "type": "array", "items": { "$ref": "#/components/schemas/Site" } } }
        },
        "SiteTrouble": {
            "type": "object",
            "required": ["error", "code"],
            "properties": {
                "error": { "type": "string" },
                "code": { "type": "string", "enum": ["unknown", "key-changed", "offline", "cut-off", "too-old", "silent", "refused", "taken", "too-many", "failed"] }
            }
        },
        "MachinePorts": {
            "type": "object",
            "required": ["ports"],
            "properties": { "ports": { "type": "array", "items": {
                "type": "object",
                "required": ["port"],
                "properties": {
                    "port": { "type": "integer" },
                    "program": { "type": ["string", "null"] },
                    "folder": { "type": ["string", "null"], "description": "The project it belongs to, where that shows" }
                }
            } } }
        }
    })
}
