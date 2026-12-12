//! Layered 4-tier Approvals, 6 Semantic Action Kinds, Session-Created Resource
//! Exemption, Cedar-style fail-closed Boundaries (`forbid` > `permit`), What-If
//! Simulator, Signed Run Assertions, and Queryable Formula-Safe CSV Audit Trail.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::guard::{GuardAction, GuardRequest, GuardRule, SafetyGuard};
use crate::hash::{constant_time_eq, hmac_sha256_hex};
use crate::model::{BotError, ConnectorKind, now_ms};
use crate::store::write_atomic;

const POLICY_STATE_FILE: &str = "policy-state.json";
const AUDIT_EVENTS_FILE: &str = "audit-events.jsonl";
/// Maximum audit rows returned by a single CSV export.
pub const MAX_CSV_EXPORT_ROWS: usize = 5_000;

/// Errors returned by policy and boundary validation.
#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("invalid boundary rule '{0}': {1}")]
    InvalidBoundary(String, String),
    #[error("approval not found: {0}")]
    NotFound(String),
    #[error("bot error: {0}")]
    Bot(#[from] BotError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Who initiated a Bot run (carried in signed RunAssertions and audit rows).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InitiatorKind {
    #[default]
    Person,
    Routine,
    Responsibility,
    Memory,
    Handoff,
    Deployment,
    Directory,
    Unknown,
}

impl InitiatorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Routine => "routine",
            Self::Responsibility => "responsibility",
            Self::Memory => "memory",
            Self::Handoff => "handoff",
            Self::Deployment => "deployment",
            Self::Directory => "directory",
            Self::Unknown => "unknown",
        }
    }

    /// True for unattended background runs ("Nobody watching" audit filter).
    pub fn is_nobody_watching(self) -> bool {
        matches!(
            self,
            Self::Routine | Self::Responsibility | Self::Memory | Self::Handoff
        )
    }
}

/// How the caller authenticated to trigger a run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    #[default]
    Session,
    ApiKey,
    AppToken,
    PeerMesh,
}

impl CredentialKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::ApiKey => "api-key",
            Self::AppToken => "app-token",
            Self::PeerMesh => "peer-mesh",
        }
    }
}

/// Cryptographically signed run assertion preventing spoofing across handoffs and callbacks.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunAssertion {
    pub run_id: String,
    pub session_id: String,
    pub bot_id: String,
    pub actor_id: String,
    pub initiator_kind: InitiatorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator_id: Option<String>,
    pub credential_kind: CredentialKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub handoff_depth: u8,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
}

impl RunAssertion {
    fn canonical_payload(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.run_id,
            self.session_id,
            self.bot_id,
            self.actor_id,
            self.initiator_kind.as_str(),
            self.initiator_id.as_deref().unwrap_or(""),
            self.credential_kind.as_str(),
            self.credential_id.as_deref().unwrap_or(""),
            self.handoff_depth,
            self.issued_at_ms,
            self.expires_at_ms
        )
    }

    /// Signs this assertion with `hmac_key`.
    pub fn sign(&self, hmac_key: &[u8]) -> String {
        hmac_sha256_hex(hmac_key, self.canonical_payload().as_bytes())
    }

    /// Verifies signature and expiry at `now_ms_val`.
    pub fn verify(&self, hmac_key: &[u8], signature_hex: &str, now_ms_val: i64) -> bool {
        if now_ms_val > self.expires_at_ms {
            return false;
        }
        let expected = self.sign(hmac_key);
        constant_time_eq(expected.as_bytes(), signature_hex.as_bytes())
    }
}

/// The 6 universal high-consequence semantic action kinds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticActionKind {
    Payment,
    CredentialOrSecurity,
    DeleteOrArchive,
    SendExternal,
    ShareAccess,
    PostOrPublish,
}

impl SemanticActionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Payment => "Payment",
            Self::CredentialOrSecurity => "Password or security change",
            Self::DeleteOrArchive => "Delete or archive",
            Self::SendExternal => "Send to people",
            Self::ShareAccess => "Share access",
            Self::PostOrPublish => "Post or publish",
        }
    }
}

/// Structured action context evaluated by the semantic classifier (prose body is ignored).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ActionClassifyInput {
    #[serde(default)]
    pub tool_name: String,
    #[serde(default)]
    pub destructive_hint: bool,
    #[serde(default)]
    pub read_only_hint: bool,
    #[serde(default)]
    pub action_intent: String, // e.g. "activate", "type", "navigate", "mcp_write", "run_command"
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub element_role: Option<String>,
    #[serde(default)]
    pub element_name: Option<String>,
    #[serde(default)]
    pub input_type: Option<String>,
    /// Prose body content (explicitly ignored by semantic classification).
    #[serde(default)]
    pub prose_body: Option<String>,
}

/// Result of semantic classification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticClassification {
    pub kind: SemanticActionKind,
    /// True when this is a website password/2FA form change requiring human handoff.
    pub requires_human_handoff: bool,
}

