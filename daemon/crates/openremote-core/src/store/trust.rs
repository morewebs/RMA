use std::collections::BTreeSet;

use crate::ids::DeviceId;

fn default_true() -> bool {
    true
}

/// Per-machine Cloud trust and plugin supply-chain policy, persisted in
/// owner-only `state.json` and editable only through the local console
/// (`GET/PUT /cloud/trust`, never reachable over peer routes).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TrustPolicy {
    /// Whether peer devices of the account may drive Machine/Chat routes here.
    #[serde(default = "default_true")]
    pub allow_remote_control: bool,
    /// When non-empty, only these peer device IDs may drive Machine/Chat routes.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub allowed_remote_peers: BTreeSet<DeviceId>,
    /// Explicitly blocked peer device IDs, refused even when `allow_remote_control` is true.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub denied_remote_peers: BTreeSet<DeviceId>,
    /// Whether incoming `sync.browser` notes may update this device's browser settings/bookmarks.
    #[serde(default = "default_true")]
    pub accept_browser_sync: bool,
    /// Whether command-sourced plugins re-run their command automatically at chat start.
    /// Off by default so chat launch never executes external plugin refresh commands silently.
    #[serde(default)]
    pub auto_rerun_plugin_commands: bool,
    /// When true, marketplace plugin installs require a verified catalog SHA-256 pin.
    #[serde(default)]
    pub require_plugin_sha256: bool,
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self {
            allow_remote_control: true,
            allowed_remote_peers: BTreeSet::new(),
            denied_remote_peers: BTreeSet::new(),
            accept_browser_sync: true,
            auto_rerun_plugin_commands: false,
            require_plugin_sha256: false,
        }
    }
}

impl TrustPolicy {
    /// Whether `peer` is permitted to invoke Machine/Chat routes on this computer.
    pub fn peer_may_drive(&self, peer: &DeviceId) -> bool {
        if !self.allow_remote_control {
            return false;
        }
        if self.denied_remote_peers.contains(peer) {
            return false;
        }
        if !self.allowed_remote_peers.is_empty() && !self.allowed_remote_peers.contains(peer) {
            return false;
        }
        true
    }
}
