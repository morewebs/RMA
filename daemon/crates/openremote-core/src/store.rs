use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use thiserror::Error;

mod connections;
mod healing;
mod trust;
use healing::SeqLine;
pub use trust::TrustPolicy;

/// Millis in half an hour - the uptime band's slice size.
const HALF_HOUR_MS: i64 = 1_800_000;

/// Receipts buy idempotency for client retries, and retries come back
/// within minutes, not years - so the table is bounded. Past the cap the
/// oldest go; a request older than the window replaying executes again,
/// exactly as it would on a machine that never saw the first attempt.
const RECEIPT_CAP: usize = 10_000;

/// The grid's hostname slug: lowercase, alphanumerics and single dashes
/// (runs of separators collapse - `Build  BOX` and `build-box` are the
/// same machine).
fn run_status(ended: TurnOutcome) -> AutomationRunStatus {
    match ended {
        TurnOutcome::Completed => AutomationRunStatus::Completed,
        TurnOutcome::Interrupted => AutomationRunStatus::Interrupted,
        TurnOutcome::Failed => AutomationRunStatus::Failed,
    }
}

fn is_at_work(session: &Session) -> bool {
    use SessionStatus::{Starting, Waiting, Working};
    matches!(session.status, Starting | Working | Waiting)
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

use crate::events::{Event, EventPayload};
use crate::ids::{DecisionId, DeviceId, MachineId, ProjectId, RuleId, SessionId};
use crate::model::{
    AgentContext, AutomationRule, AutomationRun, AutomationRunStatus, Decision, DecisionState,
    GlobalPluginRecord, InstalledPlugin, IntegrationLevel, Machine, MachineStatus,
    MarketplaceRecord, McpServerEntry, MessageRole, ModelEndpoint, Origin, ParentLink, Project,
    QueuedMessage, RUN_LONGEST_MINUTES, RUN_QUIET_MINUTES, Receipt, ReceiptStatus, Session,
    SessionStatus, TitleSource, TurnOutcome, TurnSnapshot,
};

/// How long a rule's chat and its agents have been at rest when its run is
/// taken to be over.
const RULE_RUN_REST_MS: i64 = 10_000;
pub const RULE_ALREADY_RUNNING: &str = "this rule already has a run in progress";
const AUTOMATION_HISTORY_LIMIT: usize = 30;

/// A run that is over because it took too long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StuckRun {
    pub rule: RuleId,
    pub run: uuid::Uuid,
    pub chat: Option<SessionId>,
    pub why: String,
    /// The chats in which nothing happened for too long. A command running in
    /// one of them says nothing until it ends, so the run is not stuck then.
    /// Empty when the run is over whatever it does.
    pub quiet: Vec<SessionId>,
}

fn said_minutes(minutes: u32) -> String {
    let (count, unit) = if minutes % 60 == 0 {
        (minutes / 60, "hour")
    } else {
        (minutes, "minute")
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("bad state file: {0}")]
    BadState(String),
    /// A replicated range doesn't continue the log: the caller pulls from
    /// `have` instead.
    #[error("gap: have {have}, got {got}")]
    Gap { have: u64, got: u64 },
}

/// A synced chat deleted everywhere. Peers that still hold it delete their
/// copy instead of handing it back.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Tombstone {
    pub at: i64,
    pub by: DeviceId,
}

/// Where a synced chat's log stands, for comparing with a peer's.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SessionSummary {
    pub id: SessionId,
    pub executor: DeviceId,
    /// The next sequence number: how many events this copy holds.
    pub head: u64,
    #[serde(default)]
    pub created_at: i64,
    pub updated_at: i64,
    /// When the user last sent it a message (`Session::last_prompt_at`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompt_at: Option<i64>,
    /// The bot it belongs to, so a list can keep it with that bot before the
    /// chat's log is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    /// What a list says of the chat, so that a device without a copy of its
    /// own names it and puts it in its place without reading its log.
    #[serde(default)]
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SessionStatus>,
    /// The plan limit that stopped it. None is said, not left out: a list that
    /// had one drops it.
    #[serde(default)]
    pub limit: Option<crate::ChatLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participant_bot_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<RuleId>,
}

/// What a replicated append did.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplicaAppend {
    pub appended: usize,
    pub head: u64,
}

/// Outcome of forking a chat into a new local chat before a target message.
#[derive(Clone, Debug)]
pub struct ForkedSession {
    pub session: Session,
    pub copied_messages: usize,
}

/// Sessions, decisions, receipts - the durable daemon state.
///
/// Persistence: per-session append-only `events.jsonl` plus an atomically
/// rewritten `state.json`. No database in slice 1. On open, sessions that
/// were alive when the daemon died go to `failed` with reason
/// `daemon restart`, and their pending decisions retire silently - the
/// console treats unresolved `decision.requested` on non-alive sessions as
/// history.
/// Current schema version of `state.json`. Future versions fail loudly rather
/// than silently discarding unknown fields on downgrade; older unversioned
/// files (0) are backed up before migrating to version 1.
pub const STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct State {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    trust_policy: TrustPolicy,
    #[serde(default)]
    integration_level: IntegrationLevel,
    #[serde(default)]
    agent_context: AgentContext,
    sessions: BTreeMap<SessionId, Session>,
    decisions: BTreeMap<DecisionId, Decision>,
    receipts: BTreeMap<String, Receipt>,
    #[serde(default)]
    next_seq: BTreeMap<SessionId, u64>,
    #[serde(default)]
    machines: BTreeMap<MachineId, Machine>,
    /// Per machine: the half-hour starts (ms) the agent was present for.
    #[serde(default)]
    presence: BTreeMap<MachineId, Vec<i64>>,
    /// Read under its old name too: these were "plugins" before the
    /// plugin system took that name.
    #[serde(default, alias = "plugins")]
    mcp_servers: BTreeMap<String, McpServerEntry>,
    /// The model endpoints an older RMA kept here, keys included, until
    /// they have moved to `connections.json` and protected storage. Read
    /// and emptied by the move; nothing adds to it.
    #[serde(default)]
    model_endpoints: BTreeMap<String, ModelEndpoint>,
    /// The chats from before a chat named its model source have been fixed
    /// to what they ran on. An older RMA drops this field, and its chats
    /// follow the default again, so they are fixed again after it.
    #[serde(default)]
    chat_sources_pinned: bool,
    /// The plugins the user installed on this machine, by id
    /// (`name@marketplace`). The first builds keyed them by bare name; open
    /// re-keys those.
    #[serde(default)]
    installed_plugins: BTreeMap<String, InstalledPlugin>,
    /// The built-in harness plugins the user turned off.
    #[serde(default)]
    disabled_builtins: BTreeSet<String>,
    /// The account's Global plugins as this device last heard of them, by
    /// id - removed ones included, so a removal reaches every device. A
    /// record installs nothing (see `GlobalPluginRecord`).
    #[serde(default)]
    global_plugins: BTreeMap<String, GlobalPluginRecord>,
    /// The plugin marketplaces on this machine, by catalog name.
    #[serde(default)]
    marketplaces: BTreeMap<String, MarketplaceRecord>,
    /// The marketplaces OpenRemote added on its own, ever - so one the
    /// user removed is not added back on the next start.
    #[serde(default)]
    seeded_marketplaces: BTreeSet<String>,
    #[serde(default)]
    rules: BTreeMap<RuleId, AutomationRule>,
    #[serde(default)]
    projects: BTreeMap<ProjectId, Project>,
    /// This computer's id in Cloud mode, once it has one.
    #[serde(default)]
    this_device: Option<DeviceId>,
    #[serde(default)]
    tombstones: BTreeMap<SessionId, Tombstone>,
    /// Chats that are gone while their folder may still be there: it could
    /// not be deleted yet, and must not bring them back.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    removed: BTreeSet<SessionId>,
    /// The chats whose agent has used OpenRemote's browser here. This
    /// device's own fact, never in a chat's events, so it never travels:
    /// the browser is used where the chat runs. Never cleared while the
    /// chat lives, so its browser tools are never taken from it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    browser_used: BTreeSet<SessionId>,
    /// Local git tree snapshots captured around each turn of a chat.
    /// Never replicated over Cloud: the git objects exist only in the
    /// repository on this computer.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    turn_snapshots: BTreeMap<SessionId, Vec<TurnSnapshot>>,
}

/// Maximum unpersisted pure-delta bytes (`message.delta` / `reasoning.delta`)
/// buffered ahead of `state.json`. Kept well under `healing::TAIL` (64 KiB) so
/// startup log healing always catches up 100% of deltas after a crash while
/// avoiding a full `state.json` rewrite on every streamed token.
const DELTA_PERSIST_THRESHOLD: usize = 32 * 1024;

pub struct Store {
    dir: PathBuf,
    state: State,
    /// Model connections and voice defaults (`connections.json`).
    connections: connections::ConnectionsFile,
    /// The chats' pictures, beside the store (`<data_dir>/blobs`): shared
    /// out so a picture is read and written without the store's lock.
    blobs: std::sync::Arc<crate::blobs::Blobs>,
    /// Bytes of pure streaming deltas appended to `events.jsonl` since the
    /// last `state.json` rewrite.
    unsaved_delta_bytes: std::sync::atomic::AtomicUsize,
    /// When a failed save of `state.json` is tried again (ms); 0 while the
    /// file holds all it should.
    save_again_at: std::sync::atomic::AtomicI64,
    /// How many times each chat was rewound since the store opened. A chat's
    /// sequence numbers are used again after a rewind, so whoever follows it
    /// by number has to start over.
    rewinds: BTreeMap<SessionId, u64>,
    /// The user's messages that just left each chat's queue. The transcript
    /// has them next, and they were counted when they were written.
    left_queue: BTreeMap<SessionId, Vec<String>>,
    /// Chats whose App is up before they exist (`expect_session`).
    expected: BTreeMap<SessionId, Session>,
}

/// How long to wait before a failed save of `state.json` is tried again.
const SAVE_AGAIN_MS: i64 = 2_000;

/// The folder of one chat's own files under the store's: its events, and
/// whatever else belongs to this device's copy of it. Deleting the chat
/// removes the folder.
pub fn session_dir(store: &std::path::Path, id: &SessionId) -> PathBuf {
    store.join("sessions").join(id.to_string())
}

