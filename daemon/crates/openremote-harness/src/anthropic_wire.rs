//! Wire frames of the Anthropic-Messages stream-json family - spoken by
//! Claude Code (`--output-format stream-json`), Grok Build
//! (`--output-format streaming-messages-json`, verified live 2026-10-01),
//! and Antigravity (same flags). Everything unknown stays as raw JSON -
//! the driver forwards what it recognizes and drops what it doesn't, the
//! way the SDK swallows `keep_alive` and hidden lifecycle frames.

use serde_json::Value;

/// A parsed stdout frame, recognized or not.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// `system` with `subtype: "init"` - carries the harness session id.
    Init {
        session_id: String,
        model: Option<String>,
        permission_mode: Option<String>,
        /// The commands this session can run (claude's `slash_commands`):
        /// names only; the descriptions come from `initialize`.
        slash_commands: Vec<String>,
    },
    /// `assistant` message - content blocks (text / tool_use).
    Assistant {
        content: Vec<Value>,
        model: Option<String>,
        parent_tool_use_id: Option<String>,
        /// The slash command this frame answers, when the CLI wrote the
        /// frame itself for a command it ran on the spot (`effort`,
        /// `model`): its `local_command_run.command`.
        local_command: Option<String>,
        /// `message.usage`, verbatim: what this one model call read and
        /// wrote. Absent where the CLI does not send it.
        usage: Option<Value>,
    },
    /// `user` frame carrying tool results (tool results come back as user
    /// messages on stdout).
    UserToolResults {
        content: Vec<Value>,
        parent_tool_use_id: Option<String>,
    },
    /// `stream_event` with a text delta (only with
    /// `--include-partial-messages`). `subagent` when it names a parent call.
    TextDelta { text: String, subagent: bool },
    /// `stream_event` with a thinking delta (same flag) - the model's own
    /// reasoning streaming, `delta.type: "thinking_delta"`.
    ThinkingDelta { text: String, subagent: bool },
    /// `result` - the turn boundary. Never guess turn state before it.
    /// `usage` rides verbatim (the SDK's own fields: input_tokens,
    /// cache_read_input_tokens, cache_creation_input_tokens, …). Claude
    /// Code sums it over every model call of the turn.
    /// `model_usage` is `modelUsage`, verbatim: one entry per model the
    /// process has used, each with its `contextWindow`.
    /// `cost_usd` is the SDK's own `total_cost_usd`, a sibling of `usage`.
    Result {
        subtype: String,
        terminal_reason: Option<String>,
        is_error: bool,
        usage: Option<Value>,
        cost_usd: Option<f64>,
        model_usage: Option<Value>,
        /// Why the turn failed, where the CLI says.
        error: Option<String>,
    },
    /// `system` with `subtype: "compact_boundary"` - the conversation was
    /// compacted here (the SDK's own marker).
    CompactBoundary,
    /// `system` with `subtype: "api_retry"` - a call to the model failed and
    /// the CLI waits before the next one.
    Retry {
        reason: String,
        wait_ms: Option<u64>,
    },
    /// CLI → host control request, e.g. `can_use_tool`.
    ControlRequest { request_id: String, request: Value },
    /// host ↔ CLI control response (ours out; theirs in for interrupts).
    ControlResponse { response: Value },
    /// Something else (`keep_alive`, hidden lifecycle frames, future types).
    Other { kind: String, raw: Value },
}

/// What a failed `result` says went wrong. Grok wraps its server's answer in
/// JSON, with the model and its settings listed below the sentence.
fn failure(raw: &Value) -> Option<String> {
    let errors = raw.get("errors").and_then(Value::as_array)?;
    let mut told: Vec<String> = Vec::new();
    for error in errors.iter().filter_map(Value::as_str) {
        // Claude Code's notes to its own developers.
        if error.starts_with("[ede_diagnostic]") {
            continue;
        }
        let inner = error
            .find('{')
            .and_then(|at| serde_json::from_str::<Value>(&error[at..]).ok())
            .and_then(|inner| inner.get("message")?.as_str().map(String::from));
        let text = inner.unwrap_or_else(|| error.to_string());
        let text = text.split("\n\n").next().unwrap_or_default().trim();
        if !text.is_empty() && !told.iter().any(|known| known == text) {
            told.push(text.to_string());
        }
    }
    (!told.is_empty()).then(|| told.join("\n"))
}

