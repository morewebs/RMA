//! Local-only daemon backend for OpenRemote Bots: Axum HTTP router,
//! self-scoped Bot MCP tools, HMAC-SHA256 webhook verification with offline
//! queuing, outbound-only connector normalization, isolated secret storage,
//! and an immutable per-bot JSONL activity log.

pub mod connectors;
pub mod mcp;
pub mod routes;
pub mod secrets;
pub mod webhook;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openremote_bots::{BotError, BotStore, ConnectorKind, GuardRule, now_ms};
use openremote_core::fsx;
use serde::{Deserialize, Serialize};

pub use routes::router;
use secrets::{FileSecretStore, SecretStore};
use webhook::{OfflineWebhookQueue, ReplayGuard};

const ACTIVITY_JSONL: &str = "activity.jsonl";
const QUESTIONS_JSON: &str = "questions.json";
const GUARD_RULES_JSON: &str = "guard.json";

/// Immutable audit record written to `<data_dir>/bots/<bot-id>/activity.jsonl`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotActivityEntry {
    pub timestamp_ms: i64,
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<ConnectorKind>,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_decision: Option<String>,
    pub summary: String,
}

impl BotActivityEntry {
    /// Creates a new activity record stamped with the current Unix time in ms.
    pub fn new(
        bot_id: impl Into<String>,
        action: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            timestamp_ms: now_ms(),
            bot_id: bot_id.into(),
            actor: None,
            connector: None,
            action: action.into(),
            approval_decision: None,
            summary: summary.into(),
        }
    }
}

/// Pending question surfaced by `bot_ask_user` into the bot's Needs You inbox.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotQuestion {
    pub id: String,
    pub bot_id: String,
    pub question: String,
    #[serde(default)]
    pub suggested_replies: Vec<String>,
    pub created_at: i64,
}

/// Shared state backing the `/bots` router and self-scoped Bot MCP tools.
#[derive(Clone)]
pub struct BotsState {
    pub store: BotStore,
    pub secrets: Arc<dyn SecretStore>,
    pub webhook_queue: OfflineWebhookQueue,
    pub replay_guard: Arc<ReplayGuard>,
    io_lock: Arc<Mutex<()>>,
}

impl BotsState {
    /// Creates bot backend state rooted under `data_dir` using the default
    /// owner-only file-backed secret store (`<data_dir>/bots-secrets.json`).
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let dir = data_dir.into();
        let secrets = Arc::new(FileSecretStore::in_data_dir(&dir));
        Self::with_secrets(dir, secrets)
    }

    /// Creates bot backend state using a caller-supplied [`SecretStore`]
    /// backend (such as an OS keychain adapter or an in-memory store in tests).
    pub fn with_secrets(data_dir: impl Into<PathBuf>, secrets: Arc<dyn SecretStore>) -> Self {
        let dir = data_dir.into();
        Self {
            store: BotStore::new(&dir),
            secrets,
            webhook_queue: OfflineWebhookQueue::in_data_dir(&dir),
            replay_guard: Arc::new(ReplayGuard::default()),
            io_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Appends one immutable audit entry to `<bot-id>/activity.jsonl`.
    pub fn record_activity(&self, entry: &BotActivityEntry) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(&entry.bot_id)?;
        let path = dir.join(ACTIVITY_JSONL);
        let mut line = serde_json::to_string(entry)?;
        line.push('\n');

        let _guard = self.lock_io()?;
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        file.write_all(line.as_bytes())?;
        file.sync_data()?;
        fsx::restrict(&path)?;
        Ok(())
    }

    /// Returns up to `limit` activity records for `bot_id`, newest first.
    /// Tolerates a truncated final line left by an abrupt crash.
    pub fn list_activity(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotActivityEntry>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(ACTIVITY_JSONL);
        let _guard = self.lock_io()?;
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(BotError::Io(err)),
        };

        let lines: Vec<&str> = raw.lines().collect();
        let mut entries = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<BotActivityEntry>(trimmed) {
                Ok(entry) => entries.push(entry),
                Err(_) if idx + 1 == lines.len() => break,
                Err(err) => return Err(BotError::Json(err)),
            }
        }
        entries.reverse();
        if entries.len() > limit {
            entries.truncate(limit);
        }
        Ok(entries)
    }

    /// Persists a question posted by `bot_ask_user` into `<bot-id>/questions.json`.
    pub fn record_question(&self, question: &BotQuestion) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(&question.bot_id)?;
        let path = dir.join(QUESTIONS_JSON);
        let _guard = self.lock_io()?;
        let mut items = read_json_vec::<BotQuestion>(&path)?;
        items.push(question.clone());
        write_json_private(&path, &items)
    }

    /// Lists recorded questions for `bot_id` in chronological order.
    pub fn list_questions(&self, bot_id: &str) -> Result<Vec<BotQuestion>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        read_json_vec(&dir.join(QUESTIONS_JSON))
    }

    /// Reads per-bot Safety Guard allow/deny rules from `<bot-id>/guard.json`.
    pub fn read_guard_rules(&self, bot_id: &str) -> Result<Vec<GuardRule>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        read_json_vec(&dir.join(GUARD_RULES_JSON))
    }

    /// Writes per-bot Safety Guard allow/deny rules atomically to `<bot-id>/guard.json`.
    pub fn write_guard_rules(&self, bot_id: &str, rules: &[GuardRule]) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        write_json_private(&dir.join(GUARD_RULES_JSON), rules)
    }

    fn existing_bot_dir(&self, bot_id: &str) -> Result<PathBuf, BotError> {
        let _ = self.store.get_bot(bot_id)?;
        self.store.bot_dir(bot_id)
    }

    fn lock_io(&self) -> Result<std::sync::MutexGuard<'_, ()>, BotError> {
        self.io_lock
            .lock()
            .map_err(|_| BotError::Io(std::io::Error::other("bots io lock poisoned")))
    }
}

fn read_json_vec<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>, BotError> {
    match fs::read_to_string(path) {
        Ok(raw) => Ok(serde_json::from_str(&raw)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(BotError::Io(err)),
    }
}

fn write_json_private<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), BotError> {
    let mut encoded = serde_json::to_string_pretty(value)?;
    encoded.push('\n');
    fsx::write_private(path, encoded.as_bytes())?;
    Ok(())
}
