//! Opt-in cross-machine agent orchestration policy, Noise public-key pinning,
//! privilege non-escalation, and deterministic machine selection.
//!
//! Cross-machine delegation is disabled by default (`OrchestrationPolicy.enabled == false`).
//! Every linked machine is pinned to its 32-byte X25519 Noise static public key
//! (encoded as 64 lowercase hex characters); if the peer's presented key ever
//! changes, delegation is denied until the user explicitly re-approves it.

use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openremote_core::DeviceId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default cap on concurrent child chats delegated to one peer machine.
pub const DEFAULT_MAX_ACTIVE_CHILDREN: usize = 4;

/// Access tier granted to a linked peer machine for orchestration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerAccess {
    /// Inspect status and read child output only; launching remote chats is denied.
    Read,
    /// Launch remote chats with human-in-the-loop approval required.
    Ask,
    /// Permit autonomous execution when the parent chat is also running in `Full` mode.
    Full,
}

/// Permission level of the calling parent chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParentMode {
    /// Read-only planning chat: never allowed to launch remote children.
    Plan,
    /// Interactive approval mode.
    Ask,
    /// Autonomous execution mode.
    Full,
}

impl ParentMode {
    /// Map a stored session `permission_mode` string into a conservative
    /// [`ParentMode`]. Unknown or absent modes default to [`ParentMode::Ask`].
    pub fn from_permission_mode(mode: Option<&str>) -> Self {
        let Some(raw) = mode.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::Ask;
        };
        let lower = raw.to_ascii_lowercase();
        if lower == "plan" || lower == "read_only" || lower == "readonly" {
            Self::Plan
        } else if matches!(
            lower.as_str(),
            "bypass_permissions"
                | "bypasspermissions"
                | "full"
                | "never"
                | "dontask"
                | "auto"
                | "yolo"
        ) {
            Self::Full
        } else {
            Self::Ask
        }
    }
}

/// Effective permission mode assigned to a newly launched remote child chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildMode {
    Ask,
    Full,
}

/// Action a parent chat is attempting against a linked peer machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrchestrationAction {
    List,
    Read,
    Launch,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OrchestrationError {
    #[error("cross-machine orchestration is disabled on this computer")]
    Disabled,
    #[error("machine {0} is not approved for cross-machine orchestration")]
    UnlinkedPeer(DeviceId),
    #[error("invalid Noise public key: {0}")]
    InvalidPubkey(String),
    #[error("machine {device_id}'s Noise key changed - re-approve it before delegating work")]
    KeyRotated { device_id: DeviceId },
    #[error("chats in plan mode cannot launch remote child chats")]
    PlanCannotLaunch,
    #[error("this machine link is read-only and cannot launch remote child chats")]
    ReadOnlyLink,
    #[error("machine {device_id} already has {active} active child chat(s) (limit {limit})")]
    ChildLimitReached {
        device_id: DeviceId,
        active: usize,
        limit: usize,
    },
    #[error("max_active_children must be at least 1")]
    InvalidChildLimit,
    #[error("no online linked machine matches the requested App and model")]
    NoEligibleMachine,
}

/// Validate and normalize a 32-byte Noise public key represented as 64 hex chars.
pub fn normalize_noise_pubkey_hex(raw: &str) -> Result<String, OrchestrationError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(OrchestrationError::InvalidPubkey(
            "expected 64 hexadecimal characters (32-byte X25519 public key)".into(),
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// Convert a base64url-encoded 32-byte Noise public key (as stored in
/// `Identity::noise_public`) into canonical 64-char lowercase hex.
pub fn noise_pubkey_hex_from_base64url(raw: &str) -> Result<String, OrchestrationError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(raw.trim())
        .map_err(|e| OrchestrationError::InvalidPubkey(format!("bad base64url key: {e}")))?;
    if bytes.len() != 32 {
        return Err(OrchestrationError::InvalidPubkey(format!(
            "expected 32 bytes, got {}",
            bytes.len()
        )));
    }
    let mut out = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

fn default_max_children() -> usize {
    DEFAULT_MAX_ACTIVE_CHILDREN
}

/// One approved remote machine linked for cross-machine orchestration, pinned
/// to its X25519 Noise static public key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerLink {
    pub device_id: DeviceId,
    #[serde(default)]
    pub name: String,
    pub noise_pubkey_hex: String,
    pub access: PeerAccess,
    #[serde(default = "default_max_children")]
    pub max_active_children: usize,
    #[serde(default)]
    pub approved_at: i64,
}

impl PeerLink {
    pub fn new(
        device_id: DeviceId,
        name: impl Into<String>,
        noise_pubkey_hex: &str,
        access: PeerAccess,
        max_active_children: usize,
    ) -> Result<Self, OrchestrationError> {
        if max_active_children == 0 {
            return Err(OrchestrationError::InvalidChildLimit);
        }
        let normalized = normalize_noise_pubkey_hex(noise_pubkey_hex)?;
        Ok(Self {
            device_id,
            name: name.into(),
            noise_pubkey_hex: normalized,
            access,
            max_active_children,
            approved_at: openremote_core::now_ms(),
        })
    }
}

/// Device-local opt-in policy governing which peer machines chats on this
/// computer may delegate work to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchestrationPolicy {
    /// Disabled by default: the user must explicitly opt in.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub links: BTreeMap<DeviceId, PeerLink>,
}

