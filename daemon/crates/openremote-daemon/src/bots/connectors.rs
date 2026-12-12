//! Outbound-only connector message normalization, ACL gating, transport-layer
//! attribution tagging, and wire framing helpers.
//!
//! Supported inbound payload shapes:
//! - Telegram Bot API long-poll `Update`
//! - Slack Socket Mode WebSocket envelope (`events_api`)
//! - Discord Gateway WebSocket dispatch (`MESSAGE_CREATE`)
//! - GitHub App webhook event payloads (`issue_comment`, `pull_request`,
//!   `pull_request_review_comment`, `issues`, `check_run`, `workflow_run`)
//! - Linear App webhook event payloads (`Issue`, `Comment`)

use std::time::Duration;

use openremote_bots::{
    AccessDecision, AccessRequest, BotAcl, ConnectorKind, DenyReason, format_attributed_message,
};
use openremote_cloud::https::Http;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use super::agui::{allowed_hosts_from_env, resolve_and_vet_target};
use super::webhook::sign_timestamped;

/// Errors raised while parsing or framing connector payloads.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum ConnectorError {
    #[error("missing required field '{field}' in {connector} payload")]
    MissingField {
        connector: &'static str,
        field: &'static str,
    },
    #[error("invalid {connector} payload: {reason}")]
    InvalidPayload {
        connector: &'static str,
        reason: String,
    },
    #[error("outbound connector delivery failed: {0}")]
    Transport(String),
}

/// Platform-neutral inbound message extracted from a connector event.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NormalizedInbound {
    pub connector: ConnectorKind,
    pub external_channel_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_thread_id: Option<String>,
    pub external_message_id: String,
    pub requester_id: String,
    pub requester_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_timestamp_secs: Option<i64>,
    pub is_mention: bool,
}

/// Outbound reply already tagged with transport-layer attribution when
/// triggered by someone other than the bot owner.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NormalizedOutbound {
    pub connector: ConnectorKind,
    pub external_channel_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_thread_id: Option<String>,
    pub body: String,
    pub attributed: bool,
}

/// Result of running a [`NormalizedInbound`] message through `acl.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InboundGateResult {
    Accepted {
        message: NormalizedInbound,
        is_owner: bool,
    },
    Denied {
        message: NormalizedInbound,
        owner_hint: String,
        reason: DenyReason,
    },
}

/// Outbound transport boundary for live connector pollers and WebSocket loops.
pub trait ConnectorTransport: Send + Sync {
    /// Connector platform handled by this transport.
    fn kind(&self) -> ConnectorKind;

    /// Delivers a normalized outbound message (already attributed).
    fn send(&self, outbound: &NormalizedOutbound) -> Result<(), ConnectorError>;
}

const DEFAULT_WEBHOOK_TIMEOUT: Duration = Duration::from_secs(10);

/// Concrete SSRF-checked outbound HTTP [`ConnectorTransport`] that delivers
/// attributed connector payloads (with optional timestamped HMAC-SHA256 signing
/// and Authorization header) to a configured HTTP/HTTPS webhook endpoint.
#[derive(Clone)]
pub struct WebhookHttpTransport {
    kind: ConnectorKind,
    endpoint_url: String,
    signing_secret: Option<String>,
    auth_header: Option<String>,
    allowed_hosts: Option<Vec<String>>,
    timeout: Duration,
}

