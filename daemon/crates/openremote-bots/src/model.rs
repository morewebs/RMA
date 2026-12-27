//! Domain types, validation rules, connector definitions, and handoff guards.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current JSON schema version for bot configuration files.
pub const SCHEMA_VERSION: u32 = 1;

/// Maximum number of bot-to-bot handoffs permitted for a single work item.
pub const MAX_HANDOFF_HOPS: u8 = 3;

/// Maximum length of a bot directory identifier.
pub const MAX_BOT_ID_LEN: usize = 64;

/// Maximum length of a bot `@handle` (excluding the leading `@`).
pub const MAX_HANDLE_LEN: usize = 48;

/// Maximum length of a keychain reference identifier.
pub const MAX_KEYCHAIN_REF_LEN: usize = 128;

/// Errors returned by the file-first bot store and helper modules.
#[derive(Debug, Error)]
pub enum BotError {
    #[error(
        "invalid bot id '{0}': must be 1..=64 lowercase ASCII letters, digits, '-' or '_' starting with a letter or digit"
    )]
    InvalidBotId(String),
    #[error(
        "invalid bot handle '{0}': must be 1..=48 lowercase ASCII letters, digits, '-' or '_' starting with a letter or digit"
    )]
    InvalidHandle(String),
    #[error("invalid connector configuration: {0}")]
    InvalidConnector(String),
    #[error(
        "raw secret rejected in '{field}': store secrets in the OS keychain and reference them by id"
    )]
    RawSecretRejected { field: String },
    #[error("bot not found: {0}")]
    NotFound(String),
    #[error("bot already exists: {0}")]
    AlreadyExists(String),
    #[error("no memory history snapshot available for bot '{0}'")]
    NoMemoryHistory(String),
    #[error("invalid memory snapshot id '{0}'")]
    InvalidSnapshotId(String),
    #[error("handoff hop limit exceeded: hop {hops} exceeds maximum of {max}")]
    HandoffHopLimitExceeded { hops: u8, max: u8 },
    #[error("bot '{0}' cannot hand off to itself")]
    SelfHandoff(String),
    #[error("import source error: {0}")]
    ImportSource(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Returns current Unix time in milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn default_true() -> bool {
    true
}

pub(crate) fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Returns true for legacy Windows DOS device names that cannot safely name a
/// file or directory on NTFS/FAT filesystems.
fn is_windows_reserved_name(name: &str) -> bool {
    matches!(
        name,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn is_valid_slug(value: &str, max_len: usize) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > max_len {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

/// Validates a bot identifier against path traversal and cross-platform
/// filesystem restrictions.
pub fn validate_bot_id(id: &str) -> Result<(), BotError> {
    if !is_valid_slug(id, MAX_BOT_ID_LEN) || is_windows_reserved_name(id) {
        return Err(BotError::InvalidBotId(id.to_string()));
    }
    Ok(())
}

/// Validates a bot handle (without a leading `@`).
pub fn validate_handle(handle: &str) -> Result<(), BotError> {
    if !is_valid_slug(handle, MAX_HANDLE_LEN) {
        return Err(BotError::InvalidHandle(handle.to_string()));
    }
    Ok(())
}

/// Strips an optional leading `@`, lowercases, and validates a bot handle.
pub fn normalize_handle(raw: &str) -> Result<String, BotError> {
    let trimmed = raw.trim().trim_start_matches('@').to_ascii_lowercase();
    validate_handle(&trimmed)?;
    Ok(trimmed)
}

/// Converts an arbitrary label into a safe lowercase bot identifier slug.
/// Falls back to `"imported-bot"` when the input contains no ASCII letters or digits.
pub fn slugify_bot_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= MAX_BOT_ID_LEN {
            break;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '_').to_string();
    if trimmed.is_empty() || is_windows_reserved_name(&trimmed) {
        "imported-bot".to_string()
    } else {
        trimmed
    }
}

/// Checks whether a string looks like a pasted raw secret instead of an OS
/// keychain reference identifier.
pub fn looks_like_raw_secret(value: &str) -> bool {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();

    const SECRET_PREFIXES: &[&str] = &[
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "xapp-",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "lin_api_",
        "sk-",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "whsec_",
        "ya29.",
        "npm_",
        "pypi-",
        "bearer ",
        "basic ",
        "-----begin",
    ];
    if SECRET_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }

    // AWS access key ids (`AKIA...` / `ASIA...`) and Google API keys (`AIza...`)
    // are contiguous token strings, so require length >= 16 and no `/` separator
    // to avoid false positives on keychain paths like `asia/slack-bot`.
    if trimmed.len() >= 16
        && !trimmed.contains('/')
        && (trimmed.starts_with("AKIA")
            || trimmed.starts_with("ASIA")
            || trimmed.starts_with("AIza"))
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return true;
    }

    // Telegram Bot API tokens follow `<bot_id>:<secret>` with at least 6 digits
    // before the colon and 20+ token characters after it.
    if let Some((left, right)) = trimmed.split_once(':') {
        if left.len() >= 6
            && left.bytes().all(|b| b.is_ascii_digit())
            && right.len() >= 20
            && !right.contains(':')
        {
            return true;
        }
    }

    // Discord bot tokens are three base64-like segments separated by dots.
    let dot_parts: Vec<&str> = trimmed.split('.').collect();
    if dot_parts.len() == 3
        && dot_parts[0].len() >= 20
        && dot_parts[1].len() >= 6
        && dot_parts[2].len() >= 20
        && dot_parts.iter().all(|p| {
            p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
    {
        return true;
    }

    // JWTs start with base64url-encoded JSON header (`eyJ`).
    if trimmed.starts_with("eyJ") && dot_parts.len() == 3 && trimmed.len() >= 40 {
        return true;
    }

    false
}

/// Validates that a connector credential field stores a keychain reference id
/// rather than a raw token or multiline secret.
pub fn validate_keychain_ref(field: &str, value: &str) -> Result<(), BotError> {
    if value.is_empty() || value.len() > MAX_KEYCHAIN_REF_LEN {
        return Err(BotError::InvalidConnector(format!(
            "'{field}' must be 1..={MAX_KEYCHAIN_REF_LEN} characters"
        )));
    }
    if looks_like_raw_secret(value) {
        return Err(BotError::RawSecretRejected {
            field: field.to_string(),
        });
    }
    let valid_chars = value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'));
    if !valid_chars {
        return Err(BotError::InvalidConnector(format!(
            "'{field}' may only contain ASCII letters, digits, '-', '_', '.', ':' or '/'"
        )));
    }
    Ok(())
}

/// Approval policy for actions requested by a bot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Every gated action waits for explicit human approval (safe default).
    #[default]
    AskForApproval,
    /// Only read-only inspection tools may run.
    ReadOnly,
    /// Edits inside the bot's isolated workspace are allowed without pausing
    /// outside Safety Guard checks.
    WorkspaceWrite,
    /// Broad access; requires an explicit user warning when external
    /// connectors are enabled.
    FullAccess,
}

impl PermissionMode {
    /// Returns true when pairing this permission mode with teammates or
    /// external webhooks requires a prominent warning.
    pub fn requires_external_exposure_warning(&self) -> bool {
        matches!(self, Self::FullAccess)
    }

    /// Human-readable label safe for UI and brief copy.
    pub fn label(&self) -> &'static str {
        match self {
            Self::AskForApproval => "Ask for approval",
            Self::ReadOnly => "Read only",
            Self::WorkspaceWrite => "Workspace write",
            Self::FullAccess => "Full access",
        }
    }

    /// Canonical OpenRemote session permission word enforced when spawning
    /// a Bot session so a Bot's policy is honored by the runtime App.
    pub fn to_canonical_session_word(&self) -> &'static str {
        match self {
            Self::ReadOnly => "plan",
            Self::AskForApproval => "manual",
            Self::WorkspaceWrite => "accept_edits",
            Self::FullAccess => "bypass_permissions",
        }
    }
}