impl OrchestrationPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Approve (or update) a peer machine link with its pinned Noise public key.
    pub fn approve_peer(&mut self, mut link: PeerLink) -> Result<(), OrchestrationError> {
        if link.max_active_children == 0 {
            return Err(OrchestrationError::InvalidChildLimit);
        }
        link.noise_pubkey_hex = normalize_noise_pubkey_hex(&link.noise_pubkey_hex)?;
        self.links.insert(link.device_id, link);
        Ok(())
    }

    /// Remove a linked peer machine from the policy.
    pub fn revoke_peer(&mut self, device_id: &DeviceId) -> Option<PeerLink> {
        self.links.remove(device_id)
    }

    /// Explicitly re-approve a peer after a legitimate key rotation.
    pub fn reapprove_peer_key(
        &mut self,
        device_id: &DeviceId,
        new_noise_pubkey_hex: &str,
    ) -> Result<&PeerLink, OrchestrationError> {
        let normalized = normalize_noise_pubkey_hex(new_noise_pubkey_hex)?;
        let link = self
            .links
            .get_mut(device_id)
            .ok_or(OrchestrationError::UnlinkedPeer(*device_id))?;
        link.noise_pubkey_hex = normalized;
        link.approved_at = openremote_core::now_ms();
        Ok(link)
    }

    /// Verify that orchestration is enabled, `device_id` is linked, and the
    /// peer's presented Noise public key matches the pinned key byte for byte.
    pub fn verify_peer(
        &self,
        device_id: &DeviceId,
        presented_noise_pubkey_hex: &str,
    ) -> Result<&PeerLink, OrchestrationError> {
        if !self.enabled {
            return Err(OrchestrationError::Disabled);
        }
        let link = self
            .links
            .get(device_id)
            .ok_or(OrchestrationError::UnlinkedPeer(*device_id))?;
        let presented = normalize_noise_pubkey_hex(presented_noise_pubkey_hex)?;
        let pinned = normalize_noise_pubkey_hex(&link.noise_pubkey_hex)?;
        if !openremote_core::same_secret(&presented, &pinned) {
            return Err(OrchestrationError::KeyRotated {
                device_id: *device_id,
            });
        }
        Ok(link)
    }

    /// Enforce opt-in state, key pinning, non-escalation, and child-count
    /// limits for a concrete orchestration action against `device_id`.
    pub fn authorize(
        &self,
        device_id: &DeviceId,
        presented_noise_pubkey_hex: &str,
        parent_mode: ParentMode,
        action: OrchestrationAction,
        active_children_on_peer: usize,
    ) -> Result<Option<ChildMode>, OrchestrationError> {
        let link = self.verify_peer(device_id, presented_noise_pubkey_hex)?;
        match action {
            OrchestrationAction::List | OrchestrationAction::Read => Ok(None),
            OrchestrationAction::Launch => {
                let child_mode = resolve_child_mode(parent_mode, link.access)?;
                if active_children_on_peer >= link.max_active_children {
                    return Err(OrchestrationError::ChildLimitReached {
                        device_id: *device_id,
                        active: active_children_on_peer,
                        limit: link.max_active_children,
                    });
                }
                Ok(Some(child_mode))
            }
        }
    }

    /// Persist this policy to an owner-only JSON file on disk.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            openremote_core::fsx::create_private_dir(parent)?;
        }
        let raw = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        openremote_core::fsx::write_private(path, &raw)
    }

    /// Load a policy file, returning the disabled default if absent.
    pub fn load_from(path: &Path) -> std::io::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }
}