fn remove_folder(folder: &std::path::Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl Store {
    /// Open (or create) the store under `dir`; heals torn logs and
    /// reconciles chats that were running when the daemon died. An
    /// unparseable `state.json` is quarantined beside the store (never
    /// deleted) and the session logs are replayed to re-derive what the
    /// events carry - the logs are the history, the state was the
    /// derived copy.
    pub fn open(dir: PathBuf) -> Result<Self, StoreError> {
        fs::create_dir_all(&dir)?;
        let mut state: State = match fs::read_to_string(dir.join("state.json")) {
            Ok(raw) => match serde_json::from_str::<State>(&raw) {
                Ok(state) => {
                    if state.schema_version > STATE_SCHEMA_VERSION {
                        return Err(StoreError::BadState(format!(
                            "state.json schema version {} is newer than this daemon supports ({}); upgrade RMA first",
                            state.schema_version, STATE_SCHEMA_VERSION
                        )));
                    }
                    state
                }
                Err(e) => {
                    // Booting into a panic loop until the user
                    // hand-deletes the file (losing everything) is the
                    // worse failure. Move the bad file aside - if even
                    // that fails, say so loudly instead of overwriting
                    // the user's data with fresh state.
                    let bad = dir.join(format!("state.json.bad-{}", crate::now_ms()));
                    fs::rename(dir.join("state.json"), &bad).map_err(|io| {
                        StoreError::BadState(format!(
                            "{e}; quarantining it to {} failed: {io}",
                            bad.display()
                        ))
                    })?;
                    eprintln!(
                        "warning: state.json was corrupt ({e}); it is quarantined at {} and the session logs replay",
                        bad.display()
                    );
                    State::default()
                }
            },
            Err(_) => State {
                schema_version: STATE_SCHEMA_VERSION,
                ..State::default()
            },
        };
        let mut migrated_schema = false;
        if state.schema_version < STATE_SCHEMA_VERSION {
            let state_path = dir.join("state.json");
            if state_path.is_file() {
                let bak = dir.join(format!(
                    "state.json.bak-v{}-{}",
                    state.schema_version,
                    crate::now_ms()
                ));
                if let Ok(raw) = fs::read(&state_path) {
                    let _ = crate::fsx::write_private(&bak, &raw);
                }
            }
            state.schema_version = STATE_SCHEMA_VERSION;
            migrated_schema = true;
        }
        let blobs = std::sync::Arc::new(crate::blobs::Blobs::new(&dir));
        let connections = connections::ConnectionsFile::load(&dir)?;
        let mut store = Self {
            dir,
            state,
            connections,
            blobs,
            unsaved_delta_bytes: std::sync::atomic::AtomicUsize::new(0),
            save_again_at: std::sync::atomic::AtomicI64::new(0),
            rewinds: BTreeMap::new(),
            left_queue: BTreeMap::new(),
            expected: BTreeMap::new(),
        };
        let rekeyed = store.rekey_installed_plugins();
        let contributed = store.backfill_plugin_contributions();
        let swept = store.sweep_removed();
        let healed = store.heal_logs()?;
        let discovered = store.discover_logs()?;
        let pruned = store.prune_receipts();
        let recovered_runs = store.reconcile_rule_runs();
        let reconciled = store.reconcile_crashed()? | store.hold_stranded_queues()?;
        let connected = store.migrate_model_endpoints()?;
        let titled = store.backfill_titles();
        let had_this_machine = store.machines().iter().any(|m| m.this_machine);
        let this_id = store.ensure_this_machine();
        // Opening the store means the daemon is running - present now.
        store.mark_present(&this_id).ok();
        if migrated_schema
            || rekeyed
            || contributed
            || swept
            || healed
            || discovered
            || pruned
            || recovered_runs
            || reconciled
            || connected
            || titled
            || !had_this_machine
        {
            store.persist()?;
        }
        Ok(store)
    }

    /// Current persisted schema version of `state.json`.
    pub fn schema_version(&self) -> u32 {
        self.state.schema_version
    }

    /// Current per-machine Cloud trust and plugin supply-chain policy.
    pub fn trust_policy(&self) -> &TrustPolicy {
        &self.state.trust_policy
    }

    /// Update and persist this computer's trust policy (local-only).
    pub fn set_trust_policy(&mut self, policy: TrustPolicy) -> Result<(), StoreError> {
        self.state.trust_policy = policy;
        self.persist()
    }

    /// Current RMA integration mode on this computer.
    pub fn integration_level(&self) -> IntegrationLevel {
        self.state.integration_level
    }

    /// Update and persist this computer's RMA integration mode.
    pub fn set_integration_level(
        &mut self,
        level: IntegrationLevel,
    ) -> Result<IntegrationLevel, StoreError> {
        self.state.integration_level = level;
        self.persist()?;
        Ok(level)
    }

    /// What RMA adds to the chats on this computer.
    pub fn agent_context(&self) -> AgentContext {
        self.state.agent_context
    }

    /// Update and persist what RMA adds to the chats on this computer. What
    /// could not be saved does not hold either.
    pub fn set_agent_context(&mut self, value: AgentContext) -> Result<(), StoreError> {
        let before = std::mem::replace(&mut self.state.agent_context, value);
        let saved = self.persist();
        if saved.is_err() {
            self.state.agent_context = before;
        }
        saved
    }

    /// Write an atomic owner-only backup copy (`state.json.bak`) beside `state.json`.
    pub fn backup_state(&self) -> Result<PathBuf, StoreError> {
        let bad = |e: serde_json::Error| StoreError::BadState(e.to_string());
        let mut state = serde_json::to_value(&self.state).map_err(bad)?;
        // A key that still waits in state.json to be sealed stays only there.
        connections::drop_keys(&mut state, |_| false);
        let json = serde_json::to_string_pretty(&state).map_err(bad)?;
        let path = self.dir.join("state.json.bak");
        crate::fsx::write_private(&path, json.as_bytes())?;
        self.backup_connections()?;
        Ok(path)
    }

    /// The folder the store lives in - the daemon's data dir.
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// The chats' pictures. A chat's go when the chat does.
    pub fn blobs(&self) -> std::sync::Arc<crate::blobs::Blobs> {
        std::sync::Arc::clone(&self.blobs)
    }

    /// The first plugin builds keyed installs by bare name, before plugins
    /// had marketplaces: file each under its id (`name@local`, the serde
    /// default), so the same name from a marketplace can sit beside it.
    fn rekey_installed_plugins(&mut self) -> bool {
        if self
            .state
            .installed_plugins
            .iter()
            .all(|(key, plugin)| *key == plugin.id())
        {
            return false;
        }
        let plugins = std::mem::take(&mut self.state.installed_plugins);
        self.state.installed_plugins = plugins.into_values().map(|p| (p.id(), p)).collect();
        true
    }

    /// An install saved before plugins had `contributes` has an empty one,
    /// though its record names the harness it provides: carry that harness
    /// over, so the review and the list say what the plugin adds. Only that
    /// one summary is derived - from what the user approved at install, never
    /// from the plugin's folder. A record that already lists its harnesses is
    /// left as it is.
    fn backfill_plugin_contributions(&mut self) -> bool {
        let mut changed = false;
        for plugin in self.state.installed_plugins.values_mut() {
            if let Some(harness) = &plugin.harness {
                if plugin.contributes.harnesses.is_empty() {
                    plugin.contributes.harnesses.push(harness.clone());
                    changed = true;
                }
            }
        }
        changed
    }

    /// Chats that were running here when the daemon died: mid-turn deaths
    /// lose work (failed, reason recorded), quiet ones just need a resume
    /// (stopped), and their pending decisions retire silently. A chat that
    /// waited only for a subagent, its own turn over, is a quiet one. A private
    /// chat changes silently, as always; a synced one records the change as
    /// an event so the user's other devices learn of it. Copies of chats
    /// running on another device are that device's business.
    fn reconcile_crashed(&mut self) -> Result<bool, StoreError> {
        let crashed: Vec<(SessionId, SessionStatus, bool)> = self
            .state
            .sessions
            .values()
            .filter(|s| s.status.is_alive() && self.executes_here(s))
            .map(|s| (s.id, s.status, s.executor.is_some()))
            .collect();
        let mut cut_off = Vec::new();
        for (id, was, synced) in &crashed {
            let mid_turn = match was {
                SessionStatus::Working => true,
                SessionStatus::Waiting => self.current_turn_open(id) != Some(false),
                _ => false,
            };
            let status = if mid_turn {
                SessionStatus::Failed
            } else {
                SessionStatus::Stopped
            };
            let reason = Some("daemon restart".to_string());
            if *synced {
                self.append(*id, EventPayload::SessionStatusChanged { status, reason })?;
            } else if let Some(session) = self.state.sessions.get_mut(id) {
                session.status = status;
                session.last_error = reason;
                session.updated_at = crate::now_ms();
            }
            self.forget_process(id);
            // One from another machine that never got its brief has nobody
            // there to tell its lead either.
            if mid_turn || self.unbriefed_for_another(id) {
                cut_off.push(*id);
            }
        }
        for worker in &cut_off {
            self.tell_lead_of_cut_off(worker)?;
        }
        Ok(!crashed.is_empty())
    }

    /// Whether a chat is a worker whose lead is on another machine.
    fn led_from_elsewhere(&self, worker: &Session) -> bool {
        let lead = worker.parent.as_ref().and_then(|parent| parent.device);
        lead.is_some() && lead != self.state.this_device
    }

    fn unbriefed_for_another(&self, id: &SessionId) -> bool {
        let worker = self.state.sessions.get(id);
        worker.is_some_and(|w| w.next_turn == 0 && self.led_from_elsewhere(w))
    }

    /// The chat that started a worker waits for its report, and a worker cut
    /// off by a crash sends none: say so in the lead's queue, or in the
    /// worker's own chat when its lead is on another machine.
    fn tell_lead_of_cut_off(&mut self, worker: &SessionId) -> Result<(), StoreError> {
        let Some(session) = self.state.sessions.get(worker) else {
            return Ok(());
        };
        let Some(lead) = session.parent.as_ref().map(|parent| parent.chat) else {
            return Ok(());
        };
        let title = session
            .title
            .clone()
            .unwrap_or_else(|| "Untitled chat".to_string());
        let text = format!(
            "Report from your worker \"{title}\" (id {worker}): it was cut off before it finished, because RMA stopped. What it did until then is in its chat."
        );
        if self.led_from_elsewhere(session) {
            let turn = session.next_turn.saturating_sub(1);
            let said = EventPayload::WorkerReport {
                turn,
                text,
                note: false,
                message: None,
            };
            return self.append(*worker, said).map(|_| ());
        }
        let Some((mut queue, synced)) = self
            .state
            .sessions
            .get(&lead)
            .filter(|s| self.executes_here(s))
            .map(|s| (s.queue.clone(), s.executor.is_some()))
        else {
            return Ok(());
        };
        queue.push(QueuedMessage {
            id: uuid::Uuid::new_v4().to_string(),
            text,
            at: crate::now_ms(),
            origin: Some(Origin {
                kind: "agent".into(),
                chat: *worker,
                title,
                report: true,
                note: false,
                message: None,
            }),
            by: None,
            images: Vec::new(),
        });
        if synced {
            self.append(
                lead,
                EventPayload::QueueChanged {
                    queue,
                    paused: true,
                },
            )?;
        } else if let Some(session) = self.state.sessions.get_mut(&lead) {
            session.queue = queue;
            session.queue_paused = true;
        }
        Ok(())
    }

    /// Hold the queues of chats that are down. No turn will end and send them
    /// on, and only a held queue offers the user to do it.
    fn hold_stranded_queues(&mut self) -> Result<bool, StoreError> {
        let stranded: Vec<(SessionId, Vec<QueuedMessage>, bool)> = self
            .state
            .sessions
            .values()
            .filter(|s| !s.queue.is_empty() && !s.queue_paused)
            .filter(|s| !s.status.is_alive() && self.executes_here(s))
            .map(|s| (s.id, s.queue.clone(), s.executor.is_some()))
            .collect();
        for (id, queue, synced) in &stranded {
            if *synced {
                let queue = queue.clone();
                self.append(
                    *id,
                    EventPayload::QueueChanged {
                        queue,
                        paused: true,
                    },
                )?;
            } else if let Some(session) = self.state.sessions.get_mut(id) {
                session.queue_paused = true;
            }
        }
        Ok(!stranded.is_empty())
    }

    /// A chat's App process is gone, and with it everything it held: nothing
    /// can take an answer to what it asked, and what Claude Code was allowed
    /// "for this chat" it kept only in that process. Returns how many
    /// requests this closed.
    fn forget_process(&mut self, id: &SessionId) -> usize {
        if let Some(session) = self.state.sessions.get_mut(id) {
            if session.harness == "claude" {
                session.approved_tools.clear();
            }
        }
        let mut retired = 0;
        for decision in self.state.decisions.values_mut() {
            if decision.session_id == *id && decision.state == DecisionState::Pending {
                decision.state = DecisionState::Retired;
                retired += 1;
            }
        }
        retired
    }

    /// The first words asked in a chat, from the start of its log.
    fn first_prompt(&self, id: &SessionId) -> Option<String> {
        let file = fs::File::open(self.event_log(id)).ok()?;
        let mut head = Vec::new();
        file.take(64 * 1024).read_to_end(&mut head).ok()?;
        String::from_utf8_lossy(&head)
            .lines()
            .find_map(
                |line| match serde_json::from_str::<Event>(line).ok()?.payload {
                    EventPayload::MessageAdded { message } if names_the_chat(&message) => {
                        Some(message.text)
                    }
                    _ => None,
                },
            )
    }

    /// Where a chat's name came from. One named before this was kept is told
    /// by its words: the start of its first message is nobody's choice, and
    /// anything else is taken as chosen.
    pub fn title_source(&self, id: &SessionId) -> Option<TitleSource> {
        let session = self.state.sessions.get(id)?;
        let title = session.title.as_deref()?;
        Some(
            session
                .title_source
                .unwrap_or_else(|| match self.first_prompt(id) {
                    Some(text) if crate::title_is_from(title, &text) => TitleSource::FirstMessage,
                    _ => TitleSource::User,
                }),
        )
    }

    /// Chats from before titles were stored take theirs from the first
    /// prompt in their log, and chats from before their source was kept get
    /// that too.
    fn backfill_titles(&mut self) -> bool {
        let unsourced: Vec<SessionId> = self
            .state
            .sessions
            .values()
            .filter(|s| s.title.is_none() || s.title_source.is_none())
            .map(|s| s.id)
            .collect();
        let mut changed = false;
        for id in unsourced {
            let titled = match self.title_source(&id) {
                Some(source) => Some((None, source)),
                None => self
                    .first_prompt(&id)
                    .map(|text| (Some(crate::title_from(&text)), TitleSource::FirstMessage)),
            };
            if let (Some((title, source)), Some(session)) =
                (titled, self.state.sessions.get_mut(&id))
            {
                session.title = title.or(session.title.take());
                session.title_source = Some(source);
                changed = true;
            }
        }
        changed
    }

    pub fn session(&self, id: &SessionId) -> Result<&Session, StoreError> {
        self.state
            .sessions
            .get(id)
            .or_else(|| self.expected.get(id))
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))
    }

    /// A chat that may be about to begin: whoever has its id finds it, and
    /// it is in no list, on no disk and on no other device.
    pub fn expect_session(&mut self, session: Session) {
        self.expected.insert(session.id, session);
    }

    pub fn forget_expected(&mut self, id: &SessionId) {
        self.expected.remove(id);
    }

    pub fn sessions(&self) -> Vec<&Session> {
        self.state.sessions.values().collect()
    }

    pub fn decision(&self, id: &DecisionId) -> Result<&Decision, StoreError> {
        self.state
            .decisions
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("decision {id}")))
    }

    /// Record a live model, effort, or fast change. A `None` field is left
    /// as it was. An empty effort word returns to the App's default.
    /// Permission is start-time everywhere - the write lands on the next
    /// resume, never on a live process.
    #[allow(clippy::too_many_arguments)]
    pub fn update_session_settings(
        &mut self,
        id: &SessionId,
        model: Option<String>,
        effort: Option<String>,
        fast: Option<bool>,
        permission_mode: Option<String>,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        if let Some(model) = model {
            let trimmed = model.trim().to_string();
            if !trimmed.is_empty() {
                crate::model::validate_model_id(&trimmed).map_err(StoreError::Conflict)?;
                session.model = Some(trimmed);
            } else {
                session.model = None;
            }
        }
        if effort.is_some() {
            session.effort = effort.filter(|word| !word.trim().is_empty());
        }
        if let Some(fast) = fast {
            session.fast = fast;
        }
        if permission_mode.is_some() {
            session.permission_mode = permission_mode;
        }
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Put a chat's model, effort and fast back exactly as they were, `None`
    /// included. A live harness that refuses a change it was handed has the
    /// change undone this way, so the store never claims a model the harness
    /// did not take.
    pub fn restore_session_settings(
        &mut self,
        id: &SessionId,
        model: Option<String>,
        effort: Option<String>,
        fast: bool,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.model = model;
        session.effort = effort;
        session.fast = fast;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    pub fn decisions(&self, session_id: &SessionId) -> Vec<&Decision> {
        self.state
            .decisions
            .values()
            .filter(|d| &d.session_id == session_id)
            .collect()
    }

    pub fn blocking_decisions(&self) -> impl Iterator<Item = &Decision> {
        self.state
            .decisions
            .values()
            .filter(|decision| decision.blocks_turn())
    }

    pub fn receipt(&self, request_id: &str) -> Option<&Receipt> {
        self.state.receipts.get(request_id)
    }

    // ---- machines ----

    /// The daemon's own machine: created on first open, one stable id for
    /// the install's lifetime.
    pub fn ensure_this_machine(&mut self) -> MachineId {
        if let Some((id, _)) = self.state.machines.iter().find(|(_, m)| m.this_machine) {
            return *id;
        }
        let id = MachineId::new();
        let machine = Machine {
            id,
            name: slug(&crate::hostname()),
            platform: std::env::consts::OS.to_string(),
            status: MachineStatus::Online,
            this_machine: true,
            enrollment_token: None,
            created_at: crate::now_ms(),
            updated_at: crate::now_ms(),
            last_seen: Some(crate::now_ms()),
        };
        self.state.machines.insert(id, machine);
        id
    }

    pub fn machines(&self) -> Vec<&Machine> {
        self.state.machines.values().collect()
    }

    pub fn machine(&self, id: &MachineId) -> Result<&Machine, StoreError> {
        self.state
            .machines
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("machine {id}")))
    }

    /// Add a machine: it lands `waiting` - it comes online when its agent
    /// checks in (the next machines pass), never from this call. Duplicate
    /// hostnames are rejected.
    pub fn create_machine(&mut self, name: &str, platform: &str) -> Result<Machine, StoreError> {
        let name = slug(name);
        if name.is_empty() {
            return Err(StoreError::BadState("a machine needs a name".into()));
        }
        if self.state.machines.values().any(|m| m.name == name) {
            return Err(StoreError::Conflict(format!(
                "'{name}' is already in the list"
            )));
        }
        let machine = Machine {
            id: MachineId::new(),
            name,
            platform: platform.to_string(),
            status: MachineStatus::Waiting,
            this_machine: false,
            enrollment_token: Some(uuid::Uuid::new_v4().to_string()),
            created_at: crate::now_ms(),
            updated_at: crate::now_ms(),
            last_seen: None,
        };
        let id = machine.id;
        self.state.machines.insert(id, machine.clone());
        self.persist()?;
        Ok(machine)
    }

    pub fn remove_machine(&mut self, id: &MachineId) -> Result<(), StoreError> {
        let machine = self.machine(id)?;
        if machine.this_machine {
            return Err(StoreError::Conflict(
                "this machine is the daemon itself".into(),
            ));
        }
        self.state.machines.remove(id);
        self.state.presence.remove(id);
        self.persist()
    }

    /// Record the current half-hour as present for a machine. Metadata,
    /// not history - nothing renders from the raw list; `presence` folds
    /// it into the 24-hour band. Returns true when a new slice landed (it
    /// persists then and only then).
    pub fn mark_present(&mut self, id: &MachineId) -> Result<bool, StoreError> {
        if self.machine(id).is_err() {
            return Ok(false);
        }
        let now = crate::now_ms();
        let slice = now - (now % HALF_HOUR_MS);
        let entries = self.state.presence.entry(*id).or_default();
        if entries.last().is_some_and(|last| *last >= slice) {
            return Ok(false);
        }
        entries.push(slice);
        let floor = slice - HALF_HOUR_MS * 48;
        entries.retain(|start| *start >= floor);
        self.persist()?;
        Ok(true)
    }

    /// 48 half-hour slices over the last 24 hours, oldest first; true =
    /// the agent was present.
    pub fn presence(&self, id: &MachineId) -> Vec<bool> {
        let now = crate::now_ms();
        let current = now - (now % HALF_HOUR_MS);
        let up = self.state.presence.get(id);
        (0..48)
            .rev()
            .map(|offset| {
                let start = current - offset * HALF_HOUR_MS;
                up.is_some_and(|entries| entries.binary_search(&start).is_ok())
            })
            .collect()
    }

    // ---- plugins ----

    pub fn installed_plugins(&self) -> Vec<&InstalledPlugin> {
        self.state.installed_plugins.values().collect()
    }

    /// One installed plugin by id (`name@marketplace`).
    pub fn installed_plugin(&self, id: &str) -> Result<&InstalledPlugin, StoreError> {
        self.state
            .installed_plugins
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("plugin {id}")))
    }

    /// Record an install - a new plugin, or an update of one by id. A
    /// project install names its project: without one it would take the
    /// plain id, this machine's own install of the plugin, and replace it.
    pub fn put_installed_plugin(&mut self, plugin: InstalledPlugin) -> Result<(), StoreError> {
        if plugin.scope.is_project() && plugin.project.is_none() {
            return Err(StoreError::Conflict(format!(
                "{} is for a project but names none",
                plugin.name
            )));
        }
        self.state.installed_plugins.insert(plugin.id(), plugin);
        self.persist()
    }

    pub fn remove_installed_plugin(&mut self, id: &str) -> Result<(), StoreError> {
        if self.state.installed_plugins.remove(id).is_none() {
            return Err(StoreError::NotFound(format!("plugin {id}")));
        }
        self.persist()
    }

    pub fn set_installed_plugin_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<InstalledPlugin, StoreError> {
        let plugin = self
            .state
            .installed_plugins
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("plugin {id}")))?;
        plugin.enabled = enabled;
        plugin.updated_at = crate::now_ms();
        let out = plugin.clone();
        self.persist()?;
        Ok(out)
    }

    // ---- Global plugins: the account's records ----

    /// This device's own write: it replaces whatever is held.
    pub fn put_global_plugin(&mut self, record: GlobalPluginRecord) -> Result<(), StoreError> {
        self.state.global_plugins.insert(record.id(), record);
        self.persist()
    }

    /// Off, for another device's removal, without the time a person's own
    /// change gets: the record that turned it off stays the newer word
    /// until someone here installs it again or turns it back on.
    pub fn turn_off_installed_plugin_keeping_time(
        &mut self,
        id: &str,
    ) -> Result<InstalledPlugin, StoreError> {
        let plugin = self
            .state
            .installed_plugins
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("plugin {id}")))?;
        plugin.enabled = false;
        let out = plugin.clone();
        self.persist()?;
        Ok(out)
    }

    pub fn global_plugins(&self) -> Vec<&GlobalPluginRecord> {
        self.state.global_plugins.values().collect()
    }

    pub fn global_plugin(&self, id: &str) -> Option<&GlobalPluginRecord> {
        self.state.global_plugins.get(id)
    }

    /// Keep a record when it is a later write than the one held (or the
    /// first of its id). True when it was kept.
    pub fn merge_global_plugin(&mut self, record: GlobalPluginRecord) -> Result<bool, StoreError> {
        let id = record.id();
        if let Some(held) = self.state.global_plugins.get(&id) {
            if !record.newer_than(held) {
                return Ok(false);
            }
        }
        self.state.global_plugins.insert(id, record);
        self.persist()?;
        Ok(true)
    }

    pub fn builtin_enabled(&self, id: &str) -> bool {
        !self.state.disabled_builtins.contains(id)
    }

    pub fn set_builtin_enabled(&mut self, id: &str, enabled: bool) -> Result<(), StoreError> {
        if enabled {
            self.state.disabled_builtins.remove(id);
        } else {
            self.state.disabled_builtins.insert(id.to_string());
        }
        self.persist()
    }

    // ---- plugin marketplaces ----

    pub fn marketplaces(&self) -> Vec<&MarketplaceRecord> {
        self.state.marketplaces.values().collect()
    }

    pub fn marketplace(&self, name: &str) -> Result<&MarketplaceRecord, StoreError> {
        self.state
            .marketplaces
            .get(name)
            .ok_or_else(|| StoreError::NotFound(format!("marketplace {name}")))
    }

    /// Record a marketplace - newly added, or refreshed, by name.
    pub fn put_marketplace(&mut self, record: MarketplaceRecord) -> Result<(), StoreError> {
        self.state.marketplaces.insert(record.name.clone(), record);
        self.persist()
    }

    pub fn remove_marketplace(&mut self, name: &str) -> Result<(), StoreError> {
        if self.state.marketplaces.remove(name).is_none() {
            return Err(StoreError::NotFound(format!("marketplace {name}")));
        }
        self.persist()
    }

    /// Add one of OpenRemote's own marketplaces - once, ever: one the user
    /// removed stays removed. True when it was added now.
    pub fn seed_marketplace(&mut self, record: MarketplaceRecord) -> Result<bool, StoreError> {
        if self.state.seeded_marketplaces.contains(&record.name) {
            return Ok(false);
        }
        self.state.seeded_marketplaces.insert(record.name.clone());
        self.state
            .marketplaces
            .entry(record.name.clone())
            .or_insert(record);
        self.persist()?;
        Ok(true)
    }

    // ---- MCP servers ----

    pub fn mcp_servers(&self) -> Vec<&McpServerEntry> {
        self.state.mcp_servers.values().collect()
    }

    pub fn mcp_server(&self, id: &str) -> Result<&McpServerEntry, StoreError> {
        self.state
            .mcp_servers
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("MCP server {id}")))
    }

    /// Add an MCP server on a machine. Marketplace installs dedup by
    /// `catalog@machine`; custom ones by name per machine. The state
    /// change only - machine reachability is the caller's ruling.
    pub fn add_mcp_server(
        &mut self,
        mut entry: McpServerEntry,
    ) -> Result<McpServerEntry, StoreError> {
        let dup = match &entry.catalog_id {
            Some(_) => self.state.mcp_servers.contains_key(&entry.id),
            None => self.state.mcp_servers.values().any(|p| {
                p.catalog_id.is_none() && p.machine == entry.machine && p.name == entry.name
            }),
        };
        if dup {
            return Err(StoreError::Conflict(format!(
                "'{}' is already on that machine",
                entry.name
            )));
        }
        entry.updated_at = crate::now_ms();
        let id = entry.id.clone();
        self.state.mcp_servers.insert(id, entry.clone());
        self.persist()?;
        Ok(entry)
    }

    pub fn remove_mcp_server(&mut self, id: &str) -> Result<(), StoreError> {
        if self.state.mcp_servers.remove(id).is_none() {
            return Err(StoreError::NotFound(format!("MCP server {id}")));
        }
        self.persist()
    }

    pub fn set_mcp_server_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<McpServerEntry, StoreError> {
        let entry = self
            .state
            .mcp_servers
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("MCP server {id}")))?;
        entry.enabled = enabled;
        entry.updated_at = crate::now_ms();
        let out = entry.clone();
        self.persist()?;
        Ok(out)
    }

    /// Record that the machine has the key this entry needs - the key
    /// itself never crosses this API.
    pub fn acknowledge_mcp_server_key(&mut self, id: &str) -> Result<McpServerEntry, StoreError> {
        let entry = self
            .state
            .mcp_servers
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("MCP server {id}")))?;
        if !entry.needs_key {
            return Err(StoreError::Conflict(format!(
                "'{}' does not need a key",
                entry.name
            )));
        }
        entry.has_key = true;
        entry.updated_at = crate::now_ms();
        let out = entry.clone();
        self.persist()?;
        Ok(out)
    }

    /// Point a chat at another folder: a project move (`Some`), or out of
    /// every project into the home folder (`None`). A live harness keeps
    /// working where it is until its owner restarts it there; the supervisor's
    /// move stops and resumes it, so this write is only the fact.
    pub fn set_session_workspace(
        &mut self,
        id: &SessionId,
        workspace: Option<PathBuf>,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.workspace = workspace;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Mark (`Some(seq)`) or clear (`None`) a moved chat's carry: its next
    /// plain message hands a fresh conversation the chat's messages before
    /// `seq`. `clear_grants` drops the tools the harness granted to the
    /// conversation the chat left behind.
    pub fn set_carry_transcript(
        &mut self,
        id: &SessionId,
        carry: Option<u64>,
        clear_grants: bool,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.carry_transcript = carry;
        if clear_grants {
            session.approved_tools.clear();
        }
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Rebind a conversation to another Bot (`Some(bot_id)`) or clear its Bot
    /// binding (`None`), persisting atomically.
    pub fn set_session_bot(
        &mut self,
        id: &SessionId,
        bot_id: Option<String>,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.bot_id = bot_id;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Update the participating Bot ids of a multi-Bot Group Conversation.
    pub fn set_session_participants(
        &mut self,
        id: &SessionId,
        participant_bot_ids: Vec<String>,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.participant_bot_ids = participant_bot_ids;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Pin or unpin a conversation in the sidebar.
    pub fn set_session_pinned(
        &mut self,
        id: &SessionId,
        pinned: bool,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.pinned = pinned;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Update the Bot brief execution mode (`"interactive" | "look_around" | "memory_upkeep"`).
    pub fn set_session_brief_mode(
        &mut self,
        id: &SessionId,
        brief_mode: Option<String>,
    ) -> Result<Session, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        session.brief_mode = brief_mode;
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    // ---- automations ----

    pub fn rules(&self) -> Vec<&AutomationRule> {
        self.state.rules.values().collect()
    }

    pub fn rule(&self, id: &RuleId) -> Result<&AutomationRule, StoreError> {
        self.state
            .rules
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("rule {id}")))
    }

    pub fn save_rule(&mut self, mut rule: AutomationRule) -> Result<AutomationRule, StoreError> {
        rule.updated_at = crate::now_ms();
        let id = rule.id;
        let previous = self.state.rules.insert(id, rule.clone());
        if let Err(err) = self.persist() {
            if let Some(previous) = previous {
                self.state.rules.insert(id, previous);
            } else {
                self.state.rules.remove(&id);
            }
            return Err(err);
        }
        Ok(rule)
    }

    pub fn remove_rule(&mut self, id: &RuleId) -> Result<(), StoreError> {
        if self.state.rules.remove(id).is_none() {
            return Err(StoreError::NotFound(format!("rule {id}")));
        }
        self.persist()
    }

    /// Reserve the run before starting a process. Clock, webhook, and manual
    /// requests all take this path under the store lock.
    pub fn begin_rule_run(&mut self, id: &RuleId) -> Result<uuid::Uuid, StoreError> {
        let mut rule = self.rule(id)?.clone();
        if !rule.enabled {
            return Err(StoreError::Conflict("the rule is not enabled".into()));
        }
        if rule
            .runs
            .first()
            .is_some_and(|r| r.status == AutomationRunStatus::Running)
        {
            return Err(StoreError::Conflict(RULE_ALREADY_RUNNING.into()));
        }
        let run_id = uuid::Uuid::new_v4();
        let started_at = crate::now_ms();
        rule.runs.insert(
            0,
            AutomationRun {
                id: run_id,
                status: AutomationRunStatus::Running,
                started_at,
                finished_at: None,
                chat: None,
                cost_usd: None,
                error: None,
            },
        );
        rule.runs.truncate(AUTOMATION_HISTORY_LIMIT);
        rule.last_run = Some(started_at);
        if rule.trigger.once_at.is_some() {
            rule.enabled = false;
        }
        self.save_rule(rule)?;
        Ok(run_id)
    }

    pub fn attach_rule_chat(
        &mut self,
        id: &RuleId,
        run_id: uuid::Uuid,
        chat: SessionId,
    ) -> Result<(), StoreError> {
        let rule = self
            .state
            .rules
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("rule {id}")))?;
        let run = rule
            .runs
            .first_mut()
            .filter(|r| r.id == run_id)
            .ok_or_else(|| StoreError::NotFound(format!("automation run {run_id}")))?;
        run.chat = Some(chat);
        rule.last_chat = Some(chat);
        self.persist()
    }

    pub fn fail_rule_run(
        &mut self,
        id: &RuleId,
        run_id: uuid::Uuid,
        why: &str,
    ) -> Result<(), StoreError> {
        if let Some(rule) = self.state.rules.get_mut(id) {
            if Self::finish_rule_run(rule, run_id, AutomationRunStatus::Failed, crate::now_ms()) {
                if let Some(run) = rule.runs.first_mut() {
                    run.error = Some(why.to_owned());
                }
                self.persist()?;
            }
        }
        Ok(())
    }

    fn finish_rule_run(
        rule: &mut AutomationRule,
        run_id: uuid::Uuid,
        status: AutomationRunStatus,
        at: i64,
    ) -> bool {
        let Some(run) = rule
            .runs
            .first_mut()
            .filter(|r| r.id == run_id && r.status == AutomationRunStatus::Running)
        else {
            return false;
        };
        run.status = status;
        run.finished_at = Some(at);
        if status == AutomationRunStatus::Failed {
            rule.consecutive_failures = rule.consecutive_failures.saturating_add(1);
            if rule.pause_on_failures && rule.consecutive_failures >= 3 {
                rule.enabled = false;
            }
        } else {
            rule.consecutive_failures = 0;
        }
        true
    }

    fn reconcile_rule_runs(&mut self) -> bool {
        let mut changed = false;
        let at = crate::now_ms();
        for rule in self.state.rules.values_mut() {
            if let Some(run_id) = rule.runs.first().map(|r| r.id) {
                changed |= Self::finish_rule_run(rule, run_id, AutomationRunStatus::Unknown, at);
            }
        }
        changed
    }

    /// The agents below a chat: its workers, theirs, and so on.
    fn agents_below(&self, chat: &SessionId) -> Vec<&Session> {
        let mut seen = std::collections::HashSet::from([*chat]);
        let mut open = vec![*chat];
        let mut below = Vec::new();
        while let Some(lead) = open.pop() {
            for session in self.state.sessions.values() {
                let its_own = session.parent.as_ref().is_some_and(|p| p.chat == lead);
                if its_own && seen.insert(session.id) {
                    open.push(session.id);
                    below.push(session);
                }
            }
        }
        below
    }

    /// Whether more is to come in a chat whose turn has ended: messages wait
    /// in its queue, or an agent below it is at work.
    pub fn goes_on(&self, chat: &SessionId) -> bool {
        let queued = |s: &Session| s.status.is_alive() && !s.queue.is_empty() && !s.queue_paused;
        self.state.sessions.get(chat).is_some_and(queued)
            || self
                .agents_below(chat)
                .into_iter()
                .any(|s| queued(s) || is_at_work(s))
    }

    /// End the runs whose chat and agents have all come to rest without
    /// another turn of the chat: a worker that was stopped reports nothing.
    pub fn settle_rule_runs(&mut self, now: i64) -> Result<(), StoreError> {
        let mut over = Vec::new();
        for rule in self.state.rules.values() {
            let Some(run) = rule.runs.first() else {
                continue;
            };
            let chat = run
                .chat
                .filter(|_| run.status == AutomationRunStatus::Running)
                .and_then(|chat| self.state.sessions.get(&chat));
            let Some(chat) = chat else {
                continue;
            };
            // A report may be on its way from a worker that ended just now.
            let moved = self
                .agents_below(&chat.id)
                .into_iter()
                .map(|s| s.updated_at);
            let moved = moved.fold(chat.updated_at.max(run.started_at), i64::max);
            let settled =
                !is_at_work(chat) && now - moved >= RULE_RUN_REST_MS && !self.goes_on(&chat.id);
            if !settled {
                continue;
            }
            let events = self.events_after(&chat.id, None)?;
            let ended = events.iter().rev().find_map(|event| match &event.payload {
                EventPayload::TurnCompleted { coarse, .. } => Some(run_status(*coarse)),
                _ => None,
            });
            if let Some(status) = ended {
                over.push((rule.id, run.id, status));
            }
        }
        let mut changed = false;
        for (rule, run, status) in over {
            if let Some(rule) = self.state.rules.get_mut(&rule) {
                changed |= Self::finish_rule_run(rule, run, status, now);
            }
        }
        if changed {
            self.persist()?;
        }
        Ok(())
    }

    /// The runs that have gone on for too long, and why: nothing happened in
    /// the chat or its agents for as long as the rule allows, or the run is a
    /// day old. One that waits for an answer nobody gives is quiet too. The
    /// times the computer was `asleep` (from, to) do not count.
    pub fn stuck_rule_runs(&self, now: i64, asleep: &[(i64, i64)]) -> Vec<StuckRun> {
        let mut stuck = Vec::new();
        for rule in self.state.rules.values() {
            let Some(run) = rule.runs.first() else {
                continue;
            };
            if run.status != AutomationRunStatus::Running {
                continue;
            }
            let chat = run.chat.and_then(|chat| self.state.sessions.get(&chat));
            let moved = chat.map_or(run.started_at, |chat| {
                self.agents_below(&chat.id)
                    .into_iter()
                    .map(|s| s.updated_at)
                    .fold(chat.updated_at.max(run.started_at), i64::max)
            });
            let quiet = rule.quiet_minutes.unwrap_or(RUN_QUIET_MINUTES);
            let past = |since: i64, minutes: u32| {
                let slept = asleep
                    .iter()
                    .map(|(from, to)| (to - since.max(*from)).max(0));
                now - since - slept.sum::<i64>() >= i64::from(minutes) * 60_000
            };
            let mut silent = Vec::new();
            let why = if past(run.started_at, RUN_LONGEST_MINUTES) {
                format!("Stopped after {}.", said_minutes(RUN_LONGEST_MINUTES))
            } else if past(moved, quiet) {
                let mut chats: Vec<&Session> = chat.into_iter().collect();
                chats.extend(
                    chat.iter()
                        .flat_map(|chat| self.agents_below(&chat.id))
                        .filter(|agent| agent.status.is_alive()),
                );
                // It goes on by itself when its App's limit is over.
                let goes_on = |chat: &&Session| {
                    chat.limit
                        .as_ref()
                        .is_some_and(|limit| limit.next.is_some())
                };
                if chats.iter().any(goes_on) {
                    continue;
                }
                silent = chats.iter().map(|chat| chat.id).collect();
                let waits = chat.is_some_and(|chat| chat.status == SessionStatus::Waiting);
                let what = if waits {
                    "it waited for an answer"
                } else {
                    "nothing happened"
                };
                format!("Stopped: {what} for {}.", said_minutes(quiet))
            } else {
                continue;
            };
            stuck.push(StuckRun {
                rule: rule.id,
                run: run.id,
                chat: chat.map(|chat| chat.id),
                why,
                quiet: silent,
            });
        }
        stuck
    }

    fn apply_rule_run_event(&mut self, event: &Event, at: i64) {
        let (status, cost) = match &event.payload {
            // Its agents still work, or their reports wait in its queue: the
            // chat goes on in another turn.
            EventPayload::TurnCompleted {
                coarse: TurnOutcome::Completed | TurnOutcome::Failed,
                ..
            } if self.goes_on(&event.session_id) => return,
            EventPayload::TurnCompleted { coarse, .. } => (Some(run_status(*coarse)), None),
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Failed,
                ..
            } => (Some(AutomationRunStatus::Failed), None),
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Stopped,
                ..
            } => (Some(AutomationRunStatus::Interrupted), None),
            EventPayload::UsageCost {
                turn: Some(0) | None,
                cost_usd,
            } if cost_usd.is_finite() && *cost_usd >= 0.0 => (None, Some(*cost_usd)),
            _ => return,
        };
        let why = match &event.payload {
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Failed,
                reason,
            } => reason.as_deref(),
            _ => None,
        };
        for rule in self.state.rules.values_mut() {
            if let Some(run) = rule
                .runs
                .iter_mut()
                .find(|r| r.chat == Some(event.session_id))
            {
                if let Some(cost) = cost {
                    run.cost_usd = Some(cost);
                } else if let Some(status) = status {
                    let id = run.id;
                    if Self::finish_rule_run(rule, id, status, at) {
                        if let Some(run) = rule.runs.first_mut() {
                            run.error = why.map(str::to_owned);
                        }
                    }
                }
                break;
            }
        }
    }

    // ---- projects ----

    pub fn projects(&self) -> Vec<&Project> {
        self.state.projects.values().collect()
    }

    pub fn project(&self, id: &ProjectId) -> Result<&Project, StoreError> {
        self.state
            .projects
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("project {id}")))
    }

    /// Register a project. A folder already in a project is refused - one
    /// registration per folder, so a chat's project is never ambiguous.
    pub fn save_project(&mut self, mut project: Project) -> Result<Project, StoreError> {
        if project.folders.iter().any(|folder| {
            self.state
                .projects
                .values()
                .any(|p| p.folders.contains(folder))
        }) {
            return Err(StoreError::Conflict(
                "that folder is already a project".into(),
            ));
        }
        project.updated_at = crate::now_ms();
        let id = project.id;
        self.state.projects.insert(id, project.clone());
        self.persist()?;
        Ok(project)
    }

    /// Unregister: the folder on disk and every chat that ran in it are
    /// untouched - the chats stop being grouped, nothing more.
    pub fn remove_project(&mut self, id: &ProjectId) -> Result<(), StoreError> {
        if self.state.projects.remove(id).is_none() {
            return Err(StoreError::NotFound(format!("project {id}")));
        }
        self.persist()
    }

    // ---- receipts ----

    /// Record a receipt. An `accepted` receipt may progress to a terminal
    /// state (the same request completing); a terminal receipt is final -
    /// a duplicate never re-executes, the stored outcome stands.
    pub fn record_receipt(&mut self, receipt: Receipt) -> Result<bool, StoreError> {
        if let Some(existing) = self.state.receipts.get(&receipt.request_id) {
            let progressable = existing.status == ReceiptStatus::Accepted
                && receipt.status != ReceiptStatus::Accepted;
            if !progressable {
                return Ok(false);
            }
        }
        let request_id = receipt.request_id.clone();
        self.state.receipts.insert(request_id, receipt);
        // Before persisting, so the bounded table is what lands on disk.
        self.prune_receipts();
        self.persist()?;
        Ok(true)
    }

    /// Evict the oldest receipts past `RECEIPT_CAP` (by update time, then
    /// request id, so ties evict deterministically). Called on every
    /// record and on open, so a table that grew under an older build is
    /// bounded the first time this build sees it.
    fn prune_receipts(&mut self) -> bool {
        let len = self.state.receipts.len();
        if len <= RECEIPT_CAP {
            return false;
        }
        let mut ranked: Vec<(i64, String)> = self
            .state
            .receipts
            .iter()
            .map(|(id, r)| (r.updated_at, id.clone()))
            .collect();
        ranked.sort_unstable();
        let evicted: Vec<String> = ranked
            .into_iter()
            .take(len - RECEIPT_CAP)
            .map(|(_, id)| id)
            .collect();
        for id in evicted {
            self.state.receipts.remove(&id);
        }
        true
    }

    /// Mark all pending decisions of a session retired - silently, by contract.
    pub fn retire_pending(&mut self, session_id: &SessionId) -> Result<usize, StoreError> {
        let had_grants = self
            .state
            .sessions
            .get(session_id)
            .is_some_and(|s| !s.approved_tools.is_empty());
        let retired = self.forget_process(session_id);
        if retired > 0 || had_grants {
            self.persist()?;
        }
        Ok(retired)
    }

    /// Record the harness's own session id (metadata, not history - resume
    /// reads it; the console never renders it).
    pub fn set_harness_ref(
        &mut self,
        session_id: &SessionId,
        harness_ref: String,
    ) -> Result<(), StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| StoreError::NotFound(format!("session {session_id}")))?;
        session.harness_session_ref = Some(harness_ref);
        session.updated_at = crate::now_ms();
        self.persist()
    }

    /// The session's next event seq - one past the last applied. A cheap
    /// drain-progress signal: a caller watching a pump finish its backlog
    /// can tell "still applying" from "nothing left" without reading the
    /// whole log.
    pub fn next_seq(&self, session_id: &SessionId) -> u64 {
        self.state.next_seq.get(session_id).copied().unwrap_or(0)
    }

    /// Hand out the session's next turn number (monotonic, per-session).
    pub fn bump_turn(&mut self, session_id: &SessionId) -> Result<u64, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| StoreError::NotFound(format!("session {session_id}")))?;
        let turn = session.next_turn;
        session.next_turn += 1;
        session.updated_at = crate::now_ms();
        self.persist()?;
        Ok(turn)
    }

    /// Session metadata from the harness (`init` frame): its conversation
    /// id for resume, and the model / permission mode it actually runs.
    /// Metadata, not history - nothing here is an event. Returns whether
    /// anything the console renders actually changed (a same-model repeat
    /// init is not a change).
    pub fn note_session(
        &mut self,
        session_id: &SessionId,
        harness_ref: Option<String>,
        model: Option<String>,
        permission_mode: Option<String>,
    ) -> Result<bool, StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| StoreError::NotFound(format!("session {session_id}")))?;
        let mut changed = false;
        if let Some(r) = harness_ref {
            if session.harness_session_ref.as_deref() != Some(r.as_str()) {
                session.harness_session_ref = Some(r);
                changed = true;
            }
        }
        if let Some(m) = model {
            if session.model.as_deref() != Some(m.as_str()) {
                session.model = Some(m);
                changed = true;
            }
        }
        if let Some(p) = permission_mode {
            if session.permission_mode.as_deref() != Some(p.as_str()) {
                session.permission_mode = Some(p);
                changed = true;
            }
        }
        if changed {
            session.updated_at = crate::now_ms();
            self.persist()?;
        }
        Ok(changed)
    }

    /// Record a tool the harness granted for the rest of the session (its
    /// own session-scope answer word). Facts, not history - the
    /// `session.updated` event that follows carries them to the console.
    pub fn note_approved_tool(
        &mut self,
        session_id: &SessionId,
        tool: &str,
    ) -> Result<(), StoreError> {
        let session = self
            .state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| StoreError::NotFound(format!("session {session_id}")))?;
        if !session.approved_tools.iter().any(|t| t == tool) {
            session.approved_tools.push(tool.to_string());
            session.updated_at = crate::now_ms();
            self.persist()?;
        }
        Ok(())
    }

    /// A chat's agent used OpenRemote's browser (see `State::browser_used`).
    pub fn note_browser_used(&mut self, session_id: &SessionId) -> Result<(), StoreError> {
        if !self.state.sessions.contains_key(session_id) {
            return Err(StoreError::NotFound(format!("session {session_id}")));
        }
        if self.state.browser_used.insert(*session_id) {
            self.persist()?;
        }
        Ok(())
    }

    /// Whether a chat's agent has used OpenRemote's browser here.
    pub fn browser_used(&self, session_id: &SessionId) -> bool {
        self.state.browser_used.contains(session_id)
    }

    // ---- per-turn shadow snapshots and chat fork ----

    /// Store (or replace) the pre-turn git tree snapshot for `(session_id, turn)`.
    pub fn record_pre_turn_snapshot(&mut self, snapshot: TurnSnapshot) -> Result<(), StoreError> {
        let session_id = snapshot.session_id;
        if !self.state.sessions.contains_key(&session_id) {
            return Err(StoreError::NotFound(format!("session {session_id}")));
        }
        let entries = self.state.turn_snapshots.entry(session_id).or_default();
        if let Some(existing) = entries.iter_mut().find(|s| s.turn == snapshot.turn) {
            *existing = snapshot;
        } else {
            entries.push(snapshot);
            entries.sort_by_key(|s| s.turn);
        }
        self.persist()
    }

    /// Attach the post-turn git tree SHA once a turn settles.
    pub fn record_post_turn_snapshot(
        &mut self,
        session_id: &SessionId,
        turn: u64,
        post_turn_tree_sha: String,
        post_turn_ref: Option<String>,
        completed_at: i64,
    ) -> Result<(), StoreError> {
        let Some(entries) = self.state.turn_snapshots.get_mut(session_id) else {
            return Err(StoreError::NotFound(format!(
                "snapshot for session {session_id} turn {turn}"
            )));
        };
        let Some(entry) = entries.iter_mut().find(|s| s.turn == turn) else {
            return Err(StoreError::NotFound(format!(
                "snapshot for session {session_id} turn {turn}"
            )));
        };
        entry.post_turn_tree_sha = Some(post_turn_tree_sha);
        entry.post_turn_ref = post_turn_ref;
        entry.completed_at = Some(completed_at);
        self.persist()
    }

    /// All recorded turn snapshots for `session_id`, ordered by turn ascending.
    pub fn turn_snapshots(&self, session_id: &SessionId) -> Result<Vec<TurnSnapshot>, StoreError> {
        self.session(session_id)?;
        Ok(self
            .state
            .turn_snapshots
            .get(session_id)
            .cloned()
            .unwrap_or_default())
    }

    /// The snapshot recorded for a single turn of `session_id`.
    pub fn turn_snapshot(
        &self,
        session_id: &SessionId,
        turn: u64,
    ) -> Result<TurnSnapshot, StoreError> {
        self.session(session_id)?;
        self.state
            .turn_snapshots
            .get(session_id)
            .and_then(|list| list.iter().find(|s| s.turn == turn))
            .cloned()
            .ok_or_else(|| {
                StoreError::NotFound(format!("snapshot for session {session_id} turn {turn}"))
            })
    }

    /// Rewind a local (non-synced) chat's transcript to immediately before `turn`.
    ///
    /// Synced chats keep an append-only event log replicated by sequence number,
    /// so in-place truncation is refused for them. Rewinding clears
    /// `harness_session_ref` and sets `carry_transcript` so the next resume
    /// opens a fresh harness conversation with the remaining history as context.
    pub fn rewind_session_before_turn(
        &mut self,
        session_id: &SessionId,
        turn: u64,
    ) -> Result<(Session, usize), StoreError> {
        let session = self.session(session_id)?.clone();
        if !self.executes_here(&session) {
            return Err(StoreError::Conflict(format!(
                "chat {session_id} runs on another device"
            )));
        }
        if session.executor.is_some() {
            return Err(StoreError::Conflict(
                "cannot rewind a synced chat's transcript - use files_only or fork the chat instead"
                    .into(),
            ));
        }
        let events = self.events_after(session_id, None)?;
        let snapshot_seq = self
            .state
            .turn_snapshots
            .get(session_id)
            .and_then(|list| list.iter().find(|s| s.turn == turn))
            .and_then(|s| s.turn_start_seq);
        let cut_seq = find_turn_cut_seq(&events, turn, snapshot_seq)
            .ok_or_else(|| StoreError::NotFound(format!("turn {turn} in session {session_id}")))?;
        // Always keep `session.created` at seq 0 so the log stays replayable.
        let cut_seq = cut_seq.max(1);
        let kept: Vec<&Event> = events.iter().filter(|e| e.seq < cut_seq).collect();
        let removed_events = events.len().saturating_sub(kept.len());

        let mut lines = String::new();
        for event in &kept {
            lines.push_str(
                &serde_json::to_string(event).map_err(|e| StoreError::BadState(e.to_string()))?,
            );
            lines.push('\n');
        }
        let log_dir = session_dir(&self.dir, session_id);
        fs::create_dir_all(&log_dir)?;
        crate::fsx::write_private(&log_dir.join("events.jsonl"), lines.as_bytes())?;
        *self.rewinds.entry(*session_id).or_insert(0) += 1;

        let new_next_seq = kept.last().map_or(0, |e| e.seq + 1);
        self.state.next_seq.insert(*session_id, new_next_seq);
        self.state
            .decisions
            .retain(|_, d| !(d.session_id == *session_id && d.turn >= turn));
        if let Some(entries) = self.state.turn_snapshots.get_mut(session_id) {
            entries.retain(|s| s.turn < turn);
            if entries.is_empty() {
                self.state.turn_snapshots.remove(session_id);
            }
        }
        let updated = {
            let entry = self
                .state
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| StoreError::NotFound(format!("session {session_id}")))?;
            entry.status = SessionStatus::Stopped;
            entry.last_error = None;
            entry.harness_session_ref = None;
            entry.carry_transcript = Some(new_next_seq);
            entry.next_turn = entry.next_turn.min(turn);
            entry.queue.clear();
            entry.queue_paused = false;
            entry.approved_tools.clear();
            entry.updated_at = crate::now_ms();
            entry.clone()
        };
        self.persist()?;
        Ok((updated, removed_events))
    }

    /// Fork `source_id` into a brand-new local stopped chat containing only the
    /// messages before `before_message_id` (strictly preceding when `exclusive`
    /// is true, or including the target message when `exclusive` is false).
    ///
    /// The original chat is never modified. The fork keeps the same workspace
    /// and model preferences, clears `harness_session_ref` so it never resumes
    /// the source harness conversation, stays local (`executor = None`), and
    /// sets `carry_transcript` so resuming opens a fresh harness conversation
    /// seeded with the copied messages.
    pub fn fork_chat_before_message(
        &mut self,
        source_id: &SessionId,
        before_message_id: &str,
        exclusive: bool,
    ) -> Result<ForkedSession, StoreError> {
        let source = self.session(source_id)?.clone();
        let events = self.events_after(source_id, None)?;
        let target_seq = events
            .iter()
            .find_map(|event| match &event.payload {
                EventPayload::MessageAdded { message } if message.id == before_message_id => {
                    Some(event.seq)
                }
                _ => None,
            })
            .ok_or_else(|| {
                StoreError::NotFound(format!(
                    "message {before_message_id} in session {source_id}"
                ))
            })?;

        let copied: Vec<crate::model::ChatMessage> = events
            .into_iter()
            .filter(|event| {
                if exclusive {
                    event.seq < target_seq
                } else {
                    event.seq <= target_seq
                }
            })
            .filter_map(|event| match event.payload {
                EventPayload::MessageAdded { message } => Some(message),
                _ => None,
            })
            .collect();

        let new_id = SessionId::new();
        // Retain ownership of any attached pictures referenced by copied
        // messages so deleting the source chat cannot orphan the fork's blobs.
        for message in &copied {
            for image in &message.images {
                if let Ok(Some((mime, bytes))) = self.blobs.get(&image.blob) {
                    let _ = self.blobs.put(&image.blob, &mime, &bytes, new_id);
                }
            }
        }

        let now = crate::now_ms();
        let copied_messages = copied.len();
        let next_turn = copied
            .iter()
            .map(|message| message.turn.saturating_add(1))
            .max()
            .unwrap_or(0);
        let carry_seq = 1_u64.saturating_add(copied_messages as u64);
        let title = source.title.as_deref().map(|t| format!("{t} (fork)"));
        let forked = Session {
            id: new_id,
            harness: source.harness,
            app_account_id: source.app_account_id,
            workspace: source.workspace,
            status: SessionStatus::Stopped,
            model: source.model,
            endpoint_id: source.endpoint_id,
            effort: source.effort,
            permission_mode: source.permission_mode,
            harness_session_ref: None,
            created_at: now,
            updated_at: now,
            last_prompt_at: None,
            last_error: None,
            next_turn,
            fast: source.fast,
            approved_tools: Vec::new(),
            executor: None,
            title,
            title_source: source.title_source,
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: Some(carry_seq),
            next_app: None,
            bot_id: source.bot_id.clone(),
            participant_bot_ids: source.participant_bot_ids.clone(),
            brief_mode: source.brief_mode.clone(),
            started_by: None,
            rule_id: None,
            imported_from: source.imported_from.clone(),
            pinned: false,
            limit: None,
            moved_to: None,
            moving_to: None,
        };

        let mut payloads = Vec::with_capacity(1 + copied_messages);
        payloads.push(EventPayload::SessionCreated { session: forked });
        for message in copied {
            payloads.push(EventPayload::MessageAdded { message });
        }
        self.append_batch(new_id, payloads)?;
        let session = self.session(&new_id)?.clone();
        Ok(ForkedSession {
            session,
            copied_messages,
        })
    }

    /// Append one event; see `append_batch`.
    pub fn append(
        &mut self,
        session_id: SessionId,
        payload: EventPayload,
    ) -> Result<Event, StoreError> {
        let mut events = self.append_batch(session_id, vec![payload])?;
        events
            .pop()
            .ok_or_else(|| StoreError::BadState("empty batch".to_string()))
    }

    /// Append events to a chat this device runs: assigns `seq`s and applies
    /// them, then one log write and one state write for the whole batch (a
    /// streamed reply is many events a second). Copies of chats running on
    /// another device only grow through `append_replicated`, and a chat
    /// deleted everywhere takes nothing more.
    pub fn append_batch(
        &mut self,
        session_id: SessionId,
        payloads: Vec<EventPayload>,
    ) -> Result<Vec<Event>, StoreError> {
        let actor = self.state.this_device;
        self.append_batch_as(session_id, actor, payloads)
    }

    /// Append events that happened earlier, each at its own time: a chat's
    /// history from another App. One without a time gets now.
    pub fn append_dated(
        &mut self,
        session_id: SessionId,
        payloads: Vec<(Option<i64>, EventPayload)>,
    ) -> Result<Vec<Event>, StoreError> {
        let actor = self.state.this_device;
        self.append_dated_as(session_id, actor, payloads)
    }

    /// Append a batch of events attributed to `actor` (the local device or a
    /// verified Cloud peer device).
    pub fn append_batch_as(
        &mut self,
        session_id: SessionId,
        actor: Option<DeviceId>,
        payloads: Vec<EventPayload>,
    ) -> Result<Vec<Event>, StoreError> {
        let payloads = payloads.into_iter().map(|payload| (None, payload));
        self.append_dated_as(session_id, actor, payloads.collect())
    }

    fn append_dated_as(
        &mut self,
        session_id: SessionId,
        actor: Option<DeviceId>,
        payloads: Vec<(Option<i64>, EventPayload)>,
    ) -> Result<Vec<Event>, StoreError> {
        let Some((_, first)) = payloads.first() else {
            return Ok(Vec::new());
        };
        if self.state.tombstones.contains_key(&session_id) {
            return Err(StoreError::Conflict(format!(
                "chat {session_id} was deleted"
            )));
        }
        self.clear_removed(&session_id)?;
        // Only session.created may name a session the state doesn't know -
        // it is the event that inserts it.
        match self.state.sessions.get(&session_id) {
            None if !matches!(first, EventPayload::SessionCreated { .. }) => {
                return Err(StoreError::NotFound(format!("session {session_id}")));
            }
            Some(session) if !self.executes_here(session) => {
                return Err(StoreError::Conflict(format!(
                    "chat {session_id} runs on another device"
                )));
            }
            _ => {}
        }
        let now = crate::now_ms();
        let mut lines = String::new();
        let mut events = Vec::with_capacity(payloads.len());
        let mut next = self.state.next_seq.get(&session_id).copied().unwrap_or(0);
        for (at, payload) in payloads {
            let event = Event {
                seq: next,
                session_id,
                at: Some(at.unwrap_or(now)),
                actor_device_id: actor,
                payload,
            };
            next += 1;
            lines.push_str(
                &serde_json::to_string(&event).map_err(|e| StoreError::BadState(e.to_string()))?,
            );
            lines.push('\n');
            events.push(event);
        }
        // The log first: an event it does not hold did not happen, and its
        // number goes to the next one.
        self.write_log(&session_id, &lines)?;
        self.state.next_seq.insert(session_id, next);
        for event in &events {
            self.apply(event)?;
        }
        let pure_deltas = events.iter().all(|event| {
            matches!(
                event.payload,
                EventPayload::MessageDelta { .. } | EventPayload::ReasoningDelta { .. }
            )
        });
        if pure_deltas {
            let buffered = self
                .unsaved_delta_bytes
                .fetch_add(lines.len(), std::sync::atomic::Ordering::Relaxed)
                .saturating_add(lines.len());
            if buffered >= DELTA_PERSIST_THRESHOLD {
                self.persist_after_log();
            }
        } else {
            self.persist_after_log();
        }
        Ok(events)
    }

    /// Extend this device's copy of a chat that runs on `runner` with
    /// events from its log, verbatim. They must continue the copy exactly:
    /// duplicates are skipped, a gap stops the append and is reported so the
    /// caller pulls the missing range. Event types this build doesn't know
    /// are kept as they are and skipped by state, so an older device never
    /// stalls a newer one.
    ///
    /// A chat that started private and was synced later opens with a
    /// `session.created` that names no runner; the copy takes `runner` from
    /// its first event, so it is never mistaken for a private chat here.
    pub fn append_replicated(
        &mut self,
        session_id: SessionId,
        runner: DeviceId,
        events: Vec<serde_json::Value>,
    ) -> Result<ReplicaAppend, StoreError> {
        if Some(runner) == self.state.this_device {
            return Err(StoreError::Conflict(format!(
                "chat {session_id} runs on this device"
            )));
        }
        if self.state.tombstones.contains_key(&session_id) {
            return Err(StoreError::Conflict(format!(
                "chat {session_id} was deleted"
            )));
        }
        if let Some(session) = self.state.sessions.get(&session_id) {
            if self.executes_here(session) || session.executor != Some(runner) {
                return Err(StoreError::Conflict(format!(
                    "chat {session_id} runs on another device"
                )));
            }
        }
        self.clear_removed(&session_id)?;
        let mut head = self.state.next_seq.get(&session_id).copied().unwrap_or(0);
        let mut lines = String::new();
        let mut known = Vec::new();
        let mut appended = 0;
        let mut gap = None;
        for value in events {
            let seq = value["seq"].as_u64();
            let same_chat = value["session_id"].as_str() == Some(&session_id.to_string());
            let Some(seq) = seq.filter(|_| same_chat) else {
                return Err(StoreError::BadState(
                    "a replicated event without its chat or seq".into(),
                ));
            };
            if seq < head {
                continue;
            }
            if seq > head {
                gap = Some(seq);
                break;
            }
            match serde_json::from_value::<Event>(value.clone()) {
                Ok(mut event) => {
                    let opens = matches!(event.payload, EventPayload::SessionCreated { .. });
                    if (head == 0) != opens {
                        return Err(StoreError::BadState(
                            "a copy starts with session.created, and only there".into(),
                        ));
                    }
                    if let EventPayload::SessionCreated { session } = &mut event.payload {
                        if session.executor.is_some_and(|e| e != runner) {
                            return Err(StoreError::BadState(
                                "a replicated chat names another runner".into(),
                            ));
                        }
                        session.executor = Some(runner);
                    }
                    known.push(event);
                }
                Err(_) if head == 0 => {
                    return Err(StoreError::BadState(
                        "a copy starts with session.created".into(),
                    ));
                }
                Err(_) => {}
            }
            lines.push_str(&value.to_string());
            lines.push('\n');
            head += 1;
            appended += 1;
        }
        if appended > 0 {
            self.write_log(&session_id, &lines)?;
            self.state.next_seq.insert(session_id, head);
            for event in &known {
                self.apply(event)?;
            }
            // A copy never runs anything, so nothing is left to decide once
            // the chat isn't running any more.
            if self
                .state
                .sessions
                .get(&session_id)
                .is_some_and(|s| !s.status.is_alive())
            {
                for decision in self.state.decisions.values_mut() {
                    if decision.session_id == session_id && decision.state == DecisionState::Pending
                    {
                        decision.state = DecisionState::Retired;
                    }
                }
            }
            self.persist_after_log();
        }
        match gap {
            Some(got) if appended == 0 => Err(StoreError::Gap { have: head, got }),
            _ => Ok(ReplicaAppend { appended, head }),
        }
    }

    /// Raw log lines from `from` on, about `max_bytes` of them (always at
    /// least one when there is one), and the head: what a peer pulls.
    pub fn raw_range(
        &self,
        session_id: &SessionId,
        from: u64,
        max_bytes: usize,
    ) -> Result<(Vec<String>, u64), StoreError> {
        self.session(session_id)?;
        let head = self.state.next_seq.get(session_id).copied().unwrap_or(0);
        let raw = match fs::read_to_string(self.event_log(session_id)) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), head)),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        let mut size = 0;
        for line in raw.lines() {
            let Ok(SeqLine { seq }) = serde_json::from_str(line) else {
                continue;
            };
            if seq < from {
                continue;
            }
            if !out.is_empty() && size + line.len() > max_bytes {
                break;
            }
            size += line.len();
            out.push(line.to_string());
        }
        Ok((out, head))
    }

    /// The newest raw log lines, about `max_bytes` of them (always at least
    /// one when there is one), oldest first, and the head: what a reader who
    /// names no place to start is given.
    pub fn raw_tail(
        &self,
        session_id: &SessionId,
        max_bytes: usize,
    ) -> Result<(Vec<String>, u64), StoreError> {
        self.session(session_id)?;
        let head = self.state.next_seq.get(session_id).copied().unwrap_or(0);
        let raw = match fs::read_to_string(self.event_log(session_id)) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), head)),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        let mut size = 0;
        for line in raw.lines().rev() {
            if serde_json::from_str::<SeqLine>(line).is_err() {
                continue;
            }
            if !out.is_empty() && size + line.len() > max_bytes {
                break;
            }
            size += line.len();
            out.push(line.to_string());
        }
        out.reverse();
        Ok((out, head))
    }

    /// Where every synced chat stands, and which ones were deleted.
    pub fn summaries(&self) -> (Vec<SessionSummary>, Vec<(SessionId, Tombstone)>) {
        let sessions = self
            .state
            .sessions
            .values()
            .filter_map(|s| {
                Some(SessionSummary {
                    id: s.id,
                    executor: s.executor?,
                    head: self.state.next_seq.get(&s.id).copied().unwrap_or(0),
                    created_at: s.created_at,
                    updated_at: s.updated_at,
                    last_prompt_at: s.last_prompt_at,
                    bot_id: s.bot_id.clone(),
                    harness: s.harness.clone(),
                    title: s.title.clone(),
                    workspace: s.workspace.clone(),
                    status: Some(s.status),
                    limit: s.limit.clone(),
                    parent: s.parent.clone(),
                    participant_bot_ids: s.participant_bot_ids.clone(),
                    brief_mode: s.brief_mode.clone(),
                    started_by: s.started_by.clone(),
                    rule_id: s.rule_id,
                })
            })
            .collect();
        let tombstones = self
            .state
            .tombstones
            .iter()
            .map(|(id, t)| (*id, *t))
            .collect();
        (sessions, tombstones)
    }

    /// Deletes a synced chat for good: its record, decisions and log, and
    /// remembers the deletion so no peer hands it back.
    pub fn tombstone(&mut self, session_id: SessionId, stone: Tombstone) -> Result<(), StoreError> {
        self.forget_session(&session_id);
        self.state.tombstones.insert(session_id, stone);
        self.finish_removal()
    }

    /// Guarded remote tombstone application: refuses to delete private chats,
    /// refuses stale timestamps older than an active session's `updated_at`,
    /// and never downgrades a newer existing tombstone. Returns `Ok(true)` if
    /// applied, `Ok(false)` if safely ignored.
    pub fn tombstone_checked(
        &mut self,
        session_id: SessionId,
        stone: Tombstone,
    ) -> Result<bool, StoreError> {
        self.tombstone_checked_inner(session_id, stone, false)
    }

    /// Variant for `apply_tombstone` after it already checked `stone.at >= updated_at`
    /// and stopped a running local child (stopping the child advances `updated_at`
    /// with the stop event, which must not reject the delete that caused it).
    pub fn tombstone_checked_after_stop(
        &mut self,
        session_id: SessionId,
        stone: Tombstone,
    ) -> Result<bool, StoreError> {
        self.tombstone_checked_inner(session_id, stone, true)
    }

    fn tombstone_checked_inner(
        &mut self,
        session_id: SessionId,
        stone: Tombstone,
        stopped_for_delete: bool,
    ) -> Result<bool, StoreError> {
        if let Some(session) = self.state.sessions.get(&session_id) {
            if session.executor.is_none() {
                return Ok(false);
            }
            if !stopped_for_delete && stone.at > 0 && stone.at < session.updated_at {
                return Ok(false);
            }
        }
        if let Some(existing) = self.state.tombstones.get(&session_id) {
            if existing.at >= stone.at {
                return Ok(false);
            }
        }
        self.tombstone(session_id, stone)?;
        Ok(true)
    }

    /// This device was removed from the account: every synced chat goes
    /// (the user's other devices keep theirs), and private chats stay.
    pub fn purge_synced(&mut self) -> Result<usize, StoreError> {
        let synced: Vec<SessionId> = self
            .state
            .sessions
            .values()
            .filter(|s| s.executor.is_some())
            .map(|s| s.id)
            .collect();
        for id in &synced {
            self.forget_session(id);
        }
        self.state.tombstones.clear();
        self.state.this_device = None;
        self.finish_removal()?;
        Ok(synced.len())
    }

    /// Drop a private chat that failed before anything was said in it. Says
    /// whether it did.
    pub fn forget_unused(&mut self, session_id: &SessionId) -> Result<bool, StoreError> {
        let Some(session) = self.state.sessions.get(session_id) else {
            return Ok(false);
        };
        if session.status != SessionStatus::Failed || session.executor.is_some() {
            return Ok(false);
        }
        let said = |event: &Event| matches!(event.payload, EventPayload::MessageAdded { .. });
        if self.events_after(session_id, None)?.iter().any(said) {
            return Ok(false);
        }
        self.forget_session(session_id);
        self.finish_removal()?;
        Ok(true)
    }

    /// Delete a private chat that is not running: RMA's own copy of it, its
    /// pictures included. Says whether it did. A synced chat goes by its
    /// tombstone, so its other copies go too.
    pub fn delete_private(&mut self, session_id: &SessionId) -> Result<bool, StoreError> {
        let Some(session) = self.state.sessions.get(session_id) else {
            return Ok(false);
        };
        if session.executor.is_some() || session.status.is_alive() {
            return Ok(false);
        }
        self.forget_session(session_id);
        self.finish_removal()?;
        Ok(true)
    }

    /// Takes a chat out of the state. Its files stay until that is saved:
    /// see `finish_removal`.
    fn forget_session(&mut self, session_id: &SessionId) {
        for rule in self.state.rules.values_mut() {
            if let Some(run) = rule
                .runs
                .first()
                .filter(|r| r.chat.as_ref() == Some(session_id))
            {
                Self::finish_rule_run(
                    rule,
                    run.id,
                    AutomationRunStatus::Interrupted,
                    crate::now_ms(),
                );
            }
        }
        self.state.sessions.remove(session_id);
        self.state.next_seq.remove(session_id);
        self.state.browser_used.remove(session_id);
        self.state.turn_snapshots.remove(session_id);
        self.state
            .decisions
            .retain(|_, d| d.session_id != *session_id);
        self.state.removed.insert(*session_id);
    }

    /// Saves that the forgotten chats are gone, and only then deletes their
    /// files. The other way round, a stop in between brings a chat back from
    /// what is left of its log.
    fn finish_removal(&mut self) -> Result<(), StoreError> {
        self.persist()?;
        let recorded = self.state.removed.clone();
        if self.sweep_removed() && self.persist().is_err() {
            // The saved record still names them: keep to it, so a chat that
            // comes back is taken off it before it gets a log.
            self.state.removed = recorded;
        }
        Ok(())
    }

    /// Deletes the files of chats recorded as removed. What can't be deleted
    /// now is tried again at the next start. Says whether the record changed.
    fn sweep_removed(&mut self) -> bool {
        let before = self.state.removed.len();
        for id in std::mem::take(&mut self.state.removed) {
            if self.state.sessions.contains_key(&id) {
                continue;
            }
            // A picture that stays is only disk space.
            if let Err(e) = self.blobs.release(id) {
                eprintln!("warning: chat {id}'s pictures weren't all removed: {e}");
            }
            if let Err(e) = remove_folder(&session_dir(&self.dir, &id)) {
                eprintln!("warning: the files of deleted chat {id} stay until the next start: {e}");
                self.state.removed.insert(id);
            }
        }
        self.state.removed.len() != before
    }

    /// Before a chat that was removed comes back, from another device for
    /// one: its new log must not go on after what is left of the old.
    fn clear_removed(&mut self, id: &SessionId) -> Result<(), StoreError> {
        if self.state.removed.contains(id) && !self.state.sessions.contains_key(id) {
            remove_folder(&session_dir(&self.dir, id))?;
            self.state.removed.remove(id);
            // Saved before the new log exists, or the next start deletes it.
            if let Err(e) = self.persist() {
                self.state.removed.insert(*id);
                return Err(e);
            }
        }
        Ok(())
    }

    /// How many events this device holds for a chat (its next seq).
    pub fn head(&self, session_id: &SessionId) -> u64 {
        self.state.next_seq.get(session_id).copied().unwrap_or(0)
    }

    pub fn this_device(&self) -> Option<DeviceId> {
        self.state.this_device
    }

    pub fn set_this_device(&mut self, device: Option<DeviceId>) -> Result<(), StoreError> {
        self.state.this_device = device;
        self.persist()
    }

    pub fn tombstoned(&self, session_id: &SessionId) -> bool {
        self.state.tombstones.contains_key(session_id)
    }

    /// Private chats and synced chats this device runs execute here; the
    /// rest are copies of chats running on the user's other devices.
    pub fn executes_here(&self, session: &Session) -> bool {
        session.executor.is_none() || session.executor == self.state.this_device
    }

    fn write_log(&self, session_id: &SessionId, lines: &str) -> Result<(), StoreError> {
        let log_dir = session_dir(&self.dir, session_id);
        fs::create_dir_all(&log_dir)?;
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("events.jsonl"))?;
        let held = log.metadata()?.len();
        // The append reaches the disk before the state rewrite that
        // records it (persist fsyncs): otherwise power loss can leave
        // state's next_seq past what the log really holds, and a chat
        // whose log skips numbers wedges every peer pull on it forever.
        // One sync per batch, not per event.
        let written = log
            .write_all(lines.as_bytes())
            .and_then(|()| log.sync_all());
        if let Err(e) = written {
            // A full disk can take half a line. Left there, it would spoil
            // the next event too.
            // Its own handle: one opened to append may not cut on Windows.
            let cut = fs::OpenOptions::new()
                .write(true)
                .open(log_dir.join("events.jsonl"))
                .and_then(|log| log.set_len(held));
            if let Err(cut) = cut {
                eprintln!("warning: half an event stays in the log of {session_id}: {cut}");
            }
            return Err(e.into());
        }
        Ok(())
    }

    /// How many times this chat was rewound since the store opened.
    pub fn rewinds(&self, session_id: &SessionId) -> u64 {
        self.rewinds.get(session_id).copied().unwrap_or(0)
    }

    /// Events after a cursor. `None` replays from the beginning (a fresh
    /// SSE connect); `Some(seq)` returns strictly later events (a resume -
    /// the client already has `seq`).
    pub fn events_after(
        &self,
        session_id: &SessionId,
        after: Option<u64>,
    ) -> Result<Vec<Event>, StoreError> {
        self.session(session_id)?;
        let path = self.event_log(session_id);
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for line in raw.lines() {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Event>(line) {
                Ok(event) => {
                    if after.is_none_or(|cursor| event.seq > cursor) {
                        out.push(event);
                    }
                }
                // A torn final line (crash mid-write) is history, not a failure.
                Err(e) => {
                    eprintln!("warning: dropping unparsable event line in {session_id}: {e}");
                }
            }
        }
        Ok(out)
    }

    /// Whether the chat's current turn is still open, by the transcript.
    /// `None` when it never says so.
    pub fn current_turn_open(&self, id: &SessionId) -> Option<bool> {
        let session = self.session(id).ok()?;
        let current = session.next_turn.saturating_sub(1);
        if session.next_turn == 0 {
            return Some(false); // no turn was ever started
        }
        let events = self.events_after(id, None).ok()?;
        // Scan back over everything to the last word on the current
        // turn: messages, notes, status changes, and daemon errors
        // all belong to a turn and never decide its state. The first
        // turn-scoped event found (walking back) is that word.
        let decided = events.iter().rev().find(|event| {
            matches!(
                &event.payload,
                EventPayload::TurnStarted { turn, .. }
                | EventPayload::TurnCompleted { turn, .. }
                    if *turn == current
            )
        });
        // Its own start, with no boundary after, leaves it open. No word
        // on the current turn at all (a heal, a torn write) is no answer:
        // never a guess from silence.
        decided.map(|event| matches!(&event.payload, EventPayload::TurnStarted { .. }))
    }

    /// The file of a chat's events, one line each. It only grows, up to
    /// [`Self::head`], until [`Self::rewinds`] says it was written anew.
    pub fn event_log(&self, session_id: &SessionId) -> PathBuf {
        session_dir(&self.dir, session_id).join("events.jsonl")
    }

    fn apply(&mut self, event: &Event) -> Result<(), StoreError> {
        // The event's own time, so a copy dates the chat by its history.
        let now = event.at.unwrap_or_else(crate::now_ms);
        self.apply_rule_run_event(event, now);
        match &event.payload {
            EventPayload::SessionCreated { session } => {
                self.state.sessions.insert(session.id, session.clone());
            }
            EventPayload::SessionUpdated { session } => {
                let mut session = session.clone();
                // Events from before a chat was synced name no runner; the
                // runner it has now stays.
                if session.executor.is_none() {
                    session.executor = self
                        .state
                        .sessions
                        .get(&session.id)
                        .and_then(|s| s.executor);
                }
                if let Some(existing) = self.state.sessions.get(&session.id) {
                    keep_title(&mut session, existing);
                }
                // The queue is queue.changed's alone: an update carries the
                // session's other facts and never rewinds the queue.
                if let Some(existing) = self.state.sessions.get(&session.id) {
                    session.queue = existing.queue.clone();
                    session.queue_paused = existing.queue_paused;
                    // Who started a chat is fixed when it is created: an
                    // update from a device that predates teams carries no
                    // parent and must not take the chat out of its tree.
                    if session.parent.is_none() {
                        session.parent = existing.parent.clone();
                    }
                    if session.imported_from.is_none() {
                        session.imported_from = existing.imported_from.clone();
                    }
                    // An update from a device that does not keep this time,
                    // or that was written before the last message, never
                    // takes it back.
                    session.last_prompt_at = session.last_prompt_at.max(existing.last_prompt_at);
                }
                self.state.sessions.insert(session.id, session);
            }
            EventPayload::MessageAdded { message } => {
                let from_user = message.role == MessageRole::User && message.origin.is_none();
                let waited = from_user
                    && self
                        .left_queue
                        .remove(&event.session_id)
                        .is_some_and(|texts| texts.contains(&message.text));
                if let Some(session) = self.state.sessions.get_mut(&event.session_id) {
                    session.updated_at = now;
                    // A chat that is down gets no message: what lands in one
                    // is a copy (a fork, an import), and nobody sent it now.
                    if from_user && !waited && session.status.is_alive() {
                        session.last_prompt_at = session.last_prompt_at.max(Some(now));
                    }
                    // A message of pictures alone names nothing; the
                    // next one with words does.
                    if session.title.is_none() && names_the_chat(message) {
                        session.title = Some(crate::title_from(&message.text));
                        session.title_source = Some(TitleSource::FirstMessage);
                    }
                }
            }
            EventPayload::SessionStatusChanged { status, reason } => {
                let session = self
                    .state
                    .sessions
                    .get_mut(&event.session_id)
                    .ok_or_else(|| StoreError::NotFound(format!("session {}", event.session_id)))?;
                session.status = *status;
                session.last_error = reason.clone();
                session.updated_at = now;
                if !status.is_alive() {
                    self.forget_process(&event.session_id);
                }
            }
            EventPayload::DecisionRequested { decision } => {
                self.state.decisions.insert(decision.id, decision.clone());
            }
            EventPayload::DecisionResponded {
                decision_id,
                choice,
                reply,
                ..
            } => {
                if let Some(decision) = self.state.decisions.get_mut(decision_id) {
                    if decision.state == DecisionState::Pending {
                        decision.state = DecisionState::Answered;
                        decision.answer = Some(crate::model::DecisionAnswer {
                            choice: choice.clone(),
                            reply: reply.clone(),
                            updated_input: None,
                            answered_at: now,
                        });
                    }
                }
            }
            EventPayload::DecisionRetired { decision_id, .. } => {
                if let Some(decision) = self.state.decisions.get_mut(decision_id) {
                    if decision.session_id == event.session_id
                        && decision.state == DecisionState::Pending
                    {
                        decision.state = DecisionState::Retired;
                    }
                }
            }
            EventPayload::QueueChanged { queue, paused } => {
                if let Some(session) = self.state.sessions.get_mut(&event.session_id) {
                    let left: Vec<String> = session
                        .queue
                        .iter()
                        .filter(|m| m.origin.is_none())
                        .filter(|m| queue.iter().all(|kept| kept.id != m.id))
                        .map(|m| m.text.clone())
                        .collect();
                    if left.is_empty() {
                        self.left_queue.remove(&event.session_id);
                    } else {
                        self.left_queue.insert(event.session_id, left);
                    }
                    let written = queue.iter().filter(|m| m.origin.is_none()).map(|m| m.at);
                    session.last_prompt_at = session.last_prompt_at.max(written.max());
                    session.queue = queue.clone();
                    session.queue_paused = *paused;
                    session.updated_at = now;
                }
            }
            EventPayload::TurnCompleted { turn, .. } => {
                for decision in self.state.decisions.values_mut() {
                    if decision.session_id == event.session_id
                        && decision.turn == *turn
                        && decision.state == DecisionState::Pending
                        && !decision.from_subagent()
                    {
                        decision.state = DecisionState::Retired;
                    }
                }
                if let Some(session) = self.state.sessions.get_mut(&event.session_id) {
                    session.updated_at = now;
                }
            }
            // The chat did nothing, so it stays where it is in the list.
            EventPayload::PromptSuggested { .. } => {}
            EventPayload::TurnStarted { .. }
            | EventPayload::MessageDelta { .. }
            | EventPayload::ToolStarted { .. }
            | EventPayload::ToolResult { .. }
            | EventPayload::ContextUsed { .. }
            | EventPayload::UsageCost { .. }
            | EventPayload::ReasoningAdded { .. }
            | EventPayload::ReasoningDelta { .. }
            | EventPayload::ThinkingTokens { .. }
            | EventPayload::NoteAdded { .. }
            | EventPayload::WorkerReport { .. }
            | EventPayload::DaemonError { .. } => {
                if let Some(session) = self.state.sessions.get_mut(&event.session_id) {
                    session.updated_at = now;
                }
            }
        }
        Ok(())
    }

    /// State holds webhook keys, so only this user may read it.
    fn persist(&self) -> Result<(), StoreError> {
        use std::sync::atomic::Ordering::Relaxed;
        let json = serde_json::to_string_pretty(&self.state)
            .map_err(|e| StoreError::BadState(e.to_string()))?;
        if let Err(e) = crate::fsx::write_private(&self.dir.join("state.json"), json.as_bytes()) {
            self.save_again_at
                .store(crate::now_ms() + SAVE_AGAIN_MS, Relaxed);
            return Err(e.into());
        }
        self.unsaved_delta_bytes.store(0, Relaxed);
        self.save_again_at.store(0, Relaxed);
        Ok(())
    }

    /// Save the state after events that are in their log already. A failure
    /// takes nothing back: the events happened, whoever watches the chat has
    /// to hear of them, and a start reads them from the log again. The save
    /// is tried again later (`save_if_behind`), not at every event.
    fn persist_after_log(&self) {
        let again_at = self
            .save_again_at
            .load(std::sync::atomic::Ordering::Relaxed);
        // Further away than the wait itself means that the clock was set back.
        if (1..=SAVE_AGAIN_MS).contains(&(again_at - crate::now_ms())) {
            return;
        }
        if let Err(e) = self.persist() {
            eprintln!("warning: state.json was not saved and will be tried again: {e}");
        }
    }

    /// Save the state again after a save that failed, once its time has come.
    pub fn save_if_behind(&self) {
        let again_at = self
            .save_again_at
            .load(std::sync::atomic::Ordering::Relaxed);
        if again_at != 0 {
            self.persist_after_log();
        }
    }
}

