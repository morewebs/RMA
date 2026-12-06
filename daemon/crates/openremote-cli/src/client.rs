//! Loopback HTTP/1.1 + SSE client built on the workspace's existing `hyper`
//! stack with bounded reads and redacted token handling.

use std::time::Duration;

use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use uuid::Uuid;

use crate::config::CliConfig;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_JSON_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_SSE_LINE_BYTES: usize = 1024 * 1024;

/// Structured client errors mapped to stable CLI exit codes.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("could not connect to daemon at {url}: {reason}")]
    Connect { url: String, reason: String },
    #[error("request {method} {path} timed out")]
    Timeout { method: String, path: String },
    #[error("daemon returned HTTP {status} for {method} {path}: {message}")]
    HttpStatus {
        status: u16,
        method: String,
        path: String,
        message: String,
        body: Option<Value>,
    },
    #[error("invalid response from daemon for {method} {path}: {reason}")]
    Protocol {
        method: String,
        path: String,
        reason: String,
    },
}

impl ClientError {
    /// Deterministic CLI exit code for shell scripts and agent callers.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::HttpStatus {
                status: 401 | 403, ..
            } => 3,
            Self::HttpStatus { status: 404, .. } => 4,
            Self::HttpStatus { status: 409, .. } => 5,
            _ => 1,
        }
    }
}

/// One parsed Server-Sent Event from `GET /sessions/{id}/events`.
#[derive(Clone, Debug, PartialEq)]
pub struct SseEvent {
    pub id: Option<String>,
    pub event: Option<String>,
    pub raw_data: String,
    pub data: Option<Value>,
}

/// HTTP/1.1 client targeting one OpenRemote daemon instance.
#[derive(Clone, Debug)]
pub struct DaemonClient {
    config: CliConfig,
}

