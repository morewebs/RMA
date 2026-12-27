//! Local-only daemon backend for OpenRemote Bots: Axum HTTP router,
//! self-scoped Bot MCP tools, HMAC-SHA256 webhook verification with offline
//! queuing, outbound-only connector normalization, AES-256-GCM secret storage,
//! background routine/cron/webhook scheduler, SSRF-checked AG-UI client,
//! Teach-a-Bot learning store, and immutable per-bot activity logs.

pub(crate) mod address;
pub mod agui;
pub mod connectors;
pub(crate) mod events;
pub(crate) mod github_events;
pub(crate) mod loops;
pub mod mcp;
pub(crate) mod memory_view;
pub mod parity_routes;
pub mod routes;
pub mod scheduler;
pub mod secrets;
pub(crate) mod settle;
pub mod webhook;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use futures_util::future::BoxFuture;
use openremote_bots::{
    ArtifactStore, BotBackend, BotError, BotStore, BriefMode, ConnectorKind, DemonstrationStep,
    EventsStore, FATIGUE_FAILURE_LIMIT, FatigueAlert, GuardRule, InitiatorKind, MemoryStore,
    PolicyStore, PreferencesStore, Routine, RoutineError, RoutinesStore, RunOutcome, now_ms,
    redact_pii_and_tokens, sanitize_demonstration_step,
};
use openremote_core::{SessionId, fsx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub use events::FinishedChat;
pub use routes::router;
use secrets::{
    FileSecretStore, SavedLoginStore, SecretRedactor, SecretStore, VaultCredentialStore,
};
use webhook::{OfflineWebhookQueue, ReplayGuard};

const ACTIVITY_JSONL: &str = "activity.jsonl";
const QUESTIONS_JSON: &str = "questions.json";
const GUARD_RULES_JSON: &str = "guard.json";
const CALLBACK_TOKEN_HASH_FILE: &str = "callback-token.sha256";
const LEARNING_DIR: &str = "learning";
const RECORDINGS_JSON: &str = "recordings.json";
const LEARNING_STATE_JSON: &str = "state.json";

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

/// How a routine's run ended.
pub(crate) struct RoutineEnd {
    pub outcome: RunOutcome,
    pub steps: u32,
    pub session_id: Option<String>,
    pub error: Option<String>,
    pub started_at: i64,
}

impl RoutineEnd {
    /// It could not be started at all.
    pub fn never_began(error: String) -> Self {
        Self {
            outcome: failure_of(&error),
            steps: 0,
            session_id: None,
            error: Some(error),
            started_at: now_ms(),
        }
    }
}

/// Whether a run failed for a reason that goes away by itself. An App that is
/// missing or signed out does not come back, whatever words say so.
pub(crate) fn failure_of(error: &str) -> RunOutcome {
    const PASSING: [&str; 14] = [
        "outage",
        "offline",
        "overloaded",
        "rate limit",
        "usage limit",
        "too many requests",
        "temporarily",
        "service unavailable",
        "timed out",
        "network",
        "connection refused",
        "connection reset",
        "could not connect",
        "bad gateway",
    ];
    let error = error.to_ascii_lowercase();
    match PASSING.iter().any(|word| error.contains(word)) {
        true => RunOutcome::SkippedOutage,
        false => RunOutcome::Failed,
    }
}

fn default_open() -> String {
    "open".to_string()
}

/// Pending or resolved question surfaced by `bot_ask_user` / `ask_person` into
/// the bot's Needs You inbox.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotQuestion {
    pub id: String,
    pub bot_id: String,
    pub question: String,
    /// The chat that asked, where the answer goes. Questions from before
    /// this was kept, and those no chat asked, have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub suggested_replies: Vec<String>,
    pub created_at: i64,
    #[serde(default = "default_open")]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// What RMA does when the reply is the first of the suggested ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<QuestionAction>,
}