/// How a `result` frame's run ended. A model call that failed for good (a
/// usage limit, a lost sign-in) ends as a `success` that `is_error`.
pub fn run_outcome(
    subtype: &str,
    terminal_reason: Option<&str>,
    is_error: bool,
) -> openremote_core::TurnOutcome {
    use openremote_core::TurnOutcome;
    if subtype == "success" && !is_error {
        TurnOutcome::Completed
    } else if terminal_reason.is_some_and(|reason| reason.starts_with("aborted")) {
        TurnOutcome::Interrupted
    } else {
        TurnOutcome::Failed
    }
}

/// The word for that end: a failure is never called a success.
pub fn outcome_word(
    subtype: String,
    terminal_reason: Option<String>,
    outcome: openremote_core::TurnOutcome,
) -> String {
    if outcome == openremote_core::TurnOutcome::Failed && subtype == "success" {
        terminal_reason
            .filter(|reason| !reason.is_empty() && reason != "completed")
            .unwrap_or_else(|| "error".into())
    } else {
        subtype
    }
}

/// Why a model call is tried again: the CLI's word for it (`rate_limit`,
/// `overloaded`) and the HTTP status it got.
fn retry_reason(raw: &Value) -> String {
    let word = raw
        .get("error")
        .and_then(|e| e.as_str())
        .filter(|word| !word.is_empty() && *word != "unknown")
        .map(|word| word.replace('_', " "));
    let status = raw.get("error_status").and_then(|s| s.as_u64());
    match (word, status) {
        (Some(word), Some(status)) => format!("{word} (HTTP {status})"),
        (Some(word), None) => word,
        (None, Some(status)) => format!("HTTP {status}"),
        (None, None) => "no connection".into(),
    }
}

/// Content block helpers shared by assistant/user frames.
pub fn block_texts(content: &[Value]) -> Vec<String> {
    content
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        .map(String::from)
        .collect()
}

/// The thinking blocks of an assistant message - claude's own reasoning,
/// `type: "thinking"` (or `redacted_thinking`, which carries no text).
pub fn block_thinking(content: &[Value]) -> Vec<String> {
    content
        .iter()
        .filter(|b| {
            matches!(
                b.get("type").and_then(|t| t.as_str()),
                Some("thinking") | Some("redacted_thinking")
            )
        })
        .filter_map(|b| b.get("thinking").and_then(|t| t.as_str()))
        .map(String::from)
        .collect()
}

pub fn tool_use_blocks(content: &[Value]) -> Vec<(String, String, Value)> {
    content
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
        .filter_map(|b| {
            let id = b.get("id")?.as_str()?.to_string();
            let name = b.get("name")?.as_str()?.to_string();
            let input = b.get("input").cloned().unwrap_or(Value::Null);
            Some((id, name, input))
        })
        .collect()
}

/// One tool result from a `user` frame: its words, and the pictures it
/// answered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResultBlock {
    pub tool_use_id: String,
    pub text: String,
    pub is_error: bool,
    pub images: Vec<crate::Image>,
}

pub fn tool_result_blocks(content: &[Value]) -> Vec<ToolResultBlock> {
    content
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
        .filter_map(|b| {
            let tool_use_id = b.get("tool_use_id")?.as_str()?.to_string();
            let inner = b.get("content");
            let blocks = inner.and_then(|c| c.as_array()).map(Vec::as_slice);
            let text = inner
                .and_then(|c| c.as_str())
                .map(String::from)
                .or_else(|| blocks.map(content_text))
                .unwrap_or_default();
            let is_error = b.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false);
            Some(ToolResultBlock {
                tool_use_id,
                text,
                is_error,
                images: blocks.map(content_images).unwrap_or_default(),
            })
        })
        .collect()
}