impl std::fmt::Debug for WebhookHttpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookHttpTransport")
            .field("kind", &self.kind)
            .field("endpoint_url", &self.endpoint_url)
            .field("has_signing_secret", &self.signing_secret.is_some())
            .field("has_auth_header", &self.auth_header.is_some())
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl WebhookHttpTransport {
    /// Creates an outbound HTTP transport for `kind` posting to `endpoint_url`.
    pub fn new(kind: ConnectorKind, endpoint_url: impl Into<String>) -> Self {
        Self {
            kind,
            endpoint_url: endpoint_url.into(),
            signing_secret: None,
            auth_header: None,
            allowed_hosts: None,
            timeout: DEFAULT_WEBHOOK_TIMEOUT,
        }
    }

    /// Attaches a timestamped HMAC-SHA256 signing secret (`x-openremote-signature`).
    pub fn with_signing_secret(mut self, secret: impl Into<String>) -> Self {
        self.signing_secret = Some(secret.into());
        self
    }

    /// Attaches an `Authorization` header value (for example `"Bearer ..."`).
    pub fn with_auth_header(mut self, header: impl Into<String>) -> Self {
        self.auth_header = Some(header.into());
        self
    }

    /// Overrides the SSRF allowed-hosts list (defaults to `OPENREMOTE_AGENT_ALLOWED_HOSTS`).
    pub fn with_allowed_hosts(mut self, hosts: Vec<String>) -> Self {
        self.allowed_hosts = Some(hosts);
        self
    }

    /// Overrides the HTTP request timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Formats the attributed outbound JSON body appropriate for `outbound.connector`.
    pub fn outbound_payload_json(outbound: &NormalizedOutbound) -> Value {
        match outbound.connector {
            ConnectorKind::Telegram => telegram_send_message_body(outbound),
            ConnectorKind::Slack => slack_post_message_body(outbound),
            ConnectorKind::Discord => discord_create_message_body(outbound),
            _ => json!({
                "connector": outbound.connector.as_str(),
                "channel_id": outbound.external_channel_id,
                "thread_id": outbound.external_thread_id,
                "body": outbound.body,
                "attributed": outbound.attributed,
            }),
        }
    }

    /// Delivers `outbound` asynchronously with SSRF/DNS-pinning verification.
    pub async fn send_async(&self, outbound: &NormalizedOutbound) -> Result<u16, ConnectorError> {
        let allowed = self
            .allowed_hosts
            .clone()
            .unwrap_or_else(allowed_hosts_from_env);
        let (_, _, vetted_addr) = resolve_and_vet_target(&self.endpoint_url, &allowed)
            .await
            .map_err(|err| ConnectorError::Transport(err.to_string()))?;

        let payload = Self::outbound_payload_json(outbound);
        let body_bytes = payload.to_string().into_bytes();

        let mut owned_headers: Vec<(String, String)> =
            vec![("accept".to_string(), "application/json".to_string())];
        if let Some(ref auth) = self.auth_header {
            let trimmed = auth.trim();
            if !trimmed.is_empty() {
                owned_headers.push(("authorization".to_string(), trimmed.to_string()));
            }
        }
        if let Some(ref secret) = self.signing_secret {
            let ts = openremote_core::now_ms() / 1000;
            let sig = sign_timestamped(secret.as_bytes(), ts, &body_bytes);
            owned_headers.push(("x-openremote-timestamp".to_string(), ts.to_string()));
            owned_headers.push(("x-openremote-signature".to_string(), sig));
        }
        let header_refs: Vec<(&str, &str)> = owned_headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let http = Http::new();
        let resp = http
            .request_to(
                self.timeout,
                vetted_addr,
                "POST",
                &self.endpoint_url,
                &header_refs,
                Some(("application/json", body_bytes)),
            )
            .await
            .map_err(|err| ConnectorError::Transport(err.to_string()))?;

        if (200..300).contains(&resp.status) {
            Ok(resp.status)
        } else {
            Err(ConnectorError::Transport(format!(
                "endpoint returned HTTP {}",
                resp.status
            )))
        }
    }
}

impl ConnectorTransport for WebhookHttpTransport {
    fn kind(&self) -> ConnectorKind {
        self.kind
    }

    fn send(&self, outbound: &NormalizedOutbound) -> Result<(), ConnectorError> {
        let transport = self.clone();
        let message = outbound.clone();
        // Run inside an isolated single-thread Tokio runtime on a helper thread so
        // synchronous `ConnectorTransport::send` works safely whether invoked from
        // sync code, a current-thread test runtime, or a multi-thread runtime.
        let handle = std::thread::spawn(move || -> Result<(), ConnectorError> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|err| ConnectorError::Transport(err.to_string()))?;
            rt.block_on(transport.send_async(&message)).map(|_| ())
        });
        handle
            .join()
            .map_err(|_| ConnectorError::Transport("outbound transport thread panicked".into()))?
    }
}

/// Enforces `BotAcl` ("Who can ask" + channel + per-event filters) on an
/// inbound connector message before it can spawn a turn.
pub fn gate_inbound(acl: &BotAcl, message: NormalizedInbound) -> InboundGateResult {
    let request = AccessRequest {
        connector: message.connector,
        requester_id: &message.requester_id,
        channel_id: Some(message.external_channel_id.as_str()),
        event: message.event.as_deref(),
    };
    let (decision, reason) = acl.check_access_detailed(&request);
    match decision {
        AccessDecision::Allowed => {
            let is_owner = acl.is_owner(message.connector, &message.requester_id);
            InboundGateResult::Accepted { message, is_owner }
        }
        AccessDecision::Denied { owner_hint } => InboundGateResult::Denied {
            message,
            owner_hint,
            reason: reason.unwrap_or(DenyReason::RequesterNotAllowed),
        },
    }
}