/// Classifies an action into one of the 6 semantic action kinds using verb-first
/// tool inspection, URL path-only matching, and UI control semantics while
/// avoiding false positives on read tools, query params, folders, and prose.
pub fn classify_semantic_action(input: &ActionClassifyInput) -> Option<SemanticClassification> {
    if input.read_only_hint {
        return None;
    }

    // 1. Browser / UI control semantics (website password/2FA handoff & payment/send buttons).
    let url_path = input
        .url
        .as_deref()
        .map(extract_url_path_lower)
        .unwrap_or_default();
    let elem_name = input
        .element_name
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let elem_role = input
        .element_role
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let input_type = input
        .input_type
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if input_type == "password"
        || (matches!(input.action_intent.as_str(), "type" | "activate" | "submit")
            && (url_path.contains("/security")
                || url_path.contains("/2fa")
                || url_path.contains("/mfa")
                || url_path.contains("/password"))
            && (elem_name.contains("password")
                || elem_name.contains("2fa")
                || elem_name.contains("passkey")
                || elem_name.contains("security")
                || input_type == "password"))
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::CredentialOrSecurity,
            requires_human_handoff: true,
        });
    }

    if !elem_name.is_empty() && elem_role != "treeitem" && elem_role != "tab" && elem_role != "link"
    {
        if [
            "place your order",
            "place order",
            "pay now",
            "complete purchase",
            "confirm payment",
            "buy now",
            "authorize payment",
        ]
        .iter()
        .any(|p| elem_name.contains(p))
        {
            return Some(SemanticClassification {
                kind: SemanticActionKind::Payment,
                requires_human_handoff: false,
            });
        }
        if elem_role == "button" {
            if elem_name == "send"
                || elem_name.starts_with("send ")
                || elem_name == "reply"
                || elem_name == "submit email"
            {
                return Some(SemanticClassification {
                    kind: SemanticActionKind::SendExternal,
                    requires_human_handoff: false,
                });
            }
            if elem_name == "delete"
                || elem_name.starts_with("delete ")
                || elem_name == "archive"
                || elem_name.starts_with("archive ")
            {
                return Some(SemanticClassification {
                    kind: SemanticActionKind::DeleteOrArchive,
                    requires_human_handoff: false,
                });
            }
            if elem_name == "publish" || elem_name.starts_with("publish ") {
                return Some(SemanticClassification {
                    kind: SemanticActionKind::PostOrPublish,
                    requires_human_handoff: false,
                });
            }
            if elem_name == "share" || elem_name.starts_with("share ") {
                return Some(SemanticClassification {
                    kind: SemanticActionKind::ShareAccess,
                    requires_human_handoff: false,
                });
            }
        }
    }

    // 2. MCP / App tool classification (verb-first, ignoring provider prefix and prose body).
    if input.destructive_hint {
        return Some(SemanticClassification {
            kind: SemanticActionKind::DeleteOrArchive,
            requires_human_handoff: false,
        });
    }

    let tool = input.tool_name.trim();
    if tool.is_empty() {
        return None;
    }
    let tokens: Vec<String> = tool
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if tokens.is_empty() {
        return None;
    }

    // Scan left-to-right for the first action verb (ignoring provider/resource prefixes
    // like `gmail`, `docs`, `hubspot`, `v1`). Read verbs (`get`, `list`, ...) win
    // immediately so `GMAIL_LIST_ARCHIVED` or `DOCS_GET_DELETED` never false-positive.
    let first_action_idx = tokens.iter().position(|t| is_known_verb(t.as_str()))?;
    let verb = tokens[first_action_idx].as_str();
    let tail = &tokens[first_action_idx..];

    if matches!(
        verb,
        "get"
            | "list"
            | "read"
            | "fetch"
            | "search"
            | "find"
            | "view"
            | "show"
            | "inspect"
            | "describe"
            | "overview"
            | "query"
            | "lookup"
    ) {
        return None;
    }
    // `STRIPE_POST_V1_PLANS_OVERVIEW` uses HTTP method `post` on a read-only overview resource.
    if verb == "post" && tail.last().map(String::as_str) == Some("overview") {
        return None;
    }

    if matches!(
        verb,
        "delete" | "remove" | "archive" | "destroy" | "purge" | "trash" | "drop" | "wipe"
    ) {
        return Some(SemanticClassification {
            kind: SemanticActionKind::DeleteOrArchive,
            requires_human_handoff: false,
        });
    }

    if matches!(
        verb,
        "pay" | "charge" | "refund" | "purchase" | "checkout" | "transfer" | "payout"
    ) || (matches!(verb, "create" | "capture" | "confirm")
        && tail.iter().any(|t| {
            matches!(
                t.as_str(),
                "charge"
                    | "payment"
                    | "payout"
                    | "invoice"
                    | "refund"
                    | "transfer"
                    | "subscription"
            )
        }))
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::Payment,
            requires_human_handoff: false,
        });
    }

    if matches!(verb, "rotate" | "revoke" | "reset")
        && tail.iter().any(|t| {
            matches!(
                t.as_str(),
                "password" | "secret" | "token" | "key" | "credential" | "mfa" | "2fa"
            )
        })
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::CredentialOrSecurity,
            requires_human_handoff: false,
        });
    }

    if matches!(verb, "send" | "reply" | "email" | "dm" | "notify")
        || (verb == "post"
            && tail
                .iter()
                .any(|t| matches!(t.as_str(), "message" | "comment" | "reply")))
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::SendExternal,
            requires_human_handoff: false,
        });
    }

    if matches!(verb, "share" | "invite")
        || (matches!(verb, "grant" | "add")
            && tail.iter().any(|t| {
                matches!(
                    t.as_str(),
                    "access" | "permission" | "member" | "collaborator"
                )
            }))
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::ShareAccess,
            requires_human_handoff: false,
        });
    }

    if matches!(verb, "publish" | "broadcast" | "tweet")
        || (verb == "post"
            && tail.iter().any(|t| {
                matches!(
                    t.as_str(),
                    "tweet" | "article" | "blog" | "announcement" | "status"
                )
            }))
    {
        return Some(SemanticClassification {
            kind: SemanticActionKind::PostOrPublish,
            requires_human_handoff: false,
        });
    }

    None
}

