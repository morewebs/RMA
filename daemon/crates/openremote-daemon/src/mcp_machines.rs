//! MCP tool definitions and parent-scoped dispatcher for cross-machine
//! orchestration (`openremote_machine_list`, `openremote_machine_launch`,
//! `openremote_machine_wait`, `openremote_machine_read`).
//!
//! Every call enforces the device-local opt-in [`OrchestrationPolicy`], Noise
//! public-key pinning, privilege non-escalation, per-machine child limits,
//! idempotent `start_id` launches, and strict parent-chat ownership scoping so
//! one chat can never inspect or wait on another chat's remote children.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use futures_util::future::BoxFuture;
use openremote_cloud::orchestration::{
    ChildMode, MachineCandidate, OrchestrationAction, OrchestrationError, OrchestrationPolicy,
    ParentMode, select_auto_machine_with_policy,
};
use openremote_core::{DeviceId, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

const MAX_START_ID_LEN: usize = 128;
const DEFAULT_WAIT_TIMEOUT_SECS: u64 = 60;
const MAX_WAIT_TIMEOUT_SECS: u64 = 600;
const DEFAULT_READ_TAIL: usize = 50;
const MAX_READ_TAIL: usize = 200;

/// Metadata describing one cross-machine MCP tool.
pub struct MachineTool {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    schema: fn() -> Value,
}

impl MachineTool {
    /// Render the tool definition in MCP `tools/list` JSON format.
    pub fn listing(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": (self.schema)(),
            "annotations": { "readOnlyHint": self.read_only },
        })
    }
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
    })
}

/// All cross-machine orchestration MCP tools.
pub const TOOLS: &[MachineTool] = &[
    MachineTool {
        name: "openremote_machine_list",
        description: "List linked remote machines available for cross-machine work, including online status, access tier, active child count, and installed Apps.",
        read_only: true,
        schema: || object(json!({}), &[]),
    },
    MachineTool {
        name: "openremote_machine_launch",
        description: "Start a remote child chat on a linked machine (or pass \"auto\" to pick the least-loaded eligible machine). Requires an idempotent start_id.",
        read_only: false,
        schema: || {
            object(
                json!({
                    "machine": {
                        "type": "string",
                        "description": "Target machine name, device id, or \"auto\" (default).",
                    },
                    "harness": {
                        "type": "string",
                        "description": "App id to run on the target machine, such as claude or codex.",
                    },
                    "prompt": {
                        "type": "string",
                        "description": "Initial self-contained task prompt for the remote child chat.",
                    },
                    "start_id": {
                        "type": "string",
                        "description": "Caller-supplied idempotency key so retries never launch duplicate remote chats.",
                    },
                    "model": {
                        "type": "string",
                        "description": "Optional model id required on the target machine.",
                    },
                    "worktree": {
                        "type": "boolean",
                        "description": "When true, isolate the remote child chat in its own git worktree.",
                    },
                    "workspace": {
                        "type": "string",
                        "description": "Optional workspace folder or project hint on the target machine.",
                    },
                }),
                &["harness", "prompt", "start_id"],
            )
        },
    },
    MachineTool {
        name: "openremote_machine_wait",
        description: "Wait for a remote child chat spawned by this chat to settle or reach timeout.",
        read_only: true,
        schema: || {
            object(
                json!({
                    "child_id": {
                        "type": "string",
                        "description": "Child chat id returned by openremote_machine_launch.",
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "description": "Maximum seconds to wait (1 to 600, default 60).",
                    },
                }),
                &["child_id"],
            )
        },
    },
    MachineTool {
        name: "openremote_machine_read",
        description: "Read recent messages from a remote child chat spawned by this chat.",
        read_only: true,
        schema: || {
            object(
                json!({
                    "child_id": {
                        "type": "string",
                        "description": "Child chat id returned by openremote_machine_launch.",
                    },
                    "tail": {
                        "type": "integer",
                        "description": "Maximum trailing messages to return (1 to 200, default 50).",
                    },
                }),
                &["child_id"],
            )
        },
    },
];

/// Return all cross-machine MCP tool listings for `tools/list`.
pub fn tool_listings() -> Vec<Value> {
    TOOLS.iter().map(MachineTool::listing).collect()
}