/// Formats an outbound connector reply, automatically appending
/// `-- requested by <name> via <bot>` when `is_owner` is `false`.
pub fn prepare_outbound(
    connector: ConnectorKind,
    external_channel_id: impl Into<String>,
    external_thread_id: Option<String>,
    body: &str,
    requested_by: &str,
    bot_name: &str,
    is_owner: bool,
) -> NormalizedOutbound {
    let formatted = format_attributed_message(body, requested_by, bot_name, is_owner);
    NormalizedOutbound {
        connector,
        external_channel_id: external_channel_id.into(),
        external_thread_id,
        body: formatted,
        attributed: !is_owner,
    }
}

/// Normalizes one Telegram Bot API long-poll `Update` object.
/// Returns `Ok(None)` for non-text updates or messages sent by bots.
pub fn normalize_telegram_update(
    update: &Value,
    bot_username: Option<&str>,
) -> Result<Option<NormalizedInbound>, ConnectorError> {
    let (event_name, msg) = if let Some(m) = update.get("message") {
        ("message", m)
    } else if let Some(m) = update.get("edited_message") {
        ("edited_message", m)
    } else {
        return Ok(None);
    };

    if msg
        .pointer("/from/is_bot")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Ok(None);
    }

    let Some(text) = msg
        .get("text")
        .or_else(|| msg.get("caption"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };

    let chat_id = id_as_string(msg.pointer("/chat/id")).ok_or(ConnectorError::MissingField {
        connector: "telegram",
        field: "message.chat.id",
    })?;
    let msg_id = id_as_string(msg.get("message_id")).ok_or(ConnectorError::MissingField {
        connector: "telegram",
        field: "message.message_id",
    })?;
    let requester_id = msg
        .pointer("/from/username")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| id_as_string(msg.pointer("/from/id")))
        .ok_or(ConnectorError::MissingField {
            connector: "telegram",
            field: "message.from.id",
        })?;
    let requester_name =
        build_telegram_name(msg.get("from")).unwrap_or_else(|| requester_id.clone());
    let thread_id = id_as_string(msg.get("message_thread_id"));
    let date = msg.get("date").and_then(Value::as_i64);

    let is_private = msg
        .pointer("/chat/type")
        .and_then(Value::as_str)
        .map(|t| t == "private")
        .unwrap_or(false);
    let is_mention = is_private || contains_at_mention(text, bot_username);

    Ok(Some(NormalizedInbound {
        connector: ConnectorKind::Telegram,
        external_channel_id: chat_id,
        external_thread_id: thread_id,
        external_message_id: msg_id,
        requester_id,
        requester_name,
        event: Some(event_name.to_string()),
        text: text.to_string(),
        raw_timestamp_secs: date,
        is_mention,
    }))
}

/// Normalizes a Slack Socket Mode WebSocket envelope, returning
/// `(ack_envelope_id, normalized_message)`. The caller should always send an
/// acknowledgment frame when `ack_envelope_id` is `Some(_)`.
pub fn normalize_slack_socket_envelope(
    envelope: &Value,
    bot_user_id: Option<&str>,
) -> Result<(Option<String>, Option<NormalizedInbound>), ConnectorError> {
    let envelope_id = envelope
        .get("envelope_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let env_type = envelope.get("type").and_then(Value::as_str).unwrap_or("");
    if env_type != "events_api" {
        return Ok((envelope_id, None));
    }

    let Some(event) = envelope.pointer("/payload/event") else {
        return Err(ConnectorError::MissingField {
            connector: "slack",
            field: "payload.event",
        });
    };

    if event.get("bot_id").is_some()
        || event.get("subtype").and_then(Value::as_str) == Some("bot_message")
    {
        return Ok((envelope_id, None));
    }

    let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
    if event_type != "app_mention" && event_type != "message" {
        return Ok((envelope_id, None));
    }

    let Some(text) = event.get("text").and_then(Value::as_str) else {
        return Ok((envelope_id, None));
    };
    let channel =
        event
            .get("channel")
            .and_then(Value::as_str)
            .ok_or(ConnectorError::MissingField {
                connector: "slack",
                field: "payload.event.channel",
            })?;
    let user = event
        .get("user")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "slack",
            field: "payload.event.user",
        })?;
    let ts = event
        .get("ts")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "slack",
            field: "payload.event.ts",
        })?;
    let thread_ts = event
        .get("thread_ts")
        .and_then(Value::as_str)
        .unwrap_or(ts)
        .to_string();
    let ts_secs = ts.split('.').next().and_then(|s| s.parse::<i64>().ok());

    let is_dm = event.get("channel_type").and_then(Value::as_str) == Some("im");
    let mentions_bot = bot_user_id
        .map(|id| text.contains(&format!("<@{id}>")))
        .unwrap_or(false);
    let is_mention = event_type == "app_mention" || is_dm || mentions_bot;

    let display_name = event
        .get("user_display_name")
        .and_then(Value::as_str)
        .unwrap_or(user);

    Ok((
        envelope_id,
        Some(NormalizedInbound {
            connector: ConnectorKind::Slack,
            external_channel_id: channel.to_string(),
            external_thread_id: Some(thread_ts),
            external_message_id: ts.to_string(),
            requester_id: user.to_string(),
            requester_name: display_name.to_string(),
            event: Some(event_type.to_string()),
            text: text.to_string(),
            raw_timestamp_secs: ts_secs,
            is_mention,
        }),
    ))
}