/// Execution backend bound to a Bot: a local/peer RMA App, a remote AG-UI
/// HTTP/SSE endpoint, or a remote Mastra server.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BotBackend {
    LocalApp {
        harness_id: String,
    },
    RemoteAgUi {
        endpoint: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        framework: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_header_secret_ref: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callback_token_sha256: Option<String>,
    },
    RemoteMastra {
        base_url: String,
        agent_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_header_secret_ref: Option<String>,
    },
}

/// Visibility of a Bot within the workspace or organization.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotVisibility {
    #[default]
    Private,
    Public,
}

/// Persisted multi-Bot handoff and collaboration group.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub bot_ids: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: i64,
}

/// Controls whether OpenRemote injects `MEMORY.md` or lets the App manage its
/// own native auto-memory without fighting over duplicate notes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum MemoryMode {
    #[default]
    #[serde(rename = "openremote")]
    Openremote,
    #[serde(rename = "harness_native")]
    HarnessNative,
}

/// Persistent bot manifest stored at `<data_dir>/bots/<bot-id>/bot.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotConfig {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub handle: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    pub harness_id: String,
    /// The added account of that App this bot runs on. None is the App's
    /// existing sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BotBackend>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub visibility: BotVisibility,
    /// The bot changes files only in its folder.
    #[serde(default)]
    pub isolated_computer: bool,
    /// Its owner has chosen that since it holds. It was a setting before it
    /// did anything, so one saved then is asked about once.
    #[serde(default)]
    pub folder_limit_answered: bool,
    #[serde(default)]
    pub permission_mode: PermissionMode,
    #[serde(default)]
    pub memory_mode: MemoryMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegation_bot_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_slugs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model_connection_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_around_cron: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_upkeep_cron: Option<String>,
    /// The project folder a new conversation with this bot starts in. None is
    /// the bot's own workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub works_in: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
}

