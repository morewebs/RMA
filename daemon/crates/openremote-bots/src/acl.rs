//! "Who can ask" allowlist and per-event access control stored in `acl.json`.
//!
//! Access checks fail closed: if no rule covers the incoming connector or the
//! requester is not explicitly authorized, `check_access` denies the message
//! before it can spawn a turn.

use serde::{Deserialize, Serialize};

use crate::model::{ConnectorKind, SCHEMA_VERSION, default_schema_version};

/// Binds a bot owner's identity to a specific connector so an account on one
/// platform cannot impersonate the owner's username on another.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OwnerIdentity {
    pub connector: ConnectorKind,
    pub requester_id: String,
}

/// Allowlist and filters applied to one connector.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConnectorAcl {
    pub connector: ConnectorKind,
    /// When true, any non-empty authenticated requester on this connector is
    /// accepted unless listed in `denied_requesters` or filtered by channel/event.
    /// Defaults to `false` (explicit allowlist only).
    #[serde(default)]
    pub allow_all_authenticated: bool,
    /// External requester ids or handles allowed to trigger the bot.
    #[serde(default)]
    pub allowed_requesters: Vec<String>,
    /// Explicit blocklist; always overrides `allowed_requesters`,
    /// `allow_all_authenticated`, and `owner_identities`.
    #[serde(default)]
    pub denied_requesters: Vec<String>,
    /// Optional channel/repo allowlist. When empty, all channels are permitted.
    #[serde(default)]
    pub allowed_channels: Vec<String>,
    /// Optional event filter list (exact or trailing `*` prefix, such as
    /// `"pull_request.*"`). When empty, all events are permitted.
    #[serde(default)]
    pub allowed_events: Vec<String>,
}

impl ConnectorAcl {
    /// Creates a fail-closed rule for `connector`.
    pub fn new(connector: ConnectorKind) -> Self {
        Self {
            connector,
            allow_all_authenticated: false,
            allowed_requesters: Vec::new(),
            denied_requesters: Vec::new(),
            allowed_channels: Vec::new(),
            allowed_events: Vec::new(),
        }
    }
}

/// Top-level `acl.json` document stored in a bot directory.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotAcl {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    /// Owner label shown in polite refusal messages.
    #[serde(default)]
    pub owner: String,
    /// Per-connector identities belonging to the bot owner.
    #[serde(default)]
    pub owner_identities: Vec<OwnerIdentity>,
    /// Per-connector allowlists and event filters.
    #[serde(default)]
    pub rules: Vec<ConnectorAcl>,
}

impl Default for BotAcl {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            owner: String::new(),
            owner_identities: Vec::new(),
            rules: Vec::new(),
        }
    }
}

/// Inbound connector event checked before spawning a turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessRequest<'a> {
    pub connector: ConnectorKind,
    pub requester_id: &'a str,
    pub channel_id: Option<&'a str>,
    pub event: Option<&'a str>,
}

/// Result of evaluating an inbound request against `BotAcl`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum AccessDecision {
    Allowed,
    Denied { owner_hint: String },
}

/// Machine-readable reason accompanying a denied `AccessDecision`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    EmptyRequester,
    NoConnectorRule,
    ExplicitlyDenied,
    ChannelNotAllowed,
    EventNotAllowed,
    RequesterNotAllowed,
}

