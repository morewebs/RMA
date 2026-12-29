//! JSON-RPC 2.0 and Agent Client Protocol (ACP) wire translation.
//!
//! Pure frame builders, parsers, and per-session stream state kept independent
//! of async transport so every ACP notification, permission ask, and turn
//! completion path can be exercised deterministically.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::{
    AnswerOutcome, DriverError, DriverEvent, Image, McpServer, ModelDescriptor, Prompt,
};
use serde_json::{Value, json};

/// JSON-RPC wire version mandated by ACP.
pub const JSONRPC_VERSION: &str = "2.0";

/// ACP major protocol version spoken by this client.
pub const PROTOCOL_VERSION: u64 = 1;

/// JSON-RPC 2.0 error code returned for unsupported agent-to-client requests.
pub const METHOD_NOT_FOUND_CODE: i64 = -32601;

/// Starting id for client-to-agent JSON-RPC requests.
///
/// Agents typically mint small integer request ids (`1`, `2`, `3`, ...).
/// Keeping host call ids far above that range ensures a misrouted or echoed
/// agent id can never wake one of our pending host call waiters.
pub const HOST_CALL_ID_BASE: u64 = 1 << 32;

/// Upper bound on remembered in-flight tool titles per turn so a noisy agent
/// cannot grow reader state without bound.
const MAX_TRACKED_TOOLS: usize = 512;

/// Parsed agent capability facts returned by `initialize`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentCapabilities {
    pub protocol_version: u64,
    pub load_session: bool,
    pub image_prompt: bool,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
}

/// Session metadata extracted from `session/new` or `session/load`.
#[derive(Clone, Debug)]
pub struct SessionInitInfo {
    pub session_id: String,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub available_models: Vec<ModelDescriptor>,
    pub config: SessionConfig,
}

#[derive(Clone, Copy)]
pub enum ConfigCategory {
    Model,
    Mode,
    Effort,
}

#[derive(Clone, Debug)]
pub struct ConfigSelect {
    pub id: String,
    pub current: String,
    values: Vec<ConfigValue>,
}

#[derive(Clone, Debug)]
struct ConfigValue {
    id: String,
    name: Option<String>,
    description: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SessionConfig {
    model: Option<ConfigSelect>,
    mode: Option<ConfigSelect>,
    effort: Option<ConfigSelect>,
}

impl SessionConfig {
    pub fn parse(result: &Value) -> Option<Self> {
        let mut config = Self::default();
        for item in result.get("configOptions")?.as_array()? {
            let slot = match item.get("category").and_then(Value::as_str) {
                Some("model") => &mut config.model,
                Some("mode") => &mut config.mode,
                Some("thought_level") => &mut config.effort,
                _ => continue,
            };
            if slot.is_some() || item.get("type").and_then(Value::as_str) != Some("select") {
                continue;
            }
            let (Some(id), Some(current), Some(values)) = (
                item.get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty()),
                item.get("currentValue").and_then(Value::as_str),
                item.get("options").and_then(Value::as_array),
            ) else {
                continue;
            };
            let values = values
                .iter()
                .flat_map(|option| {
                    option
                        .get("options")
                        .and_then(Value::as_array)
                        .map_or_else(|| std::slice::from_ref(option), Vec::as_slice)
                })
                .filter_map(|value| {
                    Some(ConfigValue {
                        id: value.get("value")?.as_str()?.to_owned(),
                        name: value.get("name").and_then(Value::as_str).map(String::from),
                        description: value
                            .get("description")
                            .and_then(Value::as_str)
                            .map(String::from),
                    })
                })
                .collect();
            *slot = Some(ConfigSelect {
                id: id.to_owned(),
                current: current.to_owned(),
                values,
            });
        }
        Some(config)
    }

    pub fn get(&self, category: ConfigCategory) -> Option<&ConfigSelect> {
        match category {
            ConfigCategory::Model => self.model.as_ref(),
            ConfigCategory::Mode => self.mode.as_ref(),
            ConfigCategory::Effort => self.effort.as_ref(),
        }
    }

    pub fn models(&self) -> Option<Vec<ModelDescriptor>> {
        let model = self.model.as_ref()?;
        Some(
            model
                .values
                .iter()
                .map(|value| ModelDescriptor {
                    model: value.id.clone(),
                    display_name: value.name.clone(),
                    resolved_model: None,
                    reasoning_efforts: self
                        .effort
                        .as_ref()
                        .filter(|_| value.id == model.current)
                        .map(|effort| effort.values.iter().map(|value| value.id.clone()).collect())
                        .unwrap_or_default(),
                    is_default: value.id == model.current,
                    detail: value.description.clone(),
                    note: None,
                })
                .collect(),
        )
    }
}