/// Identity and permission level of the parent chat invoking a machine tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentCaller {
    pub chat_id: SessionId,
    pub mode: ParentMode,
}

/// Live machine snapshot supplied by the mesh backend, including the peer's
/// currently presented Noise public key hex for pin verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveMachine {
    pub candidate: MachineCandidate,
    pub presented_noise_pubkey_hex: String,
}

/// Concrete launch request handed to the mesh transport backend after policy
/// authorization and machine selection succeed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchChildRequest {
    pub parent_chat_id: SessionId,
    pub device_id: DeviceId,
    pub machine_name: String,
    pub start_id: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub prompt: String,
    pub worktree: bool,
    pub workspace: Option<String>,
    pub child_mode: ChildMode,
}

/// Remote child handle returned by the backend on launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchedChild {
    pub child_id: SessionId,
    pub device_id: DeviceId,
    pub machine_name: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub worktree: bool,
    pub child_mode: ChildMode,
    pub status: String,
}

/// Result returned by [`MachineOrchestratorBackend::wait_child`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitChildResult {
    pub child_id: SessionId,
    pub status: String,
    pub settled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Result returned by [`MachineOrchestratorBackend::read_child`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadChildResult {
    pub child_id: SessionId,
    pub status: String,
    pub messages: Vec<String>,
}

#[derive(Debug, Error)]
pub enum MachineToolError {
    #[error(transparent)]
    Policy(#[from] OrchestrationError),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("machine '{0}' was not found among linked machines")]
    MachineNotFound(String),
    #[error("machine '{0}' is offline")]
    MachineOffline(String),
    #[error("machine '{machine}' does not have App '{app}'{model_note} available")]
    AppUnavailable {
        machine: String,
        app: String,
        model_note: String,
    },
    #[error("start_id '{0}' was already used with different launch parameters")]
    StartIdConflict(String),
    #[error("no such remote child chat for this chat")]
    ChildNotOwned,
    #[error("unknown machine tool '{0}'")]
    UnknownTool(String),
    #[error("remote machine error: {0}")]
    Backend(String),
}

/// Transport abstraction implemented by the Noise mesh host (or an in-memory
/// mock in unit tests).
pub trait MachineOrchestratorBackend: Send + Sync {
    fn list_machines(&self) -> BoxFuture<'static, Result<Vec<LiveMachine>, String>>;

    fn launch_child(
        &self,
        request: LaunchChildRequest,
    ) -> BoxFuture<'static, Result<LaunchedChild, String>>;

    fn wait_child(
        &self,
        device_id: DeviceId,
        child_id: SessionId,
        timeout_secs: u64,
    ) -> BoxFuture<'static, Result<WaitChildResult, String>>;

    fn read_child(
        &self,
        device_id: DeviceId,
        child_id: SessionId,
        tail: usize,
    ) -> BoxFuture<'static, Result<ReadChildResult, String>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LaunchFingerprint {
    machine_selector: String,
    harness_id: String,
    model: Option<String>,
    prompt: String,
    worktree: bool,
    workspace: Option<String>,
}

#[derive(Clone, Debug)]
struct OwnedChild {
    parent_chat_id: SessionId,
    child: LaunchedChild,
    fingerprint: LaunchFingerprint,
}

#[derive(Default)]
struct OwnershipState {
    /// `(parent_chat_id, child_id)` -> owned child metadata.
    by_child: HashMap<(SessionId, SessionId), OwnedChild>,
    /// `(parent_chat_id, start_id)` -> `child_id` for idempotent launch replay.
    by_start_id: HashMap<(SessionId, String), SessionId>,
}

/// Parent-scoped MCP handler for the four `openremote_machine_*` tools.
pub struct MachineToolHandler<B: MachineOrchestratorBackend> {
    policy: Mutex<OrchestrationPolicy>,
    ownership: Mutex<OwnershipState>,
    backend: B,
}

impl<B: MachineOrchestratorBackend> MachineToolHandler<B> {
    pub fn new(policy: OrchestrationPolicy, backend: B) -> Self {
        Self {
            policy: Mutex::new(policy),
            ownership: Mutex::new(OwnershipState::default()),
            backend,
        }
    }

    /// Replace or inspect the active [`OrchestrationPolicy`].
    pub fn update_policy(&self, f: impl FnOnce(&mut OrchestrationPolicy)) {
        let mut guard = self.policy.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard);
    }

    pub fn policy_snapshot(&self) -> OrchestrationPolicy {
        self.policy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Dispatch one MCP `tools/call` invocation and wrap the outcome in MCP's
    /// `{content: [{type: "text", text: ...}], isError?}` envelope.
    pub async fn call_tool(&self, caller: &ParentCaller, name: &str, arguments: &Value) -> Value {
        match self.dispatch(caller, name, arguments).await {
            Ok(payload) => json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into()),
                }],
            }),
            Err(err) => json!({
                "content": [{
                    "type": "text",
                    "text": err.to_string(),
                }],
                "isError": true,
            }),
        }
    }

    /// Dispatch a tool call and return its structured JSON payload or typed error.
    pub async fn dispatch(
        &self,
        caller: &ParentCaller,
        name: &str,
        arguments: &Value,
    ) -> Result<Value, MachineToolError> {
        match name {
            "openremote_machine_list" => self.handle_list().await,
            "openremote_machine_launch" => self.handle_launch(caller, arguments).await,
            "openremote_machine_wait" => self.handle_wait(caller, arguments).await,
            "openremote_machine_read" => self.handle_read(caller, arguments).await,
            other => Err(MachineToolError::UnknownTool(other.to_string())),
        }
    }

    async fn handle_list(&self) -> Result<Value, MachineToolError> {
        let policy = self.policy_snapshot();
        if !policy.enabled {
            return Err(MachineToolError::Policy(OrchestrationError::Disabled));
        }
        let live = self
            .backend
            .list_machines()
            .await
            .map_err(MachineToolError::Backend)?;
        let mut rows = Vec::new();
        for machine in live {
            let Some(link) = policy.links.get(&machine.candidate.device_id) else {
                continue;
            };
            let key_status =
                match policy.verify_peer(&link.device_id, &machine.presented_noise_pubkey_hex) {
                    Ok(_) => "pinned",
                    Err(OrchestrationError::KeyRotated { .. }) => "key_rotated",
                    Err(_) => "invalid",
                };
            rows.push(json!({
                "device_id": link.device_id,
                "name": if machine.candidate.name.is_empty() {
                    link.name.clone()
                } else {
                    machine.candidate.name.clone()
                },
                "online": machine.candidate.online,
                "access": link.access,
                "key_status": key_status,
                "active_children": machine.candidate.active_children,
                "max_active_children": link.max_active_children,
                "apps": machine.candidate.harnesses,
            }));
        }
        Ok(json!({ "machines": rows }))
    }

    async fn handle_launch(
        &self,
        caller: &ParentCaller,
        arguments: &Value,
    ) -> Result<Value, MachineToolError> {
        let policy = self.policy_snapshot();
        if !policy.enabled {
            return Err(MachineToolError::Policy(OrchestrationError::Disabled));
        }
        if caller.mode == ParentMode::Plan {
            return Err(MachineToolError::Policy(
                OrchestrationError::PlanCannotLaunch,
            ));
        }

        let machine_selector = arguments
            .get("machine")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("auto")
            .to_string();
        let harness_id = arguments
            .get("harness")
            .or_else(|| arguments.get("app"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                MachineToolError::InvalidArgument("specify an App id in 'harness'".into())
            })?
            .to_string();
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| MachineToolError::InvalidArgument("'prompt' must not be empty".into()))?
            .to_string();
        let start_id = validate_start_id(
            arguments
                .get("start_id")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )?;
        let model = arguments
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let worktree = arguments
            .get("worktree")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let workspace = arguments
            .get("workspace")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let fingerprint = LaunchFingerprint {
            machine_selector: machine_selector.clone(),
            harness_id: harness_id.clone(),
            model: model.clone(),
            prompt: prompt.clone(),
            worktree,
            workspace: workspace.clone(),
        };

        // Check idempotency cache for `(parent_chat_id, start_id)` before
        // calling the remote machine.
        {
            let guard = self.ownership.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing_id) = guard.by_start_id.get(&(caller.chat_id, start_id.clone())) {
                if let Some(owned) = guard.by_child.get(&(caller.chat_id, *existing_id)) {
                    if owned.fingerprint != fingerprint {
                        return Err(MachineToolError::StartIdConflict(start_id));
                    }
                    return Ok(json!({
                        "child": owned.child,
                        "deduplicated": true,
                    }));
                }
            }
        }

        let live = self
            .backend
            .list_machines()
            .await
            .map_err(MachineToolError::Backend)?;

        let (selected, child_mode) = if machine_selector.eq_ignore_ascii_case("auto") {
            let candidates: Vec<MachineCandidate> =
                live.iter().map(|m| m.candidate.clone()).collect();
            let mut presented_keys = BTreeMap::new();
            for m in &live {
                presented_keys.insert(m.candidate.device_id, m.presented_noise_pubkey_hex.clone());
            }
            let (chosen, mode) = select_auto_machine_with_policy(
                &policy,
                &candidates,
                &presented_keys,
                caller.mode,
                &harness_id,
                model.as_deref(),
            )?;
            (chosen.clone(), mode)
        } else {
            let parsed_id = DeviceId::parse(&machine_selector);
            let matched = live
                .iter()
                .find(|m| {
                    parsed_id.is_some_and(|id| m.candidate.device_id == id)
                        || m.candidate.name.eq_ignore_ascii_case(&machine_selector)
                        || policy
                            .links
                            .get(&m.candidate.device_id)
                            .is_some_and(|l| l.name.eq_ignore_ascii_case(&machine_selector))
                })
                .ok_or_else(|| MachineToolError::MachineNotFound(machine_selector.clone()))?;

            // Enforce pin verification, non-escalation, and child limit via policy.
            let mode = policy
                .authorize(
                    &matched.candidate.device_id,
                    &matched.presented_noise_pubkey_hex,
                    caller.mode,
                    OrchestrationAction::Launch,
                    matched.candidate.active_children,
                )?
                .ok_or(OrchestrationError::ReadOnlyLink)?;

            if !matched.candidate.online {
                return Err(MachineToolError::MachineOffline(
                    matched.candidate.name.clone(),
                ));
            }
            if !matched.candidate.supports(&harness_id, model.as_deref()) {
                let model_note = model
                    .as_deref()
                    .map(|m| format!(" with model '{m}'"))
                    .unwrap_or_default();
                return Err(MachineToolError::AppUnavailable {
                    machine: matched.candidate.name.clone(),
                    app: harness_id,
                    model_note,
                });
            }
            (matched.candidate.clone(), mode)
        };

        let request = LaunchChildRequest {
            parent_chat_id: caller.chat_id,
            device_id: selected.device_id,
            machine_name: selected.name.clone(),
            start_id: start_id.clone(),
            harness_id,
            model,
            prompt,
            worktree,
            workspace,
            child_mode,
        };
        let launched = self
            .backend
            .launch_child(request)
            .await
            .map_err(MachineToolError::Backend)?;

        {
            let mut guard = self.ownership.lock().unwrap_or_else(|e| e.into_inner());
            let key = (caller.chat_id, launched.child_id);
            guard
                .by_start_id
                .insert((caller.chat_id, start_id), launched.child_id);
            guard.by_child.insert(
                key,
                OwnedChild {
                    parent_chat_id: caller.chat_id,
                    child: launched.clone(),
                    fingerprint,
                },
            );
        }

        Ok(json!({
            "child": launched,
            "deduplicated": false,
        }))
    }

    async fn resolve_owned_child(
        &self,
        caller: &ParentCaller,
        arguments: &Value,
    ) -> Result<OwnedChild, MachineToolError> {
        let policy = self.policy_snapshot();
        if !policy.enabled {
            return Err(MachineToolError::Policy(OrchestrationError::Disabled));
        }
        let raw_id = arguments
            .get("child_id")
            .or_else(|| arguments.get("chat_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| MachineToolError::InvalidArgument("specify 'child_id'".into()))?;
        let child_id = SessionId::parse(raw_id)
            .ok_or_else(|| MachineToolError::InvalidArgument("bad child_id".into()))?;

        let owned = {
            let guard = self.ownership.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .by_child
                .get(&(caller.chat_id, child_id))
                .cloned()
                .ok_or(MachineToolError::ChildNotOwned)?
        };
        debug_assert_eq!(owned.parent_chat_id, caller.chat_id);

        // Re-check the peer's Noise pubkey pin before talking to it again.
        let live = self
            .backend
            .list_machines()
            .await
            .map_err(MachineToolError::Backend)?;
        let peer = live
            .iter()
            .find(|m| m.candidate.device_id == owned.child.device_id)
            .ok_or_else(|| MachineToolError::MachineNotFound(owned.child.machine_name.clone()))?;
        policy.authorize(
            &owned.child.device_id,
            &peer.presented_noise_pubkey_hex,
            caller.mode,
            OrchestrationAction::Read,
            peer.candidate.active_children,
        )?;
        Ok(owned)
    }

    async fn handle_wait(
        &self,
        caller: &ParentCaller,
        arguments: &Value,
    ) -> Result<Value, MachineToolError> {
        let owned = self.resolve_owned_child(caller, arguments).await?;
        let timeout_secs = arguments
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_WAIT_TIMEOUT_SECS)
            .clamp(1, MAX_WAIT_TIMEOUT_SECS);
        let result = self
            .backend
            .wait_child(owned.child.device_id, owned.child.child_id, timeout_secs)
            .await
            .map_err(MachineToolError::Backend)?;
        Ok(serde_json::to_value(result).unwrap_or(Value::Null))
    }

    async fn handle_read(
        &self,
        caller: &ParentCaller,
        arguments: &Value,
    ) -> Result<Value, MachineToolError> {
        let owned = self.resolve_owned_child(caller, arguments).await?;
        let tail = arguments
            .get("tail")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, MAX_READ_TAIL))
            .unwrap_or(DEFAULT_READ_TAIL);
        let result = self
            .backend
            .read_child(owned.child.device_id, owned.child.child_id, tail)
            .await
            .map_err(MachineToolError::Backend)?;
        Ok(serde_json::to_value(result).unwrap_or(Value::Null))
    }
}

