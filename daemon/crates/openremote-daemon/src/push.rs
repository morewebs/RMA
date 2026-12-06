//! Zero-knowledge E2EE push notification triggers, subscription storage, and
//! local-only configuration router.
//!
//! Security model:
//! - Preview payloads (chat title, tool name, concise summary) are encrypted
//!   on this machine with AES-256-GCM (`ring::aead`) using a random 96-bit
//!   nonce and AAD bound to `event_type` and `chat_id_hash` (SHA-256 of the
//!   chat id). Zero plaintext prompt, title, or code leaves this computer to a
//!   push relay.
//! - Device subscriptions are stored in an owner-only (`0600` on Unix) file at
//!   `<data_dir>/push-subscriptions.json`, capped in count, with strict HTTPS
//!   public-endpoint validation that blocks HTTP, loopback, link-local, and
//!   private network targets.
//! - The Axum router exposed by [`router`] is local console-only (never added
//!   to `PEER_ROUTES`).

use std::fmt;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{DefaultBodyLimit, Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use openremote_core::fsx;
use ring::aead;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

/// AES-256 key length in bytes.
pub const PUSH_KEY_LEN: usize = 32;

/// AES-GCM 96-bit nonce length in bytes.
pub const PUSH_NONCE_LEN: usize = 12;

/// Default turn duration threshold (15 seconds) before firing `TurnDone`.
pub const DEFAULT_TURN_DONE_DURATION_MS: u64 = 15_000;

/// Default user idle threshold (60 seconds) before firing `TurnDone`.
pub const DEFAULT_TURN_DONE_IDLE_MS: u64 = 60_000;

/// Maximum number of push subscriptions stored per daemon.
pub const MAX_PUSH_SUBSCRIPTIONS: usize = 64;

/// Maximum allowed push endpoint URL length.
pub const MAX_ENDPOINT_LEN: usize = 2048;

const MAX_BODY_BYTES: usize = 64 * 1024;
const SUBSCRIPTIONS_FILE: &str = "push-subscriptions.json";
const POLICY_FILE: &str = "push-policy.json";
const PUSH_KEY_FILE: &str = "push-key.bin";
const STORE_SCHEMA_VERSION: u32 = 1;

/// High-level event classes that may trigger a push notification.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushEventType {
    ApprovalNeeded,
    Question,
    TurnDone,
    AutomationFailed,
}

impl PushEventType {
    /// Stable lowercase tag bound into the AEAD associated data.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ApprovalNeeded => "approval_needed",
            Self::Question => "question",
            Self::TurnDone => "turn_done",
            Self::AutomationFailed => "automation_failed",
        }
    }
}

/// Sensitive preview metadata sealed inside `PushTriggerEnvelope` before it
/// ever touches a push relay.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PushPreviewPlaintext {
    pub chat_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    pub summary: String,
}

/// Opaque wire envelope handed to an external push relay. Contains zero
/// plaintext chat titles, prompts, tool inputs, or code snippets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PushTriggerEnvelope {
    pub device_tokens: Vec<String>,
    pub event_type: PushEventType,
    pub chat_id_hash: String,
    pub encrypted_preview_b64: String,
    pub nonce_b64: String,
}

/// Rules governing when a daemon event emits a push trigger.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PushTriggerPolicy {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub notify_approval_needed: bool,
    #[serde(default = "default_true")]
    pub notify_question: bool,
    #[serde(default = "default_true")]
    pub notify_automation_failed: bool,
    #[serde(default = "default_true")]
    pub notify_turn_done: bool,
    #[serde(default = "default_turn_done_duration_ms")]
    pub turn_done_min_duration_ms: u64,
    #[serde(default = "default_turn_done_idle_ms")]
    pub turn_done_min_idle_ms: u64,
}

impl Default for PushTriggerPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            notify_approval_needed: true,
            notify_question: true,
            notify_automation_failed: true,
            notify_turn_done: true,
            turn_done_min_duration_ms: DEFAULT_TURN_DONE_DURATION_MS,
            turn_done_min_idle_ms: DEFAULT_TURN_DONE_IDLE_MS,
        }
    }
}

impl PushTriggerPolicy {
    /// Returns true when a completed turn should trigger a push notification:
    /// enabled AND (`duration_ms > 15s` OR `idle_ms > 60s` by default).
    pub fn should_notify_turn_done(&self, duration_ms: u64, idle_ms: u64) -> bool {
        self.enabled
            && self.notify_turn_done
            && (duration_ms > self.turn_done_min_duration_ms
                || idle_ms > self.turn_done_min_idle_ms)
    }

    /// Evaluates whether `event_type` should trigger a push notification.
    /// `ApprovalNeeded`, `Question`, and `AutomationFailed` always notify when
    /// enabled regardless of turn duration or idle time.
    pub fn should_notify(&self, event_type: PushEventType, duration_ms: u64, idle_ms: u64) -> bool {
        if !self.enabled {
            return false;
        }
        match event_type {
            PushEventType::ApprovalNeeded => self.notify_approval_needed,
            PushEventType::Question => self.notify_question,
            PushEventType::AutomationFailed => self.notify_automation_failed,
            PushEventType::TurnDone => self.should_notify_turn_done(duration_ms, idle_ms),
        }
    }
}