impl BotQuestion {
    /// A question of RMA's own, not of a chat.
    fn from_rma(
        bot_id: &str,
        question: String,
        replies: [&str; 2],
        action: QuestionAction,
    ) -> Self {
        Self {
            id: format!("q-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.to_string(),
            question,
            session_id: None,
            suggested_replies: replies.map(str::to_string).to_vec(),
            created_at: now_ms(),
            status: default_open(),
            reply: None,
            action: Some(action),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum QuestionAction {
    ResumeRoutine { routine_id: String },
    RetryWebhooks,
}

// ---- Runtime Bridge Contract (decoupled from Supervisor) ----

/// Request dispatched through [`BotRuntimeBridge::execute_bot_handoff`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HandoffDispatchRequest {
    pub source_bot_id: String,
    pub target_bot_id: String,
    pub item_id: String,
    pub message: String,
    pub hops: u8,
    pub chain: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
}

/// Outcome returned by [`BotRuntimeBridge::execute_bot_handoff`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HandoffDispatchResult {
    pub session_id: String,
    pub reply: String,
    #[serde(default)]
    pub status: String,
}

/// What a scheduled turn is a run of. There is one run of each at a time.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum RunOf {
    Routine(String),
    Automation(String),
    CheckIn(String),
    LookAround,
    ChiefSweep,
    MemoryUpkeep,
}

impl RunOf {
    /// The id of what waits for the end of this run (`loops.rs`).
    pub(crate) fn wait_id(&self, bot_id: &str) -> String {
        match self {
            Self::Routine(id) => format!("run:routine:{id}"),
            Self::Automation(id) => format!("run:automation:{bot_id}:{id}"),
            Self::CheckIn(id) => format!("run:check-in:{id}"),
            Self::LookAround => format!("run:look-around:{bot_id}"),
            Self::ChiefSweep => format!("run:chief:{bot_id}"),
            Self::MemoryUpkeep => format!("run:upkeep:{bot_id}"),
        }
    }
}

/// Request dispatched through [`BotRuntimeBridge::trigger_scheduled_turn`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScheduledTurnRequest {
    pub bot_id: String,
    pub prompt: String,
    pub mode: BriefMode,
    pub initiator_kind: InitiatorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_session_id: Option<String>,
    pub max_steps: u32,
    pub run: RunOf,
    /// The routine as it came due. It does not run when it is off, gone or
    /// another by the time its App is ready. `None` for a run by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Box<Routine>>,
}

/// Request dispatched through [`BotRuntimeBridge::trigger_webhook_turn`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WebhookTurnRequest {
    pub bot_id: String,
    pub webhook_id: String,
    pub delivery_id: String,
    pub connector: ConnectorKind,
    pub requester_id: String,
    pub requester_name: String,
    pub is_owner: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub text: String,
}