/// Enforce privilege non-escalation when a parent chat spawns a remote child.
///
/// - `Plan` parents can never launch remote children.
/// - `Read` links allow listing and reading only, never launching.
/// - A remote child receives `Full` only when both `parent_mode == Full` and
///   `peer_access == Full`; every other launchable combination yields `Ask`.
pub fn resolve_child_mode(
    parent_mode: ParentMode,
    peer_access: PeerAccess,
) -> Result<ChildMode, OrchestrationError> {
    if parent_mode == ParentMode::Plan {
        return Err(OrchestrationError::PlanCannotLaunch);
    }
    match (parent_mode, peer_access) {
        (_, PeerAccess::Read) => Err(OrchestrationError::ReadOnlyLink),
        (ParentMode::Full, PeerAccess::Full) => Ok(ChildMode::Full),
        (ParentMode::Full, PeerAccess::Ask)
        | (ParentMode::Ask, PeerAccess::Full)
        | (ParentMode::Ask, PeerAccess::Ask) => Ok(ChildMode::Ask),
        (ParentMode::Plan, _) => Err(OrchestrationError::PlanCannotLaunch),
    }
}

fn default_true() -> bool {
    true
}

/// Snapshot of a peer machine considered during `"auto"` placement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineCandidate {
    pub device_id: DeviceId,
    pub name: String,
    pub online: bool,
    pub linked: bool,
    /// False if the peer's presented Noise pubkey no longer matches its pin.
    #[serde(default = "default_true")]
    pub pubkey_valid: bool,
    pub access: PeerAccess,
    pub active_children: usize,
    pub max_active_children: usize,
    /// Installed Apps (`harness_id -> available models`).
    #[serde(default)]
    pub harnesses: BTreeMap<String, Vec<String>>,
}

impl MachineCandidate {
    /// Whether this candidate has the requested App (and requested model, when
    /// specified) installed.
    pub fn supports(&self, required_harness: &str, required_model: Option<&str>) -> bool {
        let Some(models) = self.harnesses.get(required_harness) else {
            return false;
        };
        match required_model.map(str::trim).filter(|m| !m.is_empty()) {
            None => true,
            Some(want) => models.iter().any(|m| m == want),
        }
    }
}

/// Deterministically choose the best online linked machine for `"auto"` launch:
/// eligible machines must be online, linked, pubkey-valid, launch-capable
/// (`access != Read`), below `max_active_children`, and have `required_harness`
/// (and `required_model` if provided).
///
/// Ties break deterministically by `(active_children, name, device_id)`.
pub fn select_auto_machine<'a>(
    candidates: &'a [MachineCandidate],
    required_harness: &str,
    required_model: Option<&str>,
) -> Option<&'a MachineCandidate> {
    candidates
        .iter()
        .filter(|c| {
            c.online
                && c.linked
                && c.pubkey_valid
                && c.access != PeerAccess::Read
                && c.active_children < c.max_active_children
                && c.supports(required_harness, required_model)
        })
        .min_by(|a, b| {
            a.active_children
                .cmp(&b.active_children)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.device_id.to_string().cmp(&b.device_id.to_string()))
        })
}