impl BotConfig {
    /// Creates a new bot configuration with safe defaults (ask-for-approval
    /// permission mode, OpenRemote memory mode, enabled and unpaused).
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        handle: impl Into<String>,
        harness_id: impl Into<String>,
    ) -> Result<Self, BotError> {
        let id = id.into();
        let handle = normalize_handle(&handle.into())?;
        validate_bot_id(&id)?;
        Ok(Self {
            version: SCHEMA_VERSION,
            id,
            name: name.into().trim().to_string(),
            title: None,
            handle,
            avatar: None,
            machine_id: None,
            harness_id: harness_id.into().trim().to_string(),
            app_account_id: None,
            backend: None,
            model: None,
            effort: None,
            visibility: BotVisibility::Private,
            isolated_computer: false,
            folder_limit_answered: false,
            permission_mode: PermissionMode::AskForApproval,
            memory_mode: MemoryMode::Openremote,
            delegation_bot_ids: Vec::new(),
            skill_slugs: Vec::new(),
            default_model_connection_id: None,
            look_around_cron: None,
            memory_upkeep_cron: None,
            works_in: None,
            enabled: true,
            paused: false,
            owner_id: None,
            owner_name: None,
            created_at: now_ms(),
            deleted_at: None,
        })
    }

    /// Validates identifiers and backend secret references stored inside this config.
    pub fn validate(&self) -> Result<(), BotError> {
        validate_bot_id(&self.id)?;
        validate_handle(&self.handle)?;
        if let Some(ref backend) = self.backend {
            match backend {
                BotBackend::LocalApp { .. } => {}
                BotBackend::RemoteAgUi {
                    auth_header_secret_ref,
                    ..
                } => {
                    if let Some(secret_ref) = auth_header_secret_ref {
                        validate_keychain_ref("backend.auth_header_secret_ref", secret_ref)?;
                    }
                }
                BotBackend::RemoteMastra {
                    auth_header_secret_ref,
                    ..
                } => {
                    if let Some(secret_ref) = auth_header_secret_ref {
                        validate_keychain_ref("backend.auth_header_secret_ref", secret_ref)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns true when the bot is enabled, not paused, and not soft-deleted.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.paused && self.deleted_at.is_none()
    }

    /// Returns true when this bot has been soft-deleted (retained as tombstone).
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// Resolves the effective backend, defaulting to `LocalApp { harness_id }`.
    pub fn effective_backend(&self) -> BotBackend {
        self.backend
            .clone()
            .unwrap_or_else(|| BotBackend::LocalApp {
                harness_id: self.harness_id.clone(),
            })
    }

    /// Returns true when `target_bot_id` is explicitly granted in `delegation_bot_ids`.
    pub fn can_delegate_to(&self, target_bot_id: &str) -> bool {
        self.delegation_bot_ids.iter().any(|id| id == target_bot_id)
    }
}

/// Supported outbound-only and relay-backed bot connector types.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    Telegram,
    Slack,
    Discord,
    Github,
    Linear,
    Google,
    Webhook,
}

impl ConnectorKind {
    /// Stable lowercase identifier for serialization and audit logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Telegram => "telegram",
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::Github => "github",
            Self::Linear => "linear",
            Self::Google => "google",
            Self::Webhook => "webhook",
        }
    }

    /// Human-readable platform name.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Slack => "Slack",
            Self::Discord => "Discord",
            Self::Github => "GitHub",
            Self::Linear => "Linear",
            Self::Google => "Google",
            Self::Webhook => "Webhook",
        }
    }
}