/// Classification of one parsed JSON-RPC 2.0 line received from agent stdout.
#[derive(Debug)]
pub enum IncomingFrame {
    /// Reply to a client-to-agent call (has numeric `id`, no `method`).
    Response { id: u64, frame: Value },
    /// Agent-to-client request requiring a JSON-RPC reply (has `id` and `method`).
    Request {
        id: Value,
        method: String,
        frame: Value,
    },
    /// Agent-to-client notification (has `method`, no `id`).
    Notification { method: String, params: Value },
    /// Non-object, non-JSON-RPC-2.0, or unrecognized frame shape.
    Ignored,
}

/// Classify a decoded JSON value per JSON-RPC 2.0 rules.
pub fn classify_frame(frame: Value) -> IncomingFrame {
    if !frame.is_object() {
        return IncomingFrame::Ignored;
    }
    if frame.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
        return IncomingFrame::Ignored;
    }
    let method = frame
        .get("method")
        .and_then(Value::as_str)
        .map(String::from);
    let id = frame.get("id").cloned();

    match (method, id) {
        (Some(method), Some(id)) if is_valid_request_id(&id) => {
            IncomingFrame::Request { id, method, frame }
        }
        (Some(method), None) => {
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            IncomingFrame::Notification { method, params }
        }
        (None, Some(id)) => match id.as_u64() {
            Some(host_id) => IncomingFrame::Response { id: host_id, frame },
            None => IncomingFrame::Ignored,
        },
        _ => IncomingFrame::Ignored,
    }
}

fn is_valid_request_id(id: &Value) -> bool {
    id.is_u64() || id.is_i64() || id.is_string()
}

/// Serialize a JSON-RPC request id verbatim so integer `7` stays distinct from
/// string `"7"` when the operator's approval answer comes back later.
pub fn encode_request_id(id: &Value) -> Option<String> {
    if !is_valid_request_id(id) {
        return None;
    }
    serde_json::to_string(id).ok()
}

/// Parse an encoded JSON-RPC request id back into its original JSON token.
pub fn decode_request_id(harness_ref: &str) -> Result<Value, DriverError> {
    serde_json::from_str::<Value>(harness_ref)
        .ok()
        .filter(is_valid_request_id)
        .ok_or_else(|| DriverError::Protocol("ACP request ids must be integers or strings".into()))
}

/// Build an outgoing JSON-RPC 2.0 request frame.
pub fn request_frame(id: u64, method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "method": method,
        "params": params,
    })
}

/// Build an outgoing JSON-RPC 2.0 notification frame (no `id`).
pub fn notification_frame(method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "method": method,
        "params": params,
    })
}

/// Build an outgoing JSON-RPC 2.0 success response frame.
pub fn result_response_frame(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "result": result,
    })
}

/// Build an outgoing JSON-RPC 2.0 error response frame.
pub fn error_response_frame(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "error": {
            "code": code,
            "message": message,
        },
    })
}

/// Parameters for ACP `initialize`.
///
/// `fs` and `terminal` capabilities stay explicitly `false` because the daemon
/// supervises the agent CLI rather than exposing a host filesystem/terminal RPC
/// bridge; agents keep using their own native tools.
pub fn initialize_params(client_version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": {
            "fs": {
                "readTextFile": false,
                "writeTextFile": false,
            },
            "terminal": false,
        },
        "clientInfo": {
            "name": "openremote",
            "title": "OpenRemote",
            "version": client_version,
        },
    })
}

/// Parameters for ACP `session/new`.
pub fn session_new_params(cwd: &Path, mcp_servers: &[McpServer]) -> Value {
    json!({
        "cwd": cwd.to_string_lossy(),
        "mcpServers": encode_mcp_servers(mcp_servers),
    })
}

/// Parameters for ACP `session/load` when resuming an existing conversation.
pub fn session_load_params(session_id: &str, cwd: &Path, mcp_servers: &[McpServer]) -> Value {
    json!({
        "sessionId": session_id,
        "cwd": cwd.to_string_lossy(),
        "mcpServers": encode_mcp_servers(mcp_servers),
    })
}

fn encode_mcp_servers(servers: &[McpServer]) -> Value {
    Value::Array(
        servers
            .iter()
            .map(|server| {
                json!({
                    "name": server.id,
                    "command": server.command,
                    "args": server.args,
                    "env": [],
                })
            })
            .collect(),
    )
}

