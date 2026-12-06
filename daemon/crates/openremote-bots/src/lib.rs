//! Standalone file-first Bot domain crate for OpenRemote.
//!
//! Modules:
//! - [`model`] - `bot.json`, typed connector configs (keychain refs only), validation, and 3-hop handoff guards.
//! - [`store`] - file-first bot directory store (`SOUL.md`, `MEMORY.md`, `MEMORY.history/` with 1-click Undo, atomic writes).
//! - [`acl`] - fail-closed "Who can ask" per-connector allowlists and event filters.
//! - [`brief`] - Bot Brief builder with prompt-injection guardrails, mode flags, and transport attribution.
//! - [`guard`] - deterministic Safety Guard rule engine (`ExplicitDeny > HardcodedHighRiskGuard > ExplicitAllow > DefaultAsk`).
//! - [`import`] - secret-stripping importer for Orca, PandaCode, OpenClaw, and plain Markdown bot folders.
//! - [`templates`] - 12 curated starter templates.

pub mod acl;
pub mod brief;
pub mod guard;
pub mod import;
pub mod model;
pub mod store;
pub mod templates;

pub use acl::{AccessDecision, AccessRequest, BotAcl, ConnectorAcl, DenyReason, OwnerIdentity};
pub use brief::{
    BotBrief, BotBriefInput, BriefConstraints, BriefMode, ExternalTriggerContext, build_bot_brief,
    format_attributed_message,
};
pub use guard::{
    GuardAction, GuardAuditEntry, GuardDecision, GuardRequest, GuardRule, GuardRuleKind,
    GuardSource, MatchMode, SafetyGuard, detect_high_risk_ids,
};
pub use import::{
    ImportLayout, ImportOptions, ImportReport, ImportScan, SkipReason, SkippedItem,
    import_bot_folder, is_secret_dirname, is_secret_filename, scan_import_folder,
};
pub use model::{
    BotAutomationSpec, BotConfig, BotError, BotThreadStatus, ConnectorConfig, ConnectorKind,
    ConnectorsConfig, DiscordConnector, GithubConnector, GoogleConnector, HandoffEnvelope,
    LinearConnector, MAX_BOT_ID_LEN, MAX_HANDLE_LEN, MAX_HANDOFF_HOPS, MAX_KEYCHAIN_REF_LEN,
    MemoryMode, MemorySnapshot, PermissionMode, SCHEMA_VERSION, SlackConnector, TelegramConnector,
    WebhookConnector, check_handoff_hop, looks_like_raw_secret, normalize_handle, now_ms,
    slugify_bot_id, validate_bot_id, validate_handle, validate_keychain_ref,
};
pub use store::{BotRecord, BotStore, UndoMemoryResult};
pub use templates::{BotTemplate, find_template, starter_templates};
