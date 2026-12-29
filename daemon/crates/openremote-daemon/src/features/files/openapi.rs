//! The file manager's part of `GET /openapi.json`.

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
        "tags": ["Files"],
        "summary": summary,
        "parameters": parameters,
        "responses": {
            "200": done,
            "400": answer("RMA or the system does not allow it", "FilesRefusal"),
            "404": answer("It is not there any more", "FilesRefusal"),
            "409": answer("The name is taken, or it changed meanwhile", "FilesRefusal")
        }
    })
}

/// An operation that answers with its id when it takes longer.
fn long(mut operation: Value) -> Value {
    operation["responses"]["202"] = answer("Still under way", "FilesWork");
    operation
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
    let path = || query("path", "string", true, "A whole path on this computer");
    let folder = || query("folder", "string", true, "A whole path on this computer");
    let upload = || {
        json!([
            path(),
            query("id", "string", true, "The sender's id of this upload")
        ])
    };
    let id = |what: &str| {
        json!([{
            "name": "id", "in": "path", "required": true,
            "description": what, "schema": { "type": "string" }
        }])
    };
    let string = || json!({ "type": "string" });
    let strings = || json!({ "type": "array", "items": { "type": "string" } });
    let any = |what: &str| {
        json!({
            "description": what,
            "content": { "application/json": { "schema": { "type": "object" } } }
        })
    };
    let work = || answer("Done", "FilesWork");
    json!({
        "/machine/files/places": { "get": operation(
            "filesPlaces", "Where browsing can start: the home folder and the disks",
            json!([]), any("The places")
        ) },
        "/machine/files/list": { "get": operation(
            "filesList", "What is in a folder, up to 10,000 entries",
            json!([path()]), answer("The folder", "FilesFolder")
        ) },
        "/machine/files/about": { "get": operation(
            "filesAbout", "One file or folder: its size, time and whether it can be written",
            json!([path()]), answer("The entry", "FilesEntry")
        ) },
        "/machine/files/read": { "get": operation(
            "filesRead", "Up to 1 MB of a file's bytes",
            json!([
                path(),
                query("from", "integer", false, "The first byte"),
                query("size", "integer", false, "How many bytes, 1 MB at most"),
                query("modified_ms", "integer", false, "The file's time when the reader began. 409 when it is another")
            ]),
            json!({
                "description": "The bytes",
                "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
            })
        ) },
        "/machine/files/text": {
            "get": operation(
                "filesText", "A text file of up to 2 MB, with a stamp a save names",
                json!([path()]), answer("The text", "FilesText")
            ),
            "put": with_body(
                operation(
                    "filesSave", "Save a text file. 409 when it no longer is what the stamp says",
                    json!([]), any("Its new stamp, size and time")
                ),
                &["path", "content"],
                json!({
                    "path": string(), "content": string(),
                    "stamp": { "type": "string", "description": "Left out to save over whatever is there" }
                })
            )
        },
        "/machine/files/find": { "get": operation(
            "filesFind", "Search names, or lines of text, under a folder",
            json!([
                folder(),
                query("query", "string", true, "The words"),
                query("text", "boolean", false, "Lines of text instead of names")
            ]),
            answer("What was found", "FilesFound")
        ) },
        "/machine/files/changes": { "get": operation(
            "filesChanges", "What git says of a folder's entries",
            json!([folder()]), any("Each changed entry's word by its name")
        ) },
        "/machine/files/create": { "post": with_body(
            operation("filesCreate", "Make an empty file or a folder", json!([]), any("Its path")),
            &["folder", "name", "kind"],
            json!({ "folder": string(), "name": string(), "kind": { "type": "string", "enum": ["file", "folder"] } })
        ) },
        "/machine/files/rename": { "post": with_body(
            operation("filesRename", "Rename a file or a folder", json!([]), any("Its new path")),
            &["path", "name"],
            json!({ "path": string(), "name": string() })
        ) },
        "/machine/files/copy": { "post": with_body(
            long(operation("filesCopy", "Copy into a folder. A taken name gets a number", json!([]), work())),
            &["paths", "folder"],
            json!({ "paths": strings(), "folder": string() })
        ) },
        "/machine/files/move": { "post": with_body(
            long(operation("filesMove", "Move into a folder. Nothing there is replaced", json!([]), work())),
            &["paths", "folder"],
            json!({ "paths": strings(), "folder": string() })
        ) },
        "/machine/files/delete": { "post": with_body(
            long(operation(
                "filesDelete",
                "Move to the bin, where things stay for 30 days. 409 with the code no-bin where the disk has no room for one",
                json!([]), work()
            )),
            &["paths"],
            json!({ "paths": strings(), "for_good": { "type": "boolean", "default": false, "description": "Delete at once instead" } })
        ) },
        "/machine/files/work/{id}": {
            "get": long(operation("filesWork", "How far a copy, a move or a delete is", id("The work's id"), work())),
            "delete": operation("filesStopWork", "Stop one", id("The work's id"), any("Told to stop"))
        },
        "/machine/files/bin": {
            "get": operation("filesBin", "What is in the bin, newest first", json!([]), any("One entry for each press of Delete")),
            "delete": long(operation("filesEmptyBin", "Delete what is in the bin for good", json!([]), work()))
        },
        "/machine/files/bin/{id}/restore": { "post": long(operation(
            "filesRestore", "Put back what one press deleted", id("The bin entry's id"), work()
        )) },
        "/machine/files/upload": {
            "get": operation("filesReceived", "How much of an upload arrived", upload(), any("The bytes received")),
            "put": {
                "operationId": "filesUpload",
                "tags": ["Files"],
                "summary": "Send one part of a file, 1 MB at most. The last part gives the file its name",
                "parameters": [
                    path(),
                    query("id", "string", true, "The sender's id of this upload"),
                    query("from", "integer", false, "Where in the file this part begins"),
                    query("total", "integer", true, "The size of the whole file"),
                    query("replace", "boolean", false, "Replace a file of this name")
                ],
                "requestBody": {
                    "required": true,
                    "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
                },
                "responses": {
                    "200": any("Whether the file is whole"),
                    "400": answer("RMA or the system does not allow it", "FilesRefusal"),
                    "409": answer("The name is taken, or the part does not continue what arrived", "FilesRefusal"),
                    "413": answer("The part is too large", "FilesRefusal")
                }
            },
            "delete": operation("filesDropUpload", "Give up an upload", upload(), any("What arrived is deleted"))
        }
    })
}