fn validate_start_id(raw: &str) -> Result<String, MachineToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MachineToolError::InvalidArgument(
            "'start_id' is required for idempotent launches".into(),
        ));
    }
    if trimmed.len() > MAX_START_ID_LEN {
        return Err(MachineToolError::InvalidArgument(format!(
            "'start_id' must be at most {MAX_START_ID_LEN} bytes"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(MachineToolError::InvalidArgument(
            "'start_id' must not contain control characters".into(),
        ));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use openremote_cloud::orchestration::{PeerAccess, PeerLink};

    const KEY_1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const KEY_2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const KEY_ROTATED: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

    #[derive(Clone, Default)]
    struct MockBackend {
        machines: Arc<Mutex<Vec<LiveMachine>>>,
        launches: Arc<Mutex<Vec<LaunchChildRequest>>>,
        transcripts: Arc<Mutex<HashMap<SessionId, Vec<String>>>>,
    }

    impl MachineOrchestratorBackend for MockBackend {
        fn list_machines(&self) -> BoxFuture<'static, Result<Vec<LiveMachine>, String>> {
            let machines = self.machines.lock().unwrap().clone();
            Box::pin(async move { Ok(machines) })
        }

        fn launch_child(
            &self,
            request: LaunchChildRequest,
        ) -> BoxFuture<'static, Result<LaunchedChild, String>> {
            let child_id = SessionId::new();
            self.launches.lock().unwrap().push(request.clone());
            self.transcripts.lock().unwrap().insert(
                child_id,
                vec![
                    format!("user: {}", request.prompt),
                    "assistant: done".into(),
                ],
            );
            let launched = LaunchedChild {
                child_id,
                device_id: request.device_id,
                machine_name: request.machine_name,
                harness_id: request.harness_id,
                model: request.model,
                worktree: request.worktree,
                child_mode: request.child_mode,
                status: "idle".into(),
            };
            Box::pin(async move { Ok(launched) })
        }

        fn wait_child(
            &self,
            _device_id: DeviceId,
            child_id: SessionId,
            _timeout_secs: u64,
        ) -> BoxFuture<'static, Result<WaitChildResult, String>> {
            Box::pin(async move {
                Ok(WaitChildResult {
                    child_id,
                    status: "idle".into(),
                    settled: true,
                    summary: Some("completed cleanly".into()),
                })
            })
        }

        fn read_child(
            &self,
            _device_id: DeviceId,
            child_id: SessionId,
            tail: usize,
        ) -> BoxFuture<'static, Result<ReadChildResult, String>> {
            let msgs = self
                .transcripts
                .lock()
                .unwrap()
                .get(&child_id)
                .cloned()
                .unwrap_or_default();
            let start = msgs.len().saturating_sub(tail);
            let sliced = msgs[start..].to_vec();
            Box::pin(async move {
                Ok(ReadChildResult {
                    child_id,
                    status: "idle".into(),
                    messages: sliced,
                })
            })
        }
    }

    fn setup_handler() -> (
        MachineToolHandler<MockBackend>,
        MockBackend,
        DeviceId,
        DeviceId,
    ) {
        let dev_a = DeviceId::new();
        let dev_b = DeviceId::new();
        let mut policy = OrchestrationPolicy::new();
        policy.set_enabled(true);
        policy
            .approve_peer(PeerLink::new(dev_a, "alpha", KEY_1, PeerAccess::Ask, 4).unwrap())
            .unwrap();
        policy
            .approve_peer(PeerLink::new(dev_b, "beta", KEY_2, PeerAccess::Full, 4).unwrap())
            .unwrap();

        let mut h_a = BTreeMap::new();
        h_a.insert("claude".into(), vec!["sonnet".into()]);
        let mut h_b = BTreeMap::new();
        h_b.insert("claude".into(), vec!["sonnet".into(), "opus".into()]);

        let backend = MockBackend::default();
        backend.machines.lock().unwrap().extend([
            LiveMachine {
                candidate: MachineCandidate {
                    device_id: dev_a,
                    name: "alpha".into(),
                    online: true,
                    linked: true,
                    pubkey_valid: true,
                    access: PeerAccess::Ask,
                    active_children: 2,
                    max_active_children: 4,
                    harnesses: h_a,
                },
                presented_noise_pubkey_hex: KEY_1.into(),
            },
            LiveMachine {
                candidate: MachineCandidate {
                    device_id: dev_b,
                    name: "beta".into(),
                    online: true,
                    linked: true,
                    pubkey_valid: true,
                    access: PeerAccess::Full,
                    active_children: 0,
                    max_active_children: 4,
                    harnesses: h_b,
                },
                presented_noise_pubkey_hex: KEY_2.into(),
            },
        ]);

        let handler = MachineToolHandler::new(policy, backend.clone());
        (handler, backend, dev_a, dev_b)
    }

    #[test]
    fn tool_listings_expose_all_four_machine_tools_with_valid_names() {
        let listings = tool_listings();
        let names: Vec<&str> = listings.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(
            names,
            vec![
                "openremote_machine_list",
                "openremote_machine_launch",
                "openremote_machine_wait",
                "openremote_machine_read",
            ]
        );
        for name in names {
            assert!(!name.contains("__"));
        }
    }

    #[tokio::test]
    async fn auto_launch_is_idempotent_passes_worktree_and_enforces_parent_scope() {
        let (handler, backend, _dev_a, dev_b) = setup_handler();
        let parent_1 = ParentCaller {
            chat_id: SessionId::new(),
            mode: ParentMode::Full,
        };
        let parent_2 = ParentCaller {
            chat_id: SessionId::new(),
            mode: ParentMode::Full,
        };

        // `openremote_machine_list` shows both linked machines.
        let listed = handler
            .dispatch(&parent_1, "openremote_machine_list", &json!({}))
            .await
            .unwrap();
        assert_eq!(listed["machines"].as_array().unwrap().len(), 2);

        // `auto` selects `beta` (0 active children vs 2 on `alpha`) with Full child mode.
        let launch_args = json!({
            "machine": "auto",
            "harness": "claude",
            "model": "sonnet",
            "prompt": "run integration tests",
            "start_id": "step-1",
            "worktree": true,
        });
        let first = handler
            .dispatch(&parent_1, "openremote_machine_launch", &launch_args)
            .await
            .unwrap();
        assert_eq!(first["deduplicated"], false);
        assert_eq!(first["child"]["device_id"], dev_b.to_string());
        assert_eq!(first["child"]["worktree"], true);
        assert_eq!(first["child"]["child_mode"], "full");
        let child_id = first["child"]["child_id"].as_str().unwrap().to_string();

        // Replaying the same `start_id` returns the original child without launching again.
        let replay = handler
            .dispatch(&parent_1, "openremote_machine_launch", &launch_args)
            .await
            .unwrap();
        assert_eq!(replay["deduplicated"], true);
        assert_eq!(replay["child"]["child_id"], child_id);
        assert_eq!(backend.launches.lock().unwrap().len(), 1);

        // Reusing `start_id` with different prompt returns a conflict.
        let conflict = handler
            .dispatch(
                &parent_1,
                "openremote_machine_launch",
                &json!({
                    "machine": "auto",
                    "harness": "claude",
                    "model": "sonnet",
                    "prompt": "different task",
                    "start_id": "step-1",
                    "worktree": true,
                }),
            )
            .await;
        assert!(matches!(
            conflict,
            Err(MachineToolError::StartIdConflict(_))
        ));

        // Owner parent can wait and read its child.
        let waited = handler
            .dispatch(
                &parent_1,
                "openremote_machine_wait",
                &json!({ "child_id": child_id, "timeout_secs": 15 }),
            )
            .await
            .unwrap();
        assert_eq!(waited["settled"], true);

        let read = handler
            .dispatch(
                &parent_1,
                "openremote_machine_read",
                &json!({ "child_id": child_id, "tail": 10 }),
            )
            .await
            .unwrap();
        assert_eq!(read["messages"].as_array().unwrap().len(), 2);

        // A DIFFERENT parent chat cannot wait on or read parent_1's child.
        let foreign_wait = handler
            .dispatch(
                &parent_2,
                "openremote_machine_wait",
                &json!({ "child_id": child_id }),
            )
            .await;
        assert!(matches!(foreign_wait, Err(MachineToolError::ChildNotOwned)));
        let foreign_read = handler
            .dispatch(
                &parent_2,
                "openremote_machine_read",
                &json!({ "child_id": child_id }),
            )
            .await;
        assert!(matches!(foreign_read, Err(MachineToolError::ChildNotOwned)));

        // If the peer's Noise pubkey rotates, even the owning parent is blocked from reading.
        backend.machines.lock().unwrap()[1].presented_noise_pubkey_hex = KEY_ROTATED.into();
        let rotated_read = handler
            .dispatch(
                &parent_1,
                "openremote_machine_read",
                &json!({ "child_id": child_id }),
            )
            .await;
        assert!(matches!(
            rotated_read,
            Err(MachineToolError::Policy(
                OrchestrationError::KeyRotated { .. }
            ))
        ));
    }

    #[tokio::test]
    async fn plan_parent_and_disabled_policy_are_refused_through_mcp_envelope() {
        let (handler, _backend, _dev_a, _dev_b) = setup_handler();
        let plan_caller = ParentCaller {
            chat_id: SessionId::new(),
            mode: ParentMode::Plan,
        };
        let resp = handler
            .call_tool(
                &plan_caller,
                "openremote_machine_launch",
                &json!({
                    "machine": "beta",
                    "harness": "claude",
                    "prompt": "do work",
                    "start_id": "plan-1",
                }),
            )
            .await;
        assert_eq!(resp["isError"], true);
        assert!(
            resp["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("plan mode")
        );

        // Ask-mode parent targeting a Full link gets downgraded to Ask child mode.
        let ask_caller = ParentCaller {
            chat_id: SessionId::new(),
            mode: ParentMode::Ask,
        };
        let launched = handler
            .dispatch(
                &ask_caller,
                "openremote_machine_launch",
                &json!({
                    "machine": "beta",
                    "harness": "claude",
                    "prompt": "check build",
                    "start_id": "ask-1",
                }),
            )
            .await
            .unwrap();
        assert_eq!(launched["child"]["child_mode"], "ask");

        // Disabling policy immediately blocks listing.
        handler.update_policy(|p| p.set_enabled(false));
        let disabled = handler
            .dispatch(&ask_caller, "openremote_machine_list", &json!({}))
            .await;
        assert!(matches!(
            disabled,
            Err(MachineToolError::Policy(OrchestrationError::Disabled))
        ));
    }
}
