//! HMAC-SHA256 webhook signature verification (constant-time via `ring::hmac`),
//! bounded replay protection, and a 24-hour file-backed offline queue adapter.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openremote_bots::validate_bot_id;
use openremote_core::fsx;
use ring::hmac;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::supervisor::lock_recovering;

/// Default maximum allowed clock skew / webhook age in seconds (5 minutes).
pub const DEFAULT_MAX_SKEW_SECS: i64 = 300;

/// Default maximum tracked delivery keys kept in [`ReplayGuard`].
pub const DEFAULT_MAX_REPLAY_ENTRIES: usize = 4_096;

/// Default offline webhook retention window in seconds (24 hours).
pub const DEFAULT_OFFLINE_RETENTION_SECS: i64 = 86_400;

/// Default maximum queued offline webhook items retained per bot.
pub const DEFAULT_MAX_QUEUED_ITEMS: usize = 500;

/// Default maximum raw payload size stored for one queued webhook item (256 KiB).
pub const DEFAULT_MAX_BODY_BYTES: usize = 256 * 1024;

/// How often the chat for a delivery is tried before RMA gives up on it.
pub const MAX_DELIVERY_ATTEMPTS: u32 = 5;

/// The wait after the first failed try. Each one after it is four times as
/// long: 30 seconds, 2 minutes, 8 minutes, 32 minutes.
const FIRST_RETRY_SECS: i64 = 30;

/// Errors returned while verifying or queuing inbound webhooks.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum WebhookError {
    #[error("webhook signing secret cannot be empty")]
    EmptySecret,
    #[error("malformed webhook signature header")]
    MalformedSignature,
    #[error("webhook signature verification failed")]
    InvalidSignature,
    #[error("webhook timestamp outside allowed window ({skew_secs}s > {max_skew_secs}s)")]
    TimestampOutOfWindow { skew_secs: i64, max_skew_secs: i64 },
    #[error("webhook delivery already processed (replay rejected)")]
    ReplayDetected,
    #[error("invalid bot id: {0}")]
    InvalidBotId(String),
    #[error("webhook payload exceeds maximum of {max} bytes")]
    PayloadTooLarge { max: usize },
    #[error("webhook queue is full (max {max} pending items)")]
    QueueFull { max: usize },
    #[error("webhook store error: {0}")]
    Storage(String),
}

/// Configuration for timestamped HMAC-SHA256 webhook verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebhookVerifyConfig {
    pub max_skew_secs: i64,
}

impl Default for WebhookVerifyConfig {
    fn default() -> Self {
        Self {
            max_skew_secs: DEFAULT_MAX_SKEW_SECS,
        }
    }
}

/// Computes `sha256=<hex>` over canonical `"<timestamp_secs>.<body>"`.
pub fn sign_timestamped(secret: &[u8], timestamp_secs: i64, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let mut ctx = hmac::Context::with_key(&key);
    ctx.update(timestamp_secs.to_string().as_bytes());
    ctx.update(b".");
    ctx.update(body);
    format!("sha256={}", hex_encode(ctx.sign().as_ref()))
}

/// Computes `sha256=<hex>` over raw `body` bytes (GitHub / Linear header style).
pub fn sign_raw_body(secret: &[u8], body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let tag = hmac::sign(&key, body);
    format!("sha256={}", hex_encode(tag.as_ref()))
}

/// Verifies a timestamped HMAC-SHA256 webhook signature in constant time using
/// `ring::hmac::verify`, rejecting timestamps outside `config.max_skew_secs`.
pub fn verify_timestamped(
    secret: &[u8],
    signature_header: &str,
    timestamp_secs: i64,
    body: &[u8],
    now_secs: i64,
    config: WebhookVerifyConfig,
) -> Result<(), WebhookError> {
    if secret.is_empty() {
        return Err(WebhookError::EmptySecret);
    }
    let max_skew = config.max_skew_secs.max(0);
    let skew = now_secs.saturating_sub(timestamp_secs).saturating_abs();
    if skew > max_skew {
        return Err(WebhookError::TimestampOutOfWindow {
            skew_secs: skew,
            max_skew_secs: max_skew,
        });
    }
    let sig_bytes = parse_sha256_hex(signature_header)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let mut message = Vec::with_capacity(24 + body.len());
    message.extend_from_slice(timestamp_secs.to_string().as_bytes());
    message.push(b'.');
    message.extend_from_slice(body);
    hmac::verify(&key, &message, &sig_bytes).map_err(|_| WebhookError::InvalidSignature)
}

