//! Loopback HTTP/1.1 + SSE client covering the full RMA daemon API, with
//! live `mcp-port` reload across daemon restarts/GUI handoffs, remote Cloud
//! device routing (`/devices/{id}/...`), and race-free prompt+wait streaming.

use std::sync::Arc;
use std::time::{Duration, Instant};

use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::config::CliConfig;
use crate::events::{TurnEnd, assistant_text, event_kind, newest_turn, turn_end, turn_ending};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Creating or resuming a chat starts its App, and the daemon answers only
/// once the App is up or its start has failed. An App's start can take two
/// calls of up to 60 seconds each before the daemon gives up on it, so the
/// client waits longer than that: giving up at the same moment the daemon
/// would answer abandons exactly the slow starts.
const CHAT_START_TIMEOUT: Duration = Duration::from_secs(150);
/// A failed turn's error is sent right after the turn's end, and so is the
/// start of the turn a steered message runs in when its App had to be
/// interrupted to take it. How long to keep reading for either once a turn
/// has ended.
const ERROR_GRACE: Duration = Duration::from_secs(2);
/// How many of a settled chat's newest events are read to learn how its
/// last turn ended.
const SETTLED_TAIL_EVENTS: u64 = 200;
/// A wait for workers: longer than the daemon lets one take.
const TEAM_WAIT_TIMEOUT: Duration = Duration::from_secs(275);
/// The shortest one worth starting: the daemon answers 15 seconds before its
/// caller stops holding it.
const TEAM_WAIT_LEAST: Duration = Duration::from_secs(20);
const LONG_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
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
    #[error("{0}")]
    UnsupportedRemote(String),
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
            Self::UnsupportedRemote(_) => 2,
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

/// Delivery mode for sending a message to an existing chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum SendMode {
    #[default]
    Prompt,
    Queue,
    Steer,
}

impl SendMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Queue => "queue",
            Self::Steer => "steer",
        }
    }
}

/// Summary returned by [`DaemonClient::wait_for_turn`] / [`DaemonClient::send_and_wait`].
#[derive(Clone, Debug)]
pub struct TurnWaitResult {
    pub session_id: String,
    /// The chat's status once the wait ended. A chat is `idle` again after
    /// a failed turn, so the turn's own ending is in the fields below.
    pub status: String,
    pub settled: bool,
    pub timed_out: bool,
    pub reply: String,
    pub last_seq: Option<u64>,
    pub events: Vec<Value>,
    pub pending_decisions: Vec<Value>,
    /// The App's own word for how the turn ended (`success`, `error`,
    /// `aborted`), when a turn ended.
    pub outcome: Option<String>,
    /// How the turn ended for every App alike: `completed`, `interrupted`
    /// or `failed`. `None` while no turn has ended.
    pub coarse: Option<String>,
    /// The turn failed, or the chat itself did.
    pub failed: bool,
    /// The turn was interrupted before it finished.
    pub interrupted: bool,
    /// Why it failed, in the daemon's or the App's own words.
    pub error: Option<String>,
    /// Every error the daemon reported while waiting, in order.
    pub errors: Vec<String>,
}

impl TurnWaitResult {
    pub fn to_json(&self) -> Value {
        json!({
            "session_id": self.session_id,
            "status": self.status,
            "settled": self.settled,
            "timed_out": self.timed_out,
            "outcome": self.outcome,
            "coarse": self.coarse,
            "failed": self.failed,
            "interrupted": self.interrupted,
            "error": self.error,
            "errors": self.errors,
            "reply": self.reply,
            "last_seq": self.last_seq,
            "event_count": self.events.len(),
            "events": self.events,
            "pending_decisions": self.pending_decisions,
        })
    }
}

/// What a wait saw, before it is read into a [`TurnWaitResult`].
struct WaitSeen {
    status: String,
    settled: bool,
    timed_out: bool,
    last_seq: Option<u64>,
    /// The events the caller gets back.
    events: Vec<Value>,
    pending_decisions: Vec<Value>,
    /// The chat's own `last_error`, when its status is `failed`.
    last_error: Option<String>,
}

impl WaitSeen {
    /// Join what the wait saw with `end`, how the waited turn ended.
    fn into_result(self, chat_id: &str, end: TurnEnd, reply: String) -> TurnWaitResult {
        let chat_failed = self.status == "failed";
        // An error with no turn's end after it: the turn never ran to an
        // end of its own, and the chat is not waiting on anyone.
        let errored_without_an_end = end.coarse.is_none()
            && !end.errors.is_empty()
            && self.settled
            && !self.timed_out
            && self.status != "waiting"
            && self.pending_decisions.is_empty();
        let failed =
            end.coarse.as_deref() == Some("failed") || chat_failed || errored_without_an_end;
        let interrupted = !failed && end.coarse.as_deref() == Some("interrupted");
        let error = failed.then(|| {
            if !end.errors.is_empty() {
                end.errors.join("\n")
            } else if let Some(reason) = end.failed_status_reason.clone().or(self.last_error) {
                reason
            } else if let Some(outcome) = end.outcome.as_deref() {
                format!("the turn ended as \"{outcome}\" and the App gave no reason")
            } else {
                "the chat failed and gave no reason".to_string()
            }
        });
        TurnWaitResult {
            session_id: chat_id.to_string(),
            status: self.status,
            settled: self.settled,
            timed_out: self.timed_out,
            reply,
            last_seq: self.last_seq,
            events: self.events,
            pending_decisions: self.pending_decisions,
            outcome: end.outcome,
            coarse: end.coarse,
            failed,
            interrupted,
            error,
            errors: end.errors,
        }
    }
}

/// How long the client waits for the daemon to answer.
#[derive(Clone, Copy, Debug)]
struct Timeouts {
    /// An ordinary request.
    request: Duration,
    /// A request that starts a chat's App: creating a chat or resuming one.
    chat_start: Duration,
    /// Reading on after a turn's end for the error that explains a failure,
    /// or for the turn that takes over from an interrupted one.
    error_grace: Duration,
    /// A wait for a chat's workers. The daemon is told, and answers sooner.
    team_wait: Duration,
    /// When a wait for workers has to be given up at the latest.
    team_wait_until: Option<Instant>,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            request: REQUEST_TIMEOUT,
            chat_start: CHAT_START_TIMEOUT,
            error_grace: ERROR_GRACE,
            team_wait: TEAM_WAIT_TIMEOUT,
            team_wait_until: None,
        }
    }
}

/// HTTP/1.1 + SSE client targeting one local RMA daemon (and optionally routing
/// peer-compatible commands to a linked Cloud device via `/devices/{id}/...`).
#[derive(Clone, Debug)]
pub struct DaemonClient {
    config: Arc<RwLock<CliConfig>>,
    device_id: Option<String>,
    timeouts: Timeouts,
}

impl DaemonClient {
    pub fn new(config: CliConfig) -> Self {
        Self {
            config: Arc::new(RwLock::new(config)),
            device_id: None,
            timeouts: Timeouts::default(),
        }
    }

    /// Return a shallow clone that routes peer-compatible calls to remote
    /// Cloud device `device_id` via `/devices/{device_id}/...`.
    pub fn for_device(&self, device_id: Option<String>) -> Self {
        Self {
            config: Arc::clone(&self.config),
            device_id,
            timeouts: self.timeouts,
        }
    }

    /// The same client, keeping a wait for workers open until `until` only:
    /// for a caller that is itself given up on sooner than a terminal is.
    /// What it asks before the wait takes from the same time.
    pub fn holding_team_waits_until(mut self, until: Instant) -> Self {
        self.timeouts.team_wait_until = Some(until);
        self
    }

    /// How long a wait for workers that starts now is kept open.
    fn team_wait_held(&self) -> Duration {
        let most = self.timeouts.team_wait;
        self.timeouts.team_wait_until.map_or(most, |until| {
            most.min(until.saturating_duration_since(Instant::now()))
        })
    }

    /// Whether a wait for workers that starts now has time to be of use. The
    /// daemon answers one well before its caller stops holding it, and a
    /// report it takes for a caller that is gone reaches nobody.
    pub fn has_time_for_a_team_wait(&self) -> bool {
        self.team_wait_held() >= TEAM_WAIT_LEAST
    }

