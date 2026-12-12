//! Standalone file-first Bot domain crate for OpenRemote.
//!
//! Modules:
//! - [`model`] - `bot.json` (v1/v2), backend descriptors, typed connector configs, groups, validation, and 3-hop handoff guards.
//! - [`store`] - file-first bot directory store (`SOUL.md`, `MEMORY.md`, `MEMORY.history/` with 1-click Undo, soft delete, duplicate, reset, groups).
//! - [`preferences`] - per-user roster preferences (`pinned`, `hidden`, `paused_for_user`, notification level).
//! - [`acl`] - fail-closed "Who can ask" per-connector allowlists and event filters.
//! - [`brief`] - Bot Brief builder with prompt-injection guardrails, mode flags, memory envelopes, and transport attribution.
//! - [`guard`] - deterministic Safety Guard rule engine (`ExplicitDeny > HardcodedHighRiskGuard > ExplicitAllow > DefaultAsk`).
//! - [`import`] - secret-stripping importer for Orca, PandaCode, OpenClaw, and plain Markdown bot folders.
//! - [`templates`] - 12 curated starter templates.
//! - [`routines`] - unified Routines, Goals, Proactive Checks, NL RoutineBox parser, safety floors/fatigue, and Chief of Staff.
//! - [`memory`] - dual-tier Personal + Bot-scoped reviewed memory store, hybrid recall, `MEMORY.md` projection, and cross-assistant import.
//! - [`policy`] - 6 semantic action kinds, session-created resource exemption, Cedar-style fail-closed Boundaries, What-If simulator, RunAssertion, and formula-safe CSV audit.
//! - [`reliability`] - SSRF target guard, turn reliability loops, `SENSITIVE_FIELD` demonstration redactor, and skill tool narrowing / `search_tools` virtualization.
//! - [`artifacts`] - 6 strict typed Artifact kinds, `if_version` locking, atomic exact edits, RFC 6902 patch, comments, sharing, and OOXML builders.

pub mod acl;
pub mod artifacts;
pub mod brief;
pub mod guard;
pub mod hash;
pub mod import;
pub mod memory;
pub mod model;
pub mod policy;
pub mod preferences;
pub mod reliability;
pub mod routines;
pub mod store;
pub mod templates;

pub use acl::{AccessDecision, AccessRequest, BotAcl, ConnectorAcl, DenyReason, OwnerIdentity};
pub use artifacts::{
    ArtifactBundle, ArtifactComment, ArtifactCommentThread, ArtifactError, ArtifactKind,
    ArtifactMeta, ArtifactStore, ArtifactVersionMeta, ArtifactVisibility, ExactEditOp, JsonPatchOp,
    ValidationIssue, build_ooxml_entries, validate_artifact_content,
};
pub use brief::{
    BotBrief, BotBriefInput, BriefConstraints, BriefMode, ExternalTriggerContext, build_bot_brief,
    format_attributed_message, format_memory_context_envelope,
};
pub use guard::{
    GuardAction, GuardAuditEntry, GuardDecision, GuardRequest, GuardRule, GuardRuleKind,
    GuardSource, MatchMode, SafetyGuard, detect_high_risk_ids,
};
pub use hash::{constant_time_eq, hmac_sha256_bytes, hmac_sha256_hex, sha256_bytes, sha256_hex};
pub use import::{
    ImportLayout, ImportOptions, ImportReport, ImportScan, SkipReason, SkippedItem,
    import_bot_folder, is_secret_dirname, is_secret_filename, scan_import_folder,
};
pub use memory::{
    MemoryImportCandidate, MemoryRecord, MemoryReviewState, MemoryScope, MemorySource,
    MemorySourceKind, MemorySourceOption, MemoryStore, cross_assistant_import_prompt,
    curated_memory_source_options, is_explicit_user_remember, normalize_memory_hash,
};
pub use model::{
    BotAutomationSpec, BotBackend, BotConfig, BotError, BotGroup, BotThreadStatus, BotVisibility,
    ConnectorConfig, ConnectorKind, ConnectorsConfig, DiscordConnector, GithubConnector,
    GoogleConnector, HandoffEnvelope, LinearConnector, MAX_BOT_ID_LEN, MAX_HANDLE_LEN,
    MAX_HANDOFF_HOPS, MAX_KEYCHAIN_REF_LEN, MemoryMode, MemorySnapshot, PermissionMode,
    SCHEMA_VERSION, SlackConnector, TelegramConnector, WebhookConnector, check_handoff_hop,
    looks_like_raw_secret, normalize_handle, now_ms, slugify_bot_id, validate_bot_id,
    validate_handle, validate_keychain_ref,
};
pub use policy::{
    ActionClassifyInput, ApprovalDecisionKind, ApprovalPreferences, AuditEvent, AuditQuery,
    BoundaryEffect, BoundaryReplayFlip, BoundaryRule, ConversationGrant, CredentialKind,
    InitiatorKind, MAX_CSV_EXPORT_ROWS, PendingApproval, PolicyError, PolicyEvalContext,
    PolicyStore, PolicyVerdict, RunAssertion, SemanticActionKind, SemanticClassification,
    SessionCreationRecord, VALID_BOUNDARY_ACTIONS, WhatIfLayerResult, WhatIfResult,
    classify_semantic_action, escape_formula_safe_csv_cell, translate_boundary,
};
pub use preferences::{BotPreferencePatch, BotUserPreference, NotifyLevel, PreferencesStore};
pub use reliability::{
    ContextOverflowInfo, DemonstrationStep, LoopVerdict, MAX_STOP_HOOK_NUDGES, OverflowPart,
    PROVIDER_MAX_TOOL_SCHEMAS, SILENT_STEP_PROGRESS_THRESHOLD, SkillToolBinding,
    TOOL_NARROWING_FAST_PATH_MAX, TOOL_VIRTUALIZATION_THRESHOLD, TargetGuardError, ToolDescriptor,
    ToolSelectionPlan, TurnReliability, agui_framework_presets, compact_tool_output,
    is_sensitive_field_label, parse_context_overflow, plan_tools_for_turn, redact_pii_and_tokens,
    safety_refusal_fallback, sanitize_demonstration_step, search_deferred_tools,
    validate_remote_target_url, validate_resolved_ip,
};
pub use routines::{
    CHIEF_CLOSED_RETENTION_MS, CheckIn, CheckInCadence, CheckInFeedback, CheckInItem,
    ChiefClosedItem, ChiefItemDisposition, ChiefOfStaffConfig, CoverageMode, CronSchedule,
    DEFAULT_CHIEF_INSTRUCTIONS, FATIGUE_FAILURE_LIMIT, FatigueAlert, Goal, GoalProgressEntry,
    GoalStatus, GoalTrigger, InstructionVersion, MAX_CHIEF_BOTS_PER_SWEEP,
    MAX_ENABLED_ROUTINES_PER_USER, MAX_UNATTENDED_STEPS, MIN_ROUTINE_INTERVAL_MINS,
    MISSED_WINDOW_GRACE_MS, MergedRoutineRow, PROACTIVITY_AUTO_PAUSE_IGNORED, Routine, RoutineBand,
    RoutineDraft, RoutineError, RoutineReadOutcome, RoutineRunRecord, RoutinesStore, RunOutcome,
    parse_routine_sentence,
};
pub use store::{BotRecord, BotStore, UndoMemoryResult};
pub use templates::{BotTemplate, find_template, starter_templates};