/// Telegram Bot API long-polling connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelegramConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub bot_token_ref: String,
    #[serde(default)]
    pub allowed_chat_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_timeout_secs: Option<u32>,
}

/// Slack Socket Mode connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub bot_token_ref: String,
    pub app_token_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default = "default_true")]
    pub socket_mode: bool,
}

/// Discord Gateway WebSocket connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscordConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub bot_token_ref: String,
    #[serde(default)]
    pub guild_ids: Vec<String>,
    #[serde(default)]
    pub channel_ids: Vec<String>,
}

/// GitHub App connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub app_credential_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_secret_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<String>,
    #[serde(default)]
    pub repositories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention_handle: Option<String>,
    #[serde(default)]
    pub events: Vec<String>,
}

/// Linear App connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinearConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub oauth_token_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_secret_ref: Option<String>,
    #[serde(default)]
    pub team_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_label: Option<String>,
}

/// Local-OAuth Google (Gmail / Calendar / Drive) connector configuration.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoogleConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub oauth_credential_ref: String,
    #[serde(default)]
    pub gmail_enabled: bool,
    #[serde(default)]
    pub calendar_enabled: bool,
    #[serde(default)]
    pub drive_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_interval_secs: Option<u32>,
}

/// HMAC-signed webhook connector configuration (keychain refs only).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookConnector {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub signing_secret_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_path: Option<String>,
    #[serde(default)]
    pub event_filters: Vec<String>,
}

/// Tagged union of supported connector configurations stored in `connectors.json`.
/// Each inner struct uses `deny_unknown_fields` so raw secret fields such as
/// `token`, `api_key`, or `password` are rejected at deserialization time.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectorConfig {
    Telegram(TelegramConnector),
    Slack(SlackConnector),
    Discord(DiscordConnector),
    Github(GithubConnector),
    Linear(LinearConnector),
    Google(GoogleConnector),
    Webhook(WebhookConnector),
}