/// Supported push delivery channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushPlatform {
    WebPush,
    Apns,
    Fcm,
}

/// Stored push subscription record (persisted owner-only on disk).
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PushSubscription {
    pub id: String,
    pub platform: PushPlatform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p256dh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    pub created_at: i64,
}

impl fmt::Debug for PushSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushSubscription")
            .field("id", &self.id)
            .field("platform", &self.platform)
            .field("label", &self.label)
            .field("endpoint", &self.endpoint)
            .field("has_device_token", &self.device_token.is_some())
            .field("has_p256dh", &self.p256dh.is_some())
            .field("has_auth", &self.auth.is_some())
            .field("created_at", &self.created_at)
            .finish()
    }
}

/// Safe public projection of [`PushSubscription`] returned over HTTP without
/// echoing the Web Push `auth` secret back to callers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PushSubscriptionView {
    pub id: String,
    pub platform: PushPlatform,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub endpoint: String,
    pub has_web_push_keys: bool,
    pub created_at: i64,
}

impl From<&PushSubscription> for PushSubscriptionView {
    fn from(sub: &PushSubscription) -> Self {
        Self {
            id: sub.id.clone(),
            platform: sub.platform,
            label: sub.label.clone(),
            endpoint: sub.endpoint.clone(),
            has_web_push_keys: sub.p256dh.is_some() && sub.auth.is_some(),
            created_at: sub.created_at,
        }
    }
}

/// Request payload for registering or updating a push subscription.
#[derive(Clone, Debug, Deserialize)]
pub struct RegisterSubscriptionRequest {
    pub platform: PushPlatform,
    #[serde(default)]
    pub label: Option<String>,
    pub endpoint: String,
    #[serde(default)]
    pub device_token: Option<String>,
    #[serde(default)]
    pub p256dh: Option<String>,
    #[serde(default)]
    pub auth: Option<String>,
}

/// Errors produced by push encryption, validation, or persistence.
#[derive(Debug, Error)]
pub enum PushError {
    #[error("invalid push endpoint: {0}")]
    InvalidEndpoint(String),
    #[error("invalid push subscription: {0}")]
    InvalidSubscription(String),
    #[error("push subscription limit reached (max {max})")]
    SubscriptionLimitReached { max: usize },
    #[error("push subscription not found: {0}")]
    NotFound(String),
    #[error("failed to generate cryptographic randomness")]
    RandomFailed,
    #[error("failed to encrypt push preview")]
    EncryptFailed,
    #[error("failed to decrypt push preview")]
    DecryptFailed,
    #[error("push store lock poisoned")]
    LockPoisoned,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Computes the deterministic lowercase hex SHA-256 hash of `chat_id`.
pub fn hash_chat_id(chat_id: &str) -> String {
    let digest = Sha256::digest(chat_id.as_bytes());
    hex_encode(&digest)
}

/// Generates a fresh random 256-bit AES-GCM key.
pub fn generate_push_key() -> Result<[u8; PUSH_KEY_LEN], PushError> {
    let rng = SystemRandom::new();
    let mut key = [0u8; PUSH_KEY_LEN];
    rng.fill(&mut key).map_err(|_| PushError::RandomFailed)?;
    Ok(key)
}

/// Encrypts `preview` with AES-256-GCM using a fresh random 96-bit nonce and
/// AAD bound to `(event_type, chat_id_hash)`.
pub fn encrypt_preview(
    key: &[u8; PUSH_KEY_LEN],
    device_tokens: Vec<String>,
    event_type: PushEventType,
    chat_id: &str,
    preview: &PushPreviewPlaintext,
) -> Result<PushTriggerEnvelope, PushError> {
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; PUSH_NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| PushError::RandomFailed)?;

    let chat_id_hash = hash_chat_id(chat_id);
    let aad_bytes = build_aad(event_type, &chat_id_hash);
    let mut in_out = serde_json::to_vec(preview)?;

    let unbound =
        aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| PushError::EncryptFailed)?;
    let sealing_key = aead::LessSafeKey::new(unbound);
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);
    sealing_key
        .seal_in_place_append_tag(nonce, aead::Aad::from(&aad_bytes), &mut in_out)
        .map_err(|_| PushError::EncryptFailed)?;

    Ok(PushTriggerEnvelope {
        device_tokens,
        event_type,
        chat_id_hash,
        encrypted_preview_b64: B64.encode(&in_out),
        nonce_b64: B64.encode(nonce_bytes),
    })
}