/// Live runtime execution bridge plugged in by `App` so Bot MCP handoffs,
/// scheduled routines/cron turns, and queued webhooks spawn real Supervisor
/// sessions without introducing circular dependencies.
pub trait BotRuntimeBridge: Send + Sync {
    /// Spawns or runs a scratch handoff turn on `req.target_bot_id`.
    fn execute_bot_handoff<'a>(
        &'a self,
        req: HandoffDispatchRequest,
    ) -> BoxFuture<'a, Result<HandoffDispatchResult, String>>;

    /// Triggers a scheduled routine, Look Around, Memory Upkeep, or automation
    /// turn, returning the spawned session id.
    fn trigger_scheduled_turn<'a>(
        &'a self,
        req: ScheduledTurnRequest,
    ) -> BoxFuture<'a, Result<String, String>>;

    /// Triggers a turn from an ACL-accepted webhook delivery, returning the
    /// spawned session id.
    fn trigger_webhook_turn<'a>(
        &'a self,
        req: WebhookTurnRequest,
    ) -> BoxFuture<'a, Result<String, String>>;

    /// Cancels an active handoff run on `bot_id`, returning `true` if a live
    /// run was cancelled.
    fn cancel_handoff<'a>(&'a self, bot_id: &'a str) -> BoxFuture<'a, Result<bool, String>>;

    /// Whether a bot may be given this added account of the App. `peer`:
    /// another device asks.
    fn check_account(&self, _harness: &str, _account: &str, _peer: bool) -> Result<(), String> {
        Ok(())
    }

    /// The bot whose chat this is. None for any other chat, or none at all.
    fn bot_of_chat(&self, _chat: &SessionId) -> Option<String> {
        None
    }

    /// Whether nothing this chat shows may reach the web by itself.
    fn keeps_off_the_web(&self, _chat: &str) -> bool {
        true
    }

    /// Something a bot waits for may have come (`loops.rs`): look now, not
    /// at the next round. Returns at once.
    fn settle_waits(&self) {}

    /// The chats whose agents have sent this one something since a person
    /// last did.
    fn heard_since_a_person(&self, _chat: &SessionId) -> Vec<SessionId> {
        Vec::new()
    }

    /// A chat after its last turn. None for one no person drives: a bot's, a
    /// worker's, a rule's, or one an agent wrote to last.
    fn finished_chat(&self, _chat: &SessionId) -> Option<FinishedChat> {
        None
    }

    /// The GitHub repositories of this computer's projects, `owner/name`.
    fn repositories<'a>(&'a self) -> BoxFuture<'a, Vec<String>> {
        events::no_repositories()
    }
}

// ---- Teach-a-Bot Recordings & Local Automatic Learning Store ----

/// Sanitized Teach-a-Bot browser demonstration recording persisted under
/// `<data_dir>/learning/recordings.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DemonstrationRecording {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub steps: Vec<DemonstrationStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_skill_slug: Option<String>,
    pub created_at_ms: i64,
}

/// Local Automatic Learning preferences stored in `<data_dir>/learning/state.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LearningSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true_bool")]
    pub auto_propose_skills: bool,
    #[serde(default = "default_true_bool")]
    pub auto_propose_memory: bool,
    #[serde(default = "default_cadence_hours")]
    pub cadence_hours: u32,
    #[serde(default)]
    pub excluded_bot_ids: Vec<String>,
}

fn default_true_bool() -> bool {
    true
}

fn default_cadence_hours() -> u32 {
    24
}

impl Default for LearningSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_propose_skills: true,
            auto_propose_memory: true,
            cadence_hours: default_cadence_hours(),
            excluded_bot_ids: Vec::new(),
        }
    }
}

/// Partial update payload for [`LearningSettings`].
#[derive(Clone, Debug, Default, Deserialize)]
pub struct LearningSettingsPatch {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub auto_propose_skills: Option<bool>,
    #[serde(default)]
    pub auto_propose_memory: Option<bool>,
    #[serde(default)]
    pub cadence_hours: Option<u32>,
    #[serde(default)]
    pub excluded_bot_ids: Option<Vec<String>>,
}

/// Pending or decided Automatic Learning improvement proposal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LearningProposal {
    pub id: String,
    pub bot_id: String,
    pub kind: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default = "default_pending")]
    pub status: String,
    pub created_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_ms: Option<i64>,
}

fn default_pending() -> String {
    "pending".to_string()
}

/// Execution history record for a local Automatic Learning run.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LearningRunRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    pub proposals_created: usize,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub status: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct LearningStateFile {
    #[serde(default)]
    settings: LearningSettings,
    #[serde(default)]
    proposals: Vec<LearningProposal>,
    #[serde(default)]
    runs: Vec<LearningRunRecord>,
}

/// File-backed store for Teach-a-Bot sanitized recordings and local Automatic
/// Learning proposals/settings under `<data_dir>/learning/`.
#[derive(Clone, Debug)]
pub struct LearningStore {
    dir: PathBuf,
    recordings_path: PathBuf,
    state_path: PathBuf,
}