impl ConnectorConfig {
    /// Returns the connector's platform kind.
    pub fn kind(&self) -> ConnectorKind {
        match self {
            Self::Telegram(_) => ConnectorKind::Telegram,
            Self::Slack(_) => ConnectorKind::Slack,
            Self::Discord(_) => ConnectorKind::Discord,
            Self::Github(_) => ConnectorKind::Github,
            Self::Linear(_) => ConnectorKind::Linear,
            Self::Google(_) => ConnectorKind::Google,
            Self::Webhook(_) => ConnectorKind::Webhook,
        }
    }

    /// Returns whether this connector entry is currently enabled.
    pub fn is_enabled(&self) -> bool {
        match self {
            Self::Telegram(c) => c.enabled,
            Self::Slack(c) => c.enabled,
            Self::Discord(c) => c.enabled,
            Self::Github(c) => c.enabled,
            Self::Linear(c) => c.enabled,
            Self::Google(c) => c.enabled,
            Self::Webhook(c) => c.enabled,
        }
    }

    /// Validates all keychain reference ids on this connector entry.
    pub fn validate(&self) -> Result<(), BotError> {
        match self {
            Self::Telegram(c) => validate_keychain_ref("telegram.bot_token_ref", &c.bot_token_ref),
            Self::Slack(c) => {
                validate_keychain_ref("slack.bot_token_ref", &c.bot_token_ref)?;
                validate_keychain_ref("slack.app_token_ref", &c.app_token_ref)
            }
            Self::Discord(c) => validate_keychain_ref("discord.bot_token_ref", &c.bot_token_ref),
            Self::Github(c) => {
                validate_keychain_ref("github.app_credential_ref", &c.app_credential_ref)?;
                if let Some(ref secret_ref) = c.webhook_secret_ref {
                    validate_keychain_ref("github.webhook_secret_ref", secret_ref)?;
                }
                Ok(())
            }
            Self::Linear(c) => {
                validate_keychain_ref("linear.oauth_token_ref", &c.oauth_token_ref)?;
                if let Some(ref secret_ref) = c.webhook_secret_ref {
                    validate_keychain_ref("linear.webhook_secret_ref", secret_ref)?;
                }
                Ok(())
            }
            Self::Google(c) => {
                validate_keychain_ref("google.oauth_credential_ref", &c.oauth_credential_ref)
            }
            Self::Webhook(c) => {
                if !is_valid_slug(&c.id, MAX_BOT_ID_LEN) {
                    return Err(BotError::InvalidConnector(format!(
                        "webhook id '{}' must be a lowercase slug",
                        c.id
                    )));
                }
                validate_keychain_ref("webhook.signing_secret_ref", &c.signing_secret_ref)
            }
        }
    }
}

/// Top-level `connectors.json` document for a bot. Contains zero raw secrets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorsConfig {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    #[serde(default)]
    pub connectors: Vec<ConnectorConfig>,
}

impl Default for ConnectorsConfig {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            connectors: Vec::new(),
        }
    }
}

impl ConnectorsConfig {
    /// Validates every connector's keychain reference ids and ensures webhook
    /// ids are unique.
    pub fn validate(&self) -> Result<(), BotError> {
        let mut webhook_ids = BTreeSet::new();
        for connector in &self.connectors {
            connector.validate()?;
            if let ConnectorConfig::Webhook(w) = connector {
                if !webhook_ids.insert(w.id.as_str()) {
                    return Err(BotError::InvalidConnector(format!(
                        "duplicate webhook id '{}'",
                        w.id
                    )));
                }
            }
        }
        Ok(())
    }

    /// Lists distinct enabled connector kinds in deterministic order.
    pub fn enabled_kinds(&self) -> Vec<ConnectorKind> {
        let mut kinds = BTreeSet::new();
        for connector in &self.connectors {
            if connector.is_enabled() {
                kinds.insert(connector.kind());
            }
        }
        kinds.into_iter().collect()
    }

    /// Returns true if at least one external connector is enabled.
    pub fn has_enabled_connectors(&self) -> bool {
        self.connectors.iter().any(ConnectorConfig::is_enabled)
    }
}