/// Decrypts and authenticates `envelope` using `key`, verifying AAD binding to
/// both `envelope.event_type` and `envelope.chat_id_hash`.
pub fn decrypt_preview(
    key: &[u8; PUSH_KEY_LEN],
    envelope: &PushTriggerEnvelope,
) -> Result<PushPreviewPlaintext, PushError> {
    let nonce_raw = B64
        .decode(envelope.nonce_b64.trim())
        .map_err(|_| PushError::DecryptFailed)?;
    let nonce_bytes: [u8; PUSH_NONCE_LEN] =
        nonce_raw.try_into().map_err(|_| PushError::DecryptFailed)?;

    let mut ciphertext = B64
        .decode(envelope.encrypted_preview_b64.trim())
        .map_err(|_| PushError::DecryptFailed)?;

    let aad_bytes = build_aad(envelope.event_type, &envelope.chat_id_hash);
    let unbound =
        aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| PushError::DecryptFailed)?;
    let opening_key = aead::LessSafeKey::new(unbound);
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);

    let plaintext = opening_key
        .open_in_place(nonce, aead::Aad::from(&aad_bytes), &mut ciphertext)
        .map_err(|_| PushError::DecryptFailed)?;

    serde_json::from_slice(plaintext).map_err(|_| PushError::DecryptFailed)
}

/// Strictly validates a push delivery endpoint URL:
/// - Requires `https://` scheme
/// - Rejects control characters, whitespace, embedded userinfo (`@`), and
///   oversized URLs
/// - Rejects loopback, private, link-local, CGNAT, multicast, unspecified IPs,
///   and local hostnames (`localhost`, `*.localhost`, `*.local`, `*.internal`)
pub fn validate_push_endpoint(endpoint: &str) -> Result<(), PushError> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ENDPOINT_LEN {
        return Err(PushError::InvalidEndpoint(format!(
            "endpoint must be 1..={MAX_ENDPOINT_LEN} characters"
        )));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(PushError::InvalidEndpoint(
            "endpoint cannot contain whitespace or control characters".to_string(),
        ));
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(PushError::InvalidEndpoint(
            "endpoint must use https://".to_string(),
        ));
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(PushError::InvalidEndpoint(
            "endpoint is missing a host".to_string(),
        ));
    }
    if authority.contains('@') {
        return Err(PushError::InvalidEndpoint(
            "endpoint cannot contain embedded credentials".to_string(),
        ));
    }

    let (host, port_str) = split_host_port(authority)?;
    if let Some(port_s) = port_str {
        let port: u16 = port_s
            .parse()
            .map_err(|_| PushError::InvalidEndpoint(format!("invalid port '{port_s}'")))?;
        if port == 0 {
            return Err(PushError::InvalidEndpoint(
                "port 0 is not permitted".to_string(),
            ));
        }
    }

    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower.is_empty() {
        return Err(PushError::InvalidEndpoint(
            "endpoint host is empty".to_string(),
        ));
    }

    // Reject single-label hostnames and local-network suffixes.
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".home.arpa")
    {
        return Err(PushError::InvalidEndpoint(
            "loopback and local-network push endpoints are rejected".to_string(),
        ));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(PushError::InvalidEndpoint(
                "private, loopback, or non-routable IP push endpoints are rejected".to_string(),
            ));
        }
        return Ok(());
    }

    // Reject single-label hostnames, oversized DNS names, and numeric/octal/hex
    // shorthand IPv4 notations (such as `127.1`, `0177.0.0.1`, `169.254.43518`,
    // `127.0.0.0x1`, `0x7f000001`, or `2130706433`).
    if host_lower.len() > 253 || !host_lower.contains('.') {
        return Err(PushError::InvalidEndpoint(
            "endpoint host must be a public domain name or routable IP".to_string(),
        ));
    }

    let labels: Vec<&str> = host_lower.split('.').collect();
    let valid_labels = labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    if !valid_labels {
        return Err(PushError::InvalidEndpoint(
            "endpoint host contains invalid domain characters".to_string(),
        ));
    }

    // RFC 3696 / WHATWG TLD rule: final DNS label must be at least 2 chars and
    // either all ASCII letters or a valid punycode (`xn--...`) label so dotted
    // numeric/octal/hex IPv4 shorthands can never slip through as hostnames.
    let tld = labels.last().copied().unwrap_or("");
    let valid_tld = tld.len() >= 2
        && (tld.bytes().all(|b| b.is_ascii_lowercase())
            || (tld.starts_with("xn--")
                && tld.len() > 4
                && tld[4..]
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')));
    if !valid_tld {
        return Err(PushError::InvalidEndpoint(
            "endpoint host must end with a valid top-level domain".to_string(),
        ));
    }

    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
struct SubscriptionsFile {
    version: u32,
    subscriptions: Vec<PushSubscription>,
}

impl Default for SubscriptionsFile {
    fn default() -> Self {
        Self {
            version: STORE_SCHEMA_VERSION,
            subscriptions: Vec::new(),
        }
    }
}

/// Owner-only (`0600` on Unix) file-backed store for push subscriptions and
/// trigger policy rooted under `<data_dir>`.
pub struct PushSubscriptionStore {
    data_dir: PathBuf,
    max_subscriptions: usize,
    lock: Mutex<()>,
}

impl fmt::Debug for PushSubscriptionStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushSubscriptionStore")
            .field("data_dir", &self.data_dir)
            .field("max_subscriptions", &self.max_subscriptions)
            .finish_non_exhaustive()
    }
}

