//! Remote AG-UI / Mastra client utilities:
//! - SSRF-checked connection tester (`validate_remote_target_url` + DNS IP
//!   re-validation via `validate_resolved_ip` + pinned-address HTTP request
//!   without redirects)
//! - AG-UI run payload builder supporting `openbot.runGuidance` v1 context,
//!   legacy `messages[0]` fallback, and LangGraph state/forwardedProps mirror,
//!   while keeping personal memory strictly in `context[]` (never `system`)
//! - AG-UI Server-Sent Events (SSE) frame parser.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use openremote_bots::{
    TargetGuardError, agui_framework_presets, format_memory_context_envelope,
    validate_remote_target_url, validate_resolved_ip,
};
use openremote_cloud::https::Http;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

/// Comma-separated exact `host` or `host:port` allowlist for self-hosted/local
/// remote AG-UI or Mastra endpoints (wildcards are always rejected).
pub const ALLOWED_HOSTS_ENV: &str = "OPENREMOTE_AGENT_ALLOWED_HOSTS";

const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Errors produced by remote AG-UI probing and SSE parsing.
#[derive(Debug, Error)]
pub enum AgUiError {
    #[error(transparent)]
    TargetGuard(#[from] TargetGuardError),
    #[error("DNS resolution failed for '{host}:{port}': {detail}")]
    DnsResolution {
        host: String,
        port: u16,
        detail: String,
    },
    #[error("invalid SSE JSON payload: {0}")]
    InvalidSseJson(#[from] serde_json::Error),
}

/// How Bot working guidance is placed inside an AG-UI `RunAgentInput` request.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgUiGuidanceMode {
    /// Modern AG-UI v1: `openbot.runGuidance` entry inside `context[]`.
    #[default]
    ContextV1,
    /// Legacy fallback: prepend guidance at `messages[0]` (personal memory stays in `context[]`).
    LegacyMessageZero,
}

/// Inputs used to construct an AG-UI `RunAgentInput` JSON body.
#[derive(Clone, Debug, Default)]
pub struct AgUiRunPayloadInput {
    pub thread_id: String,
    pub run_id: String,
    pub bot_id: String,
    pub framework: Option<String>,
    pub guidance_mode: AgUiGuidanceMode,
    pub run_guidance: String,
    pub personal_memories: Vec<String>,
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
    pub forwarded_props: Option<Value>,
}

/// Structured probe report returned by [`test_remote_agui_connection`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgUiConnectionTestResult {
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    pub supports_sse: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framework_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parsed AG-UI Server-Sent Event frame.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgUiSseEvent {
    RunStarted {
        thread_id: Option<String>,
        run_id: Option<String>,
        raw: Value,
    },
    RunFinished {
        thread_id: Option<String>,
        run_id: Option<String>,
        raw: Value,
    },
    RunError {
        message: String,
        code: Option<String>,
        raw: Value,
    },
    TextMessageStart {
        message_id: String,
        role: Option<String>,
        raw: Value,
    },
    TextMessageContent {
        message_id: String,
        delta: String,
        raw: Value,
    },
    TextMessageEnd {
        message_id: String,
        raw: Value,
    },
    ToolCallStart {
        tool_call_id: String,
        tool_call_name: String,
        raw: Value,
    },
    ToolCallArgs {
        tool_call_id: String,
        delta: String,
        raw: Value,
    },
    ToolCallEnd {
        tool_call_id: String,
        raw: Value,
    },
    StateSnapshot {
        snapshot: Value,
        raw: Value,
    },
    Custom {
        event_type: String,
        raw: Value,
    },
    Done,
}

/// Parses `OPENREMOTE_AGENT_ALLOWED_HOSTS` from the process environment.
pub fn allowed_hosts_from_env() -> Vec<String> {
    std::env::var(ALLOWED_HOSTS_ENV)
        .ok()
        .map(|raw| parse_allowed_hosts_csv(&raw))
        .unwrap_or_default()
}

/// Splits a comma-separated host allowlist string into trimmed entries.
pub fn parse_allowed_hosts_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Validates a remote AG-UI endpoint URL and resolves + validates every DNS IP
/// against cloud metadata and private/loopback ranges before connecting.
pub async fn resolve_and_vet_target(
    endpoint: &str,
    allowed_hosts: &[String],
) -> Result<(String, u16, SocketAddr), AgUiError> {
    let (host, port) = validate_remote_target_url(endpoint, allowed_hosts)?;
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|err| AgUiError::DnsResolution {
            host: host.clone(),
            port,
            detail: err.to_string(),
        })?
        .collect();
    if addrs.is_empty() {
        return Err(AgUiError::DnsResolution {
            host,
            port,
            detail: "DNS returned zero addresses".to_string(),
        });
    }
    for addr in &addrs {
        validate_resolved_ip(&host, port, addr.ip(), allowed_hosts)?;
    }
    Ok((host, port, addrs[0]))
}