pub(super) fn schemas() -> Value {
    let entry = json!({
        "name": { "type": "string" },
        "folder": { "type": "boolean" },
        "link": { "type": "boolean" },
        "hidden": { "type": "boolean" },
        "size": { "type": "integer" },
        "modified_ms": { "type": "integer" }
    });
    let mut about = entry.clone();
    about["path"] = json!({ "type": "string" });
    about["read_only"] = json!({ "type": "boolean" });
    json!({
        "FilesRefusal": {
            "type": "object", "required": ["error"],
            "properties": {
                "error": { "type": "string" },
                "code": { "type": "string", "enum": ["missing", "exists", "changed", "no-bin", "stopped", "refused", "failed"] }
            }
        },
        "FilesEntry": { "type": "object", "properties": about },
        "FilesFolder": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "parent": { "type": ["string", "null"] },
                "entries": { "type": "array", "items": { "type": "object", "properties": entry } },
                "more": { "type": "boolean", "description": "More were there than are listed" }
            }
        },
        "FilesText": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "content": { "type": "string" },
                "stamp": { "type": "string" },
                "size": { "type": "integer" },
                "modified_ms": { "type": "integer" },
                "read_only": { "type": "boolean" },
                "encoding": { "type": ["string", "null"], "description": "Said when it is not UTF-8" }
            }
        },
        "FilesFound": {
            "type": "object",
            "properties": {
                "matches": { "type": "array", "items": { "type": "object", "properties": {
                    "path": { "type": "string", "description": "From the searched folder, with /" },
                    "folder": { "type": "boolean" },
                    "line": { "type": "integer" },
                    "text": { "type": "string" }
                } } },
                "more": { "type": "boolean", "description": "The search ended before it saw everything" }
            }
        },
        "FilesWork": {
            "type": "object",
            "properties": {
                "work": { "type": "string" },
                "done": { "type": "boolean" },
                "files": { "type": "integer" },
                "bytes": { "type": "integer" },
                "paths": { "type": "array", "items": { "type": "string" }, "description": "Where each went" },
                "binned": { "type": "object", "description": "What went into the bin, with the id that puts it back" }
            }
        }
    })
}