impl PushSubscriptionStore {
    /// Creates a store rooted at `data_dir` with default capacity (`64`).
    pub fn in_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            max_subscriptions: MAX_PUSH_SUBSCRIPTIONS,
            lock: Mutex::new(()),
        }
    }

    /// Overrides the maximum subscription count (useful in tests).
    pub fn with_max_subscriptions(mut self, max: usize) -> Self {
        self.max_subscriptions = max.max(1);
        self
    }

    /// Lists all registered subscriptions.
    pub fn list(&self) -> Result<Vec<PushSubscription>, PushError> {
        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        Ok(self.read_subscriptions_locked()?.subscriptions)
    }

    /// Registers a new subscription or updates an existing entry matching the
    /// same `(platform, endpoint)`.
    pub fn register(
        &self,
        req: RegisterSubscriptionRequest,
    ) -> Result<PushSubscription, PushError> {
        let endpoint = req.endpoint.trim().to_string();
        validate_push_endpoint(&endpoint)?;

        if req.platform == PushPlatform::WebPush {
            let has_p256dh = req
                .p256dh
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_auth = req
                .auth
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_p256dh || !has_auth {
                return Err(PushError::InvalidSubscription(
                    "web_push subscriptions require both p256dh and auth keys".to_string(),
                ));
            }
        } else {
            let has_token = req
                .device_token
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_token {
                return Err(PushError::InvalidSubscription(
                    "apns and fcm subscriptions require a non-empty device_token".to_string(),
                ));
            }
        }

        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        let mut doc = self.read_subscriptions_locked()?;

        let label = req
            .label
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let device_token = req
            .device_token
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let p256dh = req
            .p256dh
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let auth = req
            .auth
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(existing) = doc
            .subscriptions
            .iter_mut()
            .find(|s| s.platform == req.platform && s.endpoint == endpoint)
        {
            existing.label = label;
            existing.device_token = device_token;
            existing.p256dh = p256dh;
            existing.auth = auth;
            let saved = existing.clone();
            self.write_subscriptions_locked(&doc)?;
            return Ok(saved);
        }

        if doc.subscriptions.len() >= self.max_subscriptions {
            return Err(PushError::SubscriptionLimitReached {
                max: self.max_subscriptions,
            });
        }

        let sub = PushSubscription {
            id: format!("push-{}", Uuid::new_v4().simple()),
            platform: req.platform,
            label,
            endpoint,
            device_token,
            p256dh,
            auth,
            created_at: now_ms(),
        };
        doc.subscriptions.push(sub.clone());
        self.write_subscriptions_locked(&doc)?;
        Ok(sub)
    }

    /// Removes the subscription matching `id`, returning `NotFound` if absent.
    pub fn remove(&self, id: &str) -> Result<(), PushError> {
        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        let mut doc = self.read_subscriptions_locked()?;
        let before = doc.subscriptions.len();
        doc.subscriptions.retain(|s| s.id != id);
        if doc.subscriptions.len() == before {
            return Err(PushError::NotFound(id.to_string()));
        }
        self.write_subscriptions_locked(&doc)
    }

    /// Returns opaque routing tokens for all registered subscriptions.
    pub fn device_tokens(&self) -> Result<Vec<String>, PushError> {
        let subs = self.list()?;
        Ok(subs
            .into_iter()
            .map(|s| s.device_token.unwrap_or(s.id))
            .collect())
    }

    /// Loads `push-policy.json`, falling back to [`PushTriggerPolicy::default`].
    pub fn load_policy(&self) -> Result<PushTriggerPolicy, PushError> {
        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        let path = self.data_dir.join(POLICY_FILE);
        match fs::read_to_string(&path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(PushTriggerPolicy::default())
            }
            Err(err) => Err(PushError::Io(err)),
        }
    }

    /// Persists `policy` atomically to `<data_dir>/push-policy.json` (`0600`).
    pub fn save_policy(&self, policy: &PushTriggerPolicy) -> Result<(), PushError> {
        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        fsx::create_private_dir(&self.data_dir)?;
        let mut encoded = serde_json::to_string_pretty(policy)?;
        encoded.push('\n');
        fsx::write_private(&self.data_dir.join(POLICY_FILE), encoded.as_bytes())?;
        Ok(())
    }

    /// Loads or initializes the daemon's local 32-byte E2EE push key (`0600`).
    pub fn load_or_create_key(&self) -> Result<[u8; PUSH_KEY_LEN], PushError> {
        let _guard = self.lock.lock().map_err(|_| PushError::LockPoisoned)?;
        let path = self.data_dir.join(PUSH_KEY_FILE);
        match fs::read(&path) {
            Ok(bytes) if bytes.len() == PUSH_KEY_LEN => {
                let mut key = [0u8; PUSH_KEY_LEN];
                key.copy_from_slice(&bytes);
                Ok(key)
            }
            Ok(_) => Err(PushError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "push key file has invalid length",
            ))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let key = generate_push_key()?;
                fsx::create_private_dir(&self.data_dir)?;
                fsx::write_private(&path, &key)?;
                Ok(key)
            }
            Err(err) => Err(PushError::Io(err)),
        }
    }

    fn subscriptions_path(&self) -> PathBuf {
        self.data_dir.join(SUBSCRIPTIONS_FILE)
    }

    fn read_subscriptions_locked(&self) -> Result<SubscriptionsFile, PushError> {
        let path = self.subscriptions_path();
        match fs::read_to_string(&path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(SubscriptionsFile::default())
            }
            Err(err) => Err(PushError::Io(err)),
        }
    }

    fn write_subscriptions_locked(&self, doc: &SubscriptionsFile) -> Result<(), PushError> {
        fsx::create_private_dir(&self.data_dir)?;
        let mut encoded = serde_json::to_string_pretty(doc)?;
        encoded.push('\n');
        fsx::write_private(&self.subscriptions_path(), encoded.as_bytes())?;
        Ok(())
    }
}