/// Tests connectivity to a remote AG-UI endpoint using `OPENREMOTE_AGENT_ALLOWED_HOSTS`.
pub async fn test_remote_agui_connection(
    endpoint: &str,
    framework: Option<&str>,
    auth_header: Option<&str>,
) -> Result<AgUiConnectionTestResult, AgUiError> {
    let allowed = allowed_hosts_from_env();
    test_remote_agui_connection_with_allowed(
        endpoint,
        framework,
        auth_header,
        &allowed,
        DEFAULT_PROBE_TIMEOUT,
    )
    .await
}

/// Tests connectivity to a remote AG-UI endpoint with explicit SSRF allowlist
/// and timeout, pinning the TCP/TLS connection directly to the vetted address
/// with zero HTTP redirects.
pub async fn test_remote_agui_connection_with_allowed(
    endpoint: &str,
    framework: Option<&str>,
    auth_header: Option<&str>,
    allowed_hosts: &[String],
    timeout: Duration,
) -> Result<AgUiConnectionTestResult, AgUiError> {
    let (host, port, vetted_addr) = resolve_and_vet_target(endpoint, allowed_hosts).await?;
    let framework_label = framework.and_then(|fw| {
        agui_framework_presets()
            .get(fw.trim().to_ascii_lowercase().as_str())
            .map(|s| (*s).to_string())
    });

    let probe_payload = build_agui_run_payload(&AgUiRunPayloadInput {
        thread_id: "openremote-probe-thread".to_string(),
        run_id: "openremote-probe-run".to_string(),
        bot_id: "probe".to_string(),
        framework: framework.map(str::to_string),
        guidance_mode: AgUiGuidanceMode::ContextV1,
        run_guidance: "Connection probe from OpenRemote.".to_string(),
        personal_memories: Vec::new(),
        messages: vec![json!({
            "id": "probe-msg-1",
            "role": "user",
            "content": "ping"
        })],
        tools: Vec::new(),
        forwarded_props: Some(json!({ "openremoteProbe": true })),
    });

    let mut headers = vec![("accept", "text/event-stream, application/json")];
    if let Some(auth) = auth_header.map(str::trim).filter(|s| !s.is_empty()) {
        headers.push(("authorization", auth));
    }

    let started = Instant::now();
    let http = Http::new();
    match http
        .request_to(
            timeout,
            vetted_addr,
            "POST",
            endpoint,
            &headers,
            Some(("application/json", probe_payload.to_string().into_bytes())),
        )
        .await
    {
        Ok(resp) => {
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let content_type = resp
                .headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let supports_sse = content_type
                .as_deref()
                .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));
            let ok = (200..300).contains(&resp.status);
            Ok(AgUiConnectionTestResult {
                reachable: ok,
                status_code: Some(resp.status),
                latency_ms,
                host,
                port,
                content_type,
                supports_sse,
                framework_label,
                error: if ok {
                    None
                } else {
                    Some(format!("remote endpoint returned HTTP {}", resp.status))
                },
            })
        }
        Err(err) => Ok(AgUiConnectionTestResult {
            reachable: false,
            status_code: None,
            latency_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            host,
            port,
            content_type: None,
            supports_sse: false,
            framework_label,
            error: Some(err.to_string()),
        }),
    }
}