impl DaemonClient {
    pub fn new(config: CliConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &CliConfig {
        &self.config
    }

    /// `GET /healthz` (open loopback check; never transmits the bearer token).
    pub async fn health(&self) -> Result<Value, ClientError> {
        self.request_json(Method::GET, "/healthz", None, false)
            .await
    }

    pub async fn capabilities(&self) -> Result<Value, ClientError> {
        self.get("/capabilities").await
    }

    pub async fn list_chats(&self) -> Result<Value, ClientError> {
        self.get("/sessions").await
    }

    pub async fn create_chat(&self, mut payload: Value) -> Result<Value, ClientError> {
        ensure_request_id(&mut payload);
        self.post("/sessions", payload).await
    }

    pub async fn send_prompt(&self, chat_id: &str, text: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/prompts", encode_segment(chat_id));
        self.post(
            &path,
            json!({
                "request_id": Uuid::new_v4().to_string(),
                "text": text,
            }),
        )
        .await
    }

    pub async fn stop_chat(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/stop", encode_segment(chat_id));
        self.post(&path, json!({ "request_id": Uuid::new_v4().to_string() }))
            .await
    }

    pub async fn fork_chat(
        &self,
        chat_id: &str,
        before_message_id: &str,
        exclusive: bool,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/fork", encode_segment(chat_id));
        self.post(
            &path,
            json!({
                "request_id": Uuid::new_v4().to_string(),
                "before_message_id": before_message_id,
                "exclusive": exclusive,
            }),
        )
        .await
    }

    pub async fn revert_turn(
        &self,
        chat_id: &str,
        turn_id: &str,
        mode: &str,
        force: bool,
    ) -> Result<Value, ClientError> {
        let path = format!(
            "/sessions/{}/turns/{}/revert",
            encode_segment(chat_id),
            encode_segment(turn_id)
        );
        self.post(
            &path,
            json!({
                "request_id": Uuid::new_v4().to_string(),
                "mode": mode,
                "force": force,
            }),
        )
        .await
    }

    pub async fn list_machines(&self) -> Result<Value, ClientError> {
        self.get("/machines").await
    }

    pub async fn get_machine(&self, machine_id: &str) -> Result<Value, ClientError> {
        let path = format!("/machines/{}", encode_segment(machine_id));
        self.get(&path).await
    }

    pub async fn list_automations(&self) -> Result<Value, ClientError> {
        self.get("/automations").await
    }

    pub async fn run_automation(&self, rule_id: &str) -> Result<Value, ClientError> {
        let path = format!("/automations/{}/run", encode_segment(rule_id));
        self.post(&path, json!({ "request_id": Uuid::new_v4().to_string() }))
            .await
    }

    pub async fn set_automation_enabled(
        &self,
        rule_id: &str,
        enabled: bool,
    ) -> Result<Value, ClientError> {
        let path = format!("/automations/{}/enabled", encode_segment(rule_id));
        self.post(
            &path,
            json!({
                "request_id": Uuid::new_v4().to_string(),
                "enabled": enabled,
            }),
        )
        .await
    }

    /// Mint a guest invite via the active `guest.rs` transport (`/pairing/code`
    /// for read-only, `/pairing/workspace-code` when `remote_workspace` is true).
    pub async fn pair_mint(&self, remote_workspace: bool) -> Result<Value, ClientError> {
        let path = if remote_workspace {
            "/pairing/workspace-code"
        } else {
            "/pairing/code"
        };
        self.post(path, json!({})).await
    }

    pub async fn pair_phones(&self) -> Result<Value, ClientError> {
        self.get("/pairing/phones").await
    }

    pub async fn pair_cancel(&self) -> Result<Value, ClientError> {
        self.post("/pairing/cancel", json!({})).await
    }

    pub async fn pair_revoke(&self, phone_id: &str) -> Result<Value, ClientError> {
        let path = format!("/pairing/phones/{}/revoke", encode_segment(phone_id));
        self.post(&path, json!({})).await
    }

    pub async fn list_bots(&self) -> Result<Value, ClientError> {
        self.get("/bots").await
    }

    pub async fn list_bot_templates(&self) -> Result<Value, ClientError> {
        self.get("/bots/templates").await
    }

    /// Stream `GET /sessions/{id}/events` Server-Sent Events, invoking
    /// `on_event` for each parsed event until EOF or `limit` events arrive.
    pub async fn stream_chat_events(
        &self,
        chat_id: &str,
        after: Option<u64>,
        limit: Option<usize>,
        mut on_event: impl FnMut(&SseEvent) -> Result<(), String>,
    ) -> Result<usize, ClientError> {
        let mut path = format!("/sessions/{}/events", encode_segment(chat_id));
        if let Some(seq) = after {
            path.push_str(&format!("?after={seq}"));
        }
        let target = self.full_path(&path);
        let mut sender = self.connect(&target).await?;
        let req = self.build_request(Method::GET, &target, None, true, "text/event-stream")?;

        let mut response = tokio::time::timeout(REQUEST_TIMEOUT, sender.send_request(req))
            .await
            .map_err(|_| ClientError::Timeout {
                method: "GET".to_string(),
                path: target.clone(),
            })?
            .map_err(|err| ClientError::Protocol {
                method: "GET".to_string(),
                path: target.clone(),
                reason: err.to_string(),
            })?;

        let status = response.status();
        if !status.is_success() {
            let body_bytes = read_bounded_body(response.into_body(), "GET", &target).await?;
            return Err(http_status_error(status, "GET", &target, &body_bytes));
        }

        let mut parser = SseParser::default();
        let mut count = 0usize;
        let body = response.body_mut();

        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|err| ClientError::Protocol {
                method: "GET".to_string(),
                path: target.clone(),
                reason: format!("stream read failed: {err}"),
            })?;
            let Ok(chunk) = frame.into_data() else {
                continue;
            };
            for event in parser.push_bytes(&chunk) {
                on_event(&event).map_err(|reason| ClientError::Protocol {
                    method: "GET".to_string(),
                    path: target.clone(),
                    reason,
                })?;
                count += 1;
                if let Some(max) = limit {
                    if count >= max {
                        return Ok(count);
                    }
                }
            }
        }
        if let Some(event) = parser.finish() {
            on_event(&event).map_err(|reason| ClientError::Protocol {
                method: "GET".to_string(),
                path: target.clone(),
                reason,
            })?;
            count += 1;
        }
        Ok(count)
    }

    pub async fn get(&self, path: &str) -> Result<Value, ClientError> {
        self.request_json(Method::GET, path, None, true).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value, ClientError> {
        self.request_json(Method::POST, path, Some(body), true)
            .await
    }

    async fn request_json(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        send_auth: bool,
    ) -> Result<Value, ClientError> {
        let method_str = method.as_str().to_string();
        let target = self.full_path(path);
        let mut sender = self.connect(&target).await?;
        let req = self.build_request(method, &target, body, send_auth, "application/json")?;

        let response = tokio::time::timeout(REQUEST_TIMEOUT, sender.send_request(req))
            .await
            .map_err(|_| ClientError::Timeout {
                method: method_str.clone(),
                path: target.clone(),
            })?
            .map_err(|err| ClientError::Protocol {
                method: method_str.clone(),
                path: target.clone(),
                reason: err.to_string(),
            })?;

        let status = response.status();
        let bytes = read_bounded_body(response.into_body(), &method_str, &target).await?;
        if !status.is_success() {
            return Err(http_status_error(status, &method_str, &target, &bytes));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|err| ClientError::Protocol {
            method: method_str,
            path: target,
            reason: format!("response is not valid JSON: {err}"),
        })
    }

    fn full_path(&self, path: &str) -> String {
        if self.config.base_path.is_empty() {
            path.to_string()
        } else {
            format!("{}{}", self.config.base_path, path)
        }
    }

    async fn connect(
        &self,
        _target: &str,
    ) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>, ClientError> {
        let addr = format!("{}:{}", self.config.host, self.config.port);
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&addr))
            .await
            .map_err(|_| ClientError::Connect {
                url: self.config.base_url.clone(),
                reason: "connection timed out".to_string(),
            })?
            .map_err(|err| ClientError::Connect {
                url: self.config.base_url.clone(),
                reason: err.to_string(),
            })?;
        let _ = stream.set_nodelay(true);
        let io = TokioIo::new(stream);
        let (sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|err| ClientError::Connect {
                url: self.config.base_url.clone(),
                reason: err.to_string(),
            })?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(sender)
    }

    fn build_request(
        &self,
        method: Method,
        target: &str,
        body: Option<Value>,
        send_auth: bool,
        accept: &str,
    ) -> Result<Request<Full<Bytes>>, ClientError> {
        let method_str = method.as_str().to_string();
        let host_header = format!("{}:{}", self.config.host, self.config.port);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::HOST,
            HeaderValue::from_str(&host_header).map_err(|err| ClientError::Protocol {
                method: method_str.clone(),
                path: target.to_string(),
                reason: format!("invalid Host header: {err}"),
            })?,
        );
        headers.insert(
            header::ACCEPT,
            HeaderValue::from_str(accept).expect("static accept header"),
        );
        if send_auth {
            if let Some(token) = self.config.token() {
                let auth = format!("Bearer {token}");
                headers.insert(
                    header::AUTHORIZATION,
                    HeaderValue::from_str(&auth).map_err(|err| ClientError::Protocol {
                        method: method_str.clone(),
                        path: target.to_string(),
                        reason: format!("invalid bearer token header: {err}"),
                    })?,
                );
            }
        }
        let body_bytes = match body {
            Some(value) => {
                headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                );
                let encoded = serde_json::to_vec(&value).map_err(|err| ClientError::Protocol {
                    method: method_str.clone(),
                    path: target.to_string(),
                    reason: format!("failed to serialize request body: {err}"),
                })?;
                Bytes::from(encoded)
            }
            None => Bytes::new(),
        };

        let mut builder = Request::builder().method(method).uri(target);
        if let Some(map) = builder.headers_mut() {
            *map = headers;
        }
        builder
            .body(Full::new(body_bytes))
            .map_err(|err| ClientError::Protocol {
                method: method_str,
                path: target.to_string(),
                reason: err.to_string(),
            })
    }
}