/// The words of a list of content blocks, one block per line.
pub fn content_text(blocks: &[Value]) -> String {
    blocks
        .iter()
        .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pictures in a list of content blocks, in either shape a picture
/// arrives in: the Messages API's (`source: {type: "base64", media_type,
/// data}`, how claude hands back an MCP tool's image) or MCP's own
/// (`data`, `mimeType`, how codex reports one).
pub fn content_images(blocks: &[Value]) -> Vec<crate::Image> {
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
        .filter_map(|b| {
            let (mime, data) = match b.get("source") {
                Some(source) => {
                    if source.get("type").and_then(Value::as_str) != Some("base64") {
                        return None; // a URL source names no bytes to keep
                    }
                    (source.get("media_type")?, source.get("data")?)
                }
                None => (b.get("mimeType")?, b.get("data")?),
            };
            Some(crate::Image {
                mime: mime.as_str()?.to_string(),
                data: data.as_str()?.to_string(),
                path: None,
            })
        })
        .collect()
}

/// Parse one stdout NDJSON line into a Frame. Tolerant: unknown shapes
/// become `Other` rather than errors - the wire grows between versions.
pub fn parse_frame(line: &str) -> Option<Frame> {
    let raw: Value = serde_json::from_str(line).ok()?;
    let kind = raw.get("type").and_then(|t| t.as_str())?.to_string();
    match kind.as_str() {
        "system" => match raw.get("subtype").and_then(|s| s.as_str()) {
            Some("init") => Some(Frame::Init {
                // A CLI that names no conversation has still started. Taking
                // the id with `?` dropped the whole frame, and with it the
                // model, the permission word and the command list the chat
                // needs: the start went unnoticed and a later resume looked
                // like a fresh chat. An empty ref is a fact the resume path
                // can refuse on; a dropped frame is silence.
                session_id: raw
                    .get("session_id")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .to_string(),
                model: raw.get("model").and_then(|m| m.as_str()).map(String::from),
                permission_mode: raw
                    .get("permissionMode")
                    .and_then(|m| m.as_str())
                    .map(String::from),
                slash_commands: raw
                    .get("slash_commands")
                    .and_then(|c| c.as_array())
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(|n| n.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
            }),
            Some("compact_boundary") => Some(Frame::CompactBoundary),
            Some("api_retry") => Some(Frame::Retry {
                reason: retry_reason(&raw),
                wait_ms: raw
                    .get("retry_delay_ms")
                    .and_then(|ms| ms.as_f64())
                    .map(|ms| ms as u64),
            }),
            _ => Some(Frame::Other { kind, raw }),
        },
        "assistant" => Some(Frame::Assistant {
            content: raw
                .pointer("/message/content")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default(),
            model: raw
                .pointer("/message/model")
                .and_then(|m| m.as_str())
                .map(String::from),
            parent_tool_use_id: raw
                .get("parent_tool_use_id")
                .and_then(|p| p.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            local_command: raw
                .pointer("/local_command_run/command")
                .and_then(|c| c.as_str())
                .map(String::from),
            usage: raw.pointer("/message/usage").cloned(),
        }),
        "user" => {
            let content = raw
                .pointer("/message/content")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            if content
                .iter()
                .any(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
            {
                let parent_tool_use_id = raw
                    .get("parent_tool_use_id")
                    .and_then(|p| p.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                Some(Frame::UserToolResults {
                    content,
                    parent_tool_use_id,
                })
            } else {
                Some(Frame::Other { kind, raw })
            }
        }
        "stream_event" => {
            let delta_type = raw.pointer("/event/delta/type").and_then(|t| t.as_str());
            let subagent = raw
                .get("parent_tool_use_id")
                .and_then(|p| p.as_str())
                .is_some_and(|p| !p.trim().is_empty());
            if delta_type == Some("text_delta") {
                Some(Frame::TextDelta {
                    text: raw
                        .pointer("/event/delta/text")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    subagent,
                })
            } else if delta_type == Some("thinking_delta") {
                Some(Frame::ThinkingDelta {
                    text: raw
                        .pointer("/event/delta/thinking")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    subagent,
                })
            } else {
                Some(Frame::Other { kind, raw })
            }
        }
        "result" => Some(Frame::Result {
            subtype: raw
                .get("subtype")
                .and_then(|s| s.as_str())
                .unwrap_or("success")
                .to_string(),
            terminal_reason: raw
                .get("terminal_reason")
                .and_then(|r| r.as_str())
                .map(String::from),
            is_error: raw
                .get("is_error")
                .and_then(|e| e.as_bool())
                .unwrap_or(false),
            usage: raw.get("usage").cloned(),
            error: failure(&raw),
            cost_usd: raw.get("total_cost_usd").and_then(|c| c.as_f64()),
            model_usage: raw.get("modelUsage").cloned(),
        }),
        "control_request" => Some(Frame::ControlRequest {
            request_id: raw.get("request_id").and_then(|r| r.as_str())?.to_string(),
            request: raw.get("request").cloned().unwrap_or(Value::Null),
        }),
        "control_response" => Some(Frame::ControlResponse {
            response: raw.get("response").cloned().unwrap_or(Value::Null),
        }),
        _ => Some(Frame::Other { kind, raw }),
    }
}

/// The user-message envelope written to stdin (the SDK's exact shape).
pub fn user_envelope(text: &str) -> String {
    prompt_envelope(&crate::Prompt::text(text))
}

/// A message with its pictures, in the same envelope: the words first (a
/// leading `/command` must stay the message's start), then each picture
/// as a base64 image block. Empty words are left out - a picture alone is
/// a whole message, an empty text block is not.
pub fn prompt_envelope(prompt: &crate::Prompt) -> String {
    let mut content = Vec::new();
    if !prompt.text.is_empty() || prompt.images.is_empty() {
        content.push(serde_json::json!({"type": "text", "text": prompt.text}));
    }
    for image in &prompt.images {
        content.push(serde_json::json!({
            "type": "image",
            "source": {"type": "base64", "media_type": image.mime, "data": image.data}
        }));
    }
    let envelope = serde_json::json!({
        "type": "user",
        "message": {"role": "user", "content": content},
        "parent_tool_use_id": null
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// The `interrupt` control request (host → CLI).
pub fn interrupt_envelope(request_id: &str) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "interrupt"}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// What fills the context now, as `/context` shows it. `summary` counts
/// locally, so asking costs nothing and takes no turn.
pub fn context_usage_envelope(request_id: &str) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "get_context_usage", "detail": "summary"}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// Ask for a title. With `keep` it is the conversation's own, which Claude Code
/// saves, writes once and then only repeats. Without, it is a new one for
/// `about` and nothing is saved.
pub fn title_envelope(request_id: &str, about: &str, keep: bool) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {
            "subtype": "generate_session_title", "description": about, "persist": keep
        }
    });
    envelope.to_string()
}

/// Name the conversation in Claude Code's own history.
pub fn rename_envelope(request_id: &str, title: &str) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "rename_session", "title": title, "title_generated": true}
    });
    envelope.to_string()
}