impl LearningStore {
    /// Creates a learning store rooted under `<data_dir>/learning`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref().join(LEARNING_DIR);
        Self {
            recordings_path: dir.join(RECORDINGS_JSON),
            state_path: dir.join(LEARNING_STATE_JSON),
            dir,
        }
    }

    fn load_recordings(&self) -> Result<Vec<DemonstrationRecording>, BotError> {
        read_json_vec(&self.recordings_path)
    }

    fn save_recordings(&self, items: &[DemonstrationRecording]) -> Result<(), BotError> {
        fsx::create_private_dir(&self.dir)?;
        write_json_private(&self.recordings_path, items)
    }

    fn load_state(&self) -> Result<LearningStateFile, BotError> {
        match fs::read_to_string(&self.state_path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(LearningStateFile::default())
            }
            Err(err) => Err(BotError::Io(err)),
        }
    }

    fn save_state(&self, state: &LearningStateFile) -> Result<(), BotError> {
        fsx::create_private_dir(&self.dir)?;
        write_json_private(&self.state_path, state)
    }

    /// Lists Teach-a-Bot recordings, optionally filtered by `bot_id`.
    pub fn list_recordings(
        &self,
        bot_id: Option<&str>,
    ) -> Result<Vec<DemonstrationRecording>, BotError> {
        let mut items = self.load_recordings()?;
        if let Some(bid) = bot_id {
            items.retain(|r| r.bot_id == bid);
        }
        items.sort_by_key(|r| std::cmp::Reverse(r.created_at_ms));
        Ok(items)
    }

    /// Saves a Teach-a-Bot recording after passing every step through
    /// `sanitize_demonstration_step` and scrubbing PII/tokens from text fields.
    pub fn create_recording(
        &self,
        bot_id: &str,
        title: &str,
        description: Option<String>,
        steps: Vec<DemonstrationStep>,
        generated_skill_slug: Option<String>,
    ) -> Result<DemonstrationRecording, BotError> {
        let sanitized_steps: Vec<DemonstrationStep> =
            steps.into_iter().map(sanitize_demonstration_step).collect();
        let rec = DemonstrationRecording {
            id: format!("rec-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.to_string(),
            title: redact_pii_and_tokens(title.trim()),
            description: description.map(|d| redact_pii_and_tokens(d.trim())),
            steps: sanitized_steps,
            generated_skill_slug,
            created_at_ms: now_ms(),
        };
        let mut items = self.load_recordings()?;
        items.push(rec.clone());
        self.save_recordings(&items)?;
        Ok(rec)
    }

    pub fn get_settings(&self) -> Result<LearningSettings, BotError> {
        Ok(self.load_state()?.settings)
    }

    pub fn update_settings(
        &self,
        patch: &LearningSettingsPatch,
    ) -> Result<LearningSettings, BotError> {
        let mut state = self.load_state()?;
        if let Some(enabled) = patch.enabled {
            state.settings.enabled = enabled;
        }
        if let Some(v) = patch.auto_propose_skills {
            state.settings.auto_propose_skills = v;
        }
        if let Some(v) = patch.auto_propose_memory {
            state.settings.auto_propose_memory = v;
        }
        if let Some(hours) = patch.cadence_hours {
            state.settings.cadence_hours = hours.clamp(1, 168);
        }
        if let Some(ref excluded) = patch.excluded_bot_ids {
            state.settings.excluded_bot_ids = excluded.clone();
        }
        let out = state.settings.clone();
        self.save_state(&state)?;
        Ok(out)
    }

    pub fn list_proposals(
        &self,
        bot_id: Option<&str>,
        status: Option<&str>,
    ) -> Result<Vec<LearningProposal>, BotError> {
        let state = self.load_state()?;
        let mut items: Vec<LearningProposal> = state
            .proposals
            .into_iter()
            .filter(|p| bot_id.is_none_or(|b| p.bot_id == b))
            .filter(|p| status.is_none_or(|s| p.status.eq_ignore_ascii_case(s)))
            .collect();
        items.sort_by_key(|p| std::cmp::Reverse(p.created_at_ms));
        Ok(items)
    }

    pub fn create_proposal(
        &self,
        bot_id: impl Into<String>,
        kind: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        payload: Value,
    ) -> Result<LearningProposal, BotError> {
        let mut state = self.load_state()?;
        let proposal = LearningProposal {
            id: format!("lp-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            kind: kind.into(),
            title: title.into().trim().to_string(),
            summary: summary.into().trim().to_string(),
            payload,
            status: "pending".to_string(),
            created_at_ms: now_ms(),
            decided_at_ms: None,
        };
        state.proposals.push(proposal.clone());
        self.save_state(&state)?;
        Ok(proposal)
    }

    pub fn decide_proposal(
        &self,
        proposal_id: &str,
        approve: bool,
    ) -> Result<LearningProposal, BotError> {
        let mut state = self.load_state()?;
        let item = state
            .proposals
            .iter_mut()
            .find(|p| p.id == proposal_id)
            .ok_or_else(|| BotError::NotFound(format!("learning proposal '{proposal_id}'")))?;
        item.status = if approve {
            "approved".to_string()
        } else {
            "rejected".to_string()
        };
        item.decided_at_ms = Some(now_ms());
        let out = item.clone();
        self.save_state(&state)?;
        Ok(out)
    }

    pub fn record_run(
        &self,
        bot_id: Option<String>,
        proposals_created: usize,
        status: impl Into<String>,
    ) -> Result<LearningRunRecord, BotError> {
        let mut state = self.load_state()?;
        let now = now_ms();
        let run = LearningRunRecord {
            id: format!("lrun-{}", Uuid::new_v4().simple()),
            bot_id,
            proposals_created,
            started_at_ms: now,
            finished_at_ms: now,
            status: status.into(),
        };
        state.runs.push(run.clone());
        if state.runs.len() > 200 {
            let drain = state.runs.len() - 200;
            state.runs.drain(0..drain);
        }
        self.save_state(&state)?;
        Ok(run)
    }
}

/// Shared state backing the `/bots` + parity HTTP router, self-scoped Bot MCP
/// tools, and background scheduler.
#[derive(Clone)]
pub struct BotsState {
    pub store: BotStore,
    pub secrets: Arc<dyn SecretStore>,
    pub webhook_queue: OfflineWebhookQueue,
    pub replay_guard: Arc<ReplayGuard>,
    pub preferences: PreferencesStore,
    pub routines: RoutinesStore,
    pub memory: MemoryStore,
    pub policy: PolicyStore,
    pub artifacts: ArtifactStore,
    pub saved_logins: SavedLoginStore,
    pub vault_credentials: VaultCredentialStore,
    pub learning: LearningStore,
    pub redactor: Arc<SecretRedactor>,
    pub runtime_bridge: Arc<RwLock<Option<Arc<dyn BotRuntimeBridge>>>>,
    /// What the bots wait to hear.
    pub(crate) loops: loops::LoopStore,
    /// What starts routines besides the clock.
    pub(crate) events: Arc<events::Events>,
    /// How much of its bot's memory each chat has seen.
    pub(crate) memory_views: memory_view::MemoryViews,
    data_dir: PathBuf,
    io_lock: Arc<Mutex<()>>,
}

impl BotsState {
    /// Creates bot backend state rooted under `data_dir` using the default
    /// AES-256-GCM encrypted owner-only file secret store (`<data_dir>/bots-secrets.json`).
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let dir = data_dir.into();
        let secrets = Arc::new(FileSecretStore::in_data_dir(&dir));
        Self::with_secrets(dir, secrets)
    }

    /// Creates bot backend state using a caller-supplied [`SecretStore`]
    /// backend (such as an OS keychain adapter or an in-memory store in tests).
    pub fn with_secrets(data_dir: impl Into<PathBuf>, secrets: Arc<dyn SecretStore>) -> Self {
        let dir = data_dir.into();
        let redactor = Arc::new(SecretRedactor::new());
        let _ = redactor.register_from_store(secrets.as_ref());
        Self {
            store: BotStore::new(&dir),
            secrets,
            webhook_queue: OfflineWebhookQueue::in_data_dir(&dir),
            replay_guard: Arc::new(ReplayGuard::default()),
            preferences: PreferencesStore::in_data_dir(&dir),
            routines: RoutinesStore::in_data_dir(&dir),
            memory: MemoryStore::in_data_dir(&dir),
            policy: PolicyStore::in_data_dir(&dir),
            artifacts: ArtifactStore::in_data_dir(&dir),
            saved_logins: SavedLoginStore::in_data_dir(&dir),
            vault_credentials: VaultCredentialStore::in_data_dir(&dir),
            learning: LearningStore::in_data_dir(&dir),
            redactor,
            runtime_bridge: Arc::new(RwLock::new(None)),
            loops: loops::LoopStore::in_data_dir(&dir),
            events: Arc::new(events::Events::new(EventsStore::in_data_dir(&dir))),
            memory_views: memory_view::MemoryViews::in_data_dir(&dir),
            data_dir: dir,
            io_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Forget the routines, goals and checks of bots whose folder is gone, so
    /// a new bot of the same name does not inherit them.
    pub(crate) fn forget_deleted_bots(&self) {
        let there = |id: &str| self.store.bot_dir(id).is_ok_and(|dir| dir.is_dir());
        if let Err(e) = self.routines.keep_bots(there) {
            eprintln!("warning: routines of deleted bots: {e}");
        }
    }

    /// Whether a run of this is still at work.
    pub(crate) fn is_running(&self, bot_id: &str, run: &RunOf) -> bool {
        let id = run.wait_id(bot_id);
        self.loops.waits().iter().any(|wait| wait.id == id)
    }

    /// Whether a routine that came due may still run: it and its bot are on,
    /// and it is what it was then.
    pub(crate) fn still_wants(&self, due: &Routine) -> bool {
        let still = self.routines.is_still(due).unwrap_or_else(|e| {
            eprintln!("warning: routine {}: {e}", due.id);
            false
        });
        still && self.store.get_bot(&due.bot_id).is_ok_and(|b| b.is_active())
    }

    /// Record how a routine's run ended, and tell the owner when it keeps
    /// failing.
    pub(crate) fn finish_routine_run(
        &self,
        routine_id: &str,
        end: RoutineEnd,
    ) -> Result<(Routine, FatigueAlert), RoutineError> {
        let RoutineEnd {
            outcome,
            steps,
            session_id,
            error,
            started_at,
        } = end;
        let why = error
            .clone()
            .unwrap_or_else(|| "no reason given".to_string());
        let (routine, alert) = self
            .routines
            .finish_run(routine_id, outcome, steps, session_id, error, started_at)?;
        let (bot, name) = (&routine.bot_id, &routine.name);
        let note = match alert {
            FatigueAlert::None => None,
            FatigueAlert::FirstFailure => Some((
                "routine.first_failure",
                format!("Routine '{name}' failed: {why}"),
            )),
            FatigueAlert::OutageNotice => Some((
                "routine.skipped_outage",
                format!("Routine '{name}' skipped due to outage: {why}"),
            )),
            FatigueAlert::AutoPausedAtLimit => {
                let _ = self.record_question(&BotQuestion::from_rma(
                    bot,
                    format!(
                        "Routine '{name}' failed {FATIGUE_FAILURE_LIMIT} times in a row and is \
                         paused now ({why}). Resume it when ready?"
                    ),
                    ["Resume routine", "Keep paused"],
                    QuestionAction::ResumeRoutine {
                        routine_id: routine.id.clone(),
                    },
                ));
                Some((
                    "routine.auto_paused",
                    format!("Routine '{name}' auto-paused after consecutive failures"),
                ))
            }
        };
        if let Some((action, summary)) = note {
            let _ = self.record_activity(&BotActivityEntry::new(bot, action, summary));
        }
        Ok((routine, alert))
    }

    fn act_on(&self, question: &BotQuestion, action: &QuestionAction) -> Result<(), BotError> {
        match action {
            QuestionAction::ResumeRoutine { routine_id } => {
                match self.routines.resume_routine(routine_id) {
                    // Deleted meanwhile: there is nothing to resume.
                    Ok(_) | Err(RoutineError::NotFound(_)) => Ok(()),
                    Err(RoutineError::Bot(e)) => Err(e),
                    Err(RoutineError::Io(e)) => Err(BotError::Io(e)),
                    Err(e) => Err(BotError::Io(std::io::Error::other(e.to_string()))),
                }
            }
            QuestionAction::RetryWebhooks => self
                .webhook_queue
                .try_again(&question.bot_id, now_ms() / 1_000)
                .map_err(|e| BotError::Io(std::io::Error::other(e.to_string()))),
        }
    }

    /// Installs the live [`BotRuntimeBridge`] (called by `App` after assembling
    /// the Supervisor).
    pub fn set_runtime_bridge(&self, bridge: Arc<dyn BotRuntimeBridge>) {
        if let Ok(mut guard) = self.runtime_bridge.write() {
            *guard = Some(bridge);
        }
    }

    /// Clears the installed [`BotRuntimeBridge`].
    pub fn clear_runtime_bridge(&self) {
        if let Ok(mut guard) = self.runtime_bridge.write() {
            *guard = None;
        }
    }

    /// Returns a cloned handle to the currently installed [`BotRuntimeBridge`],
    /// releasing the lock immediately so callers never hold locks across `.await`.
    pub fn runtime_bridge(&self) -> Option<Arc<dyn BotRuntimeBridge>> {
        self.runtime_bridge
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Something a bot waits for may have come.
    pub fn settle_waits(&self) {
        if let Some(bridge) = self.runtime_bridge() {
            bridge.settle_waits();
        }
    }

    /// Appends one immutable audit entry to `<bot-id>/activity.jsonl`.
    pub fn record_activity(&self, entry: &BotActivityEntry) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(&entry.bot_id)?;
        let path = dir.join(ACTIVITY_JSONL);
        let mut sanitized = entry.clone();
        sanitized.summary = self.redactor.redact(&sanitized.summary);
        let mut line = serde_json::to_string(&sanitized)?;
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

    /// Persists a question posted by `bot_ask_user` / `ask_person` into `<bot-id>/questions.json`.
    pub fn record_question(&self, question: &BotQuestion) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(&question.bot_id)?;
        let path = dir.join(QUESTIONS_JSON);
        let _guard = self.lock_io()?;
        let mut items = read_json_vec::<BotQuestion>(&path)?;
        items.push(question.clone());
        write_json_private(&path, &items)
    }

    /// Lists all recorded questions for `bot_id` in chronological order.
    pub fn list_questions(&self, bot_id: &str) -> Result<Vec<BotQuestion>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        read_json_vec(&dir.join(QUESTIONS_JSON))
    }

    /// Lists only open (unanswered, undismissed) questions for `bot_id`.
    pub fn list_open_questions(&self, bot_id: &str) -> Result<Vec<BotQuestion>, BotError> {
        Ok(self
            .list_questions(bot_id)?
            .into_iter()
            .filter(|q| q.status == "open")
            .collect())
    }

    /// Marks question `qid` on `bot_id` as `"answered"` with `reply`. When a
    /// chat asked, the answer goes there, so the first one stands: another
    /// is refused, as is one to a question that was dismissed.
    pub fn respond_question(
        &self,
        bot_id: &str,
        qid: &str,
        reply: &str,
    ) -> Result<BotQuestion, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(QUESTIONS_JSON);
        let _guard = self.lock_io()?;
        let mut items = read_json_vec::<BotQuestion>(&path)?;
        let target = items
            .iter_mut()
            .find(|q| q.id == qid)
            .ok_or_else(|| BotError::NotFound(format!("question '{qid}'")))?;
        let reply = reply.trim();
        let asker = target.session_id.as_deref();
        if let Some(chat) = asker.and_then(SessionId::parse) {
            if target.status == "answered" && target.reply.as_deref() == Some(reply) {
                return Ok(target.clone());
            }
            if target.status != "open" {
                return Err(BotError::AlreadyExists(format!(
                    "question '{qid}' was {} before",
                    target.status
                )));
            }
            // First, so an answer that was saved is always brought.
            let wait = loops::Wait::new(qid, bot_id, Some(chat), loops::On::Answer);
            self.loops.wait_for(wait)?;
        }
        let first = target.suggested_replies.first();
        if target.status == "open" && first.is_some_and(|first| first == reply) {
            if let Some(action) = &target.action {
                // First: when it cannot be done, the question stays open.
                self.act_on(target, action)?;
            }
        }
        target.status = "answered".to_string();
        target.reply = Some(reply.to_string());
        let updated = target.clone();
        write_json_private(&path, &items)?;
        Ok(updated)
    }

    /// Marks question `qid` on `bot_id` as `"dismissed"`. An answer that is
    /// on its way to the chat that asked stands: the question is returned as
    /// it is.
    pub fn dismiss_question(&self, bot_id: &str, qid: &str) -> Result<BotQuestion, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(QUESTIONS_JSON);
        let _guard = self.lock_io()?;
        let mut items = read_json_vec::<BotQuestion>(&path)?;
        let target = items
            .iter_mut()
            .find(|q| q.id == qid)
            .ok_or_else(|| BotError::NotFound(format!("question '{qid}'")))?;
        if target.session_id.is_some() && target.status == "answered" {
            return Ok(target.clone());
        }
        target.status = "dismissed".to_string();
        let updated = target.clone();
        write_json_private(&path, &items)?;
        Ok(updated)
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

    /// Reads the stored SHA-256 hex digest of a bot's callback bearer token
    /// (checking `BotBackend::RemoteAgUi.callback_token_sha256` first, then the
    /// per-bot private hash file).
    pub fn read_callback_token_hash(&self, bot_id: &str) -> Result<Option<String>, BotError> {
        let cfg = self.store.get_bot(bot_id)?;
        if let Some(BotBackend::RemoteAgUi {
            callback_token_sha256: Some(hash),
            ..
        }) = cfg.backend
        {
            return Ok(Some(hash));
        }
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        match fs::read_to_string(dir.join(CALLBACK_TOKEN_HASH_FILE)) {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(trimmed.to_string()))
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(BotError::Io(err)),
        }
    }

    /// Persists only the SHA-256 hex digest of a newly rotated callback token.
    pub fn write_callback_token_hash(
        &self,
        bot_id: &str,
        sha256_hex: &str,
    ) -> Result<(), BotError> {
        let mut cfg = self.store.get_bot(bot_id)?;
        if let Some(BotBackend::RemoteAgUi {
            ref mut callback_token_sha256,
            ..
        }) = cfg.backend
        {
            *callback_token_sha256 = Some(sha256_hex.to_string());
            self.store.save_bot(&cfg)?;
        }
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        let mut line = sha256_hex.to_string();
        line.push('\n');
        fsx::write_private(&dir.join(CALLBACK_TOKEN_HASH_FILE), line.as_bytes())?;
        Ok(())
    }

    /// Revokes any stored callback token hash for `bot_id`.
    pub fn delete_callback_token_hash(&self, bot_id: &str) -> Result<bool, BotError> {
        let mut cfg = self.store.get_bot(bot_id)?;
        let mut had = false;
        if let Some(BotBackend::RemoteAgUi {
            ref mut callback_token_sha256,
            ..
        }) = cfg.backend
        {
            if callback_token_sha256.take().is_some() {
                had = true;
                self.store.save_bot(&cfg)?;
            }
        }
        let dir = self.existing_bot_dir(bot_id)?;
        let _guard = self.lock_io()?;
        let path = dir.join(CALLBACK_TOKEN_HASH_FILE);
        if path.exists() {
            fs::remove_file(&path)?;
            had = true;
        }
        Ok(had)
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
