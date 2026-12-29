//! The moves' part of `GET /openapi.json`.

use serde_json::{Value, json};

fn answer(description: &str, schema: &str) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{schema}") } } }
    })
}

fn chat() -> Value {
    json!([{
        "name": "id", "in": "path", "required": true,
        "description": "The chat", "schema": { "type": "string", "format": "uuid" }
    }])
}

fn to_machine() -> Value {
    json!({
        "required": true,
        "content": { "application/json": { "schema": {
            "type": "object", "required": ["machine"],
            "properties": { "machine": { "type": "string", "format": "uuid" } }
        } } }
    })
}

pub(super) fn paths() -> Value {
    json!({
        "/sessions/{id}/move/look": {
            "post": {
                "operationId": "lookBeforeMove",
                "tags": ["Moves"],
                "summary": "What would go along to another machine, and where it would land",
                "parameters": chat(),
                "requestBody": to_machine(),
                "responses": {
                    "200": answer("What a move would do", "MoveSeen"),
                    "403": answer("The machine does not let this device in", "MoveTrouble"),
                    "404": answer("No such chat or machine", "MoveTrouble"),
                    "409": answer("The chat cannot move now; `code` says why", "MoveTrouble"),
                    "502": answer("It went wrong", "MoveTrouble"),
                    "503": answer("The machine is offline", "MoveTrouble")
                }
            }
        },
        "/sessions/{id}/move": {
            "get": {
                "operationId": "followMove",
                "tags": ["Moves"],
                "summary": "How the chat's last move goes",
                "parameters": chat(),
                "responses": { "200": {
                    "description": "The move, or null",
                    "content": { "application/json": { "schema": {
                        "type": "object", "required": ["move"],
                        "properties": { "move": {
                            "oneOf": [{ "$ref": "#/components/schemas/Move" }, { "type": "null" }]
                        } }
                    } } }
                } }
            },
            "post": {
                "operationId": "moveChat",
                "tags": ["Moves"],
                "summary": "Move the chat, its project and its unsaved changes to another machine",
                "parameters": chat(),
                "requestBody": to_machine(),
                "responses": {
                    "202": answer("On its way; the chat here stays until it is there", "Move"),
                    "404": answer("No such chat", "MoveTrouble"),
                    "409": answer("The chat cannot move now", "MoveTrouble"),
                    "503": answer("This computer is not connected", "MoveTrouble")
                }
            },
            "delete": {
                "operationId": "undoMove",
                "tags": ["Moves"],
                "summary": "Call off a move that has not arrived",
                "parameters": chat(),
                "responses": {
                    "200": answer("The chat, which goes on here", "Session"),
                    "404": answer("No such chat", "MoveTrouble"),
                    "409": answer("The other machine is opening it, or has it already", "MoveTrouble")
                }
            }
        },
        "/sessions/{id}/move/stay": {
            "post": {
                "operationId": "stayAfterMove",
                "tags": ["Moves"],
                "summary": "Go on here with a chat that moved, or whose move has no known end",
                "parameters": chat(),
                "responses": {
                    "200": answer("The chat, which goes on here beside its copy", "Session"),
                    "404": answer("No such chat", "MoveTrouble"),
                    "409": answer("It is still moving", "MoveTrouble")
                }
            }
        },
        "/sessions/{id}/as-lead": {
            "post": {
                "operationId": "actAsLead",
                "tags": ["Moves"],
                "summary": "What a worker's lead on another machine has it do. Only that machine may ask",
                "parameters": chat(),
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object", "required": ["lead", "title", "compact", "act"],
                        "properties": {
                            "lead": { "type": "string", "format": "uuid", "description": "The lead's chat" },
                            "title": { "type": "string", "description": "The lead's name" },
                            "compact": { "type": "boolean", "description": "Which team tools the answer names" },
                            "act": { "type": "string", "enum": [
                                "message", "interrupt", "stop", "resume", "diff", "clean", "permission"
                            ] }
                        }
                    } } }
                },
                "responses": {
                    "200": {
                        "description": "What came of it: `ok` with words for the lead, or `error` with why not",
                        "content": { "application/json": { "schema": {
                            "type": "object",
                            "properties": { "ok": { "type": "string" }, "error": { "type": "string" } }
                        } } }
                    },
                    "400": { "description": "That is no chat" },
                    "403": { "description": "The caller is not another machine" }
                }
            }
        },
        "/moves/expect": {
            "post": {
                "operationId": "expectMove",
                "tags": ["Moves"],
                "summary": "Let one chat of another machine move to this computer",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": {
                        "type": "object", "required": ["from", "chat", "for"],
                        "properties": {
                            "from": { "type": "string", "format": "uuid", "description": "The machine it is on" },
                            "chat": { "type": "string", "format": "uuid" },
                            "for": {
                                "type": "string", "enum": ["look", "move", "nothing"],
                                "description": "`look` lets that machine ask where the chat would land, for ten minutes. `move` lets the chat arrive once within a day. `nothing` takes either back"
                            }
                        }
                    } } }
                },
                "responses": { "204": { "description": "Noted" } }
            }
        }
    })
}

pub(super) fn schemas() -> Value {
    json!({
        "Move": {
            "type": "object",
            "required": ["machine", "step", "sent", "total"],
            "properties": {
                "machine": { "type": "string", "format": "uuid" },
                "step": { "type": "string", "enum": ["packing", "sending", "opening", "done", "failed"] },
                "sent": { "type": "integer", "description": "Bytes" },
                "total": { "type": "integer", "description": "Bytes" },
                "chat": { "type": "string", "format": "uuid", "description": "The chat there, once it is" },
                "folder": { "type": "string", "description": "Where it works there" },
                "error": { "type": "string" },
                "code": { "type": "string" },
                "unsure": { "type": "boolean", "description": "The chat may be there already, and the machine does not answer. It is asked again until it does" }
            }
        },
        "MoveSeen": {
            "type": "object",
            "required": ["signed_in", "lands", "load", "commits", "private"],
            "properties": {
                "signed_in": { "type": "boolean", "description": "Whether the chat's App is signed in there" },
                "lands": {
                    "type": ["object", "null"],
                    "description": "Where the project lands; null for a chat without a folder",
                    "properties": {
                        "how": { "type": "string", "enum": ["folder", "worktree", "new"] },
                        "folder": { "type": "string" },
                        "have": { "type": ["string", "null"], "description": "The latest commit both have" }
                    }
                },
                "load": { "type": ["object", "null"], "description": "The unsaved changes, and what stays" },
                "commits": { "type": "integer", "description": "Commits the machine does not have yet" },
                "private": { "type": "boolean", "description": "Only this computer has the chat now; there, the account's other devices get it too" }
            }
        },
        "MoveTrouble": {
            "type": "object",
            "required": ["error", "code"],
            "properties": {
                "error": { "type": "string" },
                "code": { "type": "string", "enum": [
                    "unknown", "offline", "too-old", "refused", "not-now", "no-git", "no-commit",
                    "unfinished", "too-big", "lfs", "shallow", "no-app", "arrived",
                    "cut-short", "failed"
                ] }
            }
        }
    })
}
