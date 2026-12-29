//! The terminals' part of `GET /openapi.json`.

use serde_json::{Value, json};

fn answer(description: &str, schema: &str) -> Value {
    json!({
        "description": description,
        "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{schema}") } } }
    })
}

fn query(name: &str, kind: &str, required: bool, description: &str) -> Value {
    json!({
        "name": name, "in": "query", "required": required,
        "description": description, "schema": { "type": kind }
    })
}

fn operation(id: &str, summary: &str, parameters: Value, done: Value) -> Value {
    json!({
        "operationId": id,
        "tags": ["Terminals"],
        "summary": summary,
        "parameters": parameters,
        "responses": {
            "200": done,
            "404": answer("The terminal is closed, or the folder is not there", "TerminalRefusal")
        }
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
    let id = json!({
        "name": "id", "in": "path", "required": true,
        "description": "The terminal", "schema": { "type": "string" }
    });
    let ok = || {
        json!({
            "description": "Done",
            "content": { "application/json": { "schema": {
                "type": "object", "properties": { "ok": { "type": "boolean" } }
            } } }
        })
    };
    let sized = json!({
        "description": "The size holds from this `about` on",
        "content": { "application/json": { "schema": {
            "type": "object", "properties": { "about": { "type": "integer" } }
        } } }
    });
    let screen = || {
        json!({
            "description": "One line of JSON (TerminalOutput), a line feed, then the output's bytes",
            "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
        })
    };
    let reading = || {
        vec![
            query("from", "integer", false, "How far the output is known"),
            query("about", "integer", false, "The `about` that is known"),
            query("most", "integer", false, "The most bytes to answer with"),
        ]
    };
    let size = || json!({ "cols": { "type": "integer" }, "rows": { "type": "integer" } });

    let mut output = vec![query(
        "wait_ms",
        "integer",
        false,
        "How long to wait for something new, 15 seconds at most",
    )];
    output.extend(reading());
    let mut input = vec![
        query("writer", "string", true, "The console's name for itself"),
        query(
            "number",
            "integer",
            true,
            "Counts this writer's parts. The same one again is not typed again",
        ),
    ];
    input.extend(reading());

    let mut opening = size();
    opening["folder"] = json!({
        "type": "string", "description": "A whole path. The home folder without it"
    });
    opening["shell"] = json!({
        "type": "string", "description": "One of the list's shells. Its first without it"
    });
    let mut open = with_body(
        operation(
            "openTerminal",
            "Start a shell of this computer in a folder, as the account RMA runs in",
            json!([]),
            answer("The terminal", "Terminal"),
        ),
        &["cols", "rows"],
        opening,
    );
    open["responses"]["409"] = answer("Too many are open", "TerminalRefusal");

    let mut typing = operation(
        "typeInTerminal",
        "Type into a terminal, and read what that did on its screen",
        json!(input),
        screen(),
    );
    typing["requestBody"] = json!({
        "required": true,
        "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
    });

    json!({
        "/machine/terminals": {
            "get": operation(
                "listTerminals",
                "The terminals of this computer, and the shells it can open",
                json!([]),
                answer("The terminals", "TerminalList")
            ),
            "post": open
        },
        "/machine/terminals/{id}": {
            "parameters": [id.clone()],
            "delete": operation(
                "closeTerminal",
                "End a terminal's shell and what runs in it",
                json!([]),
                ok()
            )
        },
        "/machine/terminals/{id}/output": {
            "parameters": [id.clone()],
            "get": operation(
                "readTerminal",
                "Read a terminal's output after a place, at once or when there is more",
                json!(output),
                screen()
            )
        },
        "/machine/terminals/{id}/input": {
            "parameters": [id.clone()],
            "post": typing
        },
        "/machine/terminals/{id}/size": {
            "parameters": [id],
            "put": with_body(
                operation("resizeTerminal", "Set a terminal's size", json!([]), sized),
                &["cols", "rows"],
                size()
            )
        }
    })
}

pub(super) fn schemas() -> Value {
    let string = || json!({ "type": "string" });
    let integer = || json!({ "type": "integer" });
    let ended = || {
        json!({
            "type": ["integer", "null"],
            "description": "Set once it is over: the exit code, or -1 when it was ended"
        })
    };
    json!({
        "TerminalRefusal": {
            "type": "object",
            "required": ["error", "code"],
            "properties": {
                "error": string(),
                "code": { "type": "string", "enum": ["gone", "missing", "too-many", "failed"] }
            }
        },
        "Terminal": {
            "type": "object",
            "required": ["id", "title", "shell", "folder", "opened_ms", "cols", "rows", "ended", "busy"],
            "properties": {
                "id": string(),
                "title": { "type": "string", "description": "What the shell or its program calls itself" },
                "shell": string(),
                "folder": string(),
                "opened_ms": integer(),
                "cols": integer(),
                "rows": integer(),
                "ended": ended(),
                "busy": {
                    "type": ["boolean", "null"],
                    "description": "Whether a program runs in it. Null where the system does not say"
                }
            }
        },
        "TerminalList": {
            "type": "object",
            "required": ["terminals", "shells"],
            "properties": {
                "terminals": { "type": "array", "items": { "$ref": "#/components/schemas/Terminal" } },
                "shells": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["id", "name"],
                        "properties": { "id": string(), "name": string() }
                    }
                }
            }
        },
        "TerminalOutput": {
            "type": "object",
            "required": ["afresh", "from", "next", "about", "title", "cols", "rows", "ended"],
            "properties": {
                "afresh": {
                    "type": "boolean",
                    "description": "The screen has to be emptied first: this does not follow what was known"
                },
                "from": integer(),
                "next": { "type": "integer", "description": "Where to read on" },
                "about": { "type": "integer", "description": "Changes with the title, the size and the end" },
                "title": string(),
                "cols": integer(),
                "rows": integer(),
                "ended": ended(),
                "expects": { "type": "integer", "description": "After typing: the part to send next" }
            }
        }
    })
}