    pub fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    pub async fn config_snapshot(&self) -> CliConfig {
        self.config.read().await.clone()
    }

    /// Reject local-only calls when `--device` targets a remote Cloud peer.
    pub fn require_local(&self, feature: &str) -> Result<(), ClientError> {
        if let Some(dev) = &self.device_id {
            return Err(ClientError::UnsupportedRemote(format!(
                "{feature} is local-only and cannot be routed to remote device '{dev}'"
            )));
        }
        Ok(())
    }

    /// Prefix `path` with `/devices/{id}` when targeting a remote Cloud device.
    fn scoped_path(&self, path: &str) -> String {
        match &self.device_id {
            Some(dev) => format!("/devices/{}{}", encode_segment(dev), path),
            None => path.to_string(),
        }
    }

    // ---- Health, daemon lifecycle, capabilities, diagnostics ----

    /// `GET /healthz` (open loopback check; never transmits the bearer token).
    pub async fn health(&self) -> Result<Value, ClientError> {
        self.request_json(Method::GET, "/healthz", None, false, REQUEST_TIMEOUT)
            .await
    }

    pub async fn daemon_status(&self) -> Result<Value, ClientError> {
        self.require_local("daemon status")?;
        self.get("/daemon/status").await
    }

    pub async fn daemon_shutdown(&self, reason: &str, force: bool) -> Result<Value, ClientError> {
        self.require_local("daemon stop")?;
        self.post(
            "/daemon/shutdown",
            json!({ "reason": reason, "force": force }),
        )
        .await
    }

    pub async fn capabilities(&self) -> Result<Value, ClientError> {
        self.get(&self.scoped_path("/capabilities")).await
    }

    pub async fn diagnostics(&self) -> Result<Value, ClientError> {
        self.require_local("diagnostics")?;
        self.get("/diagnostics").await
    }

    pub async fn backup_state(&self) -> Result<Value, ClientError> {
        self.require_local("state backup")?;
        self.post("/state/backup", json!({})).await
    }

    pub async fn openapi(&self) -> Result<Value, ClientError> {
        self.require_local("openapi")?;
        self.get("/openapi.json").await
    }

    pub async fn get_receipt(&self, request_id: &str) -> Result<Value, ClientError> {
        self.require_local("receipt lookup")?;
        let path = format!("/receipts/{}", encode_segment(request_id));
        self.get(&path).await
    }

    pub async fn notices(&self) -> Result<String, ClientError> {
        self.require_local("notices")?;
        self.request_text(Method::GET, "/notices", true).await
    }

    // ---- Chats / Sessions ----