/// Parameters for ACP `session/prompt`.
pub fn session_prompt_params(session_id: &str, prompt: &Prompt) -> Value {
    let mut blocks = Vec::new();
    // An image-only prompt does not need a filler empty text block.
    if !prompt.text.is_empty() || prompt.images.is_empty() {
        blocks.push(json!({
            "type": "text",
            "text": prompt.text,
        }));
    }
    for image in &prompt.images {
        blocks.push(json!({
            "type": "image",
            "data": image.data,
            "mimeType": image.mime,
        }));
    }
    json!({
        "sessionId": session_id,
        "prompt": blocks,
    })
}

/// Parameters for ACP `session/cancel` notification.
pub fn session_cancel_params(session_id: &str) -> Value {
    json!({ "sessionId": session_id })
}

/// Parameters for ACP `session/set_model`.
pub fn session_set_model_params(session_id: &str, model_id: &str) -> Value {
    json!({
        "sessionId": session_id,
        "modelId": model_id,
    })
}

/// Parameters for ACP `session/set_mode`.
pub fn session_set_mode_params(session_id: &str, mode_id: &str) -> Value {
    json!({
        "sessionId": session_id,
        "modeId": mode_id,
    })
}

/// ACP `RequestPermissionResponse` payload when the operator selects an option.
pub fn permission_selected_result(option_id: &str) -> Value {
    json!({
        "outcome": {
            "outcome": "selected",
            "optionId": option_id,
        }
    })
}

/// ACP `RequestPermissionResponse` payload when the turn it belongs to was
/// cancelled.
pub fn permission_cancelled_result() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