/// Verifies a raw-body HMAC-SHA256 signature (`sha256=<hex>` or bare `<hex>`)
/// in constant time via `ring::hmac::verify`.
pub fn verify_raw_body(
    secret: &[u8],
    signature_header: &str,
    body: &[u8],
) -> Result<(), WebhookError> {
    if secret.is_empty() {
        return Err(WebhookError::EmptySecret);
    }
    let sig_bytes = parse_sha256_hex(signature_header)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(&key, body, &sig_bytes).map_err(|_| WebhookError::InvalidSignature)
}

struct ReplayState {
    seen: HashMap<String, i64>,
    order: VecDeque<(String, i64)>,
}

/// Bounded in-memory replay cache preventing duplicate webhook delivery within
/// the configured TTL window.
pub struct ReplayGuard {
    ttl_secs: i64,
    max_entries: usize,
    state: Mutex<ReplayState>,
}

impl Default for ReplayGuard {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_SKEW_SECS, DEFAULT_MAX_REPLAY_ENTRIES)
    }
}

impl ReplayGuard {
    /// Creates a replay cache with `ttl_secs` retention and `max_entries` cap.
    pub fn new(ttl_secs: i64, max_entries: usize) -> Self {
        Self {
            ttl_secs: ttl_secs.max(1),
            max_entries: max_entries.max(1),
            state: Mutex::new(ReplayState {
                seen: HashMap::new(),
                order: VecDeque::new(),
            }),
        }
    }

    /// Rejects `delivery_key` if seen within the active TTL window; otherwise
    /// records it while evicting expired or oldest entries to stay bounded.
    pub fn check_and_record(&self, delivery_key: &str, now_secs: i64) -> Result<(), WebhookError> {
        let key = delivery_key.trim();
        if key.is_empty() {
            return Err(WebhookError::MalformedSignature);
        }
        let mut guard = self
            .state
            .lock()
            .map_err(|_| WebhookError::Storage("replay guard lock poisoned".to_string()))?;

        // Evict expired entries from the front (and handle clock rollback cleanly).
        while let Some((oldest_key, oldest_at)) = guard.order.front() {
            if now_secs.saturating_sub(*oldest_at) > self.ttl_secs {
                let evicted_key = oldest_key.clone();
                let evicted_at = *oldest_at;
                guard.order.pop_front();
                if guard.seen.get(&evicted_key).copied() == Some(evicted_at) {
                    guard.seen.remove(&evicted_key);
                }
            } else {
                break;
            }
        }

        if let Some(&seen_at) = guard.seen.get(key) {
            if now_secs.saturating_sub(seen_at) <= self.ttl_secs {
                return Err(WebhookError::ReplayDetected);
            }
        }

        // Enforce strict capacity ceiling when full.
        while guard.seen.len() >= self.max_entries {
            if let Some((oldest_key, oldest_at)) = guard.order.pop_front() {
                if guard.seen.get(&oldest_key).copied() == Some(oldest_at) {
                    guard.seen.remove(&oldest_key);
                }
            } else {
                guard.seen.clear();
                break;
            }
        }

        let owned = key.to_string();
        guard.seen.insert(owned.clone(), now_secs);
        guard.order.push_back((owned, now_secs));
        Ok(())
    }

    /// This delivery was not taken after all, so the sender may bring it again.
    pub fn forget(&self, delivery_key: &str) {
        lock_recovering(&self.state)
            .seen
            .remove(delivery_key.trim());
    }

    /// Returns the number of currently tracked delivery keys.
    pub fn len(&self) -> usize {
        self.state.lock().map(|g| g.seen.len()).unwrap_or(0)
    }

    /// Returns true when no delivery keys are tracked.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One queued webhook delivery held on disk while a bot or machine was offline.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct QueuedWebhook {
    pub delivery_id: String,
    pub bot_id: String,
    pub webhook_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub received_at_secs: i64,
    pub body: String,
    /// How often its chat could not be started.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
    /// It is not tried again before this.
    #[serde(default)]
    pub not_before_secs: i64,
}

