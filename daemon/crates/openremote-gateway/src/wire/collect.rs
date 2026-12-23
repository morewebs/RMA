//! Puts a finished stream back together, for an App that asked for one whole
//! answer.

use serde_json::{Value, json};

use super::{SseEvent, UpstreamError};

/// The Messages answer, or the status and body of its error.
pub fn messages(events: &[SseEvent]) -> Result<Value, (u16, Value)> {
    read_messages(events).map_err(|error| (error.status, error.messages()))
}

/// The Responses answer, or the status and body of its error.
pub fn responses(events: &[SseEvent]) -> Result<Value, (u16, Value)> {
    let fail = |error: UpstreamError| (error.status, error.responses());
    for event in events {
        let Some(mut event) = event.json() else {
            continue;
        };
        match event["type"].as_str().unwrap_or_default() {
            "response.completed" | "response.incomplete" => return Ok(event["response"].take()),
            "response.failed" | "error" => return Err(fail(UpstreamError::event(&event))),
            _ => {}
        }
    }
    Err(fail(UpstreamError::cut_off()))
}

pub(super) fn read_messages(events: &[SseEvent]) -> Result<Value, UpstreamError> {
    let mut message = Value::Null;
    let mut blocks: Vec<Value> = Vec::new();
    let mut arguments = String::new();
    let mut ended = false;
    for event in events {
        if event.data.trim().is_empty() || event.is_done() {
            continue;
        }
        let Some(mut event) = event.json() else {
            return Err(UpstreamError::unreadable());
        };
        match event["type"].as_str().unwrap_or_default() {
            "error" => return Err(UpstreamError::event(&event)),
            "message_start" => {
                message = event["message"].take();
                if !message.is_object() {
                    return Err(UpstreamError::unreadable());
                }
                if !message["usage"].is_object() {
                    message["usage"] = json!({});
                }
            }
            "message_delta" if message.is_null() => return Err(UpstreamError::unreadable()),
            "content_block_start" => {
                arguments.clear();
                let block = event["content_block"].take();
                if !block.is_object() {
                    return Err(UpstreamError::unreadable());
                }
                blocks.push(block);
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                if let Some(part) = delta["partial_json"].as_str() {
                    arguments.push_str(part);
                }
                for field in ["text", "thinking", "signature"] {
                    if let (Some(more), Some(block)) = (delta[field].as_str(), blocks.last_mut()) {
                        let so_far = block[field].as_str().unwrap_or_default();
                        block[field] = json!(format!("{so_far}{more}"));
                    }
                }
            }
            "content_block_stop" if !arguments.is_empty() => {
                let input = serde_json::from_str::<Value>(&arguments)
                    .ok()
                    .filter(Value::is_object);
                let input = input.ok_or_else(UpstreamError::bad_call)?;
                if let Some(block) = blocks.last_mut() {
                    block["input"] = input;
                }
                arguments.clear();
            }
            "message_delta" => {
                for field in ["stop_reason", "stop_sequence"] {
                    if !event["delta"][field].is_null() {
                        message[field] = event["delta"][field].take();
                    }
                }
                if let Some(usage) = event["usage"].as_object() {
                    for (name, count) in usage {
                        message["usage"][name] = count.clone();
                    }
                }
            }
            "message_stop" => ended = true,
            _ => {}
        }
    }
    if !ended || !message.is_object() {
        return Err(UpstreamError::cut_off());
    }
    message["content"] = json!(blocks);
    Ok(message)
}