async fn read_bounded_body(
    mut body: hyper::body::Incoming,
    method: &str,
    path: &str,
) -> Result<Vec<u8>, ClientError> {
    let mut out = Vec::new();
    while let Some(frame) = tokio::time::timeout(REQUEST_TIMEOUT, body.frame())
        .await
        .map_err(|_| ClientError::Timeout {
            method: method.to_string(),
            path: path.to_string(),
        })?
    {
        let frame = frame.map_err(|err| ClientError::Protocol {
            method: method.to_string(),
            path: path.to_string(),
            reason: err.to_string(),
        })?;
        let Ok(chunk) = frame.into_data() else {
            continue;
        };
        if out.len().saturating_add(chunk.len()) > MAX_JSON_BODY_BYTES {
            return Err(ClientError::Protocol {
                method: method.to_string(),
                path: path.to_string(),
                reason: format!("response body exceeded {MAX_JSON_BODY_BYTES}-byte cap"),
            });
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn http_status_error(status: StatusCode, method: &str, path: &str, bytes: &[u8]) -> ClientError {
    let parsed = serde_json::from_slice::<Value>(bytes).ok();
    let message = parsed
        .as_ref()
        .and_then(|v| {
            v.get("error")
                .and_then(Value::as_str)
                .or_else(|| v.get("message").and_then(Value::as_str))
        })
        .map(String::from)
        .unwrap_or_else(|| {
            let text = String::from_utf8_lossy(bytes);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                status.canonical_reason().unwrap_or("request failed").into()
            } else {
                trimmed.chars().take(240).collect()
            }
        });
    ClientError::HttpStatus {
        status: status.as_u16(),
        method: method.to_string(),
        path: path.to_string(),
        message,
        body: parsed,
    }
}

fn ensure_request_id(payload: &mut Value) {
    if let Some(obj) = payload.as_object_mut() {
        let missing = obj
            .get("request_id")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty());
        if missing {
            obj.insert(
                "request_id".to_string(),
                Value::String(Uuid::new_v4().to_string()),
            );
        }
    }
}

/// Percent-encode one URL path segment per RFC 3986 unreserved characters so an
/// untrusted id can never inject `/` or `?` into the request target.
pub fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.as_bytes() {
        if matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~'
        ) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// Incremental, bounded SSE parser handling arbitrary chunk boundaries and
/// both `\n` and `\r\n` line delimiters.
#[derive(Default)]
pub struct SseParser {
    line_buf: Vec<u8>,
    drop_overlong: bool,
    id: Option<String>,
    event: Option<String>,
    data_lines: Vec<String>,
}

impl SseParser {
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        for &byte in chunk {
            if byte == b'\n' {
                if self.drop_overlong {
                    self.drop_overlong = false;
                    self.line_buf.clear();
                    continue;
                }
                if self.line_buf.last() == Some(&b'\r') {
                    self.line_buf.pop();
                }
                let line = String::from_utf8_lossy(&self.line_buf).into_owned();
                self.line_buf.clear();
                if let Some(ev) = self.handle_line(&line) {
                    events.push(ev);
                }
            } else if !self.drop_overlong {
                if self.line_buf.len() >= MAX_SSE_LINE_BYTES {
                    self.drop_overlong = true;
                    self.line_buf.clear();
                } else {
                    self.line_buf.push(byte);
                }
            }
        }
        events
    }

    pub fn finish(&mut self) -> Option<SseEvent> {
        if !self.line_buf.is_empty() && !self.drop_overlong {
            if self.line_buf.last() == Some(&b'\r') {
                self.line_buf.pop();
            }
            let line = String::from_utf8_lossy(&self.line_buf).into_owned();
            self.line_buf.clear();
            let _ = self.handle_line(&line);
        }
        self.flush_event()
    }

    fn handle_line(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            return self.flush_event();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, raw_val) = match line.split_once(':') {
            Some((k, v)) => (k, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "id" => self.id = Some(raw_val.to_string()),
            "event" => self.event = Some(raw_val.to_string()),
            "data" => self.data_lines.push(raw_val.to_string()),
            _ => {}
        }
        None
    }

    fn flush_event(&mut self) -> Option<SseEvent> {
        if self.data_lines.is_empty() && self.event.is_none() {
            self.id = None;
            return None;
        }
        let raw_data = self.data_lines.join("\n");
        self.data_lines.clear();
        let data = serde_json::from_str::<Value>(&raw_data).ok();
        Some(SseEvent {
            id: self.id.take(),
            event: self.event.take(),
            raw_data,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_segment_escapes_path_and_query_separators() {
        assert_eq!(encode_segment("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(
            encode_segment("../evil?x=1#frag"),
            "..%2Fevil%3Fx%3D1%23frag"
        );
    }

    #[test]
    fn sse_parser_handles_splits_crlf_comments_and_multiline_data() {
        let mut parser = SseParser::default();
        let mut got = Vec::new();
        got.extend(parser.push_bytes(b": keepalive\r\nid: 7\r\nevent: delta\r\n"));
        assert!(got.is_empty());
        got.extend(parser.push_bytes(b"data: {\"seq\":7,\r\n"));
        got.extend(parser.push_bytes(b"data: \"text\":\"hi\"}\r\n\r\n"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id.as_deref(), Some("7"));
        assert_eq!(got[0].event.as_deref(), Some("delta"));
        assert_eq!(got[0].data.as_ref().unwrap()["seq"], 7);
        assert_eq!(got[0].data.as_ref().unwrap()["text"], "hi");
    }
}