    pub async fn list_chats(&self) -> Result<Value, ClientError> {
        // Local daemon holds all local + synced chats (including remote-executed ones).
        // When explicitly targeting a remote device, filter synced chats by executor or
        // query `/sync/summary` on that device.
        if let Some(dev) = &self.device_id {
            let all = self.get("/sessions").await?;
            let filtered: Vec<Value> = all
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row.get("executor").and_then(Value::as_str) == Some(dev.as_str()))
                .cloned()
                .collect();
            return Ok(Value::Array(filtered));
        }
        self.get("/sessions").await
    }

    pub async fn get_chat(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}", encode_segment(chat_id));
        self.get(&path).await
    }

    /// Bounded read of a chat's metadata, recent events, and pending decisions.
    /// Uses `GET /sessions/{id}/history` on local daemons (works for private and
    /// synced chats alike) and falls back to `GET /sync/sessions/{id}/events`
    /// when talking to an older daemon.
    pub async fn read_chat_history(
        &self,
        chat_id: &str,
        from_seq: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, ClientError> {
        self.read_history(chat_id, from_seq, limit, false).await
    }

    /// The same read as a transcript needs it: each message once, `limit`
    /// counting messages and steps. An older daemon counts every event.
    pub async fn read_chat_transcript(
        &self,
        chat_id: &str,
        from_seq: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, ClientError> {
        self.read_history(chat_id, from_seq, limit, true).await
    }

    async fn read_history(
        &self,
        chat_id: &str,
        from_seq: Option<u64>,
        limit: Option<usize>,
        readable: bool,
    ) -> Result<Value, ClientError> {
        let mut params = Vec::new();
        if readable {
            params.push(("readable", "true".to_string()));
        }
        if let Some(from) = from_seq {
            params.push(("from", from.to_string()));
        }
        if let Some(lim) = limit {
            params.push(("limit", lim.to_string()));
        }
        let path = with_query(
            &format!("/sessions/{}/history", encode_segment(chat_id)),
            &params,
        );
        match self.get(&path).await {
            Ok(val) => Ok(val),
            Err(ClientError::HttpStatus { status: 404, .. }) => {
                // Backwards compatibility with older daemons lacking `/history`.
                let session = self.get_chat(chat_id).await?;
                let decisions = self
                    .list_decisions(chat_id)
                    .await
                    .unwrap_or_else(|_| json!([]));
                let sync_path = format!(
                    "/sync/sessions/{}/events?from={}",
                    encode_segment(chat_id),
                    from_seq.unwrap_or(0)
                );
                let range = self
                    .get(&sync_path)
                    .await
                    .unwrap_or_else(|_| json!({ "events": [], "head": 0 }));
                let mut events = range
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(lim) = limit {
                    if events.len() > lim {
                        let drop_n = events.len() - lim;
                        events.drain(..drop_n);
                    }
                }
                Ok(json!({
                    "session": session,
                    "head": range.get("head").cloned().unwrap_or_else(|| json!(0)),
                    "events": events,
                    "decisions": decisions,
                }))
            }
            Err(err) => Err(err),
        }
    }

    pub async fn create_chat(&self, mut payload: Value) -> Result<Value, ClientError> {
        ensure_request_id(&mut payload, None);
        if let Some(dev) = &self.device_id {
            if let Some(obj) = payload.as_object_mut() {
                obj.entry("device_id".to_string())
                    .or_insert_with(|| Value::String(dev.clone()));
            }
        }
        self.request_json(
            Method::POST,
            "/sessions",
            Some(payload),
            true,
            self.timeouts.chat_start,
        )
        .await
    }

    pub async fn delete_chat(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}", encode_segment(chat_id));
        self.delete(&path).await
    }

    pub async fn send_prompt(&self, chat_id: &str, text: &str) -> Result<Value, ClientError> {
        self.send_message(chat_id, text, SendMode::Prompt, &[], false, None)
            .await
    }

    pub async fn send_message(
        &self,
        chat_id: &str,
        text: &str,
        mode: SendMode,
        mentioned_chats: &[String],
        dismiss_questions: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let suffix = match mode {
            SendMode::Prompt => "prompts",
            SendMode::Queue => "queue",
            SendMode::Steer => "steer",
        };
        let path = format!("/sessions/{}/{suffix}", encode_segment(chat_id));
        let mut body = json!({
            "text": text,
            "dismiss_questions": dismiss_questions,
        });
        if !mentioned_chats.is_empty() {
            body["mentioned_chats"] = json!(mentioned_chats);
        }
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn queue_resume(
        &self,
        chat_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/queue/resume", encode_segment(chat_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn queue_remove(
        &self,
        chat_id: &str,
        item_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!(
            "/sessions/{}/queue/{}/remove",
            encode_segment(chat_id),
            encode_segment(item_id)
        );
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn queue_steer(
        &self,
        chat_id: &str,
        item_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!(
            "/sessions/{}/queue/{}/steer",
            encode_segment(chat_id),
            encode_segment(item_id)
        );
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn interrupt_chat(
        &self,
        chat_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/interrupt", encode_segment(chat_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn stop_chat(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.stop_chat_with_id(chat_id, None).await
    }

    pub async fn stop_chat_with_id(
        &self,
        chat_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/stop", encode_segment(chat_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn resume_chat(
        &self,
        chat_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/resume", encode_segment(chat_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.request_json(
            Method::POST,
            &path,
            Some(body),
            true,
            self.timeouts.chat_start,
        )
        .await
    }

    pub async fn wake_chat(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/wake", encode_segment(chat_id));
        self.post(&path, json!({})).await
    }

    pub async fn chat_recovery(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/recovery", encode_segment(chat_id));
        self.get(&path).await
    }

    pub async fn rename_chat(
        &self,
        chat_id: &str,
        title: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/title", encode_segment(chat_id));
        let mut body = json!({ "title": title });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn set_chat_workspace(
        &self,
        chat_id: &str,
        project_id: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/workspace", encode_segment(chat_id));
        let mut body = json!({ "project_id": project_id });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn set_chat_settings(
        &self,
        chat_id: &str,
        mut patch: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/settings", encode_segment(chat_id));
        ensure_request_id(&mut patch, request_id);
        self.post(&path, patch).await
    }

    pub async fn set_chat_endpoint(
        &self,
        chat_id: &str,
        endpoint_id: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/endpoint", encode_segment(chat_id));
        let mut body = json!({ "endpoint_id": endpoint_id });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn set_chat_sync(
        &self,
        chat_id: &str,
        synced: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/sync", encode_segment(chat_id));
        let mut body = json!({ "synced": synced });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn list_snapshots(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/snapshots", encode_segment(chat_id));
        self.get(&path).await
    }

    pub async fn fork_chat(
        &self,
        chat_id: &str,
        before_message_id: &str,
        exclusive: bool,
    ) -> Result<Value, ClientError> {
        self.fork_chat_with_id(chat_id, before_message_id, exclusive, None)
            .await
    }

    pub async fn fork_chat_with_id(
        &self,
        chat_id: &str,
        before_message_id: &str,
        exclusive: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/fork", encode_segment(chat_id));
        let mut body = json!({
            "before_message_id": before_message_id,
            "exclusive": exclusive,
        });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn revert_turn(
        &self,
        chat_id: &str,
        turn_id: &str,
        mode: &str,
        force: bool,
    ) -> Result<Value, ClientError> {
        self.revert_turn_with_id(chat_id, turn_id, mode, force, None)
            .await
    }

    pub async fn revert_turn_with_id(
        &self,
        chat_id: &str,
        turn_id: &str,
        mode: &str,
        force: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!(
            "/sessions/{}/turns/{}/revert",
            encode_segment(chat_id),
            encode_segment(turn_id)
        );
        let mut body = json!({
            "mode": mode,
            "force": force,
        });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn stop_chat_team(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.require_local("chat team stop")?;
        let path = format!("/sessions/{}/team/stop", encode_segment(chat_id));
        self.post(&path, json!({})).await
    }

    pub async fn call_agent_tool(
        &self,
        chat_id: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value, ClientError> {
        self.call_agent_tool_from(chat_id, name, arguments, false)
            .await
    }

    /// One of a chat's team tools. `outside_turn` says the call is not the
    /// chat's own agent's (a person or a script at a terminal), so the
    /// daemon does not tie it to whatever turn the chat is in.
    pub async fn call_agent_tool_from(
        &self,
        chat_id: &str,
        name: &str,
        arguments: Value,
        outside_turn: bool,
    ) -> Result<Value, ClientError> {
        self.require_local("team orchestration")?;
        let path = format!("/sessions/{}/agents/call", encode_segment(chat_id));
        let mut body = json!({
            "name": name,
            "arguments": arguments,
        });
        if outside_turn {
            body["outside_turn"] = Value::Bool(true);
        }
        let waits = name == "agents_wait"
            || (name == "agents_query" && body["arguments"]["action"] == "wait");
        if waits {
            let held = self.team_wait_held();
            body["holds_s"] = json!(held.as_millis().div_ceil(1000) as u64);
            return self
                .request_json(Method::POST, &path, Some(body), true, held)
                .await;
        }
        self.post(&path, body).await
    }

    // ---- Decisions / Approvals ----

    pub async fn list_decisions(&self, chat_id: &str) -> Result<Value, ClientError> {
        let path = format!("/sessions/{}/decisions", encode_segment(chat_id));
        self.get(&path).await
    }

    pub async fn answer_decision(
        &self,
        decision_id: &str,
        choice: Option<&str>,
        reply: Option<Value>,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = format!("/decisions/{}/answer", encode_segment(decision_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        if let Some(c) = choice {
            body["choice"] = Value::String(c.to_string());
        }
        if let Some(r) = reply {
            body["reply"] = r;
        }
        self.post(&path, body).await
    }

    // ---- Workspace / FS / Git helpers ----

    pub async fn fs_dirs(&self, path_arg: Option<&str>) -> Result<Value, ClientError> {
        let params: Vec<(&str, String)> = path_arg
            .map(|p| vec![("path", p.to_string())])
            .unwrap_or_default();
        let path = with_query(&self.scoped_path("/fs/dirs"), &params);
        self.get(&path).await
    }

    pub async fn list_files(&self, dir: &str, query: Option<&str>) -> Result<Value, ClientError> {
        let mut params = vec![("dir", dir.to_string())];
        if let Some(q) = query {
            params.push(("q", q.to_string()));
        }
        let path = with_query(&self.scoped_path("/files"), &params);
        self.get(&path).await
    }

    pub async fn list_commands(
        &self,
        harness: Option<&str>,
        dir: Option<&str>,
    ) -> Result<Value, ClientError> {
        let mut params = Vec::new();
        if let Some(h) = harness {
            params.push(("harness", h.to_string()));
        }
        if let Some(d) = dir {
            params.push(("dir", d.to_string()));
        }
        let path = with_query(&self.scoped_path("/commands"), &params);
        self.get(&path).await
    }

    pub async fn git_places(&self, dirs: &[String]) -> Result<Value, ClientError> {
        self.require_local("git places")?;
        self.post("/git/places", json!({ "dirs": dirs })).await
    }

    // ---- Cloud, Cloud Devices, Local Machines ----

    pub async fn cloud_status(&self) -> Result<Value, ClientError> {
        self.require_local("cloud status")?;
        self.get("/cloud").await
    }

    pub async fn cloud_signin(&self, open_browser: bool) -> Result<Value, ClientError> {
        self.require_local("cloud signin")?;
        self.post("/cloud/signin", json!({ "open": open_browser }))
            .await
    }

    pub async fn cloud_signin_cancel(&self) -> Result<Value, ClientError> {
        self.require_local("cloud signin cancel")?;
        self.post("/cloud/signin/cancel", json!({})).await
    }

    pub async fn cloud_signout(&self) -> Result<Value, ClientError> {
        self.require_local("cloud signout")?;
        self.post("/cloud/signout", json!({})).await
    }

    pub async fn cloud_trust_get(&self) -> Result<Value, ClientError> {
        self.require_local("cloud trust")?;
        self.get("/cloud/trust").await
    }

    pub async fn cloud_trust_set(&self, policy: Value) -> Result<Value, ClientError> {
        self.require_local("cloud trust")?;
        self.put("/cloud/trust", policy).await
    }

    pub async fn cloud_create_enrollment(&self) -> Result<Value, ClientError> {
        self.require_local("cloud enroll")?;
        self.post("/cloud/enrollments", json!({})).await
    }

    pub async fn cloud_teams_request(
        &self,
        method: Method,
        subpath: &str,
        body: Option<Value>,
    ) -> Result<Value, ClientError> {
        self.require_local("cloud teams")?;
        let clean = subpath.trim_start_matches('/');
        let path = if clean.is_empty() {
            "/cloud/teams".to_string()
        } else {
            format!("/cloud/teams/{clean}")
        };
        self.request_json(method, &path, body, true, REQUEST_TIMEOUT)
            .await
    }

    pub async fn list_cloud_devices(&self) -> Result<Value, ClientError> {
        self.get("/cloud/devices").await
    }

    pub async fn set_cloud_device_kind(
        &self,
        device_id: &str,
        kind: &str,
    ) -> Result<Value, ClientError> {
        self.require_local("device kind")?;
        let path = format!("/cloud/devices/{}/kind", encode_segment(device_id));
        self.post(&path, json!({ "kind": kind })).await
    }

    pub async fn remove_cloud_device(&self, device_id: &str) -> Result<Value, ClientError> {
        self.require_local("device remove")?;
        let path = format!("/cloud/devices/{}", encode_segment(device_id));
        self.delete(&path).await
    }

    /// The apps that use RMA through `rma-mcp`, and what each may do.
    pub async fn list_mcp_apps(&self) -> Result<Value, ClientError> {
        self.get("/mcp-apps").await
    }

    /// Name the app `rma-mcp` works for, and read what it may do.
    pub async fn ask_as_mcp_app(
        &self,
        name: &str,
        permissions: &[&str],
    ) -> Result<Value, ClientError> {
        let body = json!({ "name": name, "permissions": permissions });
        self.post("/mcp-apps/ask", body).await
    }

    pub async fn allow_mcp_app(&self, id: &str, granted: &[String]) -> Result<Value, ClientError> {
        let body = json!({ "state": "allowed", "granted": granted });
        self.put(&format!("/mcp-apps/{}", encode_segment(id)), body)
            .await
    }

    pub async fn remove_mcp_app(&self, id: &str) -> Result<Value, ClientError> {
        self.delete(&format!("/mcp-apps/{}", encode_segment(id)))
            .await
    }

    pub async fn list_machines(&self) -> Result<Value, ClientError> {
        self.get(&self.scoped_path("/machines")).await
    }

    pub async fn get_machine(&self, machine_id: &str) -> Result<Value, ClientError> {
        let path = format!("/machines/{}", encode_segment(machine_id));
        self.get(&path).await
    }

    pub async fn create_machine(
        &self,
        mut body: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("machine add")?;
        ensure_request_id(&mut body, request_id);
        self.post("/machines", body).await
    }

    pub async fn remove_machine(
        &self,
        machine_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("machine remove")?;
        let req_id = request_id
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let path = with_query(
            &format!("/machines/{}", encode_segment(machine_id)),
            &[("request_id", req_id)],
        );
        self.delete(&path).await
    }

    pub async fn install_harness(
        &self,
        machine_id: &str,
        harness: &str,
        with_runtime: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/machines/{}/harnesses",
            encode_segment(machine_id)
        ));
        let mut body = json!({
            "harness": harness,
            "with_runtime": with_runtime,
        });
        ensure_request_id(&mut body, request_id);
        self.request_json(Method::POST, &path, Some(body), true, LONG_REQUEST_TIMEOUT)
            .await
    }

    // ---- Apps / Harnesses, Accounts, ACP, Model Endpoints, Projects ----

    pub async fn harness_models(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!("/harnesses/{}/models", encode_segment(harness_id)));
        self.get(&path).await
    }

    pub async fn refresh_harness_catalog(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = format!("/harnesses/{}/catalog/refresh", encode_segment(harness_id));
        self.post(&path, json!({})).await
    }

    pub async fn harness_signin_start(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!("/harnesses/{}/signin", encode_segment(harness_id)));
        self.post(&path, json!({})).await
    }

    pub async fn harness_signin_status(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!("/harnesses/{}/signin", encode_segment(harness_id)));
        self.get(&path).await
    }

    pub async fn harness_signin_input(
        &self,
        harness_id: &str,
        text: &str,
    ) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/harnesses/{}/signin/input",
            encode_segment(harness_id)
        ));
        self.post(&path, json!({ "text": text })).await
    }

    pub async fn harness_signin_stop(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/harnesses/{}/signin/stop",
            encode_segment(harness_id)
        ));
        self.post(&path, json!({})).await
    }

    pub async fn list_app_accounts(&self, harness_id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/harnesses/{}/accounts",
            encode_segment(harness_id)
        ));
        self.get(&path).await
    }

    pub async fn create_app_account(
        &self,
        harness_id: &str,
        body: Value,
    ) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/harnesses/{}/accounts",
            encode_segment(harness_id)
        ));
        self.post(&path, body).await
    }

    pub async fn update_app_account(
        &self,
        harness_id: &str,
        account_id: &str,
        body: Value,
    ) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!(
            "/harnesses/{}/accounts/{}",
            encode_segment(harness_id),
            encode_segment(account_id)
        ));
        self.patch(&path, body).await
    }

    pub async fn list_acp_harnesses(&self) -> Result<Value, ClientError> {
        self.require_local("acp harnesses")?;
        self.get("/acp/harnesses").await
    }

    pub async fn save_acp_harnesses(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("acp harnesses")?;
        self.put("/acp/harnesses", body).await
    }

    pub async fn list_model_endpoints(&self, harness: Option<&str>) -> Result<Value, ClientError> {
        let params: Vec<(&str, String)> = harness
            .map(|h| vec![("harness", h.to_string())])
            .unwrap_or_default();
        let path = with_query(&self.scoped_path("/model-endpoints"), &params);
        self.get(&path).await
    }

    pub async fn save_model_endpoint(
        &self,
        mut body: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("model endpoint save")?;
        ensure_request_id(&mut body, request_id);
        self.post("/model-endpoints", body).await
    }

    pub async fn remove_model_endpoint(
        &self,
        id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("model endpoint remove")?;
        let req_id = request_id
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let path = with_query(
            &format!("/model-endpoints/{}", encode_segment(id)),
            &[("request_id", req_id)],
        );
        self.delete(&path).await
    }

    pub async fn set_model_endpoint_enabled(
        &self,
        id: &str,
        enabled: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("model endpoint enable")?;
        let path = format!("/model-endpoints/{}/enabled", encode_segment(id));
        let mut body = json!({ "enabled": enabled });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn set_default_model_endpoint(
        &self,
        mut body: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("model endpoint default")?;
        ensure_request_id(&mut body, request_id);
        self.post("/model-endpoints/default", body).await
    }

    pub async fn model_endpoint_models(&self, id: &str) -> Result<Value, ClientError> {
        let path = self.scoped_path(&format!("/model-endpoints/{}/models", encode_segment(id)));
        self.get(&path).await
    }

    pub async fn list_projects(&self) -> Result<Value, ClientError> {
        self.get(&self.scoped_path("/projects")).await
    }

    pub async fn save_project(
        &self,
        folders: Vec<String>,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let path = self.scoped_path("/projects");
        let mut body = json!({ "folders": folders });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn remove_project(
        &self,
        project_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        let req_id = request_id
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let path = with_query(
            &self.scoped_path(&format!("/projects/{}", encode_segment(project_id))),
            &[("request_id", req_id)],
        );
        self.delete(&path).await
    }

    // ---- Bots ----

    pub async fn list_bots(&self, full: bool) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        let path = if full { "/bots?include=full" } else { "/bots" };
        self.get(path).await
    }

    pub async fn list_bot_templates(&self) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get("/bots/templates").await
    }

    pub async fn get_bot(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}", encode_segment(id))).await
    }

    pub async fn create_bot(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.post("/bots", body).await
    }

    pub async fn update_bot(&self, id: &str, patch: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.patch(&format!("/bots/{}", encode_segment(id)), patch)
            .await
    }

    pub async fn delete_bot(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.delete(&format!("/bots/{}", encode_segment(id))).await
    }

    pub async fn import_bot(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.post("/bots/import", body).await
    }

    pub async fn get_bot_soul(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}/soul", encode_segment(id)))
            .await
    }

    pub async fn set_bot_soul(&self, id: &str, content: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.put(
            &format!("/bots/{}/soul", encode_segment(id)),
            json!({ "content": content }),
        )
        .await
    }

    pub async fn get_bot_memory(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}/memory", encode_segment(id)))
            .await
    }

    pub async fn set_bot_memory(&self, id: &str, content: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.put(
            &format!("/bots/{}/memory", encode_segment(id)),
            json!({ "content": content }),
        )
        .await
    }

    pub async fn bot_memory_history(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}/memory/history", encode_segment(id)))
            .await
    }

    pub async fn bot_memory_undo(
        &self,
        id: &str,
        snapshot_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        let body = match snapshot_id {
            Some(s) => json!({ "snapshot_id": s }),
            None => json!({}),
        };
        self.post(&format!("/bots/{}/memory/undo", encode_segment(id)), body)
            .await
    }

    pub async fn get_bot_acl(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}/acl", encode_segment(id))).await
    }

    pub async fn set_bot_acl(&self, id: &str, acl: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.put(&format!("/bots/{}/acl", encode_segment(id)), acl)
            .await
    }

    pub async fn check_bot_acl(&self, id: &str, req: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.post(&format!("/bots/{}/acl/check", encode_segment(id)), req)
            .await
    }

    pub async fn get_bot_connectors(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.get(&format!("/bots/{}/connectors", encode_segment(id)))
            .await
    }

    pub async fn set_bot_connectors(&self, id: &str, body: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.put(&format!("/bots/{}/connectors", encode_segment(id)), body)
            .await
    }

    pub async fn check_bot_guard(&self, id: &str, req: Value) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        self.post(&format!("/bots/{}/guard/check", encode_segment(id)), req)
            .await
    }

    pub async fn bot_activity(&self, id: &str, limit: Option<usize>) -> Result<Value, ClientError> {
        self.require_local("bots")?;
        let params: Vec<(&str, String)> = limit
            .map(|l| vec![("limit", l.to_string())])
            .unwrap_or_default();
        let path = with_query(&format!("/bots/{}/activity", encode_segment(id)), &params);
        self.get(&path).await
    }

    // ---- Automations ----

    pub async fn list_automations(&self) -> Result<Value, ClientError> {
        self.require_local("automations")?;
        self.get("/automations").await
    }

    pub async fn save_automation(
        &self,
        mut rule: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("automations")?;
        ensure_request_id(&mut rule, request_id);
        self.post("/automations", rule).await
    }

    pub async fn remove_automation(
        &self,
        rule_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("automations")?;
        let req_id = request_id
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let path = with_query(
            &format!("/automations/{}", encode_segment(rule_id)),
            &[("request_id", req_id)],
        );
        self.delete(&path).await
    }

    pub async fn run_automation(&self, rule_id: &str) -> Result<Value, ClientError> {
        self.run_automation_with_id(rule_id, None).await
    }

    pub async fn run_automation_with_id(
        &self,
        rule_id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("automations")?;
        let path = format!("/automations/{}/run", encode_segment(rule_id));
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn set_automation_enabled(
        &self,
        rule_id: &str,
        enabled: bool,
    ) -> Result<Value, ClientError> {
        self.set_automation_enabled_with_id(rule_id, enabled, None)
            .await
    }

    pub async fn set_automation_enabled_with_id(
        &self,
        rule_id: &str,
        enabled: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("automations")?;
        let path = format!("/automations/{}/enabled", encode_segment(rule_id));
        let mut body = json!({ "enabled": enabled });
        ensure_request_id(&mut body, request_id);
        self.post(&path, body).await
    }

    pub async fn trigger_webhook(
        &self,
        hook_id: &str,
        key: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        self.require_local("webhooks")?;
        let path = with_query(
            &format!("/hooks/{}", encode_segment(hook_id)),
            &[("key", key.to_string())],
        );
        self.request_json_with_headers(
            Method::POST,
            &path,
            Some(payload),
            false,
            &[("X-OpenRemote-Webhook-Key", key)],
            REQUEST_TIMEOUT,
        )
        .await
    }

    // ---- Plugins, Marketplaces, Configured MCP Servers, Skills ----

    pub async fn list_plugins(&self) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.get("/plugins").await
    }

    pub async fn stage_plugin(&self, source: Value) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.post("/plugins/stage", source).await
    }

    pub async fn install_staged_plugin(
        &self,
        stage_id: &str,
        body: Value,
    ) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.post(
            &format!("/plugins/stage/{}/install", encode_segment(stage_id)),
            body,
        )
        .await
    }

    pub async fn cancel_staged_plugin(&self, stage_id: &str) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.post(
            &format!("/plugins/stage/{}/cancel", encode_segment(stage_id)),
            json!({}),
        )
        .await
    }

    pub async fn set_plugin_enabled(
        &self,
        id: &str,
        enabled: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        let mut body = json!({ "enabled": enabled });
        ensure_request_id(&mut body, request_id);
        self.post(&format!("/plugins/{}/enabled", encode_segment(id)), body)
            .await
    }

    pub async fn remove_plugin(
        &self,
        id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&format!("/plugins/{}/remove", encode_segment(id)), body)
            .await
    }

    pub async fn get_plugin_settings(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.get(&format!("/plugins/{}/settings", encode_segment(id)))
            .await
    }

    pub async fn save_plugin_settings(&self, id: &str, body: Value) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.post(&format!("/plugins/{}/settings", encode_segment(id)), body)
            .await
    }

    pub async fn plugin_request(
        &self,
        id: &str,
        name: &str,
        params: Value,
    ) -> Result<Value, ClientError> {
        self.require_local("plugins")?;
        self.post(
            &format!("/plugins/{}/request", encode_segment(id)),
            json!({ "name": name, "params": params }),
        )
        .await
    }

    pub async fn read_plugin_file(&self, id: &str, rel_path: &str) -> Result<String, ClientError> {
        self.require_local("plugins")?;
        let encoded_rel = rel_path
            .trim_start_matches('/')
            .split('/')
            .map(encode_segment)
            .collect::<Vec<_>>()
            .join("/");
        self.request_text(
            Method::GET,
            &format!("/plugins/{}/files/{encoded_rel}", encode_segment(id)),
            true,
        )
        .await
    }

    pub async fn list_marketplaces(&self) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.get("/marketplaces").await
    }

    pub async fn add_marketplace(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.post("/marketplaces", body).await
    }

    pub async fn marketplace_catalog(&self) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.get("/marketplaces/catalog").await
    }

    pub async fn refresh_marketplace(&self, name: &str) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.post(
            &format!("/marketplaces/{}/refresh", encode_segment(name)),
            json!({}),
        )
        .await
    }

    pub async fn set_marketplace_enabled(
        &self,
        name: &str,
        enabled: bool,
    ) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.post(
            &format!("/marketplaces/{}/enabled", encode_segment(name)),
            json!({ "enabled": enabled }),
        )
        .await
    }

    pub async fn remove_marketplace(&self, name: &str) -> Result<Value, ClientError> {
        self.require_local("marketplaces")?;
        self.post(
            &format!("/marketplaces/{}/remove", encode_segment(name)),
            json!({}),
        )
        .await
    }

    pub async fn list_mcp_servers(&self) -> Result<Value, ClientError> {
        self.require_local("mcp-servers")?;
        self.get("/mcp-servers").await
    }

    pub async fn create_mcp_server(
        &self,
        mut body: Value,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("mcp-servers")?;
        ensure_request_id(&mut body, request_id);
        self.post("/mcp-servers", body).await
    }

    pub async fn remove_mcp_server(
        &self,
        id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("mcp-servers")?;
        let req_id = request_id
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let path = with_query(
            &format!("/mcp-servers/{}", encode_segment(id)),
            &[("request_id", req_id)],
        );
        self.delete(&path).await
    }

    pub async fn set_mcp_server_enabled(
        &self,
        id: &str,
        enabled: bool,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("mcp-servers")?;
        let mut body = json!({ "enabled": enabled });
        ensure_request_id(&mut body, request_id);
        self.post(
            &format!("/mcp-servers/{}/enabled", encode_segment(id)),
            body,
        )
        .await
    }

    pub async fn acknowledge_mcp_server_key(
        &self,
        id: &str,
        request_id: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("mcp-servers")?;
        let mut body = json!({});
        ensure_request_id(&mut body, request_id);
        self.post(&format!("/mcp-servers/{}/key", encode_segment(id)), body)
            .await
    }

    pub async fn list_skills(
        &self,
        project: Option<&str>,
        scope: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("skills")?;
        let mut params = Vec::new();
        if let Some(p) = project {
            params.push(("project", p.to_string()));
        }
        if let Some(s) = scope {
            params.push(("scope", s.to_string()));
        }
        let path = with_query("/skills", &params);
        self.get(&path).await
    }

    pub async fn toggle_skill(
        &self,
        id: &str,
        enabled: bool,
        project: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("skills")?;
        let mut body = json!({ "id": id, "enabled": enabled });
        if let Some(p) = project {
            body["project"] = Value::String(p.to_string());
        }
        self.post("/skills/toggle", body).await
    }

    // ---- GitHub, Browser, Teams, Pairing, Push ----

    pub async fn github_issues(
        &self,
        repo: Option<&str>,
        cwd: Option<&str>,
        state: Option<&str>,
        label: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Value, ClientError> {
        self.require_local("github")?;
        let mut params = Vec::new();
        if let Some(v) = repo {
            params.push(("repo", v.to_string()));
        }
        if let Some(v) = cwd {
            params.push(("cwd", v.to_string()));
        }
        if let Some(v) = state {
            params.push(("state", v.to_string()));
        }
        if let Some(v) = label {
            params.push(("label", v.to_string()));
        }
        if let Some(v) = limit {
            params.push(("limit", v.to_string()));
        }
        self.get(&with_query("/github/issues", &params)).await
    }

    pub async fn github_prs(
        &self,
        repo: Option<&str>,
        cwd: Option<&str>,
        state: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Value, ClientError> {
        self.require_local("github")?;
        let mut params = Vec::new();
        if let Some(v) = repo {
            params.push(("repo", v.to_string()));
        }
        if let Some(v) = cwd {
            params.push(("cwd", v.to_string()));
        }
        if let Some(v) = state {
            params.push(("state", v.to_string()));
        }
        if let Some(v) = limit {
            params.push(("limit", v.to_string()));
        }
        self.get(&with_query("/github/prs", &params)).await
    }

    pub async fn github_pr_checks(
        &self,
        number: u64,
        repo: Option<&str>,
        cwd: Option<&str>,
        logs: bool,
    ) -> Result<Value, ClientError> {
        self.require_local("github")?;
        let mut params = Vec::new();
        if let Some(v) = repo {
            params.push(("repo", v.to_string()));
        }
        if let Some(v) = cwd {
            params.push(("cwd", v.to_string()));
        }
        if logs {
            params.push(("logs", "true".to_string()));
        }
        self.get(&with_query(
            &format!("/github/prs/{number}/checks"),
            &params,
        ))
        .await
    }

    pub async fn github_pr_comments(
        &self,
        number: u64,
        repo: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<Value, ClientError> {
        self.require_local("github")?;
        let mut params = Vec::new();
        if let Some(v) = repo {
            params.push(("repo", v.to_string()));
        }
        if let Some(v) = cwd {
            params.push(("cwd", v.to_string()));
        }
        self.get(&with_query(
            &format!("/github/prs/{number}/comments"),
            &params,
        ))
        .await
    }

    pub async fn github_pr_fix_prompt(
        &self,
        number: u64,
        body: Value,
    ) -> Result<Value, ClientError> {
        self.require_local("github")?;
        self.post(&format!("/github/prs/{number}/fix-prompt"), body)
            .await
    }

    pub async fn browser_state(&self) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.get("/browser").await
    }

    pub async fn browser_history(
        &self,
        q: Option<&str>,
        before: Option<i64>,
        limit: Option<usize>,
    ) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        let mut params = Vec::new();
        if let Some(v) = q {
            params.push(("q", v.to_string()));
        }
        if let Some(v) = before {
            params.push(("before", v.to_string()));
        }
        if let Some(v) = limit {
            params.push(("limit", v.to_string()));
        }
        self.get(&with_query("/browser/history", &params)).await
    }

    pub async fn browser_bookmarks(&self) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.get("/browser/bookmarks").await
    }

    pub async fn browser_save_bookmark(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.post("/browser/bookmarks", body).await
    }

    pub async fn browser_remove_bookmark(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.post(
            &format!("/browser/bookmarks/{}/remove", encode_segment(id)),
            json!({}),
        )
        .await
    }

    pub async fn browser_tools(&self) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.get("/browser/tools").await
    }

    pub async fn browser_call(
        &self,
        chat_id: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value, ClientError> {
        self.require_local("browser")?;
        self.post(
            &format!("/sessions/{}/browser/call", encode_segment(chat_id)),
            json!({ "name": name, "arguments": arguments }),
        )
        .await
    }

    pub async fn team_settings_get(&self) -> Result<Value, ClientError> {
        self.require_local("team settings")?;
        self.get("/agents/settings").await
    }

    pub async fn team_settings_set(&self, patch: Value) -> Result<Value, ClientError> {
        self.require_local("team settings")?;
        self.post("/agents/settings", patch).await
    }

    pub async fn pair_mint(&self, remote_workspace: bool) -> Result<Value, ClientError> {
        self.require_local("pairing")?;
        let path = if remote_workspace {
            "/pairing/workspace-code"
        } else {
            "/pairing/code"
        };
        self.post(path, json!({})).await
    }

    pub async fn pair_phones(&self) -> Result<Value, ClientError> {
        self.require_local("pairing")?;
        self.get("/pairing/phones").await
    }

    pub async fn pair_cancel(&self) -> Result<Value, ClientError> {
        self.require_local("pairing")?;
        self.post("/pairing/cancel", json!({})).await
    }

    pub async fn pair_revoke(&self, phone_id: &str) -> Result<Value, ClientError> {
        self.require_local("pairing")?;
        let path = format!("/pairing/phones/{}/revoke", encode_segment(phone_id));
        self.post(&path, json!({})).await
    }

    pub async fn push_subscriptions(&self) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.get("/push/subscriptions").await
    }

    pub async fn push_register(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.post("/push/subscriptions", body).await
    }

    pub async fn push_delete(&self, id: &str) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.delete(&format!("/push/subscriptions/{}", encode_segment(id)))
            .await
    }

    pub async fn push_policy_get(&self) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.get("/push/policy").await
    }

    pub async fn push_policy_set(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.put("/push/policy", body).await
    }

    pub async fn push_test(&self, body: Value) -> Result<Value, ClientError> {
        self.require_local("push")?;
        self.post("/push/test", body).await
    }

    // ---- Streaming & race-free send+wait ----

    /// Open `GET /sessions/{id}/events` and return the live HTTP response body
    /// so callers can subscribe *before* posting a prompt (preventing missed
    /// fast-turn events).
    async fn open_event_stream(
        &self,
        chat_id: &str,
        after: Option<u64>,
    ) -> Result<(String, hyper::body::Incoming), ClientError> {
        let mut path = format!("/sessions/{}/events", encode_segment(chat_id));
        if let Some(seq) = after {
            path.push_str(&format!("?after={seq}"));
        }
        let cfg = self.config_snapshot().await;
        let target = full_path(&cfg, &path);
        let mut sender = self.connect_with_reload(&cfg).await?;
        let cfg_now = self.config_snapshot().await;
        let req = build_request(
            &cfg_now,
            Method::GET,
            &target,
            None,
            true,
            "text/event-stream",
            &[],
        )?;
        let response = tokio::time::timeout(REQUEST_TIMEOUT, sender.send_request(req))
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
        Ok((target, response.into_body()))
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
        let (target, mut body) = self.open_event_stream(chat_id, after).await?;
        let mut parser = SseParser::default();
        let mut count = 0usize;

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

    /// The sequence number of the chat's newest event: the cursor that makes
    /// an event stream start with whatever comes next. The daemon's `head`
    /// is the number the next event will get, and a stream sends only events
    /// strictly after its cursor, so the cursor is one below the head.
    /// `None` when the chat has no events yet, or its history cannot be read.
    async fn newest_seq(&self, chat_id: &str) -> Option<u64> {
        self.read_chat_history(chat_id, None, Some(1))
            .await
            .ok()
            .and_then(|v| v.get("head").and_then(Value::as_u64))
            .and_then(|head| head.checked_sub(1))
    }

    /// Race-free send + wait: opens the SSE event stream at the chat's newest
    /// event BEFORE posting the message, then collects assistant reply text
    /// and events until the turn ends, the chat stops or fails, a pending
    /// approval/question arrives, or `wait_secs` elapses. A turn that failed
    /// or was interrupted is reported as such in the result, with the reason.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_and_wait(
        &self,
        chat_id: &str,
        text: &str,
        mode: SendMode,
        mentioned_chats: &[String],
        dismiss_questions: bool,
        request_id: Option<&str>,
        wait_secs: u64,
    ) -> Result<(Value, TurnWaitResult), ClientError> {
        let cursor = self.newest_seq(chat_id).await;
        let (target, body) = self.open_event_stream(chat_id, cursor).await?;

        let sent = self
            .send_message(
                chat_id,
                text,
                mode,
                mentioned_chats,
                dismiss_questions,
                request_id,
            )
            .await?;

        let wait = self
            .collect_turn_from_stream(chat_id, &target, body, Duration::from_secs(wait_secs), true)
            .await?;
        Ok((sent, wait))
    }

    /// Wait for an already-running chat turn to end or raise a pending
    /// approval/question, up to `wait_secs`. When no turn is running, the
    /// result says how the chat's newest turn ended (after `after`, when
    /// that is given), so a turn that failed before the wait began is still
    /// reported as failed.
    pub async fn wait_for_turn(
        &self,
        chat_id: &str,
        after: Option<u64>,
        wait_secs: u64,
    ) -> Result<TurnWaitResult, ClientError> {
        let newest = self.newest_seq(chat_id).await;
        let cursor = after.or(newest);

        // Check immediately if already settled or waiting on an approval.
        let session = self.get_chat(chat_id).await?;
        let status = session
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let pending = self.pending_decisions(chat_id).await;
        if !pending.is_empty() || matches!(status.as_str(), "idle" | "stopped" | "failed") {
            let from = match after {
                Some(seq) => seq.saturating_add(1),
                None => newest.map_or(0, |seq| (seq + 1).saturating_sub(SETTLED_TAIL_EVENTS)),
            };
            let recent = self
                .read_chat_history(chat_id, Some(from), None)
                .await
                .ok()
                .and_then(|v| v.get("events").and_then(Value::as_array).cloned())
                .unwrap_or_default();
            let last_error = session
                .get("last_error")
                .and_then(Value::as_str)
                .filter(|_| status == "failed")
                .map(str::to_string);
            let seen = WaitSeen {
                status,
                settled: true,
                timed_out: false,
                last_seq: cursor,
                events: Vec::new(),
                pending_decisions: pending,
                last_error,
            };
            let end = turn_end(newest_turn(&recent));
            return Ok(seen.into_result(chat_id, end, String::new()));
        }

        let (target, body) = self.open_event_stream(chat_id, cursor).await?;
        self.collect_turn_from_stream(
            chat_id,
            &target,
            body,
            Duration::from_secs(wait_secs),
            false,
        )
        .await
    }

    async fn collect_turn_from_stream(
        &self,
        chat_id: &str,
        target: &str,
        mut body: hyper::body::Incoming,
        timeout: Duration,
        expect_activity_first: bool,
    ) -> Result<TurnWaitResult, ClientError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut parser = SseParser::default();
        let mut events: Vec<Value> = Vec::new();
        let mut last_seq: Option<u64> = None;
        let mut saw_activity = !expect_activity_first;
        let mut saw_error = false;
        let mut settled = false;
        let mut timed_out = false;
        let mut status = "working".to_string();
        // Set once a turn has ended as failed with no error seen yet: the
        // error that explains it comes right after, so reading goes on
        // until then, and no longer.
        let mut grace_until: Option<tokio::time::Instant> = None;
        // A message sent to an App that cannot take one mid-turn interrupts
        // the running turn and runs in the turn after it. So when a turn
        // that began before the message ends as interrupted, the grace is
        // for that next turn to begin; `handover` says the grace is of this
        // kind.
        let mut turn_began_here = !expect_activity_first;
        let mut handover = false;
        // Where the waited turn's events begin in `events`.
        let mut turn_from = 0usize;

        'stream: loop {
            let limit = grace_until.map_or(deadline, |grace| grace.min(deadline));
            let Some(remaining) = limit.checked_duration_since(tokio::time::Instant::now()) else {
                timed_out = grace_until.is_none();
                break;
            };
            let next_frame = match tokio::time::timeout(remaining, body.frame()).await {
                Ok(Some(Ok(frame))) => frame,
                Ok(Some(Err(err))) => {
                    return Err(ClientError::Protocol {
                        method: "GET".to_string(),
                        path: target.to_string(),
                        reason: format!("stream read failed: {err}"),
                    });
                }
                Ok(None) => break,
                Err(_) => {
                    timed_out = grace_until.is_none();
                    break;
                }
            };
            let Ok(chunk) = next_frame.into_data() else {
                continue;
            };
            for ev in parser.push_bytes(&chunk) {
                let Some(parsed) = ev.data else {
                    continue;
                };
                if let Some(seq) = parsed.get("seq").and_then(Value::as_u64) {
                    last_seq = Some(seq);
                }
                let mut stop = false;
                match event_kind(&parsed) {
                    // The turn the message runs in has begun: the wait is
                    // for this turn, not the one that made way for it.
                    "turn.started" if handover => {
                        handover = false;
                        grace_until = None;
                        turn_began_here = true;
                        saw_error = false;
                        settled = false;
                        turn_from = events.len();
                    }
                    // The next turn has begun: the ended turn's events are over.
                    "turn.started" if grace_until.is_some() => break 'stream,
                    "turn.started" => {
                        saw_activity = true;
                        turn_began_here = true;
                    }
                    "message.delta" | "message.added" | "tool.started" | "tool.result"
                    | "reasoning.added" | "reasoning.delta" => {
                        saw_activity = true;
                    }
                    "daemon.error" => {
                        saw_activity = true;
                        saw_error = true;
                        stop = grace_until.is_some();
                    }
                    "decision.requested" => {
                        status = "waiting".to_string();
                        settled = true;
                        stop = true;
                    }
                    "turn.completed" => {
                        saw_activity = true;
                        settled = true;
                        let ending = turn_ending(&parsed);
                        handover = ending == "interrupted" && !turn_began_here;
                        if handover || (ending == "failed" && !saw_error) {
                            grace_until =
                                Some(tokio::time::Instant::now() + self.timeouts.error_grace);
                        } else {
                            stop = true;
                        }
                    }
                    "session.status_changed" => {
                        if let Some(st) = parsed.get("status").and_then(Value::as_str) {
                            status = st.to_string();
                            if matches!(st, "working" | "starting") {
                                saw_activity = true;
                            } else if grace_until.is_some() {
                                // The chat goes idle between a failed turn's
                                // end and its error; a chat that stopped or
                                // failed has nothing more to say.
                                stop = matches!(st, "stopped" | "failed");
                            } else if st == "waiting"
                                || (saw_activity && matches!(st, "idle" | "stopped" | "failed"))
                            {
                                settled = true;
                                stop = true;
                            }
                        }
                    }
                    _ => {}
                }
                events.push(parsed);
                if stop {
                    break 'stream;
                }
            }
        }

        // Refresh final session status & pending decisions snapshot.
        let mut last_error = None;
        if let Ok(session) = self.get_chat(chat_id).await {
            if let Some(st) = session.get("status").and_then(Value::as_str) {
                status = st.to_string();
                if matches!(st, "idle" | "stopped" | "failed" | "waiting") && !timed_out {
                    settled = true;
                }
                if st == "failed" {
                    last_error = session
                        .get("last_error")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
            }
        }
        let pending_decisions = self.pending_decisions(chat_id).await;
        if !pending_decisions.is_empty() {
            settled = true;
        }

        let reply = assistant_text(&events[turn_from..]);
        let end = turn_end(&events[turn_from..]);
        let seen = WaitSeen {
            status,
            settled,
            timed_out,
            last_seq,
            events,
            pending_decisions,
            last_error,
        };
        Ok(seen.into_result(chat_id, end, reply))
    }

    async fn pending_decisions(&self, chat_id: &str) -> Vec<Value> {
        self.list_decisions(chat_id)
            .await
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.get("state").and_then(Value::as_str) == Some("pending"))
            .collect()
    }

    // ---- Generic HTTP methods ----

    pub async fn get(&self, path: &str) -> Result<Value, ClientError> {
        self.request_json(Method::GET, path, None, true, self.timeouts.request)
            .await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value, ClientError> {
        self.request_json(Method::POST, path, Some(body), true, self.timeouts.request)
            .await
    }

    pub async fn put(&self, path: &str, body: Value) -> Result<Value, ClientError> {
        self.request_json(Method::PUT, path, Some(body), true, self.timeouts.request)
            .await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Result<Value, ClientError> {
        self.request_json(Method::PATCH, path, Some(body), true, self.timeouts.request)
            .await
    }

    pub async fn delete(&self, path: &str) -> Result<Value, ClientError> {
        self.request_json(Method::DELETE, path, None, true, self.timeouts.request)
            .await
    }

    /// Raw escape hatch (`rma-cli api <METHOD> <PATH>`), returning parsed JSON
    /// or `{ "text": ... }` for non-JSON responses.
    pub async fn raw_request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        send_auth: bool,
    ) -> Result<Value, ClientError> {
        let normalized = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let scoped = self.scoped_path(&normalized);
        let method_str = method.as_str().to_string();
        let (status, bytes) = self
            .send_raw_with_reload(
                method,
                &scoped,
                body,
                send_auth,
                "application/json",
                &[],
                REQUEST_TIMEOUT,
            )
            .await?;
        if !status.is_success() {
            return Err(http_status_error(status, &method_str, &scoped, &bytes));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(val) => Ok(val),
            Err(_) => Ok(json!({ "text": String::from_utf8_lossy(&bytes).into_owned() })),
        }
    }

    async fn request_json(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        send_auth: bool,
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        self.request_json_with_headers(method, path, body, send_auth, &[], timeout)
            .await
    }

    async fn request_json_with_headers(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        send_auth: bool,
        extra_headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        let method_str = method.as_str().to_string();
        let (status, bytes) = self
            .send_raw_with_reload(
                method,
                path,
                body,
                send_auth,
                "application/json",
                extra_headers,
                timeout,
            )
            .await?;
        if !status.is_success() {
            return Err(http_status_error(status, &method_str, path, &bytes));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|err| ClientError::Protocol {
            method: method_str,
            path: path.to_string(),
            reason: format!("response is not valid JSON: {err}"),
        })
    }

    async fn request_text(
        &self,
        method: Method,
        path: &str,
        send_auth: bool,
    ) -> Result<String, ClientError> {
        let method_str = method.as_str().to_string();
        let (status, bytes) = self
            .send_raw_with_reload(
                method,
                path,
                None,
                send_auth,
                "text/plain",
                &[],
                REQUEST_TIMEOUT,
            )
            .await?;
        if !status.is_success() {
            return Err(http_status_error(status, &method_str, path, &bytes));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_raw_with_reload(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        send_auth: bool,
        accept: &str,
        extra_headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<(StatusCode, Vec<u8>), ClientError> {
        let method_str = method.as_str().to_string();
        let cfg = self.config_snapshot().await;
        let mut sender = self.connect_with_reload(&cfg).await?;
        let cfg_now = self.config_snapshot().await;
        let target = full_path(&cfg_now, path);
        let req = build_request(
            &cfg_now,
            method,
            &target,
            body,
            send_auth,
            accept,
            extra_headers,
        )?;
        let response = tokio::time::timeout(timeout, sender.send_request(req))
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
        Ok((status, bytes))
    }

    /// Connect to the daemon, automatically reloading `<data_dir>/mcp-port` once
    /// if the previous port refused connections (e.g. after a desktop GUI
    /// handoff or daemon restart).
    async fn connect_with_reload(
        &self,
        initial: &CliConfig,
    ) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>, ClientError> {
        match connect_once(initial).await {
            Ok(sender) => Ok(sender),
            Err(first_err) => {
                let reloaded = {
                    let mut guard = self.config.write().await;
                    if guard.reload_from_data_dir() {
                        Some(guard.clone())
                    } else {
                        None
                    }
                };
                if let Some(updated) = reloaded {
                    connect_once(&updated).await
                } else {
                    Err(first_err)
                }
            }
        }
    }
}

async fn connect_once(
    cfg: &CliConfig,
) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>, ClientError> {
    let addr = format!("{}:{}", cfg.host, cfg.port);
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&addr))
        .await
        .map_err(|_| ClientError::Connect {
            url: cfg.base_url.clone(),
            reason: "connection timed out".to_string(),
        })?
        .map_err(|err| ClientError::Connect {
            url: cfg.base_url.clone(),
            reason: err.to_string(),
        })?;
    let _ = stream.set_nodelay(true);
    let io = TokioIo::new(stream);
    let (sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|err| ClientError::Connect {
            url: cfg.base_url.clone(),
            reason: err.to_string(),
        })?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(sender)
}

fn full_path(cfg: &CliConfig, path: &str) -> String {
    if cfg.base_path.is_empty() {
        path.to_string()
    } else {
        format!("{}{}", cfg.base_path, path)
    }
}

fn build_request(
    cfg: &CliConfig,
    method: Method,
    target: &str,
    body: Option<Value>,
    send_auth: bool,
    accept: &str,
    extra_headers: &[(&str, &str)],
) -> Result<Request<Full<Bytes>>, ClientError> {
    let method_str = method.as_str().to_string();
    let host_header = format!("{}:{}", cfg.host, cfg.port);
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
        if let Some(token) = cfg.token() {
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
    for &(name, val) in extra_headers {
        let key = http::header::HeaderName::from_bytes(name.as_bytes()).map_err(|err| {
            ClientError::Protocol {
                method: method_str.clone(),
                path: target.to_string(),
                reason: format!("invalid header name '{name}': {err}"),
            }
        })?;
        let hv = HeaderValue::from_str(val).map_err(|err| ClientError::Protocol {
            method: method_str.clone(),
            path: target.to_string(),
            reason: format!("invalid header value for '{name}': {err}"),
        })?;
        headers.insert(key, hv);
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

pub fn ensure_request_id(payload: &mut Value, explicit: Option<&str>) {
    if let Some(obj) = payload.as_object_mut() {
        if let Some(id) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("request_id".to_string(), Value::String(id.to_string()));
            return;
        }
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

/// Percent-encode one URL path segment or query value per RFC 3986 unreserved
/// characters so untrusted input can never inject `/`, `?`, `&`, or `#`.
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

/// Append URL-encoded query parameters to `path`.
pub fn with_query(path: &str, params: &[(&str, String)]) -> String {
    if params.is_empty() {
        return path.to_string();
    }
    let sep = if path.contains('?') { '&' } else { '?' };
    let encoded = params
        .iter()
        .map(|(k, v)| format!("{}={}", encode_segment(k), encode_segment(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{path}{sep}{encoded}")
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

    /// A daemon that takes `delay` to answer every request.
    async fn slow_daemon(delay: Duration) -> DaemonClient {
        use axum::routing::{get, post};
        let answer = move || async move {
            tokio::time::sleep(delay).await;
            axum::Json(json!({ "id": "11111111-1111-1111-1111-111111111111", "status": "idle" }))
        };
        let app = axum::Router::new()
            .route("/sessions", post(answer))
            .route("/sessions/{id}", get(answer))
            .route("/sessions/{id}/resume", post(answer));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let env = crate::config::EnvLookup::from_pairs(std::iter::empty::<(&str, &str)>());
        let cfg = CliConfig::resolve(Some(url.as_str()), Some("t"), None, &env, true).unwrap();
        DaemonClient::new(cfg)
    }

    #[tokio::test]
    async fn starting_a_chat_gets_a_longer_limit_than_an_ordinary_request() {
        let chat = "11111111-1111-1111-1111-111111111111";
        let mut client = slow_daemon(Duration::from_millis(600)).await;
        client.timeouts = Timeouts {
            request: Duration::from_millis(150),
            chat_start: Duration::from_secs(20),
            ..Timeouts::default()
        };

        // Both ways of starting a chat's App wait out a slow start.
        client
            .create_chat(json!({ "harness": "codex" }))
            .await
            .expect("create waits for a slow start");
        client
            .resume_chat(chat, None)
            .await
            .expect("resume waits for a slow start");

        // An ordinary request keeps the ordinary limit.
        let ordinary = client.get_chat(chat).await;
        assert!(
            matches!(ordinary, Err(ClientError::Timeout { .. })),
            "{ordinary:?}"
        );
    }

    #[test]
    fn the_chat_start_limit_outlasts_an_apps_own_start_limits() {
        // An App's start is up to two calls of 60 seconds each (Codex:
        // `initialize`, then `thread/start`). Giving up at the same moment
        // the daemon would answer abandons exactly the slow starts.
        let limits = Timeouts::default();
        assert_eq!(limits.request, Duration::from_secs(60));
        assert!(
            limits.chat_start > Duration::from_secs(120),
            "{:?}",
            limits.chat_start
        );
    }

    #[test]
    fn encode_segment_and_query_escape_separators() {
        assert_eq!(encode_segment("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(
            encode_segment("../evil?x=1#frag"),
            "..%2Fevil%3Fx%3D1%23frag"
        );
        assert_eq!(
            with_query(
                "/github/issues",
                &[("repo", "a/b".into()), ("limit", "5".into())]
            ),
            "/github/issues?repo=a%2Fb&limit=5"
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