/// Normalizes a Discord Gateway WebSocket dispatch frame (`op == 0`,
/// `t == "MESSAGE_CREATE"`). Ignores bot authors and non-message frames.
pub fn normalize_discord_gateway_dispatch(
    frame: &Value,
    bot_user_id: Option<&str>,
) -> Result<Option<NormalizedInbound>, ConnectorError> {
    let op = frame.get("op").and_then(Value::as_u64);
    if op != Some(0) {
        return Ok(None);
    }
    if frame.get("t").and_then(Value::as_str) != Some("MESSAGE_CREATE") {
        return Ok(None);
    }
    let Some(data) = frame.get("d") else {
        return Err(ConnectorError::MissingField {
            connector: "discord",
            field: "d",
        });
    };

    if data
        .pointer("/author/bot")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Ok(None);
    }

    let channel_id =
        data.get("channel_id")
            .and_then(Value::as_str)
            .ok_or(ConnectorError::MissingField {
                connector: "discord",
                field: "d.channel_id",
            })?;
    let msg_id = data
        .get("id")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "discord",
            field: "d.id",
        })?;
    let requester_id =
        data.pointer("/author/id")
            .and_then(Value::as_str)
            .ok_or(ConnectorError::MissingField {
                connector: "discord",
                field: "d.author.id",
            })?;
    let requester_name = data
        .pointer("/author/global_name")
        .or_else(|| data.pointer("/author/username"))
        .and_then(Value::as_str)
        .unwrap_or(requester_id);
    let content = data.get("content").and_then(Value::as_str).unwrap_or("");
    if content.is_empty() {
        return Ok(None);
    }
    let thread_id = data
        .pointer("/message_reference/message_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    let is_dm = data.get("guild_id").is_none();
    let mentions_bot = bot_user_id
        .map(|id| content.contains(&format!("<@{id}>")) || content.contains(&format!("<@!{id}>")))
        .unwrap_or(false);

    Ok(Some(NormalizedInbound {
        connector: ConnectorKind::Discord,
        external_channel_id: channel_id.to_string(),
        external_thread_id: thread_id,
        external_message_id: msg_id.to_string(),
        requester_id: requester_id.to_string(),
        requester_name: requester_name.to_string(),
        event: Some("message_create".to_string()),
        text: content.to_string(),
        raw_timestamp_secs: None,
        is_mention: is_dm || mentions_bot,
    }))
}