/// Builds an AG-UI `RunAgentInput` request payload.
///
/// Security invariant:
/// - Confirmed personal memories are wrapped in `<openremote-personal-memory>`
///   and placed strictly inside `context[]`, never inside any `system` message
///   or system prompt.
/// - In `ContextV1` mode, `run_guidance` is placed under `context[]` with
///   `description = "openbot.runGuidance"`.
/// - In `LegacyMessageZero` mode, `run_guidance` is prepended as `messages[0]`
///   (`role = "developer"`).
/// - For LangGraph frameworks (`langgraph`, `langgraph-ts`), guidance metadata
///   is mirrored into `forwardedProps.openbot_run_guidance` and
///   `state.runGuidance` (still keeping personal memory strictly in `context[]`).
pub fn build_agui_run_payload(input: &AgUiRunPayloadInput) -> Value {
    let mut context: Vec<Value> = Vec::new();
    let mut messages = input.messages.clone();
    let trimmed_guidance = input.run_guidance.trim();

    let guidance_obj = json!({
        "version": 1,
        "botId": input.bot_id,
        "guidance": trimmed_guidance,
    });

    if !trimmed_guidance.is_empty() {
        match input.guidance_mode {
            AgUiGuidanceMode::ContextV1 => {
                context.push(json!({
                    "description": "openbot.runGuidance",
                    "value": guidance_obj,
                }));
            }
            AgUiGuidanceMode::LegacyMessageZero => {
                messages.insert(
                    0,
                    json!({
                        "id": format!("openbot-guidance-{}", input.run_id),
                        "role": "developer",
                        "content": trimmed_guidance,
                    }),
                );
            }
        }
    }

    // Personal memory ALWAYS rides inside `context[]` wrapped in the untrusted-data
    // envelope and is NEVER injected into `system` messages.
    let mem_refs: Vec<&str> = input.personal_memories.iter().map(String::as_str).collect();
    if let Some(envelope) = format_memory_context_envelope(&mem_refs) {
        context.push(json!({
            "description": "openremote.personalMemory",
            "value": envelope,
        }));
    }

    let is_langgraph = input
        .framework
        .as_deref()
        .map(|f| f.trim().to_ascii_lowercase())
        .is_some_and(|f| f == "langgraph" || f == "langgraph-ts");

    let mut forwarded = match input.forwarded_props.clone() {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let mut state_map = serde_json::Map::new();
    if is_langgraph && !trimmed_guidance.is_empty() {
        forwarded.insert("openbot_run_guidance".to_string(), guidance_obj.clone());
        state_map.insert("runGuidance".to_string(), guidance_obj);
    }

    json!({
        "threadId": input.thread_id,
        "runId": input.run_id,
        "state": Value::Object(state_map),
        "messages": messages,
        "tools": input.tools,
        "context": context,
        "forwardedProps": Value::Object(forwarded),
    })
}

/// Parses one raw line from an AG-UI SSE stream (`data: ...`).
/// Blank lines, comments (`:`), and non-data directives return `Ok(None)`.
pub fn parse_agui_sse_line(line: &str) -> Result<Option<AgUiSseEvent>, AgUiError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok(None);
    }
    let Some(data) = trimmed.strip_prefix("data:") else {
        // Ignore `event:`, `id:`, `retry:` control lines.
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }
    if payload == "[DONE]" {
        return Ok(Some(AgUiSseEvent::Done));
    }
    let raw: Value = serde_json::from_str(payload)?;
    let event_type = raw
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("CUSTOM")
        .to_string();

    let parsed = match event_type.as_str() {
        "RUN_STARTED" => AgUiSseEvent::RunStarted {
            thread_id: str_field(&raw, &["threadId", "thread_id"]),
            run_id: str_field(&raw, &["runId", "run_id"]),
            raw,
        },
        "RUN_FINISHED" => AgUiSseEvent::RunFinished {
            thread_id: str_field(&raw, &["threadId", "thread_id"]),
            run_id: str_field(&raw, &["runId", "run_id"]),
            raw,
        },
        "RUN_ERROR" => AgUiSseEvent::RunError {
            message: str_field(&raw, &["message", "error"])
                .unwrap_or_else(|| "remote AG-UI run failed".to_string()),
            code: str_field(&raw, &["code"]),
            raw,
        },
        "TEXT_MESSAGE_START" => AgUiSseEvent::TextMessageStart {
            message_id: str_field(&raw, &["messageId", "message_id"]).unwrap_or_default(),
            role: str_field(&raw, &["role"]),
            raw,
        },
        "TEXT_MESSAGE_CONTENT" => AgUiSseEvent::TextMessageContent {
            message_id: str_field(&raw, &["messageId", "message_id"]).unwrap_or_default(),
            delta: str_field(&raw, &["delta", "content"]).unwrap_or_default(),
            raw,
        },
        "TEXT_MESSAGE_END" => AgUiSseEvent::TextMessageEnd {
            message_id: str_field(&raw, &["messageId", "message_id"]).unwrap_or_default(),
            raw,
        },
        "TOOL_CALL_START" => AgUiSseEvent::ToolCallStart {
            tool_call_id: str_field(&raw, &["toolCallId", "tool_call_id"]).unwrap_or_default(),
            tool_call_name: str_field(&raw, &["toolCallName", "tool_call_name"])
                .unwrap_or_default(),
            raw,
        },
        "TOOL_CALL_ARGS" => AgUiSseEvent::ToolCallArgs {
            tool_call_id: str_field(&raw, &["toolCallId", "tool_call_id"]).unwrap_or_default(),
            delta: str_field(&raw, &["delta", "args"]).unwrap_or_default(),
            raw,
        },
        "TOOL_CALL_END" => AgUiSseEvent::ToolCallEnd {
            tool_call_id: str_field(&raw, &["toolCallId", "tool_call_id"]).unwrap_or_default(),
            raw,
        },
        "STATE_SNAPSHOT" => AgUiSseEvent::StateSnapshot {
            snapshot: raw.get("snapshot").cloned().unwrap_or(Value::Null),
            raw,
        },
        _ => AgUiSseEvent::Custom { event_type, raw },
    };
    Ok(Some(parsed))
}