// serde wants a reference here.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// File-backed JSONL offline queue at `<data_dir>/bots-webhook-queue/<bot-id>.jsonl`.
#[derive(Clone, Debug)]
pub struct OfflineWebhookQueue {
    dir: PathBuf,
    retention_secs: i64,
    max_items: usize,
    max_body_bytes: usize,
    /// Held from reading a file to writing it.
    lock: Arc<Mutex<()>>,
}

impl OfflineWebhookQueue {
    /// Creates an offline queue rooted under `<data_dir>/bots-webhook-queue`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            dir: data_dir.as_ref().join("bots-webhook-queue"),
            retention_secs: DEFAULT_OFFLINE_RETENTION_SECS,
            max_items: DEFAULT_MAX_QUEUED_ITEMS,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            lock: Arc::default(),
        }
    }

    /// Overrides retention window and capacity limits (useful in tests).
    pub fn with_limits(
        mut self,
        retention_secs: i64,
        max_items: usize,
        max_body_bytes: usize,
    ) -> Self {
        self.retention_secs = retention_secs.max(1);
        self.max_items = max_items.max(1);
        self.max_body_bytes = max_body_bytes.max(1);
        self
    }

    /// Appends one verified webhook delivery to `<bot-id>.jsonl`, pruning
    /// expired entries first and enforcing size and item caps.
    pub fn enqueue(&self, item: &QueuedWebhook, now_secs: i64) -> Result<(), WebhookError> {
        let path = self.queue_path(&item.bot_id)?;
        if item.body.len() > self.max_body_bytes {
            return Err(WebhookError::PayloadTooLarge {
                max: self.max_body_bytes,
            });
        }

        let _guard = lock_recovering(&self.lock);
        let mut existing = self.read_unexpired(&path, now_secs)?;
        if existing
            .iter()
            .any(|prev| prev.delivery_id == item.delivery_id)
        {
            return Err(WebhookError::ReplayDetected);
        }
        if existing.len() >= self.max_items {
            return Err(WebhookError::QueueFull {
                max: self.max_items,
            });
        }

        fsx::create_private_dir(&self.dir).map_err(|e| WebhookError::Storage(e.to_string()))?;
        if existing.is_empty() && path.exists() {
            // Rewrite cleanly when old entries were pruned away.
            existing.push(item.clone());
            self.write_all(&path, &existing)?;
            return Ok(());
        }

        let mut line =
            serde_json::to_string(item).map_err(|e| WebhookError::Storage(e.to_string()))?;
        line.push('\n');
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&path)
            .map_err(|e| WebhookError::Storage(e.to_string()))?;
        file.write_all(line.as_bytes())
            .map_err(|e| WebhookError::Storage(e.to_string()))?;
        file.sync_data()
            .map_err(|e| WebhookError::Storage(e.to_string()))?;
        fsx::restrict(&path).map_err(|e| WebhookError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Returns all unexpired pending items for `bot_id` without removing them.
    pub fn peek_pending(
        &self,
        bot_id: &str,
        now_secs: i64,
    ) -> Result<Vec<QueuedWebhook>, WebhookError> {
        let path = self.queue_path(bot_id)?;
        self.read_unexpired(&path, now_secs)
    }

    /// The deliveries to deal with now, oldest first. They stay in the file
    /// until `done`, so a daemon that ends in the middle loses none.
    pub fn due(&self, bot_id: &str, now_secs: i64) -> Result<Vec<QueuedWebhook>, WebhookError> {
        let mut items = self.peek_pending(bot_id, now_secs)?;
        items.retain(|i| i.attempts < MAX_DELIVERY_ATTEMPTS && i.not_before_secs <= now_secs);
        Ok(items)
    }

    /// This delivery is dealt with.
    pub fn done(&self, item: &QueuedWebhook, now_secs: i64) -> Result<(), WebhookError> {
        self.change(&item.bot_id, now_secs, |items| {
            items.retain(|i| i.delivery_id != item.delivery_id);
        })
    }

    /// The chat for this delivery could not be started. Says whether it is
    /// tried again by itself, later each time. When it is not, it waits for
    /// `try_again` until it is too old.
    pub fn failed(&self, item: &QueuedWebhook, now_secs: i64) -> Result<bool, WebhookError> {
        let attempts = item.attempts + 1;
        self.change(&item.bot_id, now_secs, |items| {
            for i in items
                .iter_mut()
                .filter(|i| i.delivery_id == item.delivery_id)
            {
                i.attempts = attempts;
                i.not_before_secs = now_secs + FIRST_RETRY_SECS * 4_i64.pow(attempts.min(5) - 1);
            }
        })?;
        Ok(attempts < MAX_DELIVERY_ATTEMPTS)
    }

    /// Try the deliveries again that were given up.
    pub fn try_again(&self, bot_id: &str, now_secs: i64) -> Result<(), WebhookError> {
        self.change(bot_id, now_secs, |items| {
            for i in items
                .iter_mut()
                .filter(|i| i.attempts >= MAX_DELIVERY_ATTEMPTS)
            {
                i.attempts = 0;
                i.not_before_secs = now_secs;
            }
        })
    }

    /// Take everything out of the queue, for the caller to deal with.
    pub fn drain_pending(
        &self,
        bot_id: &str,
        now_secs: i64,
    ) -> Result<Vec<QueuedWebhook>, WebhookError> {
        let mut taken = Vec::new();
        self.change(bot_id, now_secs, |items| taken = std::mem::take(items))?;
        Ok(taken)
    }

    /// Forget what waits for a bot that is gone.
    pub fn forget_bot(&self, bot_id: &str) -> Result<(), WebhookError> {
        let path = self.queue_path(bot_id)?;
        let _guard = lock_recovering(&self.lock);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(WebhookError::Storage(e.to_string()))
            }
            _ => Ok(()),
        }
    }

    fn change(
        &self,
        bot_id: &str,
        now_secs: i64,
        f: impl FnOnce(&mut Vec<QueuedWebhook>),
    ) -> Result<(), WebhookError> {
        let path = self.queue_path(bot_id)?;
        let _guard = lock_recovering(&self.lock);
        let mut items = self.read_unexpired(&path, now_secs)?;
        if items.is_empty() {
            return Ok(());
        }
        f(&mut items);
        self.write_all(&path, &items)
    }

    fn queue_path(&self, bot_id: &str) -> Result<PathBuf, WebhookError> {
        validate_bot_id(bot_id).map_err(|e| WebhookError::InvalidBotId(e.to_string()))?;
        Ok(self.dir.join(format!("{bot_id}.jsonl")))
    }

    fn read_unexpired(
        &self,
        path: &Path,
        now_secs: i64,
    ) -> Result<Vec<QueuedWebhook>, WebhookError> {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(WebhookError::Storage(err.to_string())),
        };
        let lines: Vec<&str> = raw.lines().collect();
        let mut items = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<QueuedWebhook>(trimmed) {
                Ok(entry) => {
                    if now_secs.saturating_sub(entry.received_at_secs) <= self.retention_secs {
                        items.push(entry);
                    }
                }
                Err(_) if idx + 1 == lines.len() => {
                    // Tolerate a truncated trailing line left by an abrupt crash.
                    break;
                }
                Err(err) => return Err(WebhookError::Storage(err.to_string())),
            }
        }
        Ok(items)
    }

    fn write_all(&self, path: &Path, items: &[QueuedWebhook]) -> Result<(), WebhookError> {
        let mut buf = String::new();
        for item in items {
            let line =
                serde_json::to_string(item).map_err(|e| WebhookError::Storage(e.to_string()))?;
            buf.push_str(&line);
            buf.push('\n');
        }
        fsx::write_private(path, buf.as_bytes()).map_err(|e| WebhookError::Storage(e.to_string()))
    }
}