fn extract_url_path_lower(raw_url: &str) -> String {
    let without_frag = raw_url.split('#').next().unwrap_or(raw_url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    if let Some(scheme_pos) = without_query.find("://") {
        let after_scheme = &without_query[scheme_pos + 3..];
        if let Some(slash) = after_scheme.find('/') {
            return after_scheme[slash..].to_ascii_lowercase();
        }
        return "/".to_string();
    }
    without_query.to_ascii_lowercase()
}

fn is_known_verb(token: &str) -> bool {
    matches!(
        token,
        "get"
            | "list"
            | "read"
            | "fetch"
            | "search"
            | "find"
            | "view"
            | "show"
            | "inspect"
            | "describe"
            | "overview"
            | "query"
            | "lookup"
            | "delete"
            | "remove"
            | "archive"
            | "destroy"
            | "purge"
            | "trash"
            | "drop"
            | "wipe"
            | "pay"
            | "charge"
            | "refund"
            | "purchase"
            | "checkout"
            | "transfer"
            | "payout"
            | "create"
            | "capture"
            | "confirm"
            | "rotate"
            | "revoke"
            | "reset"
            | "send"
            | "reply"
            | "email"
            | "dm"
            | "notify"
            | "share"
            | "invite"
            | "grant"
            | "add"
            | "publish"
            | "broadcast"
            | "tweet"
            | "post"
    )
}

/// Tracks verified resources created in a session so same-session edit/delete
/// proceeds without prompting until shared, sent, or published externally.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SessionCreationRecord {
    pub session_id: String,
    pub app_id: String,
    pub resource_id: String,
    pub shared_externally: bool,
    pub created_at_ms: i64,
}

/// Allowed Cedar-style action intents in Boundaries.
pub const VALID_BOUNDARY_ACTIONS: &[&str] = &[
    "*",
    "navigate",
    "activate",
    "type",
    "read",
    "read_file",
    "write_file",
    "list_files",
    "download_file",
    "run_command",
    "mcp_read",
    "mcp_write",
    "other",
];

/// Effect of a Boundary policy rule (`forbid` strictly overrides `permit`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryEffect {
    Forbid,
    Permit,
}

/// Schema-checked Cedar-style action boundary rule.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BoundaryRule {
    pub id: String,
    pub name: String,
    pub effect: BoundaryEffect,
    /// Action intent (must belong to `VALID_BOUNDARY_ACTIONS`).
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_pattern: Option<String>,
    /// When `Some(true)`, matches only unattended runs (`initiator.kind != "person"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator_not_person: Option<bool>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional rendered Cedar policy representation for display/export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cedar_text: Option<String>,
}

fn default_true() -> bool {
    true
}

impl BoundaryRule {
    /// Strict schema validation on save (fail-closed on unknown action or empty fields).
    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.id.trim().is_empty() {
            return Err(PolicyError::InvalidBoundary(
                self.id.clone(),
                "id cannot be empty".to_string(),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(PolicyError::InvalidBoundary(
                self.id.clone(),
                "name cannot be empty".to_string(),
            ));
        }
        if !VALID_BOUNDARY_ACTIONS.contains(&self.action.as_str()) {
            return Err(PolicyError::InvalidBoundary(
                self.id.clone(),
                format!(
                    "unknown action '{}'; expected one of {:?}",
                    self.action, VALID_BOUNDARY_ACTIONS
                ),
            ));
        }
        Ok(())
    }

    pub fn matches(&self, ctx: &PolicyEvalContext) -> bool {
        if !self.enabled {
            return false;
        }
        if self.action != "*" && !self.action.eq_ignore_ascii_case(&ctx.action) {
            return false;
        }
        if let Some(ref bid) = self.bot_id {
            if bid != "*" && bid != &ctx.bot_id {
                return false;
            }
        }
        if let Some(ref pat) = self.tool_pattern {
            if !simple_glob_match(pat, &ctx.tool_name) {
                return false;
            }
        }
        if let Some(ref host_pat) = self.host_pattern {
            let host = ctx.host.as_deref().unwrap_or("");
            if !simple_glob_match(host_pat, host) {
                return false;
            }
        }
        if let Some(ref path_pat) = self.path_pattern {
            let path = ctx.file_path.as_deref().unwrap_or("");
            if !simple_glob_match(path_pat, path) {
                return false;
            }
        }
        if let Some(require_unattended) = self.initiator_not_person {
            let is_unattended = ctx.initiator_kind != InitiatorKind::Person;
            if is_unattended != require_unattended {
                return false;
            }
        }
        true
    }

    /// Renders a readable Cedar policy representation matching the rule predicates.
    pub fn render_cedar(&self) -> String {
        let effect = match self.effect {
            BoundaryEffect::Forbid => "forbid",
            BoundaryEffect::Permit => "permit",
        };
        let action_clause = if self.action == "*" {
            "action".to_string()
        } else {
            format!("action == OpenRemote::Action::\"{}\"", self.action)
        };
        let mut conds = Vec::new();
        if let Some(ref bid) = self.bot_id {
            conds.push(format!("principal == OpenRemote::Bot::\"{bid}\""));
        }
        if let Some(ref tool) = self.tool_pattern {
            conds.push(format!("context.tool like \"{tool}\""));
        }
        if let Some(ref host) = self.host_pattern {
            conds.push(format!("context.host like \"{host}\""));
        }
        if let Some(true) = self.initiator_not_person {
            conds.push("context.initiator.kind != \"person\"".to_string());
        }
        if conds.is_empty() {
            format!("{effect} (\n  principal,\n  {action_clause},\n  resource\n);")
        } else {
            format!(
                "{effect} (\n  principal,\n  {action_clause},\n  resource\n)\nwhen {{\n  {}\n}};",
                conds.join(" &&\n  ")
            )
        }
    }
}

/// Natural-language to Boundary rule translator (`POST /boundaries/translate`).
pub fn translate_boundary(english: &str) -> Result<BoundaryRule, PolicyError> {
    let trimmed = english.trim();
    if trimmed.is_empty() {
        return Err(PolicyError::InvalidBoundary(
            "translate".to_string(),
            "description cannot be empty".to_string(),
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let effect = if lower.starts_with("allow ") || lower.starts_with("permit ") {
        BoundaryEffect::Permit
    } else {
        BoundaryEffect::Forbid
    };
    let action = if lower.contains("shell") || lower.contains("command") || lower.contains("bash") {
        "run_command"
    } else if lower.contains("write file") || lower.contains("edit file") {
        "write_file"
    } else if lower.contains("download") {
        "download_file"
    } else if lower.contains("navigate") || lower.contains("visit") || lower.contains("browse") {
        "navigate"
    } else if lower.contains("submit") || lower.contains("click") || lower.contains("form") {
        "activate"
    } else if lower.contains("mcp") || lower.contains("app") {
        "mcp_write"
    } else {
        "*"
    };
    let initiator_not_person = if lower.contains("routine")
        || lower.contains("unattended")
        || lower.contains("nobody watching")
        || lower.contains("background")
    {
        Some(true)
    } else {
        None
    };
    let host_pattern = extract_domain_hint(&lower);
    let mut rule = BoundaryRule {
        id: format!("bnd-{}", Uuid::new_v4().simple()),
        name: trimmed.chars().take(64).collect(),
        effect,
        action: action.to_string(),
        bot_id: None,
        tool_pattern: None,
        host_pattern,
        path_pattern: None,
        initiator_not_person,
        dry_run: false,
        enabled: true,
        cedar_text: None,
    };
    rule.cedar_text = Some(rule.render_cedar());
    rule.validate()?;
    Ok(rule)
}

fn extract_domain_hint(lower: &str) -> Option<String> {
    for tok in lower.split_whitespace() {
        let clean = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '*' && c != '-');
        if clean.contains('.')
            && clean.len() >= 4
            && !clean.starts_with('.')
            && !clean.ends_with('.')
        {
            return Some(format!("*{clean}"));
        }
    }
    None
}

/// Decision options presented on `ApprovalCard`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecisionKind {
    AllowOnce,
    AllowConversation,
    AlwaysAllow,
    Deny,
    DidItMyself,
}

/// Active conversation-scoped grant displayed in `ConversationAllowancesBar`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConversationGrant {
    pub id: String,
    pub session_id: String,
    pub bot_id: String,
    pub tool_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_kind: Option<SemanticActionKind>,
    pub created_at_ms: i64,
}

/// Pending human approval card waiting in chat and Needs You.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PendingApproval {
    pub id: String,
    pub session_id: String,
    pub bot_id: String,
    pub tool_name: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_kind: Option<SemanticActionKind>,
    pub handoff_only: bool,
    pub status: String, // "pending" | "allowed" | "denied" | "did_it_myself"
    pub created_at_ms: i64,
}