/// End one running task. The CLI says what became of it in a
/// `task_notification`.
pub fn stop_task_envelope(request_id: &str, task_id: &str) -> String {
    task_envelope(request_id, "stop_task", task_id)
}

/// Stop guessing the user's next message in a running process, or go on.
pub fn pause_suggestions_envelope(request_id: &str, paused: bool) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "set_prompt_suggestions_paused", "paused": paused}
    });
    envelope.to_string()
}

/// Read the end of what a background command wrote.
pub fn task_output_envelope(request_id: &str, task_id: &str) -> String {
    task_envelope(request_id, "get_task_output", task_id)
}

fn task_envelope(request_id: &str, subtype: &str, task_id: &str) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": subtype, "task_id": task_id}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// The `initialize` control request (host → CLI) - the SDK's own startup
/// handshake. Its response carries the session's model catalog: the same
/// list the CLI's `/model` picker serves, pick words and effort levels.
pub fn initialize_envelope(request_id: &str) -> String {
    let envelope = serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "initialize", "protocol_version": 1}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// The host's answer to an `AskUserQuestion` can_use_tool request - the
/// SDK's own question wire (agent-sdk/user-input): `allow`, with
/// `updatedInput` carrying the original input plus the chosen `answers`
/// keyed by the question's own text. A structured question is answered
/// with its selected labels, never with the approval allow/deny pair -
/// a "Postgres" choice is a delivered answer, not a permission.
pub fn can_use_tool_question_response(request_id: &str, updated_input: &Value) -> String {
    let response = serde_json::json!({
        "behavior": "allow",
        "updatedInput": if updated_input.is_null() { serde_json::json!({}) } else { updated_input.clone() }
    });
    let envelope = serde_json::json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": request_id, "response": response}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// The host's answer to a `can_use_tool` request: `allow` or `deny`, with
/// `updatedInput` defaulting to the original input on allow (pre-2.1.207
/// CLIs reject an allow without it).
pub fn can_use_tool_response(
    request_id: &str,
    allow: bool,
    original_input: &Value,
    deny_message: &str,
) -> String {
    let response = if allow {
        serde_json::json!({
            "behavior": "allow",
            "updatedInput": if original_input.is_null() { serde_json::json!({}) } else { original_input.clone() }
        })
    } else {
        serde_json::json!({"behavior": "deny", "message": deny_message})
    };
    let envelope = serde_json::json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": request_id, "response": response}
    });
    serde_json::to_string(&envelope).expect("envelope serializes")
}

