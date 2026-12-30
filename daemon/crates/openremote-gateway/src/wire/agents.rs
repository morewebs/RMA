//! Codex's messages between agents, in a form every source accepts.
//!
//! Codex marks the text it gives a subagent as `encrypted`, so OpenAI returns
//! it sealed and Codex sends it on as an `agent_message`. Only OpenAI's own API
//! reads those: a ChatGPT plan refuses the whole request, on that turn and on
//! every later one. Without the mark the text comes back readable, and an
//! ordinary message can carry it.

use serde_json::{Value, json};

use super::note;

/// Rewrites a Responses request in place.
pub(super) fn open_request(body: &mut Value) {
    if let Some(tools) = body.get_mut("tools") {
        unmark_tools(tools);
    }
    let input = body.get_mut("input").and_then(Value::as_array_mut);
    for item in input.into_iter().flatten() {
        match item["type"].as_str() {
            Some("additional_tools") => {
                if let Some(tools) = item.get_mut("tools") {
                    unmark_tools(tools);
                }
            }
            Some("agent_message") => *item = message(item),
            _ => {}
        }
    }
}

/// Tells Codex that nothing in this call is sealed. Otherwise it files the text
/// for a subagent as sealed, which OpenAI's own API could not read later.
pub(super) fn open_call(item: &mut Value) {
    if item["type"] == "function_call" && item["encrypted_function_args"].is_null() {
        item["encrypted_function_args"] = json!([]);
    }
}

fn unmark_tools(tools: &mut Value) {
    for tool in tools.as_array_mut().into_iter().flatten() {
        if let Some(group) = tool.get_mut("tools") {
            unmark_tools(group);
        }
        if let Some(schema) = tool.get_mut("parameters") {
            unmark(schema);
        }
    }
}

fn unmark(schema: &mut Value) {
    match schema {
        Value::Array(schemas) => schemas.iter_mut().for_each(unmark),
        Value::Object(fields) => {
            if fields.get("encrypted").is_some_and(Value::is_boolean) {
                fields.remove("encrypted");
            }
            for (name, value) in fields {
                match name.as_str() {
                    // The names in here are the tool's own.
                    "properties" => {
                        let own = value.as_object_mut().into_iter().flatten();
                        own.for_each(|(_, schema)| unmark(schema));
                    }
                    "default" | "enum" | "const" | "examples" => {}
                    _ => unmark(value),
                }
            }
        }
        _ => {}
    }
}

/// Its text already names the sender and the task.
fn message(item: &Value) -> Value {
    let parts = item["content"].as_array().into_iter().flatten();
    let content: Vec<Value> = parts
        .map(|part| match part["encrypted_content"].as_str() {
            Some(text) if is_sealed(text) => {
                json!({"type":"input_text","text":note("a message only OpenAI can read")})
            }
            Some(text) => json!({"type":"input_text","text":text}),
            None => part.clone(),
        })
        .collect();
    json!({"type":"message","role":"user","content":content})
}

/// OpenAI's sealed text is one long Fernet token.
fn is_sealed(text: &str) -> bool {
    text.starts_with("gAAAA") && !text.contains(char::is_whitespace)
}