/// User-level approval preferences (`Extra Vigilant`, host command policy).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ApprovalPreferences {
    #[serde(default)]
    pub extra_vigilant: bool,
    #[serde(default)]
    pub reviewer_guidance: Option<String>,
}

/// Input context evaluated across all policy & approval layers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolicyEvalContext {
    pub session_id: String,
    pub bot_id: String,
    pub actor_id: String,
    pub action: String,
    pub tool_name: String,
    pub command_or_target: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub resource_id: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub element_role: Option<String>,
    #[serde(default)]
    pub element_name: Option<String>,
    #[serde(default)]
    pub input_type: Option<String>,
    #[serde(default)]
    pub destructive_hint: bool,
    #[serde(default)]
    pub read_only_hint: bool,
    #[serde(default)]
    pub lasting_only: bool,
    #[serde(default)]
    pub initiator_kind: InitiatorKind,
    #[serde(default)]
    pub proactive_origin: bool,
    #[serde(default)]
    pub host_folder_write: bool,
    #[serde(default)]
    pub connector: Option<ConnectorKind>,
}

/// Final verdict produced by `PolicyStore::evaluate`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum PolicyVerdict {
    Allow {
        reason: String,
        #[serde(default)]
        dry_run_forbid_rule: Option<String>,
    },
    Ask {
        reason: String,
        action_kind: Option<SemanticActionKind>,
    },
    Handoff {
        reason: String,
        action_kind: SemanticActionKind,
    },
    Deny {
        reason: String,
        matched_rule_id: Option<String>,
    },
}

/// Per-layer trace row returned by the What-If Simulator (`POST /what-if/check`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WhatIfLayerResult {
    pub layer: String,
    pub outcome: String,
    pub detail: String,
}

/// Complete What-If simulation result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WhatIfResult {
    pub final_verdict: PolicyVerdict,
    pub layers: Vec<WhatIfLayerResult>,
}

/// Immutable audit event stored in `<data_dir>/audit-events.jsonl`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub timestamp_ms: i64,
    pub outcome: String, // "allowed" | "refused" | "failed" | "asked"
    #[serde(default)]
    pub dry_run: bool,
    pub actor_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub initiator_kind: InitiatorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator_id: Option<String>,
    pub credential_kind: CredentialKind,
    pub surface: String, // "app" | "computer" | "governance" | "auth"
    pub action: String,
    pub target_summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rule_id: Option<String>,
}

/// Query filter for `GET /audit-events` and `GET /audit-events/export`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub actor_id: Option<String>,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub nobody_watching: Option<bool>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Replay finding showing an audit event whose outcome flips under a candidate rule.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BoundaryReplayFlip {
    pub audit_event_id: String,
    pub previous_outcome: String,
    pub projected_outcome: String,
    pub action: String,
    pub target_summary: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PolicyStateFile {
    #[serde(default)]
    boundaries: Vec<BoundaryRule>,
    #[serde(default)]
    preferences: ApprovalPreferences,
    #[serde(default)]
    conversation_grants: Vec<ConversationGrant>,
    #[serde(default)]
    always_allow_kinds: Vec<(String, String, Option<SemanticActionKind>)>, // (bot_id, tool_name, kind)
    #[serde(default)]
    session_creations: Vec<SessionCreationRecord>,
    #[serde(default)]
    pending_approvals: Vec<PendingApproval>,
}

/// Persistent policy, approvals, boundaries, and queryable audit store.
#[derive(Clone, Debug)]
pub struct PolicyStore {
    state_path: PathBuf,
    audit_path: PathBuf,
}