/// Shared state backing the local-only `/push/*` Axum router.
#[derive(Clone, Debug)]
pub struct PushState {
    pub store: Arc<PushSubscriptionStore>,
}

impl PushState {
    /// Creates push state rooted under `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            store: Arc::new(PushSubscriptionStore::in_data_dir(data_dir)),
        }
    }

    /// Wraps a custom [`PushSubscriptionStore`] (for example with a test limit).
    pub fn from_store(store: PushSubscriptionStore) -> Self {
        Self {
            store: Arc::new(store),
        }
    }

    /// Returns the `<data_dir>` path backing this push store.
    pub fn data_dir(&self) -> &Path {
        &self.store.data_dir
    }
}

/// Builds a self-contained local-only Axum [`Router`] for push subscriptions,
/// trigger policy, and encrypted test envelope previews.
pub fn router(state: PushState) -> Router {
    Router::new()
        .route(
            "/push/subscriptions",
            get(list_subscriptions).post(register_subscription),
        )
        .route("/push/subscriptions/{id}", delete(delete_subscription))
        .route("/push/policy", get(get_policy).put(put_policy))
        .route("/push/test", post(test_push))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl From<PushError> for ApiError {
    fn from(err: PushError) -> Self {
        let status = match &err {
            PushError::InvalidEndpoint(_)
            | PushError::InvalidSubscription(_)
            | PushError::Json(_) => StatusCode::BAD_REQUEST,
            PushError::NotFound(_) => StatusCode::NOT_FOUND,
            PushError::SubscriptionLimitReached { .. } => StatusCode::CONFLICT,
            PushError::RandomFailed
            | PushError::EncryptFailed
            | PushError::DecryptFailed
            | PushError::LockPoisoned
            | PushError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

#[derive(Default, Deserialize)]
struct TestPushBody {
    #[serde(default)]
    event_type: Option<PushEventType>,
    #[serde(default)]
    chat_id: Option<String>,
    #[serde(default)]
    chat_title: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    summary: Option<String>,
}

async fn list_subscriptions(State(state): State<PushState>) -> ApiResult<Json<Value>> {
    let subs = state.store.list()?;
    let views: Vec<PushSubscriptionView> = subs.iter().map(PushSubscriptionView::from).collect();
    Ok(Json(json!({ "subscriptions": views })))
}

async fn register_subscription(
    State(state): State<PushState>,
    Json(req): Json<RegisterSubscriptionRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let sub = state.store.register(req)?;
    let view = PushSubscriptionView::from(&sub);
    Ok((StatusCode::CREATED, Json(json!({ "subscription": view }))))
}

async fn delete_subscription(
    State(state): State<PushState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    state.store.remove(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

async fn get_policy(State(state): State<PushState>) -> ApiResult<Json<PushTriggerPolicy>> {
    Ok(Json(state.store.load_policy()?))
}

async fn put_policy(
    State(state): State<PushState>,
    Json(policy): Json<PushTriggerPolicy>,
) -> ApiResult<Json<PushTriggerPolicy>> {
    state.store.save_policy(&policy)?;
    Ok(Json(policy))
}

async fn test_push(
    State(state): State<PushState>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let req: TestPushBody = if body.trim_ascii().is_empty() {
        TestPushBody::default()
    } else {
        serde_json::from_slice(&body).map_err(PushError::Json)?
    };
    let key = state.store.load_or_create_key()?;
    let device_tokens = state.store.device_tokens()?;
    let event_type = req.event_type.unwrap_or(PushEventType::ApprovalNeeded);
    let chat_id = req.chat_id.unwrap_or_else(|| "test-chat".to_string());
    let preview = PushPreviewPlaintext {
        chat_title: req
            .chat_title
            .unwrap_or_else(|| "Encrypted push test".to_string()),
        tool_name: req.tool_name,
        summary: req.summary.unwrap_or_else(|| {
            "This preview was encrypted on your device before reaching any push relay.".to_string()
        }),
    };
    let count = device_tokens.len();
    let envelope = encrypt_preview(&key, device_tokens, event_type, &chat_id, &preview)?;
    Ok(Json(json!({
        "envelope": envelope,
        "subscription_count": count,
    })))
}

fn build_aad(event_type: PushEventType, chat_id_hash: &str) -> Vec<u8> {
    format!("openremote-push-v1:{}:{chat_id_hash}", event_type.as_str()).into_bytes()
}

fn split_host_port(authority: &str) -> Result<(&str, Option<&str>), PushError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return Err(PushError::InvalidEndpoint(
                "unclosed IPv6 bracket in host".to_string(),
            ));
        };
        if tail.is_empty() {
            return Ok((host, None));
        }
        let Some(port) = tail.strip_prefix(':') else {
            return Err(PushError::InvalidEndpoint(
                "unexpected characters after IPv6 host".to_string(),
            ));
        };
        return Ok((host, Some(port)));
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if host.contains(':') {
            return Err(PushError::InvalidEndpoint(
                "IPv6 hosts must be wrapped in brackets".to_string(),
            ));
        }
        return Ok((host, Some(port)));
    }
    Ok((authority, None))
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_v4(v4),
        IpAddr::V6(v6) => is_disallowed_v6(v6),
    }
}

fn is_disallowed_v4(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        // Shared address space / CGNAT: 100.64.0.0/10
        || (a == 100 && (b & 0b1100_0000) == 64)
        // Current network: 0.0.0.0/8
        || a == 0
        // Benchmarking: 198.18.0.0/15
        || (a == 198 && (b == 18 || b == 19))
        // Reserved: 240.0.0.0/4
        || a >= 240
}

fn is_disallowed_v6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_disallowed_v4(mapped);
    }
    let segs = v6.segments();
    let v4_from = |hi: u16, lo: u16| Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));

    // Deprecated IPv4-compatible `::/96` (`::127.0.0.1`, `::`, `::1`).
    if segs[..6] == [0, 0, 0, 0, 0, 0] {
        return true;
    }
    // IPv4-translated `::ffff:0:0:0/96` (RFC 2765) and well-known NAT64
    // `64:ff9b::/96` (RFC 6052): reject when the embedded IPv4 is disallowed.
    if (segs[..6] == [0, 0, 0, 0, 0xffff, 0] || segs[..6] == [0x0064, 0xff9b, 0, 0, 0, 0])
        && is_disallowed_v4(v4_from(segs[6], segs[7]))
    {
        return true;
    }
    // Local-use NAT64 `64:ff9b:1::/48` (RFC 8215).
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001 {
        return true;
    }
    // 6to4 `2002::/16`: check embedded IPv4 in segments 1..3.
    if segs[0] == 0x2002 && is_disallowed_v4(v4_from(segs[1], segs[2])) {
        return true;
    }
    // Teredo `2001:0000::/32` and documentation `2001:db8::/32`.
    if segs[0] == 0x2001 && (segs[1] == 0x0000 || segs[1] == 0x0db8) {
        return true;
    }

    let seg0 = segs[0];
    let is_ula = (seg0 & 0xfe00) == 0xfc00;
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || is_ula || is_link_local
}