/// Locate the first event seq that belongs to `turn` so rewinding cuts the
/// turn's opening `working` transition along with `turn.started`.
fn find_turn_cut_seq(events: &[Event], turn: u64, snapshot_seq: Option<u64>) -> Option<u64> {
    if let Some(idx) = events
        .iter()
        .position(|e| matches!(e.payload, EventPayload::TurnStarted { turn: t } if t == turn))
    {
        if idx > 0 {
            let prev = &events[idx - 1];
            if prev.seq > 0
                && matches!(
                    prev.payload,
                    EventPayload::SessionStatusChanged {
                        status: SessionStatus::Working,
                        ..
                    }
                )
            {
                return Some(prev.seq);
            }
        }
        return Some(events[idx].seq);
    }
    if let Some(seq) = snapshot_seq {
        return Some(seq);
    }
    events.iter().find_map(|e| match &e.payload {
        EventPayload::MessageAdded { message } if message.turn >= turn => Some(e.seq),
        _ => None,
    })
}

/// What an update without a title, or without its source, leaves of the ones
/// the chat has.
fn keep_title(session: &mut Session, existing: &Session) {
    if session.title.is_none() {
        session.title.clone_from(&existing.title);
        session.title_source = existing.title_source;
    } else if session.title_source.is_none() && existing.title.is_some() {
        // An RMA that keeps no source changes a name only when the user does.
        // Its cut of the first message can differ from this one's.
        let cut = |title: &Option<String>| {
            let title = title.as_deref()?.strip_suffix('…')?;
            Some(title.to_string())
        };
        let same = session.title == existing.title
            || existing.title_source == Some(TitleSource::FirstMessage)
                && matches!(
                    (cut(&session.title), cut(&existing.title)),
                    (Some(a), Some(b)) if a.starts_with(&b) || b.starts_with(&a)
                );
        session.title_source = if same {
            existing.title_source
        } else {
            Some(TitleSource::User)
        };
    }
}