impl PolicyStore {
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref();
        Self {
            state_path: dir.join(POLICY_STATE_FILE),
            audit_path: dir.join(AUDIT_EVENTS_FILE),
        }
    }

    fn load(&self) -> Result<PolicyStateFile, PolicyError> {
        match fs::read_to_string(&self.state_path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(PolicyStateFile::default())
            }
            Err(err) => Err(PolicyError::Io(err)),
        }
    }

    fn save(&self, state: &PolicyStateFile) -> Result<(), PolicyError> {
        let mut encoded = serde_json::to_string_pretty(state)?;
        encoded.push('\n');
        write_atomic(&self.state_path, encoded.as_bytes())?;
        Ok(())
    }

    pub fn list_boundaries(&self) -> Result<Vec<BoundaryRule>, PolicyError> {
        Ok(self.load()?.boundaries)
    }

    pub fn save_boundaries(
        &self,
        mut rules: Vec<BoundaryRule>,
    ) -> Result<Vec<BoundaryRule>, PolicyError> {
        for r in &mut rules {
            r.validate()?;
            if r.cedar_text.is_none() {
                r.cedar_text = Some(r.render_cedar());
            }
        }
        let mut state = self.load()?;
        state.boundaries = rules.clone();
        self.save(&state)?;
        Ok(rules)
    }

    pub fn get_preferences(&self) -> Result<ApprovalPreferences, PolicyError> {
        Ok(self.load()?.preferences)
    }

    pub fn update_preferences(
        &self,
        prefs: ApprovalPreferences,
    ) -> Result<ApprovalPreferences, PolicyError> {
        let mut state = self.load()?;
        state.preferences = prefs.clone();
        self.save(&state)?;
        Ok(prefs)
    }

    /// Records a verified resource created in `session_id` (exempt from same-session edit/delete prompts until shared).
    pub fn record_session_creation(
        &self,
        session_id: impl Into<String>,
        app_id: impl Into<String>,
        resource_id: impl Into<String>,
    ) -> Result<(), PolicyError> {
        let mut state = self.load()?;
        let sid = session_id.into();
        let aid = app_id.into();
        let rid = resource_id.into();
        if !state
            .session_creations
            .iter()
            .any(|c| c.session_id == sid && c.app_id == aid && c.resource_id == rid)
        {
            state.session_creations.push(SessionCreationRecord {
                session_id: sid,
                app_id: aid,
                resource_id: rid,
                shared_externally: false,
                created_at_ms: now_ms(),
            });
            self.save(&state)?;
        }
        Ok(())
    }

    /// Flips `shared_externally = true` permanently when a session-created resource is sent/shared/published.
    pub fn mark_resource_shared(
        &self,
        session_id: &str,
        app_id: &str,
        resource_id: &str,
    ) -> Result<(), PolicyError> {
        let mut state = self.load()?;
        let mut changed = false;
        for rec in &mut state.session_creations {
            if rec.session_id == session_id
                && rec.app_id == app_id
                && rec.resource_id == resource_id
            {
                rec.shared_externally = true;
                changed = true;
            }
        }
        if changed {
            self.save(&state)?;
        }
        Ok(())
    }

    pub fn list_conversation_grants(
        &self,
        session_id: Option<&str>,
    ) -> Result<Vec<ConversationGrant>, PolicyError> {
        let state = self.load()?;
        Ok(state
            .conversation_grants
            .into_iter()
            .filter(|g| session_id.is_none_or(|s| g.session_id == s))
            .collect())
    }

    pub fn revoke_conversation_grant(&self, id: &str) -> Result<bool, PolicyError> {
        let mut state = self.load()?;
        let before = state.conversation_grants.len();
        state.conversation_grants.retain(|g| g.id != id);
        let removed = state.conversation_grants.len() != before;
        if removed {
            self.save(&state)?;
        }
        Ok(removed)
    }

    pub fn list_pending_approvals(
        &self,
        bot_id: Option<&str>,
    ) -> Result<Vec<PendingApproval>, PolicyError> {
        let state = self.load()?;
        Ok(state
            .pending_approvals
            .into_iter()
            .filter(|a| a.status == "pending")
            .filter(|a| bot_id.is_none_or(|b| a.bot_id == b))
            .collect())
    }

    pub fn create_pending_approval(
        &self,
        session_id: impl Into<String>,
        bot_id: impl Into<String>,
        tool_name: impl Into<String>,
        summary: impl Into<String>,
        action_kind: Option<SemanticActionKind>,
        handoff_only: bool,
    ) -> Result<PendingApproval, PolicyError> {
        let mut state = self.load()?;
        let item = PendingApproval {
            id: format!("apr-{}", Uuid::new_v4().simple()),
            session_id: session_id.into(),
            bot_id: bot_id.into(),
            tool_name: tool_name.into(),
            summary: summary.into(),
            action_kind,
            handoff_only,
            status: "pending".to_string(),
            created_at_ms: now_ms(),
        };
        state.pending_approvals.push(item.clone());
        self.save(&state)?;
        Ok(item)
    }

    /// Resolves a pending approval, installing conversation or always-allow grants when chosen.
    pub fn decide_approval(
        &self,
        approval_id: &str,
        decision: ApprovalDecisionKind,
    ) -> Result<PendingApproval, PolicyError> {
        let mut state = self.load()?;
        let idx = state
            .pending_approvals
            .iter()
            .position(|a| a.id == approval_id)
            .ok_or_else(|| PolicyError::NotFound(approval_id.to_string()))?;
        let (session_id, bot_id, tool_name, action_kind) = {
            let a = &mut state.pending_approvals[idx];
            a.status = match decision {
                ApprovalDecisionKind::AllowOnce
                | ApprovalDecisionKind::AllowConversation
                | ApprovalDecisionKind::AlwaysAllow => "allowed".to_string(),
                ApprovalDecisionKind::Deny => "denied".to_string(),
                ApprovalDecisionKind::DidItMyself => "did_it_myself".to_string(),
            };
            (
                a.session_id.clone(),
                a.bot_id.clone(),
                a.tool_name.clone(),
                a.action_kind,
            )
        };
        if decision == ApprovalDecisionKind::AllowConversation {
            state.conversation_grants.push(ConversationGrant {
                id: format!("cg-{}", Uuid::new_v4().simple()),
                session_id,
                bot_id,
                tool_name,
                action_kind,
                created_at_ms: now_ms(),
            });
        } else if decision == ApprovalDecisionKind::AlwaysAllow {
            let entry = (bot_id, tool_name, action_kind);
            if !state.always_allow_kinds.contains(&entry) {
                state.always_allow_kinds.push(entry);
            }
        }
        let out = state.pending_approvals[idx].clone();
        self.save(&state)?;
        Ok(out)
    }

    /// Evaluates every layer in production order (also powers the What-If simulator).
    pub fn evaluate_what_if(
        &self,
        ctx: &PolicyEvalContext,
        guard_rules: &[GuardRule],
    ) -> Result<WhatIfResult, PolicyError> {
        let state = self.load()?;
        let mut layers = Vec::new();
        let mut dry_run_forbid_rule: Option<String> = None;

        // Layer 1: Cedar-style Boundaries (forbid > permit, fail-closed on non-empty permit set).
        let active_boundaries: Vec<&BoundaryRule> =
            state.boundaries.iter().filter(|r| r.enabled).collect();
        let mut matched_forbid: Option<&BoundaryRule> = None;
        let mut has_permit_rules = false;
        let mut matched_permit: Option<&BoundaryRule> = None;
        for rule in &active_boundaries {
            if rule.effect == BoundaryEffect::Permit && !rule.dry_run {
                has_permit_rules = true;
            }
            if rule.matches(ctx) {
                match rule.effect {
                    BoundaryEffect::Forbid => {
                        if rule.dry_run {
                            dry_run_forbid_rule = Some(rule.id.clone());
                        } else if matched_forbid.is_none() {
                            matched_forbid = Some(rule);
                        }
                    }
                    BoundaryEffect::Permit => {
                        if matched_permit.is_none() {
                            matched_permit = Some(rule);
                        }
                    }
                }
            }
        }
        if let Some(forbid) = matched_forbid {
            layers.push(WhatIfLayerResult {
                layer: "boundaries".to_string(),
                outcome: "deny".to_string(),
                detail: format!("Forbid boundary '{}' matched", forbid.name),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Deny {
                    reason: format!("Blocked by boundary '{}'", forbid.name),
                    matched_rule_id: Some(forbid.id.clone()),
                },
                layers,
            });
        }
        if has_permit_rules && matched_permit.is_none() {
            layers.push(WhatIfLayerResult {
                layer: "boundaries".to_string(),
                outcome: "deny".to_string(),
                detail: "Permit boundaries exist and none permitted this action (fail-closed)"
                    .to_string(),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Deny {
                    reason: "Not permitted by active Boundaries (fail-closed)".to_string(),
                    matched_rule_id: None,
                },
                layers,
            });
        }
        layers.push(WhatIfLayerResult {
            layer: "boundaries".to_string(),
            outcome: if dry_run_forbid_rule.is_some() {
                "dry_run_forbid".to_string()
            } else {
                "pass".to_string()
            },
            detail: dry_run_forbid_rule
                .as_ref()
                .map(|id| format!("Dry-run forbid rule '{id}' matched (logged only)"))
                .unwrap_or_else(|| "No forbidding boundary matched".to_string()),
        });

        // Layer 2: SafetyGuard deterministic rules (ExplicitDeny > HardcodedHighRisk > LastingOnly).
        let guard = SafetyGuard::new(guard_rules.to_vec());
        let guard_req = GuardRequest {
            bot_id: ctx.bot_id.clone(),
            tool: ctx.tool_name.clone(),
            command_or_target: ctx.command_or_target.clone(),
            args: ctx.args.clone(),
            lasting_only: ctx.lasting_only,
            actor: Some(ctx.actor_id.clone()),
            connector: ctx.connector,
        };
        let guard_decision = guard.evaluate(&guard_req);
        if guard_decision.action == GuardAction::Deny {
            layers.push(WhatIfLayerResult {
                layer: "safety_guard".to_string(),
                outcome: "deny".to_string(),
                detail: guard_decision.reason.clone(),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Deny {
                    reason: guard_decision.reason,
                    matched_rule_id: guard_decision.matched_rule_id,
                },
                layers,
            });
        }
        if guard_decision.action == GuardAction::AlwaysAsk {
            layers.push(WhatIfLayerResult {
                layer: "safety_guard".to_string(),
                outcome: "always_ask".to_string(),
                detail: guard_decision.reason.clone(),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Ask {
                    reason: guard_decision.reason,
                    action_kind: None,
                },
                layers,
            });
        }
        layers.push(WhatIfLayerResult {
            layer: "safety_guard".to_string(),
            outcome: format!("{:?}", guard_decision.action).to_ascii_lowercase(),
            detail: guard_decision.reason.clone(),
        });

        // Layer 3: Proactive finding & Desktop Host Folder override.
        if (ctx.proactive_origin || ctx.host_folder_write) && !ctx.read_only_hint {
            let reason = if ctx.proactive_origin {
                "Task started from a proactive finding requires approval for every write"
                    .to_string()
            } else {
                "Writing inside a mounted host folder requires explicit confirmation".to_string()
            };
            layers.push(WhatIfLayerResult {
                layer: "origin_override".to_string(),
                outcome: "ask".to_string(),
                detail: reason.clone(),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Ask {
                    reason,
                    action_kind: None,
                },
                layers,
            });
        }

        // Layer 4: 6 Semantic Action Kinds + Session-Created Resource Exemption + Scoped Grants.
        let classify_input = ActionClassifyInput {
            tool_name: ctx.tool_name.clone(),
            destructive_hint: ctx.destructive_hint,
            read_only_hint: ctx.read_only_hint,
            action_intent: ctx.action.clone(),
            url: ctx.url.clone(),
            element_role: ctx.element_role.clone(),
            element_name: ctx.element_name.clone(),
            input_type: ctx.input_type.clone(),
            prose_body: None,
        };
        if let Some(cls) = classify_semantic_action(&classify_input) {
            if cls.requires_human_handoff {
                let reason =
                    "Website password or 2FA change must be completed by the human".to_string();
                layers.push(WhatIfLayerResult {
                    layer: "semantic_action_kind".to_string(),
                    outcome: "handoff".to_string(),
                    detail: reason.clone(),
                });
                return Ok(WhatIfResult {
                    final_verdict: PolicyVerdict::Handoff {
                        reason,
                        action_kind: cls.kind,
                    },
                    layers,
                });
            }

            // Session-created unshared resource exemption for DeleteOrArchive.
            if cls.kind == SemanticActionKind::DeleteOrArchive && !state.preferences.extra_vigilant
            {
                if let (Some(app), Some(res)) = (&ctx.app_id, &ctx.resource_id) {
                    let exempt = state.session_creations.iter().any(|c| {
                        c.session_id == ctx.session_id
                            && c.app_id == *app
                            && c.resource_id == *res
                            && !c.shared_externally
                    });
                    if exempt {
                        layers.push(WhatIfLayerResult {
                            layer: "session_created_exemption".to_string(),
                            outcome: "allow".to_string(),
                            detail: format!(
                                "Resource '{res}' was created earlier in this chat and has not been shared"
                            ),
                        });
                        return Ok(WhatIfResult {
                            final_verdict: PolicyVerdict::Allow {
                                reason: "Exempt: unshared resource created in this session"
                                    .to_string(),
                                dry_run_forbid_rule,
                            },
                            layers,
                        });
                    }
                }
            }

            // Kind-specific conversation grant or always-allow rule.
            let has_conv_grant = state.conversation_grants.iter().any(|g| {
                g.session_id == ctx.session_id
                    && g.bot_id == ctx.bot_id
                    && g.tool_name == ctx.tool_name
                    && g.action_kind == Some(cls.kind)
            });
            let has_always_grant = state
                .always_allow_kinds
                .iter()
                .any(|(b, t, k)| b == &ctx.bot_id && t == &ctx.tool_name && *k == Some(cls.kind));
            if !has_conv_grant && !has_always_grant {
                let reason = format!("{} requires your approval", cls.kind.label());
                layers.push(WhatIfLayerResult {
                    layer: "semantic_action_kind".to_string(),
                    outcome: "ask".to_string(),
                    detail: reason.clone(),
                });
                return Ok(WhatIfResult {
                    final_verdict: PolicyVerdict::Ask {
                        reason,
                        action_kind: Some(cls.kind),
                    },
                    layers,
                });
            }
            layers.push(WhatIfLayerResult {
                layer: "semantic_action_kind".to_string(),
                outcome: "allow_via_grant".to_string(),
                detail: format!("Granted for {}", cls.kind.label()),
            });
        }

        // Layer 5: Extra Vigilant toggle.
        if state.preferences.extra_vigilant && !ctx.read_only_hint {
            let reason = "Extra Vigilant mode asks before every state-changing action".to_string();
            layers.push(WhatIfLayerResult {
                layer: "extra_vigilant".to_string(),
                outcome: "ask".to_string(),
                detail: reason.clone(),
            });
            return Ok(WhatIfResult {
                final_verdict: PolicyVerdict::Ask {
                    reason,
                    action_kind: None,
                },
                layers,
            });
        }

        Ok(WhatIfResult {
            final_verdict: PolicyVerdict::Allow {
                reason: "Permitted by policy".to_string(),
                dry_run_forbid_rule,
            },
            layers,
        })
    }

    // ---- Audit Trail & Formula-Safe CSV Export ----

    pub fn record_audit(&self, event: &AuditEvent) -> Result<(), PolicyError> {
        if let Some(parent) = self.audit_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut line = serde_json::to_string(event)?;
        line.push('\n');
        let mut opts = fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&self.audit_path)?;
        file.write_all(line.as_bytes())?;
        file.sync_data()?;
        Ok(())
    }

    pub fn query_audit(&self, query: &AuditQuery) -> Result<Vec<AuditEvent>, PolicyError> {
        let raw = match fs::read_to_string(&self.audit_path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(PolicyError::Io(err)),
        };
        let search_lower = query
            .search
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let mut events = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(ev) = serde_json::from_str::<AuditEvent>(trimmed) else {
                continue;
            };
            if let Some(ref bid) = query.bot_id {
                if ev.bot_id.as_deref() != Some(bid.as_str()) {
                    continue;
                }
            }
            if let Some(ref aid) = query.actor_id {
                if &ev.actor_id != aid {
                    continue;
                }
            }
            if let Some(ref out) = query.outcome {
                if !ev.outcome.eq_ignore_ascii_case(out) {
                    continue;
                }
            }
            if query.nobody_watching == Some(true) && !ev.initiator_kind.is_nobody_watching() {
                continue;
            }
            if let Some(ref needle) = search_lower {
                let hay = format!(
                    "{} {} {} {} {}",
                    ev.actor_id,
                    ev.bot_id.as_deref().unwrap_or(""),
                    ev.action,
                    ev.target_summary,
                    ev.matched_rule_id.as_deref().unwrap_or("")
                )
                .to_ascii_lowercase();
                if !hay.contains(needle) {
                    continue;
                }
            }
            events.push(ev);
        }
        events.reverse(); // Newest first.
        if let Some(limit) = query.limit {
            events.truncate(limit);
        }
        Ok(events)
    }

    /// Explains one recorded audit event in plain language.
    pub fn explain_audit_event(&self, event_id: &str) -> Result<Option<String>, PolicyError> {
        let all = self.query_audit(&AuditQuery::default())?;
        let Some(ev) = all.into_iter().find(|e| e.id == event_id) else {
            return Ok(None);
        };
        let mode = if ev.initiator_kind.is_nobody_watching() {
            format!(
                "an unattended {} run (nobody watching)",
                ev.initiator_kind.as_str()
            )
        } else {
            format!("an interactive {} turn", ev.initiator_kind.as_str())
        };
        let rule_note = ev
            .matched_rule_id
            .as_deref()
            .map(|r| format!(" matched rule '{r}'"))
            .unwrap_or_default();
        Ok(Some(format!(
            "Action '{}' on '{}' during {} for actor '{}' was {}{}.",
            ev.action, ev.target_summary, mode, ev.actor_id, ev.outcome, rule_note
        )))
    }

    /// Replays a candidate Boundary rule over historical audit events and reports flips.
    pub fn replay_boundary(
        &self,
        candidate: &BoundaryRule,
    ) -> Result<Vec<BoundaryReplayFlip>, PolicyError> {
        candidate.validate()?;
        let events = self.query_audit(&AuditQuery {
            limit: Some(500),
            ..AuditQuery::default()
        })?;
        let mut flips = Vec::new();
        for ev in events {
            let ctx = PolicyEvalContext {
                session_id: ev.session_id.clone().unwrap_or_default(),
                bot_id: ev.bot_id.clone().unwrap_or_default(),
                actor_id: ev.actor_id.clone(),
                action: ev.action.clone(),
                tool_name: ev.action.clone(),
                command_or_target: ev.target_summary.clone(),
                initiator_kind: ev.initiator_kind,
                ..PolicyEvalContext::default()
            };
            if candidate.matches(&ctx) {
                let projected = match candidate.effect {
                    BoundaryEffect::Forbid => "refused",
                    BoundaryEffect::Permit => "allowed",
                };
                if projected != ev.outcome {
                    flips.push(BoundaryReplayFlip {
                        audit_event_id: ev.id,
                        previous_outcome: ev.outcome,
                        projected_outcome: projected.to_string(),
                        action: ev.action,
                        target_summary: ev.target_summary,
                    });
                }
            }
        }
        Ok(flips)
    }

    /// Exports filtered audit events to RFC 4180 CSV protected against spreadsheet
    /// formula injection, capped at `MAX_CSV_EXPORT_ROWS` (5,000), and self-audits
    /// an `audit.exported` entry.
    pub fn export_audit_csv(
        &self,
        query: &AuditQuery,
        actor_id: &str,
    ) -> Result<(String, Option<usize>), PolicyError> {
        let mut unbounded = query.clone();
        unbounded.limit = None;
        let all = self.query_audit(&unbounded)?;
        let total = all.len();
        let truncated_total = if total > MAX_CSV_EXPORT_ROWS {
            Some(total)
        } else {
            None
        };
        let rows = &all[..total.min(MAX_CSV_EXPORT_ROWS)];

        let mut csv = String::from(
            "id,timestamp_ms,outcome,dry_run,actor_id,bot_id,session_id,initiator_kind,credential_kind,surface,action,target_summary,matched_rule_id\r\n",
        );
        for ev in rows {
            let fields = [
                ev.id.as_str(),
                &ev.timestamp_ms.to_string(),
                ev.outcome.as_str(),
                if ev.dry_run { "true" } else { "false" },
                ev.actor_id.as_str(),
                ev.bot_id.as_deref().unwrap_or(""),
                ev.session_id.as_deref().unwrap_or(""),
                ev.initiator_kind.as_str(),
                ev.credential_kind.as_str(),
                ev.surface.as_str(),
                ev.action.as_str(),
                ev.target_summary.as_str(),
                ev.matched_rule_id.as_deref().unwrap_or(""),
            ];
            for (idx, cell) in fields.iter().enumerate() {
                if idx > 0 {
                    csv.push(',');
                }
                csv.push_str(&escape_formula_safe_csv_cell(cell));
            }
            csv.push_str("\r\n");
        }

        // Self-audit the export itself.
        self.record_audit(&AuditEvent {
            id: format!("aud-{}", Uuid::new_v4().simple()),
            timestamp_ms: now_ms(),
            outcome: "allowed".to_string(),
            dry_run: false,
            actor_id: actor_id.to_string(),
            bot_id: query.bot_id.clone(),
            session_id: None,
            run_id: None,
            initiator_kind: InitiatorKind::Person,
            initiator_id: None,
            credential_kind: CredentialKind::Session,
            surface: "governance".to_string(),
            action: "audit.exported".to_string(),
            target_summary: format!(
                "Exported {} audit row(s) (total matching: {total})",
                rows.len()
            ),
            matched_rule_id: None,
        })?;

        Ok((csv, truncated_total))
    }
}

/// Escapes one CSV cell per RFC 4180 while neutralizing Excel/LibreOffice formula
/// injection (`=`, `+`, `-`, `@`, leading tab or CR).
pub fn escape_formula_safe_csv_cell(raw: &str) -> String {
    let first = raw.chars().next();
    let trimmed_first = raw.trim_start_matches(['\t', '\r', ' ']).chars().next();
    let dangerous = matches!(first, Some('=' | '+' | '-' | '@' | '\t' | '\r'))
        || matches!(trimmed_first, Some('=' | '+' | '-' | '@'));
    let guarded = if dangerous {
        format!("'{raw}")
    } else {
        raw.to_string()
    };
    if guarded.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn simple_glob_match(pattern: &str, text: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    let pb = p.as_bytes();
    let tb = t.as_bytes();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);
    while ti < tb.len() {
        if pi < pb.len() && (pb[pi] == b'?' || pb[pi] == tb[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pb.len() && pb[pi] == b'*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < pb.len() && pb[pi] == b'*' {
        pi += 1;
    }
    pi == pb.len()
}