fn hex_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(TABLE[(b >> 4) as usize] as char);
        out.push(TABLE[(b & 0x0f) as usize] as char);
    }
    out
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn default_true() -> bool {
    true
}

fn default_turn_done_duration_ms() -> u64 {
    DEFAULT_TURN_DONE_DURATION_MS
}

fn default_turn_done_idle_ms() -> u64 {
    DEFAULT_TURN_DONE_IDLE_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request, header};
    use tempfile::TempDir;
    use tower::ServiceExt;

    #[test]
    fn e2ee_envelope_round_trips_hides_plaintext_and_rejects_tampering() {
        let key = generate_push_key().unwrap();
        let wrong_key = generate_push_key().unwrap();
        let preview = PushPreviewPlaintext {
            chat_title: "Fix auth token rotation".to_string(),
            tool_name: Some("bash".to_string()),
            summary: "SECRET_SNIPPET_NEVER_VISIBLE_TO_RELAY".to_string(),
        };

        let env = encrypt_preview(
            &key,
            vec!["tok-1".to_string()],
            PushEventType::ApprovalNeeded,
            "chat-secret-42",
            &preview,
        )
        .unwrap();

        let wire = serde_json::to_string(&env).unwrap();
        assert!(!wire.contains("Fix auth token rotation"));
        assert!(!wire.contains("SECRET_SNIPPET_NEVER_VISIBLE_TO_RELAY"));
        assert!(!wire.contains("chat-secret-42"));
        assert_eq!(env.chat_id_hash, hash_chat_id("chat-secret-42"));

        // Exact round-trip succeeds.
        assert_eq!(decrypt_preview(&key, &env).unwrap(), preview);

        // Wrong key fails.
        assert!(matches!(
            decrypt_preview(&wrong_key, &env),
            Err(PushError::DecryptFailed)
        ));

        // Tampered event_type breaks AAD binding.
        let mut wrong_event = env.clone();
        wrong_event.event_type = PushEventType::TurnDone;
        assert!(matches!(
            decrypt_preview(&key, &wrong_event),
            Err(PushError::DecryptFailed)
        ));

        // Tampered chat_id_hash breaks AAD binding.
        let mut wrong_chat = env.clone();
        wrong_chat.chat_id_hash = hash_chat_id("other-chat");
        assert!(matches!(
            decrypt_preview(&key, &wrong_chat),
            Err(PushError::DecryptFailed)
        ));

        // Tampered ciphertext bit fails GCM authentication tag.
        let mut tampered_bytes = B64.decode(&env.encrypted_preview_b64).unwrap();
        tampered_bytes[0] ^= 0x01;
        let mut tampered = env.clone();
        tampered.encrypted_preview_b64 = B64.encode(&tampered_bytes);
        assert!(matches!(
            decrypt_preview(&key, &tampered),
            Err(PushError::DecryptFailed)
        ));

        // Fresh encryption produces a distinct random nonce.
        let env2 = encrypt_preview(
            &key,
            vec!["tok-1".to_string()],
            PushEventType::ApprovalNeeded,
            "chat-secret-42",
            &preview,
        )
        .unwrap();
        assert_ne!(env.nonce_b64, env2.nonce_b64);
    }

    #[test]
    fn trigger_policy_enforces_duration_idle_and_urgent_events() {
        let policy = PushTriggerPolicy::default();
        assert!(!policy.should_notify_turn_done(15_000, 60_000));
        assert!(policy.should_notify_turn_done(15_001, 0));
        assert!(policy.should_notify_turn_done(1_000, 60_001));

        for urgent in [
            PushEventType::ApprovalNeeded,
            PushEventType::Question,
            PushEventType::AutomationFailed,
        ] {
            assert!(policy.should_notify(urgent, 0, 0));
        }

        let mut muted = policy;
        muted.enabled = false;
        assert!(!muted.should_notify(PushEventType::ApprovalNeeded, 99_999, 99_999));
        assert!(!muted.should_notify_turn_done(99_999, 99_999));
    }

    #[test]
    fn endpoint_validation_rejects_http_private_loopback_and_local_hosts() {
        for good in [
            "https://fcm.googleapis.com/fcm/send/abc123",
            "https://updates.push.services.mozilla.com/wpush/v2/xyz",
            "https://web.push.apple.com/QAA123",
            "https://api.push.example.com:8443/v1/notify",
            "https://push.xn--p1ai/v1/notify",
            "https://[2606:4700:4700::1111]/push",
        ] {
            assert!(
                validate_push_endpoint(good).is_ok(),
                "expected valid endpoint: {good}"
            );
        }

        for bad in [
            "",
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://localhost/push",
            "https://sub.localhost/push",
            "https://printer.local/push",
            "https://service.internal/push",
            "https://127.0.0.1/push",
            "https://127.1/push",
            "https://0177.0.0.1/push",
            "https://169.254.43518/push",
            "https://127.0.0.0x1/push",
            "https://10.0.0.5/push",
            "https://172.16.0.1/push",
            "https://192.168.1.10/push",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/push",
            "https://[::1]/push",
            "https://[::127.0.0.1]/push",
            "https://[::7f00:1]/push",
            "https://[64:ff9b::127.0.0.1]/push",
            "https://[64:ff9b::169.254.169.254]/push",
            "https://[64:ff9b:1::8.8.8.8]/push",
            "https://[2002:7f00:1::1]/push",
            "https://[2001:db8::1]/push",
            "https://[fe80::1]/push",
            "https://[fc00::1]/push",
            "https://[::ffff:127.0.0.1]/push",
            "https://user:pass@fcm.googleapis.com/push",
            "https://2130706433/push",
            "https://intranet/push",
        ] {
            assert!(
                validate_push_endpoint(bad).is_err(),
                "expected invalid endpoint: {bad}"
            );
        }
    }

    #[test]
    fn subscription_store_persists_bounds_count_and_dedups() {
        let tmp = TempDir::new().unwrap();
        let store = PushSubscriptionStore::in_data_dir(tmp.path()).with_max_subscriptions(2);

        let s1 = store
            .register(RegisterSubscriptionRequest {
                platform: PushPlatform::WebPush,
                label: Some("iPhone".to_string()),
                endpoint: "https://web.push.apple.com/sub-1".to_string(),
                device_token: None,
                p256dh: Some("pub-key-1".to_string()),
                auth: Some("auth-secret-1".to_string()),
            })
            .unwrap();
        // Debug redacts auth secret.
        assert!(!format!("{s1:?}").contains("auth-secret-1"));

        // Re-registering same endpoint updates in place rather than hitting cap.
        let s1_updated = store
            .register(RegisterSubscriptionRequest {
                platform: PushPlatform::WebPush,
                label: Some("iPhone 16".to_string()),
                endpoint: "https://web.push.apple.com/sub-1".to_string(),
                device_token: None,
                p256dh: Some("pub-key-2".to_string()),
                auth: Some("auth-secret-2".to_string()),
            })
            .unwrap();
        assert_eq!(s1_updated.id, s1.id);
        assert_eq!(store.list().unwrap().len(), 1);

        let _s2 = store
            .register(RegisterSubscriptionRequest {
                platform: PushPlatform::Fcm,
                label: Some("Pixel".to_string()),
                endpoint: "https://fcm.googleapis.com/fcm/send/sub-2".to_string(),
                device_token: Some("fcm-tok-2".to_string()),
                p256dh: None,
                auth: None,
            })
            .unwrap();

        let cap_err = store.register(RegisterSubscriptionRequest {
            platform: PushPlatform::Apns,
            label: None,
            endpoint: "https://api.push.apple.com/3/device/sub-3".to_string(),
            device_token: Some("apns-tok-3".to_string()),
            p256dh: None,
            auth: None,
        });
        assert!(matches!(
            cap_err,
            Err(PushError::SubscriptionLimitReached { max: 2 })
        ));

        store.remove(&s1.id).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(tmp.path().join(SUBSCRIPTIONS_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    async fn call_router(
        app: &Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        let payload = match body {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let resp = app
            .clone()
            .oneshot(req.body(payload).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap();
        (status, json)
    }

    #[tokio::test]
    async fn push_router_crud_policy_and_encrypted_test_preview() {
        let tmp = TempDir::new().unwrap();
        let state = PushState::new(tmp.path());
        let app = router(state.clone());

        // Reject private endpoint.
        let (status, _) = call_router(
            &app,
            Method::POST,
            "/push/subscriptions",
            Some(json!({
                "platform": "web_push",
                "endpoint": "https://127.0.0.1/push",
                "p256dh": "k",
                "auth": "a"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Register valid Web Push subscription.
        let (status, created) = call_router(
            &app,
            Method::POST,
            "/push/subscriptions",
            Some(json!({
                "platform": "web_push",
                "label": "Safari iOS",
                "endpoint": "https://web.push.apple.com/QAA123",
                "p256dh": "public-key-value",
                "auth": "super-secret-auth-key"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let sub_id = created["subscription"]["id"].as_str().unwrap().to_string();
        assert!(created["subscription"].get("auth").is_none());

        // List subscriptions hides auth secret.
        let (status, listed) = call_router(&app, Method::GET, "/push/subscriptions", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed["subscriptions"].as_array().unwrap().len(), 1);
        assert!(!listed.to_string().contains("super-secret-auth-key"));

        // Update policy.
        let (status, updated) = call_router(
            &app,
            Method::PUT,
            "/push/policy",
            Some(json!({
                "enabled": true,
                "notify_approval_needed": true,
                "notify_question": true,
                "notify_automation_failed": true,
                "notify_turn_done": true,
                "turn_done_min_duration_ms": 20000,
                "turn_done_min_idle_ms": 90000
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(updated["turn_done_min_duration_ms"], 20000);

        let (status, policy) = call_router(&app, Method::GET, "/push/policy", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(policy["turn_done_min_idle_ms"], 90000);

        // POST /push/test returns zero-knowledge encrypted envelope decryptable by local key.
        let (status, tested) = call_router(
            &app,
            Method::POST,
            "/push/test",
            Some(json!({
                "event_type": "approval_needed",
                "chat_id": "chat-99",
                "chat_title": "Confidential Repo Fix",
                "tool_name": "bash",
                "summary": "Approve test run"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(tested["subscription_count"], 1);
        assert!(!tested.to_string().contains("Confidential Repo Fix"));
        assert!(!tested.to_string().contains("Approve test run"));

        let envelope: PushTriggerEnvelope =
            serde_json::from_value(tested["envelope"].clone()).unwrap();
        let key = state.store.load_or_create_key().unwrap();
        let decrypted = decrypt_preview(&key, &envelope).unwrap();
        assert_eq!(decrypted.chat_title, "Confidential Repo Fix");
        assert_eq!(decrypted.tool_name.as_deref(), Some("bash"));

        // Delete subscription.
        let (status, _) = call_router(
            &app,
            Method::DELETE,
            &format!("/push/subscriptions/{sub_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = call_router(
            &app,
            Method::DELETE,
            &format!("/push/subscriptions/{sub_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