/// The context a usage says the model saw: the input fields together (the
/// SDK's own semantics). It is the conversation's size when the usage is of
/// one model call, and a sum when it covers several. None when the frame
/// names no input at all - zero is a frame that did not report, not an
/// empty conversation.
pub fn context_used(usage: Option<&Value>) -> Option<u64> {
    let usage = usage?;
    let field = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
    let used = field("input_tokens")
        + field("cache_read_input_tokens")
        + field("cache_creation_input_tokens");
    (used > 0).then_some(used)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_init_frames() {
        let frame = parse_frame(
            r#"{"type":"system","subtype":"init","session_id":"abc","model":"sonnet","permissionMode":"default","slash_commands":["compact","notes:jot"]}"#,
        )
        .unwrap();
        match frame {
            Frame::Init {
                session_id,
                model,
                permission_mode,
                slash_commands,
            } => {
                assert_eq!(session_id, "abc");
                assert_eq!(model.as_deref(), Some("sonnet"));
                assert_eq!(permission_mode.as_deref(), Some("default"));
                assert_eq!(slash_commands, vec!["compact", "notes:jot"]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_init_without_a_session_id_keeps_the_rest_of_the_frame() {
        // A CLI that names no conversation has still started, and its
        // model, permission word and command list are real news. Dropping
        // the frame whole is what left the chat looking like it had never
        // begun: the empty ref is a fact the resume path can refuse on,
        // and silence was not.
        let frame = parse_frame(
            r#"{"type":"system","subtype":"init","model":"sonnet","permissionMode":"plan","slash_commands":["compact"]}"#,
        )
        .expect("a session_id-less init is still an init frame");
        match frame {
            Frame::Init {
                session_id,
                model,
                permission_mode,
                slash_commands,
            } => {
                assert_eq!(session_id, "");
                assert_eq!(model.as_deref(), Some("sonnet"));
                assert_eq!(permission_mode.as_deref(), Some("plan"));
                assert_eq!(slash_commands, vec!["compact"]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_result_boundaries_and_deltas() {
        let result = parse_frame(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_tools"}"#,
        )
        .unwrap();
        assert_eq!(
            result,
            Frame::Result {
                subtype: "error_during_execution".into(),
                terminal_reason: Some("aborted_tools".into()),
                is_error: true,
                usage: None,
                cost_usd: None,
                model_usage: None,
                error: None
            }
        );
        // The turn's own usage rides verbatim, and the compaction marker
        // parses on its own.
        let with_usage = parse_frame(
            r#"{"type":"result","subtype":"success","usage":{"input_tokens":10,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":5}}"#,
        )
        .unwrap();
        assert_eq!(
            with_usage,
            Frame::Result {
                subtype: "success".into(),
                terminal_reason: None,
                is_error: false,
                usage: Some(
                    json!({"input_tokens": 10, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "output_tokens": 5})
                ),
                cost_usd: None,
                model_usage: None,
                error: None
            }
        );
        // The SDK's cost is a sibling of usage, parsed on its own.
        let with_cost = parse_frame(
            r#"{"type":"result","subtype":"success","usage":{"input_tokens":10,"output_tokens":5},"total_cost_usd":0.042}"#,
        )
        .unwrap();
        assert!(matches!(
            with_cost,
            Frame::Result {
                cost_usd: Some(0.042),
                ..
            }
        ));
        let boundary = parse_frame(r#"{"type":"system","subtype":"compact_boundary"}"#).unwrap();
        assert_eq!(boundary, Frame::CompactBoundary);
        let retry = parse_frame(
            r#"{"type":"system","subtype":"api_retry","attempt":3,"max_retries":10,"retry_delay_ms":4200.5,"error_status":429,"error":"rate_limit"}"#,
        );
        assert_eq!(
            retry.unwrap(),
            Frame::Retry {
                reason: "rate limit (HTTP 429)".into(),
                wait_ms: Some(4200),
            }
        );
        let delta = parse_frame(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}}"#,
        )
        .unwrap();
        assert_eq!(
            delta,
            Frame::TextDelta {
                text: "Hel".into(),
                subagent: false,
            }
        );
        let delta = parse_frame(
            r#"{"type":"stream_event","parent_tool_use_id":"task-42","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"Hm"}}}"#,
        )
        .unwrap();
        assert_eq!(
            delta,
            Frame::ThinkingDelta {
                text: "Hm".into(),
                subagent: true,
            }
        );
    }

    #[test]
    fn a_calls_own_usage_and_the_models_windows_ride_verbatim() {
        let usage_of = |line: &str| match parse_frame(line).unwrap() {
            Frame::Assistant { usage, .. } => usage,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(
            usage_of(r#"{"type":"assistant","message":{"content":[],"usage":{"input_tokens":2}}}"#),
            Some(json!({"input_tokens": 2}))
        );
        assert_eq!(
            usage_of(r#"{"type":"assistant","message":{"content":[]}}"#),
            None
        );
        match parse_frame(
            r#"{"type":"result","subtype":"success","modelUsage":{"m":{"contextWindow":200000}}}"#,
        )
        .unwrap()
        {
            Frame::Result { model_usage, .. } => {
                assert_eq!(model_usage, Some(json!({"m": {"contextWindow": 200000}})));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_failed_result_says_why() {
        let error = |errors: Value| match parse_frame(
            &json!({"type": "result", "subtype": "error_during_execution", "errors": errors})
                .to_string(),
        ) {
            Some(Frame::Result { error, .. }) => error,
            other => panic!("{other:?}"),
        };
        // Grok 1.0.77, word for word but for the address.
        let grok = "Internal error: {\n  \"message\": \"Unauthorized (401) from https://example.test: \
                    incorrect API key provided\\n\\n  Model:     m\\n  Auth:      ApiKey\",\n  \
                    \"http_status\": 401\n}";
        assert_eq!(
            error(json!([grok])).as_deref(),
            Some("Unauthorized (401) from https://example.test: incorrect API key provided")
        );
        let model = "Couldn't set model 'x': Invalid params: \"unknown model id\".";
        assert_eq!(error(json!([model, model])).as_deref(), Some(model));
        assert_eq!(error(json!(["[ede_diagnostic] result_type=user"])), None);
        assert_eq!(error(json!([])), None);
    }

    #[test]
    fn assistant_blocks_split_into_texts_and_tool_uses() {
        let content = vec![
            json!({"type": "text", "text": "thinking"}),
            json!({"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}),
        ];
        assert_eq!(block_texts(&content), vec!["thinking".to_string()]);
        assert_eq!(
            tool_use_blocks(&content),
            vec![("t1".into(), "Bash".into(), json!({"command": "ls"}))]
        );
    }

    #[test]
    fn tool_results_come_back_as_user_frames() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":false,"content":[{"type":"text","text":"ok"}]}]}}"#;
        let frame = parse_frame(line).unwrap();
        match frame {
            Frame::UserToolResults {
                content,
                parent_tool_use_id,
            } => {
                assert_eq!(parent_tool_use_id, None);
                assert_eq!(
                    tool_result_blocks(&content),
                    vec![ToolResultBlock {
                        tool_use_id: "t1".into(),
                        text: "ok".into(),
                        is_error: false,
                        images: Vec::new(),
                    }]
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn subagent_frames_preserve_parent_tool_use_id() {
        let assist = r#"{"type":"assistant","parent_tool_use_id":"task-42","message":{"role":"assistant","content":[{"type":"tool_use","id":"sub-1","name":"Bash","input":{"command":"ls"}}]}}"#;
        match parse_frame(assist).unwrap() {
            Frame::Assistant {
                parent_tool_use_id, ..
            } => assert_eq!(parent_tool_use_id.as_deref(), Some("task-42")),
            other => panic!("unexpected {other:?}"),
        }
        // The CLI's own answer to a slash command names the command; an
        // error it words itself has the same placeholder model and no
        // command.
        let command_of = |line: &str| match parse_frame(line).unwrap() {
            Frame::Assistant { local_command, .. } => local_command,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(
            command_of(
                r#"{"type":"assistant","parent_tool_use_id":null,"local_command_run":{"command":"effort","args":"low","form":"note_and_more"},"message":{"role":"assistant","model":"<synthetic>","content":[{"type":"text","text":"Set effort level to low"}]}}"#
            )
            .as_deref(),
            Some("effort")
        );
        assert_eq!(
            command_of(
                r#"{"type":"assistant","parent_tool_use_id":null,"message":{"role":"assistant","model":"<synthetic>","content":[{"type":"text","text":"API Error: 529"}]}}"#
            ),
            None
        );
        let user = r#"{"type":"user","parent_tool_use_id":"task-42","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"sub-1","is_error":false,"content":"ok"}]}}"#;
        match parse_frame(user).unwrap() {
            Frame::UserToolResults {
                parent_tool_use_id, ..
            } => assert_eq!(parent_tool_use_id.as_deref(), Some("task-42")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn unknown_frames_stay_raw_never_error() {
        let frame = parse_frame(r#"{"type":"keep_alive"}"#).unwrap();
        assert!(matches!(frame, Frame::Other { .. }));
        assert!(parse_frame("not json").is_none());
    }

    #[test]
    fn envelopes_match_the_sdk_shapes() {
        let env = serde_json::from_str::<Value>(&user_envelope("hi")).unwrap();
        assert_eq!(env["type"], "user");
        assert_eq!(env["message"]["content"][0]["text"], "hi");
        let answer = serde_json::from_str::<Value>(&can_use_tool_response(
            "cr-1",
            true,
            &json!({"command": "ls"}),
            "",
        ))
        .unwrap();
        assert_eq!(answer["response"]["request_id"], "cr-1");
        assert_eq!(answer["response"]["response"]["behavior"], "allow");
        assert_eq!(
            answer["response"]["response"]["updatedInput"]["command"],
            "ls"
        );
        let deny = serde_json::from_str::<Value>(&can_use_tool_response(
            "cr-1",
            false,
            &Value::Null,
            "no",
        ))
        .unwrap();
        assert_eq!(deny["response"]["response"]["behavior"], "deny");
        assert_eq!(deny["response"]["response"]["message"], "no");
    }

    #[test]
    fn question_responses_answer_with_the_sdk_wire() {
        // The SDK's own shape (agent-sdk/user-input): behavior allow with
        // updatedInput carrying the answers keyed by question text. A
        // structured question is answered, never approved or denied - the
        // deny message of the approval wire must not ride along.
        let answer = serde_json::from_str::<Value>(&can_use_tool_question_response(
            "cr-7",
            &json!({"questions": [], "answers": {"Which DB?": "Postgres"}}),
        ))
        .unwrap();
        assert_eq!(answer["type"], "control_response");
        assert_eq!(answer["response"]["subtype"], "success");
        assert_eq!(answer["response"]["request_id"], "cr-7");
        assert_eq!(answer["response"]["response"]["behavior"], "allow");
        assert_eq!(
            answer["response"]["response"]["updatedInput"]["answers"]["Which DB?"],
            "Postgres"
        );
        assert!(
            answer["response"]["response"].get("message").is_none(),
            "a question answer carries no deny message; raw: {answer}"
        );
    }

    #[test]
    fn context_used_sums_every_input_field_and_never_output() {
        let usage = json!({
            "input_tokens": 10,
            "cache_read_input_tokens": 3,
            "cache_creation_input_tokens": 2,
            "output_tokens": 500
        });
        assert_eq!(context_used(Some(&usage)), Some(15));
        assert_eq!(context_used(None), None);
        // Output tokens are not context; no input at all is "not said".
        assert_eq!(context_used(Some(&json!({"output_tokens": 5}))), None);
    }
}