/// Policy-checked wrapper around [`select_auto_machine`] that also validates
/// opt-in state, `parent_mode`, and pinned Noise keys against `policy`.
pub fn select_auto_machine_with_policy<'a>(
    policy: &OrchestrationPolicy,
    candidates: &'a [MachineCandidate],
    presented_keys: &BTreeMap<DeviceId, String>,
    parent_mode: ParentMode,
    required_harness: &str,
    required_model: Option<&str>,
) -> Result<(&'a MachineCandidate, ChildMode), OrchestrationError> {
    if !policy.enabled {
        return Err(OrchestrationError::Disabled);
    }
    if parent_mode == ParentMode::Plan {
        return Err(OrchestrationError::PlanCannotLaunch);
    }
    let mut best: Option<(&'a MachineCandidate, ChildMode)> = None;
    for candidate in candidates {
        if !candidate.online || !candidate.supports(required_harness, required_model) {
            continue;
        }
        let Some(presented) = presented_keys.get(&candidate.device_id) else {
            continue;
        };
        let Ok(Some(mode)) = policy.authorize(
            &candidate.device_id,
            presented,
            parent_mode,
            OrchestrationAction::Launch,
            candidate.active_children,
        ) else {
            continue;
        };
        let better = match best {
            None => true,
            Some((cur, _)) => {
                (
                    candidate.active_children,
                    candidate.name.as_str(),
                    candidate.device_id.to_string(),
                ) < (
                    cur.active_children,
                    cur.name.as_str(),
                    cur.device_id.to_string(),
                )
            }
        };
        if better {
            best = Some((candidate, mode));
        }
    }
    best.ok_or(OrchestrationError::NoEligibleMachine)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const KEY_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    #[test]
    fn policy_defaults_disabled_and_invalidates_rotated_noise_keys() {
        let mut policy = OrchestrationPolicy::default();
        assert!(!policy.enabled);

        let dev = DeviceId::new();
        let link = PeerLink::new(dev, "gpu-box", &KEY_A.to_uppercase(), PeerAccess::Full, 3)
            .expect("valid link");
        assert_eq!(link.noise_pubkey_hex, KEY_A);
        policy.approve_peer(link).unwrap();

        // Disabled policy refuses even a matching pinned peer.
        assert_eq!(
            policy.verify_peer(&dev, KEY_A),
            Err(OrchestrationError::Disabled)
        );

        policy.set_enabled(true);
        assert!(policy.verify_peer(&dev, KEY_A).is_ok());

        // Rotated key is refused immediately until explicitly re-approved.
        assert_eq!(
            policy.verify_peer(&dev, KEY_B),
            Err(OrchestrationError::KeyRotated { device_id: dev })
        );
        assert_eq!(
            policy.authorize(&dev, KEY_B, ParentMode::Full, OrchestrationAction::Read, 0),
            Err(OrchestrationError::KeyRotated { device_id: dev })
        );

        // Explicit re-approval restores access under the new key and rejects the old key.
        policy.reapprove_peer_key(&dev, KEY_B).unwrap();
        assert!(policy.verify_peer(&dev, KEY_B).is_ok());
        assert_eq!(
            policy.verify_peer(&dev, KEY_A),
            Err(OrchestrationError::KeyRotated { device_id: dev })
        );
    }

    #[test]
    fn noise_pubkey_base64url_round_trips_to_64_char_hex() {
        let raw = [0xab_u8; 32];
        let b64 = URL_SAFE_NO_PAD.encode(raw);
        let hex = noise_pubkey_hex_from_base64url(&b64).unwrap();
        assert_eq!(hex, "ab".repeat(32));
        assert!(normalize_noise_pubkey_hex("short").is_err());
        assert!(noise_pubkey_hex_from_base64url("not-32-bytes").is_err());
    }

    #[test]
    fn privilege_non_escalation_matrix_is_strict() {
        // Plan parents can never launch regardless of link access.
        for access in [PeerAccess::Read, PeerAccess::Ask, PeerAccess::Full] {
            assert_eq!(
                resolve_child_mode(ParentMode::Plan, access),
                Err(OrchestrationError::PlanCannotLaunch)
            );
        }
        // Read links can never launch regardless of parent mode.
        for parent in [ParentMode::Ask, ParentMode::Full] {
            assert_eq!(
                resolve_child_mode(parent, PeerAccess::Read),
                Err(OrchestrationError::ReadOnlyLink)
            );
        }
        // Full is granted ONLY when BOTH parent and link are Full.
        assert_eq!(
            resolve_child_mode(ParentMode::Full, PeerAccess::Full),
            Ok(ChildMode::Full)
        );
        assert_eq!(
            resolve_child_mode(ParentMode::Full, PeerAccess::Ask),
            Ok(ChildMode::Ask)
        );
        assert_eq!(
            resolve_child_mode(ParentMode::Ask, PeerAccess::Full),
            Ok(ChildMode::Ask)
        );
        assert_eq!(
            resolve_child_mode(ParentMode::Ask, PeerAccess::Ask),
            Ok(ChildMode::Ask)
        );
    }

    #[test]
    fn read_links_allow_list_and_read_but_enforce_child_limits_on_launch() {
        let mut policy = OrchestrationPolicy::new();
        policy.set_enabled(true);
        let reader = DeviceId::new();
        let worker = DeviceId::new();
        policy
            .approve_peer(PeerLink::new(reader, "ro", KEY_A, PeerAccess::Read, 2).unwrap())
            .unwrap();
        policy
            .approve_peer(PeerLink::new(worker, "wk", KEY_B, PeerAccess::Ask, 2).unwrap())
            .unwrap();

        assert_eq!(
            policy.authorize(
                &reader,
                KEY_A,
                ParentMode::Plan,
                OrchestrationAction::List,
                0
            ),
            Ok(None)
        );
        assert_eq!(
            policy.authorize(
                &reader,
                KEY_A,
                ParentMode::Full,
                OrchestrationAction::Read,
                0
            ),
            Ok(None)
        );
        assert_eq!(
            policy.authorize(
                &reader,
                KEY_A,
                ParentMode::Full,
                OrchestrationAction::Launch,
                0
            ),
            Err(OrchestrationError::ReadOnlyLink)
        );

        assert_eq!(
            policy.authorize(
                &worker,
                KEY_B,
                ParentMode::Full,
                OrchestrationAction::Launch,
                1
            ),
            Ok(Some(ChildMode::Ask))
        );
        assert_eq!(
            policy.authorize(
                &worker,
                KEY_B,
                ParentMode::Full,
                OrchestrationAction::Launch,
                2
            ),
            Err(OrchestrationError::ChildLimitReached {
                device_id: worker,
                active: 2,
                limit: 2,
            })
        );
    }

    fn candidate(
        name: &str,
        online: bool,
        linked: bool,
        access: PeerAccess,
        active: usize,
        max: usize,
        harnesses: &[(&str, &[&str])],
    ) -> MachineCandidate {
        let mut map = BTreeMap::new();
        for (h, models) in harnesses {
            map.insert(
                (*h).to_string(),
                models.iter().map(|m| (*m).to_string()).collect(),
            );
        }
        MachineCandidate {
            device_id: DeviceId::new(),
            name: name.to_string(),
            online,
            linked,
            pubkey_valid: true,
            access,
            active_children: active,
            max_active_children: max,
            harnesses: map,
        }
    }

    #[test]
    fn auto_machine_selection_picks_fewest_active_children_deterministically() {
        let offline = candidate(
            "a-offline",
            false,
            true,
            PeerAccess::Full,
            0,
            4,
            &[("claude", &["sonnet"])],
        );
        let read_only = candidate(
            "a-readonly",
            true,
            true,
            PeerAccess::Read,
            0,
            4,
            &[("claude", &["sonnet"])],
        );
        let at_cap = candidate(
            "a-full",
            true,
            true,
            PeerAccess::Full,
            2,
            2,
            &[("claude", &["sonnet"])],
        );
        let busy = candidate(
            "b-busy",
            true,
            true,
            PeerAccess::Full,
            2,
            4,
            &[("claude", &["sonnet", "opus"])],
        );
        let idle_z = candidate(
            "z-idle",
            true,
            true,
            PeerAccess::Ask,
            1,
            4,
            &[("claude", &["sonnet"])],
        );
        let idle_a = candidate(
            "a-idle",
            true,
            true,
            PeerAccess::Ask,
            1,
            4,
            &[("claude", &["sonnet"])],
        );
        let mut rotated = candidate(
            "0-rotated",
            true,
            true,
            PeerAccess::Full,
            0,
            4,
            &[("claude", &["sonnet"])],
        );
        rotated.pubkey_valid = false;

        let list = vec![offline, read_only, at_cap, busy, idle_z, idle_a, rotated];
        let picked = select_auto_machine(&list, "claude", Some("sonnet")).expect("picks a-idle");
        assert_eq!(picked.name, "a-idle");

        // Asking for a model only `b-busy` has picks `b-busy`.
        let picked_opus = select_auto_machine(&list, "claude", Some("opus")).expect("picks b-busy");
        assert_eq!(picked_opus.name, "b-busy");

        // Missing App yields None.
        assert!(select_auto_machine(&list, "codex", None).is_none());
    }

    #[test]
    fn canonical_bypass_permissions_maps_to_full_parent_mode() {
        assert_eq!(
            ParentMode::from_permission_mode(Some("bypass_permissions")),
            ParentMode::Full
        );
        assert_eq!(
            ParentMode::from_permission_mode(Some("bypassPermissions")),
            ParentMode::Full
        );
        assert_eq!(
            ParentMode::from_permission_mode(Some("plan")),
            ParentMode::Plan
        );
        assert_eq!(
            ParentMode::from_permission_mode(Some("manual")),
            ParentMode::Ask
        );
    }
}