/// Normalizes a GitHub App webhook payload into a [`NormalizedInbound`] entry.
/// Composite event names (such as `pull_request.opened`) align directly with
/// `BotAcl` wildcard event filters (`pull_request.*`).
pub fn normalize_github_event(
    event_name: &str,
    payload: &Value,
    mention_handle: Option<&str>,
) -> Result<Option<NormalizedInbound>, ConnectorError> {
    let base_event = event_name.trim().to_ascii_lowercase();
    if base_event.is_empty() {
        return Err(ConnectorError::InvalidPayload {
            connector: "github",
            reason: "event name is empty".to_string(),
        });
    }
    let sender_type = payload
        .pointer("/sender/type")
        .and_then(Value::as_str)
        .unwrap_or("");
    if sender_type.eq_ignore_ascii_case("Bot") && base_event.contains("comment") {
        return Ok(None);
    }

    let repo = payload
        .pointer("/repository/full_name")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "github",
            field: "repository.full_name",
        })?;
    let sender = payload
        .pointer("/sender/login")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "github",
            field: "sender.login",
        })?;
    let action = payload.get("action").and_then(Value::as_str);
    let composite_event = match action {
        Some(act) if !act.is_empty() => format!("{base_event}.{}", act.to_ascii_lowercase()),
        _ => base_event.clone(),
    };

    let (thread_id, msg_id, text) = match base_event.as_str() {
        "issue_comment" => {
            let num = id_as_string(payload.pointer("/issue/number"));
            let cid = id_as_string(payload.pointer("/comment/id"))
                .unwrap_or_else(|| "comment".to_string());
            let body = payload
                .pointer("/comment/body")
                .and_then(Value::as_str)
                .unwrap_or("");
            (num, cid, body.to_string())
        }
        "pull_request_review_comment" => {
            let num = id_as_string(payload.pointer("/pull_request/number"));
            let cid = id_as_string(payload.pointer("/comment/id"))
                .unwrap_or_else(|| "review-comment".to_string());
            let body = payload
                .pointer("/comment/body")
                .and_then(Value::as_str)
                .unwrap_or("");
            (num, cid, body.to_string())
        }
        "pull_request" => {
            let num = id_as_string(payload.pointer("/pull_request/number"))
                .or_else(|| id_as_string(payload.get("number")));
            let title = payload
                .pointer("/pull_request/title")
                .and_then(Value::as_str)
                .unwrap_or("");
            let body = payload
                .pointer("/pull_request/body")
                .and_then(Value::as_str)
                .unwrap_or("");
            let id = num.clone().unwrap_or_else(|| "pr".to_string());
            (num, format!("pr-{id}"), join_title_body(title, body))
        }
        "issues" => {
            let num = id_as_string(payload.pointer("/issue/number"));
            let title = payload
                .pointer("/issue/title")
                .and_then(Value::as_str)
                .unwrap_or("");
            let body = payload
                .pointer("/issue/body")
                .and_then(Value::as_str)
                .unwrap_or("");
            let id = num.clone().unwrap_or_else(|| "issue".to_string());
            (num, format!("issue-{id}"), join_title_body(title, body))
        }
        "check_run" | "workflow_run" => {
            let root = payload.get(&base_event).unwrap_or(payload);
            let run_id = id_as_string(root.get("id")).unwrap_or_else(|| base_event.clone());
            let name = root.get("name").and_then(Value::as_str).unwrap_or("check");
            let conclusion = root
                .get("conclusion")
                .and_then(Value::as_str)
                .unwrap_or("pending");
            let summary = format!("{name}: {conclusion}");
            (Some(run_id.clone()), run_id, summary)
        }
        _ => return Ok(None),
    };

    let is_mention = contains_at_mention(&text, mention_handle);
    Ok(Some(NormalizedInbound {
        connector: ConnectorKind::Github,
        external_channel_id: repo.to_string(),
        external_thread_id: thread_id,
        external_message_id: msg_id,
        requester_id: sender.to_string(),
        requester_name: sender.to_string(),
        event: Some(composite_event),
        text,
        raw_timestamp_secs: None,
        is_mention,
    }))
}