fn parse_sha256_hex(header: &str) -> Result<[u8; 32], WebhookError> {
    let trimmed = header.trim();
    let hex = if let Some(rest) = trimmed.strip_prefix("sha256=") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("SHA256=") {
        rest
    } else {
        trimmed
    };
    if hex.len() != 64 {
        return Err(WebhookError::MalformedSignature);
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2]).ok_or(WebhookError::MalformedSignature)?;
        let lo = hex_nibble(bytes[i * 2 + 1]).ok_or(WebhookError::MalformedSignature)?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn hmac_timestamped_and_raw_verification() {
        let secret = b"whsec-test-signing-key";
        let body = br#"{"event":"workflow_run.completed"}"#;
        let ts = 1_765_000_000;
        let sig = sign_timestamped(secret, ts, body);

        assert!(
            verify_timestamped(
                secret,
                &sig,
                ts,
                body,
                ts + 120,
                WebhookVerifyConfig::default()
            )
            .is_ok()
        );
        // Bare hex without `sha256=` prefix also works.
        let bare = sig.strip_prefix("sha256=").unwrap();
        assert!(
            verify_timestamped(secret, bare, ts, body, ts, WebhookVerifyConfig::default()).is_ok()
        );
        // Tampered body fails.
        assert_eq!(
            verify_timestamped(
                secret,
                &sig,
                ts,
                br#"{"event":"tampered"}"#,
                ts,
                WebhookVerifyConfig::default()
            ),
            Err(WebhookError::InvalidSignature)
        );
        // Stale timestamp fails.
        assert!(matches!(
            verify_timestamped(
                secret,
                &sig,
                ts,
                body,
                ts + 301,
                WebhookVerifyConfig::default()
            ),
            Err(WebhookError::TimestampOutOfWindow { .. })
        ));
        // Future timestamp outside skew fails.
        assert!(matches!(
            verify_timestamped(
                secret,
                &sig,
                ts + 400,
                body,
                ts,
                WebhookVerifyConfig::default()
            ),
            Err(WebhookError::TimestampOutOfWindow { .. })
        ));
        // Malformed header rejected.
        assert_eq!(
            verify_timestamped(
                secret,
                "sha256=zzzz",
                ts,
                body,
                ts,
                WebhookVerifyConfig::default()
            ),
            Err(WebhookError::MalformedSignature)
        );

        let raw_sig = sign_raw_body(secret, body);
        assert!(verify_raw_body(secret, &raw_sig, body).is_ok());
        assert_eq!(
            verify_raw_body(b"wrong", &raw_sig, body),
            Err(WebhookError::InvalidSignature)
        );
    }

    #[test]
    fn replay_guard_rejects_duplicates_expires_and_bounds_capacity() {
        let guard = ReplayGuard::new(60, 2);
        guard.check_and_record("d-1", 100).unwrap();
        assert_eq!(
            guard.check_and_record("d-1", 150),
            Err(WebhookError::ReplayDetected)
        );
        // Capacity cap of 2 evicts oldest (`d-1`).
        guard.check_and_record("d-2", 151).unwrap();
        guard.check_and_record("d-3", 152).unwrap();
        assert_eq!(guard.len(), 2);
        // Once TTL elapses, `d-2` is accepted again.
        guard.check_and_record("d-2", 220).unwrap();
    }

    #[test]
    fn offline_queue_persists_prunes_expired_and_ignores_truncated_tail() {
        let tmp = TempDir::new().unwrap();
        let queue = OfflineWebhookQueue::in_data_dir(tmp.path()).with_limits(86_400, 10, 1024);

        let old = QueuedWebhook {
            delivery_id: "old-1".to_string(),
            bot_id: "ci-bot".to_string(),
            webhook_id: "hook-1".to_string(),
            event: Some("push".to_string()),
            received_at_secs: 1_000,
            body: "{}".to_string(),
            attempts: 0,
            not_before_secs: 0,
        };
        let fresh = QueuedWebhook {
            delivery_id: "fresh-2".to_string(),
            bot_id: "ci-bot".to_string(),
            webhook_id: "hook-1".to_string(),
            event: Some("workflow_run.completed".to_string()),
            received_at_secs: 100_000,
            body: r#"{"ok":true}"#.to_string(),
            attempts: 0,
            not_before_secs: 0,
        };

        queue.enqueue(&old, 1_000).unwrap();
        assert_eq!(
            queue.enqueue(&old, 1_005),
            Err(WebhookError::ReplayDetected)
        );
        queue.enqueue(&fresh, 100_000).unwrap();

        // Simulate a partial line from a power loss.
        let file = tmp.path().join("bots-webhook-queue").join("ci-bot.jsonl");
        let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(b"{\"delivery_id\":\"partial").unwrap();

        let pending = queue.peek_pending("ci-bot", 100_010).unwrap();
        assert_eq!(pending, vec![fresh.clone()]);

        assert_eq!(queue.due("ci-bot", 100_010).unwrap(), pending);
        queue.done(&fresh, 100_010).unwrap();
        assert!(queue.peek_pending("ci-bot", 100_020).unwrap().is_empty());

        // Path traversal bot ids rejected.
        assert!(matches!(
            queue.peek_pending("../escape", 100_020),
            Err(WebhookError::InvalidBotId(_))
        ));
    }

    fn delivery(id: &str) -> QueuedWebhook {
        QueuedWebhook {
            delivery_id: id.to_string(),
            bot_id: "ci-bot".to_string(),
            webhook_id: "hook-1".to_string(),
            event: None,
            received_at_secs: 1_000,
            body: "{}".to_string(),
            attempts: 0,
            not_before_secs: 0,
        }
    }

    fn ids(items: &[QueuedWebhook]) -> Vec<&str> {
        items.iter().map(|i| i.delivery_id.as_str()).collect()
    }

    /// The daemon can end between two of them: an update, a crash.
    #[test]
    fn a_delivery_stays_until_it_is_dealt_with() {
        let tmp = TempDir::new().unwrap();
        let queue = OfflineWebhookQueue::in_data_dir(tmp.path());
        for id in ["a", "b", "c"] {
            queue.enqueue(&delivery(id), 1_000).unwrap();
        }
        let due = queue.due("ci-bot", 1_010).unwrap();
        queue.done(&due[0], 1_010).unwrap();
        queue.enqueue(&delivery("d"), 1_011).unwrap();

        let after_a_restart = OfflineWebhookQueue::in_data_dir(tmp.path());
        let left = after_a_restart.due("ci-bot", 1_020).unwrap();
        assert_eq!(ids(&left), ["b", "c", "d"]);
    }

    #[test]
    fn a_delivery_that_fails_is_tried_later_and_not_for_ever() {
        let tmp = TempDir::new().unwrap();
        let queue = OfflineWebhookQueue::in_data_dir(tmp.path());
        queue.enqueue(&delivery("a"), 1_000).unwrap();
        let mut now = 1_000;
        let mut waits = Vec::new();
        loop {
            let due = queue.due("ci-bot", now).unwrap();
            assert_eq!(ids(&due), ["a"]);
            if !queue.failed(&due[0], now).unwrap() {
                break;
            }
            let failed_at = now;
            while queue.due("ci-bot", now).unwrap().is_empty() {
                now += 1;
            }
            waits.push(now - failed_at);
        }
        assert_eq!(waits, [30, 120, 480, 1_920]);
        assert!(queue.due("ci-bot", now + 40_000).unwrap().is_empty());
        queue.try_again("ci-bot", now).unwrap();
        assert_eq!(ids(&queue.due("ci-bot", now).unwrap()), ["a"]);
    }

    #[test]
    fn deliveries_that_come_while_others_are_dealt_with_are_kept() {
        let tmp = TempDir::new().unwrap();
        let queue = OfflineWebhookQueue::in_data_dir(tmp.path());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for n in 0..60 {
                    queue.enqueue(&delivery(&format!("in-{n}")), 1_000).unwrap();
                }
            });
            scope.spawn(|| {
                for _ in 0..60 {
                    for item in queue.due("ci-bot", 1_000).unwrap() {
                        if item.delivery_id.ends_with('0') {
                            queue.done(&item, 1_000).unwrap();
                        }
                    }
                }
            });
        });
        let left = queue.due("ci-bot", 1_000).unwrap();
        let kept = left.iter().filter(|i| !i.delivery_id.ends_with('0'));
        assert_eq!(kept.count(), 54);
    }

    #[test]
    fn a_delivery_that_was_not_taken_may_come_again() {
        let guard = ReplayGuard::new(60, 10);
        guard.check_and_record("d-1", 100).unwrap();
        guard.forget("d-1");
        guard.check_and_record("d-1", 101).unwrap();
        assert_eq!(
            guard.check_and_record("d-1", 102),
            Err(WebhookError::ReplayDetected)
        );
    }
}