impl BotAcl {
    /// Creates an empty fail-closed ACL carrying the owner's display label.
    pub fn for_owner(owner: impl Into<String>) -> Self {
        Self {
            version: SCHEMA_VERSION,
            owner: owner.into().trim().to_string(),
            owner_identities: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// Formats the polite refusal hint directed at unauthorized requesters.
    pub fn owner_hint(&self) -> String {
        let owner = sanitize_inline(&self.owner);
        if owner.is_empty() {
            "Ask the bot owner to authorize you in OpenRemote".to_string()
        } else {
            format!("Ask {owner} to authorize you in OpenRemote")
        }
    }

    /// Returns true if `(connector, requester_id)` matches a registered owner
    /// identity.
    pub fn is_owner(&self, connector: ConnectorKind, requester_id: &str) -> bool {
        let needle = normalize_identity(requester_id);
        if needle.is_empty() {
            return false;
        }
        self.owner_identities.iter().any(|entry| {
            entry.connector == connector && normalize_identity(&entry.requester_id) == needle
        })
    }

    /// Checks whether `request` is allowed to trigger a bot turn.
    pub fn check_access(&self, request: &AccessRequest<'_>) -> AccessDecision {
        self.check_access_detailed(request).0
    }

    /// Same as [`Self::check_access`], additionally returning the specific
    /// `DenyReason` for audit logs when denied.
    pub fn check_access_detailed(
        &self,
        request: &AccessRequest<'_>,
    ) -> (AccessDecision, Option<DenyReason>) {
        let requester = normalize_identity(request.requester_id);
        if requester.is_empty() {
            return (self.denied(), Some(DenyReason::EmptyRequester));
        }

        let is_owner = self.is_owner(request.connector, &requester);
        let matching_rules: Vec<&ConnectorAcl> = self
            .rules
            .iter()
            .filter(|rule| rule.connector == request.connector)
            .collect();

        if matching_rules.is_empty() {
            return if is_owner {
                (AccessDecision::Allowed, None)
            } else {
                (self.denied(), Some(DenyReason::NoConnectorRule))
            };
        }

        // An explicit deny on any rule for this connector overrides every allow.
        for rule in &matching_rules {
            if contains_identity(&rule.denied_requesters, &requester) {
                return (self.denied(), Some(DenyReason::ExplicitlyDenied));
            }
        }

        let mut last_reason = DenyReason::RequesterNotAllowed;
        for rule in &matching_rules {
            if !rule.allowed_channels.is_empty() {
                let channel_ok = request
                    .channel_id
                    .map(|ch| contains_case_insensitive(&rule.allowed_channels, ch))
                    .unwrap_or(false);
                if !channel_ok {
                    last_reason = DenyReason::ChannelNotAllowed;
                    continue;
                }
            }

            if !rule.allowed_events.is_empty() {
                let event_ok = request
                    .event
                    .map(|ev| matches_event_filter(&rule.allowed_events, ev))
                    .unwrap_or(false);
                if !event_ok {
                    last_reason = DenyReason::EventNotAllowed;
                    continue;
                }
            }

            if is_owner
                || rule.allow_all_authenticated
                || contains_identity(&rule.allowed_requesters, &requester)
            {
                return (AccessDecision::Allowed, None);
            }

            last_reason = DenyReason::RequesterNotAllowed;
        }

        (self.denied(), Some(last_reason))
    }

    fn denied(&self) -> AccessDecision {
        AccessDecision::Denied {
            owner_hint: self.owner_hint(),
        }
    }
}

fn normalize_identity(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

fn contains_identity(list: &[String], normalized_target: &str) -> bool {
    list.iter()
        .any(|entry| normalize_identity(entry) == normalized_target)
}

fn contains_case_insensitive(list: &[String], target: &str) -> bool {
    let needle = target.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return false;
    }
    list.iter()
        .any(|entry| entry.trim().to_ascii_lowercase() == needle)
}

/// Matches event names case-insensitively with optional `*` wildcard matching.
fn matches_event_filter(filters: &[String], event: &str) -> bool {
    let ev = event.trim().to_ascii_lowercase();
    if ev.is_empty() {
        return false;
    }
    filters.iter().any(|filter| {
        let pat = filter.trim().to_ascii_lowercase();
        if pat.is_empty() {
            return false;
        }
        if pat == "*" {
            return true;
        }
        if let Some(prefix) = pat.strip_suffix('*') {
            ev.starts_with(prefix)
        } else {
            ev == pat
        }
    })
}

fn sanitize_inline(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}