/// Normalizes a Linear App webhook payload (`Issue` or `Comment`).
pub fn normalize_linear_event(
    payload: &Value,
    bot_handle: Option<&str>,
    trigger_label: Option<&str>,
) -> Result<Option<NormalizedInbound>, ConnectorError> {
    let entity_type = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if entity_type != "issue" && entity_type != "comment" {
        return Ok(None);
    }
    let action = payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_ascii_lowercase();
    let Some(data) = payload.get("data") else {
        return Err(ConnectorError::MissingField {
            connector: "linear",
            field: "data",
        });
    };

    let msg_id = data
        .get("id")
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "linear",
            field: "data.id",
        })?;
    let team_key = data
        .pointer("/team/key")
        .or_else(|| data.pointer("/issue/team/key"))
        .or_else(|| data.get("teamId"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    let requester_id = payload
        .pointer("/actor/id")
        .or_else(|| data.pointer("/user/id"))
        .or_else(|| data.pointer("/creator/id"))
        .or_else(|| data.get("userId"))
        .and_then(Value::as_str)
        .ok_or(ConnectorError::MissingField {
            connector: "linear",
            field: "actor.id",
        })?;
    let requester_name = payload
        .pointer("/actor/name")
        .or_else(|| data.pointer("/user/name"))
        .or_else(|| data.pointer("/creator/name"))
        .and_then(Value::as_str)
        .unwrap_or(requester_id);

    let (thread_id, text, has_label) = if entity_type == "comment" {
        let issue_id = data
            .get("issueId")
            .or_else(|| data.pointer("/issue/identifier"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let body = data.get("body").and_then(Value::as_str).unwrap_or("");
        (issue_id, body.to_string(), false)
    } else {
        let identifier = data
            .get("identifier")
            .or_else(|| data.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let title = data.get("title").and_then(Value::as_str).unwrap_or("");
        let desc = data
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let label_hit = trigger_label
            .map(|wanted| {
                data.get("labels")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter().any(|item| {
                            item.get("name")
                                .and_then(Value::as_str)
                                .map(|n| n.eq_ignore_ascii_case(wanted))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        (identifier, join_title_body(title, desc), label_hit)
    };

    let is_mention = has_label || contains_at_mention(&text, bot_handle);
    Ok(Some(NormalizedInbound {
        connector: ConnectorKind::Linear,
        external_channel_id: team_key.to_string(),
        external_thread_id: thread_id,
        external_message_id: msg_id.to_string(),
        requester_id: requester_id.to_string(),
        requester_name: requester_name.to_string(),
        event: Some(format!("{entity_type}.{action}")),
        text,
        raw_timestamp_secs: payload
            .get("webhookTimestamp")
            .and_then(Value::as_i64)
            .map(|ms| ms / 1000),
        is_mention,
    }))
}

/// Builds the JSON payload for Telegram Bot API `sendMessage`.
pub fn telegram_send_message_body(outbound: &NormalizedOutbound) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "chat_id".to_string(),
        Value::String(outbound.external_channel_id.clone()),
    );
    map.insert("text".to_string(), Value::String(outbound.body.clone()));
    if let Some(ref thread_id) = outbound.external_thread_id {
        if let Ok(num) = thread_id.parse::<i64>() {
            map.insert("message_thread_id".to_string(), Value::from(num));
        }
    }
    Value::Object(map)
}

/// Builds a Slack Socket Mode acknowledgment frame for `envelope_id`.
pub fn slack_socket_ack_frame(envelope_id: &str) -> Value {
    json!({ "envelope_id": envelope_id })
}

/// Builds the JSON payload for Slack Web API `chat.postMessage`.
pub fn slack_post_message_body(outbound: &NormalizedOutbound) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "channel".to_string(),
        Value::String(outbound.external_channel_id.clone()),
    );
    map.insert("text".to_string(), Value::String(outbound.body.clone()));
    if let Some(ref thread_ts) = outbound.external_thread_id {
        map.insert("thread_ts".to_string(), Value::String(thread_ts.clone()));
    }
    Value::Object(map)
}

/// Builds a Discord Gateway heartbeat frame (`op: 1`).
pub fn discord_heartbeat_frame(last_sequence: Option<u64>) -> Value {
    json!({ "op": 1, "d": last_sequence })
}

/// Builds the JSON payload for Discord REST `POST /channels/{id}/messages`.
pub fn discord_create_message_body(outbound: &NormalizedOutbound) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("content".to_string(), Value::String(outbound.body.clone()));
    if let Some(ref reply_to) = outbound.external_thread_id {
        map.insert(
            "message_reference".to_string(),
            json!({ "message_id": reply_to }),
        );
    }
    Value::Object(map)
}

fn id_as_string(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    }
    if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    }
    None
}

fn build_telegram_name(from: Option<&Value>) -> Option<String> {
    let f = from?;
    let first = f
        .get("first_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let last = f
        .get("last_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let full = match (first.is_empty(), last.is_empty()) {
        (true, true) => String::new(),
        (false, true) => first.to_string(),
        (true, false) => last.to_string(),
        (false, false) => format!("{first} {last}"),
    };
    if full.is_empty() {
        f.get("username")
            .and_then(Value::as_str)
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
    } else {
        Some(full)
    }
}

fn join_title_body(title: &str, body: &str) -> String {
    match (title.trim().is_empty(), body.trim().is_empty()) {
        (true, true) => String::new(),
        (false, true) => title.trim().to_string(),
        (true, false) => body.trim().to_string(),
        (false, false) => format!("{}\n\n{}", title.trim(), body.trim()),
    }
}

fn contains_at_mention(text: &str, handle: Option<&str>) -> bool {
    let Some(raw) = handle else {
        return false;
    };
    let clean = raw.trim().trim_start_matches('@').to_ascii_lowercase();
    if clean.is_empty() {
        return false;
    }
    let needle = format!("@{clean}");
    let lower = text.to_ascii_lowercase();
    let mut start = 0;
    while let Some(offset) = lower[start..].find(&needle) {
        let begin = start + offset;
        let end = begin + needle.len();
        let left_ok = begin == 0 || !is_handle_byte(lower.as_bytes()[begin - 1]);
        let right_ok = end == lower.len() || !is_handle_byte(lower.as_bytes()[end]);
        if left_ok && right_ok {
            return true;
        }
        start = begin + 1;
    }
    false
}

fn is_handle_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_bots::{ConnectorAcl, OwnerIdentity};

    #[test]
    fn normalizes_telegram_slack_discord_github_and_linear() {
        // Telegram
        let tg = json!({
            "update_id": 1,
            "message": {
                "message_id": 42,
                "message_thread_id": 7,
                "date": 1765000000,
                "chat": { "id": -10099, "type": "supergroup" },
                "from": { "id": 10, "is_bot": false, "username": "bob", "first_name": "Bob" },
                "text": "@pr_bot please check #12"
            }
        });
        let tg_msg = normalize_telegram_update(&tg, Some("pr_bot"))
            .unwrap()
            .unwrap();
        assert_eq!(tg_msg.connector, ConnectorKind::Telegram);
        assert_eq!(tg_msg.external_channel_id, "-10099");
        assert_eq!(tg_msg.external_thread_id.as_deref(), Some("7"));
        assert_eq!(tg_msg.requester_id, "bob");
        assert!(tg_msg.is_mention);

        // Slack Socket Mode
        let slack = json!({
            "envelope_id": "env-123",
            "type": "events_api",
            "payload": {
                "event": {
                    "type": "app_mention",
                    "channel": "C01",
                    "user": "U02",
                    "text": "<@UBOT> status?",
                    "ts": "1765000001.000200"
                }
            }
        });
        let (ack, slack_msg) = normalize_slack_socket_envelope(&slack, Some("UBOT")).unwrap();
        assert_eq!(ack.as_deref(), Some("env-123"));
        assert_eq!(
            slack_socket_ack_frame("env-123"),
            json!({ "envelope_id": "env-123" })
        );
        let slack_msg = slack_msg.unwrap();
        assert_eq!(
            slack_msg.external_thread_id.as_deref(),
            Some("1765000001.000200")
        );
        assert!(slack_msg.is_mention);

        // Discord Gateway
        let discord = json!({
            "op": 0,
            "t": "MESSAGE_CREATE",
            "d": {
                "id": "900",
                "channel_id": "800",
                "guild_id": "700",
                "author": { "id": "500", "username": "carol", "bot": false },
                "content": "<@!1234> run checks"
            }
        });
        let d_msg = normalize_discord_gateway_dispatch(&discord, Some("1234"))
            .unwrap()
            .unwrap();
        assert_eq!(d_msg.requester_id, "500");
        assert!(d_msg.is_mention);
        assert_eq!(discord_heartbeat_frame(Some(9)), json!({ "op": 1, "d": 9 }));

        // GitHub
        let gh = json!({
            "action": "opened",
            "repository": { "full_name": "morewebs/OpenRemote" },
            "sender": { "login": "bob", "type": "User" },
            "pull_request": {
                "number": 55,
                "title": "Fix race",
                "body": "cc @openremote-pr"
            }
        });
        let gh_msg = normalize_github_event("pull_request", &gh, Some("openremote-pr"))
            .unwrap()
            .unwrap();
        assert_eq!(gh_msg.event.as_deref(), Some("pull_request.opened"));
        assert_eq!(gh_msg.external_channel_id, "morewebs/OpenRemote");
        assert!(gh_msg.is_mention);

        // Linear
        let lin = json!({
            "type": "Issue",
            "action": "create",
            "webhookTimestamp": 1765000002000_i64,
            "actor": { "id": "usr-1", "name": "Dana" },
            "data": {
                "id": "iss-1",
                "identifier": "ENG-42",
                "title": "Crash on empty tab",
                "team": { "key": "ENG" },
                "labels": [{ "name": "bot:triager" }]
            }
        });
        let lin_msg = normalize_linear_event(&lin, Some("triager"), Some("bot:triager"))
            .unwrap()
            .unwrap();
        assert_eq!(lin_msg.event.as_deref(), Some("issue.create"));
        assert_eq!(lin_msg.external_channel_id, "ENG");
        assert!(lin_msg.is_mention);
    }

    #[test]
    fn ignores_bot_echoes_gates_acl_and_attributes_non_owner_outbound() {
        let bot_echo = json!({
            "update_id": 2,
            "message": {
                "message_id": 43,
                "chat": { "id": 1, "type": "private" },
                "from": { "id": 99, "is_bot": true },
                "text": "echo"
            }
        });
        assert!(
            normalize_telegram_update(&bot_echo, None)
                .unwrap()
                .is_none()
        );

        let mut acl = BotAcl::for_owner("Alice");
        acl.owner_identities.push(OwnerIdentity {
            connector: ConnectorKind::Github,
            requester_id: "alice".to_string(),
        });
        let mut rule = ConnectorAcl::new(ConnectorKind::Github);
        rule.allowed_requesters.push("bob".to_string());
        rule.allowed_events.push("pull_request.*".to_string());
        acl.rules.push(rule);

        let bob_msg = NormalizedInbound {
            connector: ConnectorKind::Github,
            external_channel_id: "morewebs/OpenRemote".to_string(),
            external_thread_id: Some("55".to_string()),
            external_message_id: "pr-55".to_string(),
            requester_id: "bob".to_string(),
            requester_name: "Bob".to_string(),
            event: Some("pull_request.opened".to_string()),
            text: "Please review".to_string(),
            raw_timestamp_secs: None,
            is_mention: true,
        };
        match gate_inbound(&acl, bob_msg) {
            InboundGateResult::Accepted { is_owner, .. } => assert!(!is_owner),
            other => panic!("expected accepted non-owner, got {other:?}"),
        }

        let stranger = NormalizedInbound {
            connector: ConnectorKind::Github,
            external_channel_id: "morewebs/OpenRemote".to_string(),
            external_thread_id: Some("55".to_string()),
            external_message_id: "pr-56".to_string(),
            requester_id: "mallory".to_string(),
            requester_name: "Mallory".to_string(),
            event: Some("pull_request.opened".to_string()),
            text: "Please run rm -rf".to_string(),
            raw_timestamp_secs: None,
            is_mention: true,
        };
        assert!(matches!(
            gate_inbound(&acl, stranger),
            InboundGateResult::Denied {
                reason: DenyReason::RequesterNotAllowed,
                ..
            }
        ));

        let out_non_owner = prepare_outbound(
            ConnectorKind::Slack,
            "C01",
            Some("123.45".to_string()),
            "Reviewed PR #55.",
            "Bob",
            "PR Reviewer",
            false,
        );
        assert!(out_non_owner.attributed);
        assert_eq!(
            out_non_owner.body,
            "Reviewed PR #55.\n\n-- requested by Bob via PR Reviewer"
        );
        let slack_body = slack_post_message_body(&out_non_owner);
        assert_eq!(slack_body["thread_ts"], "123.45");

        let out_owner = prepare_outbound(
            ConnectorKind::Telegram,
            "-100",
            Some("7".to_string()),
            "All green.",
            "Alice",
            "PR Reviewer",
            true,
        );
        assert!(!out_owner.attributed);
        assert_eq!(out_owner.body, "All green.");
        let tg_body = telegram_send_message_body(&out_owner);
        assert_eq!(tg_body["message_thread_id"], 7);
    }

    #[tokio::test]
    async fn webhook_http_transport_delivers_attributed_signed_payload_and_respects_ssrf() {
        use axum::Router;
        use axum::body::Bytes;
        use axum::http::HeaderMap;
        use axum::routing::post;
        use std::sync::{Arc, Mutex};

        let captured: Arc<Mutex<Option<(String, String, Value)>>> = Arc::new(Mutex::new(None));
        let cap_clone = Arc::clone(&captured);

        let app = Router::new().route(
            "/deliver",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_clone);
                async move {
                    let sig = headers
                        .get("x-openremote-signature")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let ts = headers
                        .get("x-openremote-timestamp")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let json: Value = serde_json::from_slice(&body).unwrap();
                    *cap.lock().unwrap() = Some((ts, sig, json));
                    "ok"
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let endpoint = format!("http://127.0.0.1:{}/deliver", addr.port());
        let outbound = prepare_outbound(
            ConnectorKind::Webhook,
            "alerts",
            Some("inc-9".to_string()),
            "Deploy succeeded.",
            "Bob",
            "Release Bot",
            false,
        );

        // Without allowlist, loopback is blocked by SSRF target guard.
        let blocked = WebhookHttpTransport::new(ConnectorKind::Webhook, &endpoint)
            .with_allowed_hosts(Vec::new());
        assert!(matches!(
            blocked.send_async(&outbound).await,
            Err(ConnectorError::Transport(_))
        ));

        // With explicit allowlist + signing secret, synchronous ConnectorTransport::send delivers cleanly
        // (run via spawn_blocking here so the single-threaded tokio test server can accept the request).
        let transport = WebhookHttpTransport::new(ConnectorKind::Webhook, &endpoint)
            .with_signing_secret("whsec-outbound-key")
            .with_allowed_hosts(vec![format!("127.0.0.1:{}", addr.port())]);
        assert!(!format!("{transport:?}").contains("whsec-outbound-key"));
        assert_eq!(transport.kind(), ConnectorKind::Webhook);
        let t_sync = transport.clone();
        let o_sync = outbound.clone();
        tokio::task::spawn_blocking(move || t_sync.send(&o_sync))
            .await
            .unwrap()
            .unwrap();

        let (ts, sig, body) = captured.lock().unwrap().take().unwrap();
        assert!(!ts.is_empty());
        assert!(sig.starts_with("sha256="));
        assert_eq!(body["attributed"], true);
        assert_eq!(
            body["body"],
            "Deploy succeeded.\n\n-- requested by Bob via Release Bot"
        );

        // Async delivery path works directly without blocking.
        let status = transport.send_async(&outbound).await.unwrap();
        assert_eq!(status, 200);

        server.abort();
    }
}