/// Parse the `result` object of `initialize`.
pub fn parse_initialize_result(result: &Value) -> Result<AgentCapabilities, String> {
    let protocol_version = result
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .filter(|&v| v >= 1)
        .ok_or_else(|| "ACP initialize returned no supported protocolVersion".to_string())?;
    let caps = result.get("agentCapabilities");
    let load_session = caps
        .and_then(|c| c.get("loadSession"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let image_prompt = caps
        .and_then(|c| c.pointer("/promptCapabilities/image"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let agent_info = result.get("agentInfo");
    let agent_name = agent_info
        .and_then(|i| i.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let agent_version = agent_info
        .and_then(|i| i.get("version"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Ok(AgentCapabilities {
        protocol_version,
        load_session,
        image_prompt,
        agent_name,
        agent_version,
    })
}

/// Parse the `result` object of `session/new`.
pub fn parse_session_new_result(result: &Value) -> Result<SessionInitInfo, String> {
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ACP session/new returned no sessionId".to_string())?
        .to_string();
    Ok(extract_session_meta(session_id, result))
}

/// Parse the `result` object of `session/load`.
///
/// ACP allows `session/load` to return `{}` or `null` once replay completes; if
/// the agent echoes a `sessionId`, it must match the requested conversation.
pub fn parse_session_load_result(
    expected_session_id: &str,
    result: &Value,
) -> Result<SessionInitInfo, String> {
    if let Some(returned) = result.get("sessionId").and_then(Value::as_str) {
        if returned != expected_session_id {
            return Err(format!(
                "ACP session/load resumed '{returned}' instead of requested '{expected_session_id}'"
            ));
        }
    }
    Ok(extract_session_meta(
        expected_session_id.to_string(),
        result,
    ))
}

fn extract_session_meta(session_id: String, result: &Value) -> SessionInitInfo {
    let model = result
        .pointer("/models/currentModelId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let permission_mode = result
        .pointer("/modes/currentModeId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let available_models = result
        .pointer("/models/availableModels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let model_id = item
                        .get("modelId")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())?
                        .to_string();
                    let display_name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    let detail = item
                        .get("description")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    let is_default = model.as_deref() == Some(model_id.as_str());
                    Some(ModelDescriptor {
                        model: model_id,
                        display_name,
                        resolved_model: None,
                        reasoning_efforts: Vec::new(),
                        is_default,
                        detail,
                        note: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let config = SessionConfig::parse(result).unwrap_or_default();
    SessionInitInfo {
        session_id,
        model: config
            .model
            .as_ref()
            .map(|option| option.current.clone())
            .or(model),
        permission_mode: config
            .mode
            .as_ref()
            .map(|option| option.current.clone())
            .or(permission_mode),
        available_models: config.models().unwrap_or(available_models),
        config,
    }
}

/// Verify that `choice` matches one of the native `optionId` values the agent
/// actually sent in `session/request_permission`.
///
/// Refusing anything else guarantees OpenRemote never invents or substitutes
/// permission vocabulary on the wire.
pub fn validate_permission_choice(choice: &str, request: &Value) -> Result<(), DriverError> {
    if choice.is_empty() {
        return Err(DriverError::Harness(
            "ACP permission choice must not be empty".to_string(),
        ));
    }
    let valid = request
        .pointer("/params/options")
        .and_then(Value::as_array)
        .is_some_and(|options| {
            options
                .iter()
                .any(|opt| opt.get("optionId").and_then(Value::as_str) == Some(choice))
        });
    if valid {
        Ok(())
    } else {
        Err(DriverError::Harness(format!(
            "choice '{choice}' is not one of the permission options offered by this ACP app"
        )))
    }
}

/// Derive OpenRemote's `AnswerOutcome` from the selected ACP option's native
/// `kind` field (`allow_always` grants the tool for the rest of the session).
pub fn answer_outcome(choice: &str, request: &Value, tool_name: Option<&str>) -> AnswerOutcome {
    let kind = request
        .pointer("/params/options")
        .and_then(Value::as_array)
        .and_then(|options| {
            options.iter().find_map(|opt| {
                if opt.get("optionId").and_then(Value::as_str) == Some(choice) {
                    opt.get("kind").and_then(Value::as_str)
                } else {
                    None
                }
            })
        });
    AnswerOutcome {
        interrupts_turn: false,
        session_grant: (kind == Some("allow_always"))
            .then(|| tool_name.unwrap_or("tool").to_string()),
    }
}

/// Format a JSON-RPC error object into a concise diagnostic string.
pub fn format_rpc_error(method: &str, error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("no message");
    format!("ACP app rejected {method} (code {code}): {message}")
}

/// Translate the JSON-RPC response to `session/prompt` into optional usage
/// events plus the explicit `TurnCompleted` boundary event.
pub fn prompt_response_events(frame: &Value) -> Vec<DriverEvent> {
    if let Some(error) = frame.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no message");
        return vec![DriverEvent::TurnCompleted {
            subtype: "error".to_string(),
            coarse: TurnOutcome::Failed,
            is_error: true,
            error_message: Some(format!("{message} (code {code})")),
        }];
    }
    let result = frame.get("result").unwrap_or(&Value::Null);
    let mut events = Vec::new();
    if let Some(usage) = result.get("usage") {
        let input = usage
            .get("inputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cached_read = usage
            .get("cachedReadTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cached_write = usage
            .get("cachedWriteTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let used = input
            .saturating_add(cached_read)
            .saturating_add(cached_write);
        if used > 0 {
            events.push(DriverEvent::ContextUsed { used, window: None });
        }
        if let Some(thought) = usage
            .get("thoughtTokens")
            .and_then(Value::as_u64)
            .filter(|&t| t > 0)
        {
            events.push(DriverEvent::ThinkingTokens { tokens: thought });
        }
    }
    // Keep the agent's stopReason verbatim; never synthesize `end_turn` when absent.
    let stop_reason = result
        .get("stopReason")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let (coarse, is_error) = coarse_stop_reason(&stop_reason);
    let error_message = if stop_reason == "unknown" {
        Some("ACP session/prompt response omitted stopReason".to_string())
    } else {
        None
    };
    events.push(DriverEvent::TurnCompleted {
        subtype: stop_reason,
        coarse,
        is_error,
        error_message,
    });
    events
}

fn coarse_stop_reason(stop_reason: &str) -> (TurnOutcome, bool) {
    match stop_reason {
        "end_turn" => (TurnOutcome::Completed, false),
        "cancelled" => (TurnOutcome::Interrupted, false),
        "max_tokens" | "max_turn_requests" | "refusal" => (TurnOutcome::Failed, true),
        _ => (TurnOutcome::Failed, true),
    }
}

/// Reader-owned stream state for one ACP session.
///
/// ACP `tool_call_update` frames omit `title` when unchanged, so this tracks
/// active tool names until their terminal status or the end of the turn.
#[derive(Default)]
pub struct SessionStreamState {
    tool_names: HashMap<String, String>,
    started_tools: HashSet<String>,
}

impl SessionStreamState {
    /// Drop per-turn tool bookkeeping once a turn closes.
    pub fn on_turn_finished(&mut self) {
        self.tool_names.clear();
        self.started_tools.clear();
    }

    /// Translate one `session/update` notification's `params` into driver events.
    pub fn on_session_update(
        &mut self,
        params: &Value,
        expected_session: Option<&str>,
    ) -> Vec<DriverEvent> {
        if let (Some(expected), Some(actual)) = (
            expected_session,
            params
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty()),
        ) {
            if actual != expected {
                return Vec::new();
            }
        }
        let Some(update) = params.get("update") else {
            return Vec::new();
        };
        let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else {
            return Vec::new();
        };
        match kind {
            "agent_message_chunk" => extract_chunk_text(update)
                .map(|text| vec![DriverEvent::TextDelta { text }])
                .unwrap_or_default(),
            "agent_thought_chunk" => extract_chunk_text(update)
                .map(|text| vec![DriverEvent::ReasoningDelta { text }])
                .unwrap_or_default(),
            "tool_call" => self.on_tool_call(update, true),
            "tool_call_update" => self.on_tool_call(update, false),
            "available_commands_update" => {
                let names: Vec<String> = update
                    .get("availableCommands")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| {
                                item.get("name")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(String::from)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if names.is_empty() {
                    Vec::new()
                } else {
                    vec![DriverEvent::CommandsListed { names }]
                }
            }
            "usage_update" => usage_update_events(update),
            // The title is left out when only something else about the session
            // changed.
            "session_info_update" => update
                .get("title")
                .and_then(Value::as_str)
                .map(|title| {
                    vec![DriverEvent::TitleReported {
                        title: title.to_string(),
                    }]
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Translate one `session/request_permission` request into `ApprovalRequested`,
    /// preserving the agent's native `optionId` and `name` verbatim.
    pub fn on_permission_request(
        &self,
        id: &Value,
        frame: &Value,
        expected_session: Option<&str>,
    ) -> Option<DriverEvent> {
        let params = frame.get("params")?;
        if let (Some(expected), Some(actual)) = (
            expected_session,
            params
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty()),
        ) {
            if actual != expected {
                return None;
            }
        }
        let harness_ref = encode_request_id(id)?;
        let tool_call = params.get("toolCall");
        let tool_call_id = tool_call
            .and_then(|tc| tc.get("toolCallId"))
            .and_then(Value::as_str);
        let title = tool_call
            .and_then(|tc| tc.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let kind = tool_call
            .and_then(|tc| tc.get("kind"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let remembered = tool_call_id.and_then(|tid| self.tool_names.get(tid).cloned());
        let tool_name = title.clone().or(remembered).or(kind);
        let summary = title.or_else(|| {
            tool_call
                .and_then(|tc| tc.pointer("/rawInput/command"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        });
        // Preserve each native optionId verbatim without inventing substitutes.
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|opt| {
                        let option_id = opt
                            .get("optionId")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())?
                            .to_string();
                        let label = opt
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .unwrap_or_else(|| option_id.clone());
                        Some(DecisionOption {
                            id: option_id,
                            label,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Some(DriverEvent::ApprovalRequested {
            approval: ApprovalRequest {
                harness_ref,
                request: frame.clone(),
                spec: DecisionSpec {
                    kind: DecisionKind::Approval,
                    options,
                    tool_name,
                    summary,
                    interrupts_turn: Vec::new(),
                },
            },
        })
    }

    fn on_tool_call(&mut self, update: &Value, is_initial: bool) -> Vec<DriverEvent> {
        let tool_use_id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let explicit_name = update
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                update
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(String::from);
        if let Some(ref name) = explicit_name {
            if !tool_use_id.is_empty()
                && (self.tool_names.contains_key(&tool_use_id)
                    || self.tool_names.len() < MAX_TRACKED_TOOLS)
            {
                self.tool_names.insert(tool_use_id.clone(), name.clone());
            }
        }
        let name = explicit_name
            .or_else(|| self.tool_names.get(&tool_use_id).cloned())
            .unwrap_or_else(|| "tool".to_string());
        let status = update.get("status").and_then(Value::as_str);

        let mut events = Vec::new();
        let should_start = if is_initial {
            tool_use_id.is_empty() || !self.started_tools.contains(&tool_use_id)
        } else {
            !tool_use_id.is_empty()
                && !self.started_tools.contains(&tool_use_id)
                && matches!(status, Some("pending" | "in_progress"))
        };
        if should_start {
            if !tool_use_id.is_empty() && self.started_tools.len() < MAX_TRACKED_TOOLS {
                self.started_tools.insert(tool_use_id.clone());
            }
            events.push(DriverEvent::ToolStarted {
                tool_use_id: tool_use_id.clone(),
                name: name.clone(),
                input: extract_tool_input(update),
                parent_call_id: None,
            });
        }

        // What a running tool has written so far.
        if !is_initial && !tool_use_id.is_empty() && status == Some("in_progress") {
            let written = update.get("content").and_then(Value::as_array);
            if written.is_some_and(|content| !content.is_empty()) {
                events.push(DriverEvent::Task(
                    openremote_harness::tasks::TaskReport::Tail {
                        id: tool_use_id.clone(),
                        text: extract_tool_output(update).0,
                    },
                ));
            }
        }

        if matches!(status, Some("completed" | "failed")) {
            let (text, images) = extract_tool_output(update);
            events.push(DriverEvent::ToolResult {
                tool_use_id: tool_use_id.clone(),
                name,
                text,
                is_error: status == Some("failed"),
                images,
                parent_call_id: None,
            });
            if !tool_use_id.is_empty() {
                self.tool_names.remove(&tool_use_id);
                self.started_tools.remove(&tool_use_id);
            }
        }
        events
    }
}

fn extract_chunk_text(update: &Value) -> Option<String> {
    let content = update.get("content")?;
    if content.get("type").and_then(Value::as_str) == Some("text") {
        return content
            .get("text")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
    }
    None
}

fn extract_tool_input(update: &Value) -> Value {
    if let Some(raw) = update.get("rawInput") {
        if !raw.is_null() {
            return raw.clone();
        }
    }
    let mut fallback = serde_json::Map::new();
    for field in ["title", "kind", "locations"] {
        if let Some(value) = update.get(field) {
            if !value.is_null() {
                fallback.insert(field.to_string(), value.clone());
            }
        }
    }
    Value::Object(fallback)
}

fn extract_tool_output(update: &Value) -> (String, Vec<Image>) {
    let mut parts = Vec::new();
    let mut images = Vec::new();
    if let Some(items) = update.get("content").and_then(Value::as_array) {
        for item in items {
            match item.get("type").and_then(Value::as_str) {
                Some("content") => {
                    if let Some(inner) = item.get("content") {
                        collect_content_block(inner, &mut parts, &mut images);
                    }
                }
                Some("diff") => {
                    if let Some(path) = item.get("path").and_then(Value::as_str) {
                        let new_text = item.get("newText").and_then(Value::as_str).unwrap_or("");
                        if new_text.is_empty() {
                            parts.push(format!("diff {path}"));
                        } else {
                            parts.push(format!("diff {path}\n{new_text}"));
                        }
                    }
                }
                Some("terminal") => {
                    if let Some(tid) = item.get("terminalId").and_then(Value::as_str) {
                        parts.push(format!("terminal:{tid}"));
                    }
                }
                _ => collect_content_block(item, &mut parts, &mut images),
            }
        }
    }
    if parts.is_empty() {
        if let Some(raw) = update.get("rawOutput") {
            match raw {
                Value::Null => {}
                Value::String(s) => {
                    if !s.is_empty() {
                        parts.push(s.clone());
                    }
                }
                other => parts.push(other.to_string()),
            }
        }
    }
    (parts.join("\n"), images)
}

fn collect_content_block(block: &Value, parts: &mut Vec<String>, images: &mut Vec<Image>) {
    match block.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = block.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
        Some("image") => {
            let mime = block
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let data = block
                .get("data")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !mime.is_empty() && !data.is_empty() {
                images.push(Image {
                    mime: mime.to_string(),
                    data: data.to_string(),
                    path: None,
                });
            }
        }
        _ => {}
    }
}

fn usage_update_events(update: &Value) -> Vec<DriverEvent> {
    let mut events = Vec::new();
    if let Some(used) = update.get("used").and_then(Value::as_u64) {
        let window = update
            .get("size")
            .and_then(Value::as_u64)
            .filter(|&w| w > 0);
        if used > 0 || window.is_some() {
            events.push(DriverEvent::ContextUsed { used, window });
        }
    }
    if let Some(cost) = update.get("cost") {
        let is_usd = cost
            .get("currency")
            .and_then(Value::as_str)
            .is_some_and(|c| c.eq_ignore_ascii_case("USD"));
        if is_usd {
            if let Some(amount) = cost
                .get("amount")
                .and_then(Value::as_f64)
                .filter(|&a| a.is_finite() && a > 0.0)
            {
                events.push(DriverEvent::TurnCost { cost_usd: amount });
            }
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_frame_enforces_jsonrpc_2_0_and_distinguishes_kinds() {
        assert!(matches!(
            classify_frame(json!({"id": 1, "method": "initialize"})),
            IncomingFrame::Ignored
        ));
        assert!(matches!(
            classify_frame(json!({"jsonrpc": "1.0", "id": 1, "result": {}})),
            IncomingFrame::Ignored
        ));
        assert!(matches!(
            classify_frame(json!({"jsonrpc": "2.0", "id": 42, "result": {}})),
            IncomingFrame::Response { id: 42, .. }
        ));
        assert!(matches!(
            classify_frame(json!({
                "jsonrpc": "2.0",
                "id": "req-1",
                "method": "session/request_permission",
                "params": {}
            })),
            IncomingFrame::Request { ref method, .. } if method == "session/request_permission"
        ));
        assert!(matches!(
            classify_frame(json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {}
            })),
            IncomingFrame::Notification { ref method, .. } if method == "session/update"
        ));
    }

    #[test]
    fn request_ids_round_trip_without_confusing_integers_and_strings() {
        let int_ref = encode_request_id(&json!(7)).unwrap();
        let str_ref = encode_request_id(&json!("7")).unwrap();
        assert_ne!(int_ref, str_ref);
        assert_eq!(decode_request_id(&int_ref).unwrap(), json!(7));
        assert_eq!(decode_request_id(&str_ref).unwrap(), json!("7"));
        assert!(encode_request_id(&json!(null)).is_none());
        assert!(encode_request_id(&json!(1.5)).is_none());
        assert!(decode_request_id("true").is_err());
    }

    #[test]
    fn initialize_and_session_new_parse_capabilities_and_models() {
        let caps = parse_initialize_result(&json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": { "image": true }
            },
            "agentInfo": { "name": "demo-acp", "version": "1.2.3" }
        }))
        .unwrap();
        assert_eq!(caps.protocol_version, 1);
        assert!(caps.load_session);
        assert!(caps.image_prompt);
        assert_eq!(caps.agent_name.as_deref(), Some("demo-acp"));
        assert_eq!(caps.agent_version.as_deref(), Some("1.2.3"));
        assert!(parse_initialize_result(&json!({})).is_err());

        let init = parse_session_new_result(&json!({
            "sessionId": "sess-99",
            "models": {
                "currentModelId": "model-b",
                "availableModels": [
                    { "modelId": "model-a", "name": "Model A" },
                    { "modelId": "model-b", "name": "Model B", "description": "Fast" }
                ]
            },
            "modes": { "currentModeId": "ask" }
        }))
        .unwrap();
        assert_eq!(init.session_id, "sess-99");
        assert_eq!(init.model.as_deref(), Some("model-b"));
        assert_eq!(init.permission_mode.as_deref(), Some("ask"));
        assert_eq!(init.available_models.len(), 2);
        assert!(!init.available_models[0].is_default);
        assert!(init.available_models[1].is_default);
        assert_eq!(init.available_models[1].detail.as_deref(), Some("Fast"));
    }

    #[test]
    fn session_load_rejects_mismatched_session_id() {
        assert!(parse_session_load_result("sess-1", &json!({})).is_ok());
        assert!(parse_session_load_result("sess-1", &json!({"sessionId": "sess-1"})).is_ok());
        assert!(parse_session_load_result("sess-1", &json!({"sessionId": "sess-2"})).is_err());
    }

    #[test]
    fn session_update_streams_text_thought_tools_commands_and_usage() {
        let mut state = SessionStreamState::default();

        // Text chunk
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": "hello " }
                }
            }),
            Some("s1"),
        );
        assert!(matches!(evs.as_slice(), [DriverEvent::TextDelta { text }] if text == "hello "));

        // Different session id is ignored.
        let other = state.on_session_update(
            &json!({
                "sessionId": "s2",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": "wrong session" }
                }
            }),
            Some("s1"),
        );
        assert!(other.is_empty());

        // Thought chunk
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_thought_chunk",
                    "content": { "type": "text", "text": "checking files" }
                }
            }),
            Some("s1"),
        );
        assert!(
            matches!(evs.as_slice(), [DriverEvent::ReasoningDelta { text }] if text == "checking files")
        );

        // Tool start remembers title for update that omits it.
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "tc-1",
                    "title": "Run cargo test",
                    "kind": "execute",
                    "status": "in_progress",
                    "rawInput": { "command": "cargo test" }
                }
            }),
            Some("s1"),
        );
        assert!(matches!(
            evs.as_slice(),
            [DriverEvent::ToolStarted { tool_use_id, name, input, .. }]
                if tool_use_id == "tc-1"
                    && name == "Run cargo test"
                    && input["command"] == "cargo test"
        ));

        // Tool completion carries remembered title, text, and inline image.
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "tc-1",
                    "status": "completed",
                    "content": [
                        { "type": "content", "content": { "type": "text", "text": "ok 4 passed" } },
                        { "type": "content", "content": { "type": "image", "mimeType": "image/png", "data": "AA==" } }
                    ]
                }
            }),
            Some("s1"),
        );
        assert!(matches!(
            evs.as_slice(),
            [DriverEvent::ToolResult { tool_use_id, name, text, is_error: false, images, .. }]
                if tool_use_id == "tc-1"
                    && name == "Run cargo test"
                    && text == "ok 4 passed"
                    && images.len() == 1
        ));

        // Failed tool call falls back to rawOutput.
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "tc-2",
                    "title": "Read file",
                    "status": "failed",
                    "rawOutput": "permission denied"
                }
            }),
            Some("s1"),
        );
        assert_eq!(evs.len(), 2);
        assert!(matches!(
            &evs[1],
            DriverEvent::ToolResult { is_error: true, text, .. } if text == "permission denied"
        ));

        // Usage update with USD cost.
        let evs = state.on_session_update(
            &json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "usage_update",
                    "used": 12000,
                    "size": 200000,
                    "cost": { "amount": 0.042, "currency": "USD" }
                }
            }),
            Some("s1"),
        );
        assert_eq!(evs.len(), 2);
        assert!(matches!(
            evs[0],
            DriverEvent::ContextUsed {
                used: 12000,
                window: Some(200000)
            }
        ));
        assert!(
            matches!(evs[1], DriverEvent::TurnCost { cost_usd } if (cost_usd - 0.042).abs() < 1e-9)
        );

        // The agent named the session, then changed only its time.
        let mut info = |update: Value| {
            state.on_session_update(&json!({"sessionId": "s1", "update": update}), Some("s1"))
        };
        assert!(matches!(
            &info(json!({"sessionUpdate": "session_info_update", "title": "Fix login"}))[..],
            [DriverEvent::TitleReported { title }] if title == "Fix login"
        ));
        let time = json!({"sessionUpdate": "session_info_update", "updatedAt": "2026-01-01"});
        assert!(info(time).is_empty());
    }

    #[test]
    fn permission_request_preserves_native_option_ids_and_validates_answers() {
        let state = SessionStreamState::default();
        let req = json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "session/request_permission",
            "params": {
                "sessionId": "s1",
                "toolCall": {
                    "toolCallId": "tc-9",
                    "title": "Edit src/main.rs",
                    "kind": "edit"
                },
                "options": [
                    { "optionId": "allow_once", "name": "Allow once", "kind": "allow_once" },
                    { "optionId": "custom-always-id", "name": "Always allow edits", "kind": "allow_always" },
                    { "optionId": "reject_once", "name": "Reject", "kind": "reject_once" }
                ]
            }
        });
        let event = state
            .on_permission_request(&json!(9), &req, Some("s1"))
            .expect("approval event");
        let DriverEvent::ApprovalRequested { approval } = event else {
            panic!("expected ApprovalRequested");
        };
        assert_eq!(approval.harness_ref, "9");
        assert_eq!(approval.spec.kind, DecisionKind::Approval);
        let ids: Vec<&str> = approval
            .spec
            .options
            .iter()
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(ids, vec!["allow_once", "custom-always-id", "reject_once"]);
        assert!(approval.spec.interrupts_turn.is_empty());

        // Native ids pass; invented substitutes are rejected.
        assert!(validate_permission_choice("custom-always-id", &req).is_ok());
        assert!(validate_permission_choice("allow", &req).is_err());
        assert!(validate_permission_choice("", &req).is_err());

        // Only `kind == "allow_always"` reports a session grant.
        assert_eq!(
            answer_outcome("allow_once", &req, Some("Edit src/main.rs")),
            AnswerOutcome {
                interrupts_turn: false,
                session_grant: None,
            }
        );
        assert_eq!(
            answer_outcome("custom-always-id", &req, Some("Edit src/main.rs")),
            AnswerOutcome {
                interrupts_turn: false,
                session_grant: Some("Edit src/main.rs".to_string()),
            }
        );
    }

    #[test]
    fn prompt_response_maps_stop_reasons_without_guessing_success() {
        let ok = prompt_response_events(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "stopReason": "end_turn",
                "usage": { "inputTokens": 100, "cachedReadTokens": 50, "thoughtTokens": 25 }
            }
        }));
        assert!(matches!(
            ok.as_slice(),
            [
                DriverEvent::ContextUsed { used: 150, window: None },
                DriverEvent::ThinkingTokens { tokens: 25 },
                DriverEvent::TurnCompleted { subtype, coarse: TurnOutcome::Completed, is_error: false, .. }
            ] if subtype == "end_turn"
        ));

        let cancelled = prompt_response_events(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "stopReason": "cancelled" }
        }));
        assert!(matches!(
            cancelled.as_slice(),
            [DriverEvent::TurnCompleted { subtype, coarse: TurnOutcome::Interrupted, is_error: false, .. }]
                if subtype == "cancelled"
        ));

        let missing = prompt_response_events(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {}
        }));
        assert!(matches!(
            missing.as_slice(),
            [DriverEvent::TurnCompleted { subtype, coarse: TurnOutcome::Failed, is_error: true, .. }]
                if subtype == "unknown"
        ));

        let err = prompt_response_events(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": { "code": -32000, "message": "rate limited" }
        }));
        assert!(matches!(
            err.as_slice(),
            [DriverEvent::TurnCompleted { subtype, coarse: TurnOutcome::Failed, is_error: true, error_message: Some(msg) }]
                if subtype == "error" && msg.contains("rate limited")
        ));
    }
}