/// Whether a message can name a chat that has no title yet: the first words
/// someone asked of it. A message of pictures alone names nothing, and nor
/// does a worker's report, which says what the worker did and not what the
/// chat is for.
fn names_the_chat(message: &crate::model::ChatMessage) -> bool {
    message.role == MessageRole::User
        && !message.text.trim().is_empty()
        && message.origin.as_ref().is_none_or(|origin| !origin.report)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod session_parity_tests {
    use super::*;

    #[test]
    fn session_parity_helpers_and_backward_compat_serde_work() {
        let dir =
            std::env::temp_dir().join(format!("or-store-session-parity-{}", uuid::Uuid::new_v4()));
        let mut store = Store::open(dir.clone()).expect("store opens");
        let id = SessionId::new();
        // Verify legacy JSON missing the 4 new fields deserializes cleanly.
        let legacy_json = serde_json::json!({
            "id": id,
            "harness": "claude",
            "status": "idle",
            "created_at": 100,
            "updated_at": 100
        });
        let session: Session = serde_json::from_value(legacy_json).expect("legacy session decodes");
        assert!(session.participant_bot_ids.is_empty());
        assert_eq!(session.brief_mode, None);
        assert_eq!(session.imported_from, None);
        assert!(!session.pinned);
        let serialized = serde_json::to_value(&session).unwrap();
        assert!(serialized.get("participant_bot_ids").is_none());
        assert!(serialized.get("brief_mode").is_none());
        assert!(serialized.get("imported_from").is_none());
        assert!(serialized.get("pinned").is_none());

        store
            .append(id, EventPayload::SessionCreated { session })
            .expect("session created");
        let s1 = store
            .set_session_bot(&id, Some("bot-a".into()))
            .expect("set_session_bot");
        assert_eq!(s1.bot_id.as_deref(), Some("bot-a"));

        let s2 = store
            .set_session_participants(&id, vec!["bot-b".into(), "bot-c".into()])
            .expect("set_session_participants");
        assert_eq!(s2.participant_bot_ids, vec!["bot-b", "bot-c"]);

        let s3 = store
            .set_session_pinned(&id, true)
            .expect("set_session_pinned");
        assert!(s3.pinned);

        let s4 = store
            .set_session_brief_mode(&id, Some("look_around".into()))
            .expect("set_session_brief_mode");
        assert_eq!(s4.brief_mode.as_deref(), Some("look_around"));

        // Reopen from disk to confirm durable persistence.
        drop(store);
        let reopened = Store::open(dir.clone()).expect("reopen");
        let loaded = reopened.session(&id).expect("session persisted");
        assert_eq!(loaded.bot_id.as_deref(), Some("bot-a"));
        assert_eq!(loaded.participant_bot_ids, vec!["bot-b", "bot-c"]);
        assert!(loaded.pinned);
        assert_eq!(loaded.brief_mode.as_deref(), Some("look_around"));
        let _ = fs::remove_dir_all(dir);
    }
}