fn str_field(val: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = val.get(*k).and_then(Value::as_str) {
            return Some(s.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::header;
    use axum::routing::post;

    #[test]
    fn agui_payload_keeps_personal_memory_strictly_in_context_never_system() {
        let v1 = build_agui_run_payload(&AgUiRunPayloadInput {
            thread_id: "t-1".to_string(),
            run_id: "r-1".to_string(),
            bot_id: "ops-bot".to_string(),
            framework: Some("langgraph".to_string()),
            guidance_mode: AgUiGuidanceMode::ContextV1,
            run_guidance: "Follow runbook.".to_string(),
            personal_memories: vec!["Prefers concise bullet summaries.".to_string()],
            messages: vec![json!({ "id": "m1", "role": "user", "content": "Status?" })],
            tools: Vec::new(),
            forwarded_props: None,
        });

        let ctx = v1["context"].as_array().unwrap();
        assert_eq!(ctx.len(), 2);
        assert_eq!(ctx[0]["description"], "openbot.runGuidance");
        assert_eq!(ctx[0]["value"]["version"], 1);
        assert_eq!(ctx[1]["description"], "openremote.personalMemory");
        assert!(
            ctx[1]["value"]
                .as_str()
                .unwrap()
                .contains("<openremote-personal-memory>")
        );

        // LangGraph mirror populated, personal memory NEVER appears in messages.
        assert_eq!(
            v1["forwardedProps"]["openbot_run_guidance"]["guidance"],
            "Follow runbook."
        );
        assert_eq!(v1["state"]["runGuidance"]["botId"], "ops-bot");
        let msgs_str = v1["messages"].to_string();
        assert!(!msgs_str.contains("Prefers concise bullet summaries"));
        assert!(!msgs_str.contains("\"role\":\"system\""));

        // Legacy messages[0] mode puts guidance in messages[0] as developer, memory STILL in context[].
        let legacy = build_agui_run_payload(&AgUiRunPayloadInput {
            thread_id: "t-2".to_string(),
            run_id: "r-2".to_string(),
            bot_id: "ops-bot".to_string(),
            framework: Some("byo-url".to_string()),
            guidance_mode: AgUiGuidanceMode::LegacyMessageZero,
            run_guidance: "Legacy guidance.".to_string(),
            personal_memories: vec!["Timezone is UTC.".to_string()],
            messages: vec![json!({ "id": "m1", "role": "user", "content": "Hi" })],
            tools: Vec::new(),
            forwarded_props: None,
        });
        assert_eq!(legacy["messages"][0]["role"], "developer");
        assert_eq!(legacy["messages"][0]["content"], "Legacy guidance.");
        assert_eq!(legacy["context"].as_array().unwrap().len(), 1);
        assert_eq!(
            legacy["context"][0]["description"],
            "openremote.personalMemory"
        );
        assert!(!legacy["messages"].to_string().contains("Timezone is UTC"));
    }

    #[test]
    fn sse_parser_decodes_standard_agui_events() {
        assert!(parse_agui_sse_line("").unwrap().is_none());
        assert!(parse_agui_sse_line(": keepalive").unwrap().is_none());
        assert!(parse_agui_sse_line("event: message").unwrap().is_none());
        assert_eq!(
            parse_agui_sse_line("data: [DONE]").unwrap(),
            Some(AgUiSseEvent::Done)
        );

        let started = parse_agui_sse_line(
            r#"data: {"type":"RUN_STARTED","threadId":"th-1","runId":"run-9"}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            started,
            AgUiSseEvent::RunStarted {
                thread_id: Some(ref t),
                run_id: Some(ref r),
                ..
            } if t == "th-1" && r == "run-9"
        ));

        let delta = parse_agui_sse_line(
            r#"data: {"type":"TEXT_MESSAGE_CONTENT","messageId":"m-1","delta":"Hello"}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            delta,
            AgUiSseEvent::TextMessageContent {
                ref message_id,
                ref delta,
                ..
            } if message_id == "m-1" && delta == "Hello"
        ));

        let tool = parse_agui_sse_line(
            r#"data: {"type":"TOOL_CALL_START","toolCallId":"tc-1","toolCallName":"list_prs"}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            tool,
            AgUiSseEvent::ToolCallStart {
                ref tool_call_id,
                ref tool_call_name,
                ..
            } if tool_call_id == "tc-1" && tool_call_name == "list_prs"
        ));
    }

    #[tokio::test]
    async fn ssrf_guard_blocks_metadata_and_loopback_unless_explicitly_allowlisted() {
        // Cloud metadata is ALWAYS blocked even if listed in allowed_hosts.
        let err = test_remote_agui_connection_with_allowed(
            "http://169.254.169.254/latest/meta-data/",
            None,
            None,
            &["169.254.169.254".to_string()],
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            AgUiError::TargetGuard(TargetGuardError::BlockedHost(_))
        ));

        // Wildcard allowlist entry is rejected.
        let wild = test_remote_agui_connection_with_allowed(
            "http://127.0.0.1:8080/agui",
            None,
            None,
            &["*.local".to_string()],
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            wild,
            AgUiError::TargetGuard(TargetGuardError::WildcardNotAllowed(_))
        ));

        // Start a local mock AG-UI SSE endpoint on loopback.
        let app = Router::new().route(
            "/agui",
            post(|| async {
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    "data: {\"type\":\"RUN_STARTED\",\"threadId\":\"t\",\"runId\":\"r\"}\n\ndata: [DONE]\n\n",
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let endpoint = format!("http://127.0.0.1:{}/agui", addr.port());

        // Loopback blocked by default without exact allowlist.
        let blocked = test_remote_agui_connection_with_allowed(
            &endpoint,
            Some("langgraph"),
            None,
            &[],
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            blocked,
            AgUiError::TargetGuard(TargetGuardError::BlockedHost(_))
        ));

        // Exact host:port allowlist permits the probe and detects SSE support.
        let allowed = vec![format!("127.0.0.1:{}", addr.port())];
        let result = test_remote_agui_connection_with_allowed(
            &endpoint,
            Some("langgraph"),
            Some("Bearer test-token"),
            &allowed,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert!(result.reachable);
        assert_eq!(result.status_code, Some(200));
        assert!(result.supports_sse);
        assert_eq!(
            result.framework_label.as_deref(),
            Some("LangGraph (Python)")
        );

        server.abort();
    }
}