/// Status of a tracked bot thread in the bot inbox.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotThreadStatus {
    NeedsYou,
    #[default]
    InProgress,
    Waiting,
    Closed,
}

/// Scheduled or event-triggered automation definition attached to a bot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotAutomationSpec {
    pub id: String,
    pub name: String,
    pub trigger_type: String,
    pub schedule_or_event: String,
    pub prompt: String,
    #[serde(default = "default_true")]
    pub paused: bool,
}

/// Metadata describing one snapshot inside `<bot-id>/MEMORY.history/`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    /// Snapshot filename, formatted as `<YYYYMMDDTHHMMSSZ>-<seq>.md`.
    pub id: String,
    /// UTC timestamp segment (`YYYYMMDDTHHMMSSZ`).
    pub timestamp: String,
    /// Monotonic per-bot sequence number ensuring deterministic ordering even
    /// when multiple writes land in the same second.
    pub seq: u32,
    /// Snapshot size in bytes.
    pub size_bytes: u64,
}

/// Checks whether another bot-to-bot handoff is permitted given `current_hops`
/// completed so far, returning the incremented hop count on success.
pub fn check_handoff_hop(current_hops: u8) -> Result<u8, BotError> {
    if current_hops >= MAX_HANDOFF_HOPS {
        return Err(BotError::HandoffHopLimitExceeded {
            hops: current_hops.saturating_add(1),
            max: MAX_HANDOFF_HOPS,
        });
    }
    Ok(current_hops + 1)
}

/// Envelope passed along bot-to-bot handoffs to enforce the 3-hop cap and
/// retain the routing trail.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HandoffEnvelope {
    pub item_id: String,
    pub from_bot: String,
    pub target_bot: String,
    pub note: String,
    pub hops: u8,
    pub chain: Vec<String>,
}

impl HandoffEnvelope {
    /// Starts the first handoff (hop 1 of `MAX_HANDOFF_HOPS`) from `from_bot`
    /// to `target_bot`.
    pub fn start(
        item_id: impl Into<String>,
        from_bot: impl Into<String>,
        target_bot: impl Into<String>,
        note: impl Into<String>,
    ) -> Result<Self, BotError> {
        let from = normalize_handle(&from_bot.into())?;
        let target = normalize_handle(&target_bot.into())?;
        if from == target {
            return Err(BotError::SelfHandoff(from));
        }
        let hops = check_handoff_hop(0)?;
        Ok(Self {
            item_id: item_id.into(),
            chain: vec![from.clone(), target.clone()],
            from_bot: from,
            target_bot: target,
            note: note.into(),
            hops,
        })
    }

    /// Advances an existing handoff to `next_target`, failing once more than
    /// `MAX_HANDOFF_HOPS` (3) hops would occur.
    pub fn advance(
        &self,
        next_target: impl Into<String>,
        note: impl Into<String>,
    ) -> Result<Self, BotError> {
        let next = normalize_handle(&next_target.into())?;
        if next == self.target_bot {
            return Err(BotError::SelfHandoff(next));
        }
        let hops = check_handoff_hop(self.hops)?;
        let mut chain = self.chain.clone();
        chain.push(next.clone());
        Ok(Self {
            item_id: self.item_id.clone(),
            from_bot: self.target_bot.clone(),
            target_bot: next,
            note: note.into(),
            hops,
            chain,
        })
    }

    /// Returns true if `bot_handle` already appears in the handoff trail.
    pub fn has_visited(&self, bot_handle: &str) -> bool {
        let normalized = bot_handle
            .trim()
            .trim_start_matches('@')
            .to_ascii_lowercase();
        self.chain.iter().any(|entry| entry == &normalized)
    }

    /// Remaining hops allowed before the loop guard triggers.
    pub fn remaining_hops(&self) -> u8 {
        MAX_HANDOFF_HOPS.saturating_sub(self.hops)
    }
}
