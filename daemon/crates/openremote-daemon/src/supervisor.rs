//! The supervisor: one live driver per session, events into the store,
//! broadcasts to every listener. All session steering funnels through here
//! so receipts, decisions, and lifecycles stay single-tracked. It knows
//! nothing about any specific harness - the registry dispatches.
//!
//! Ordering contract: the store is the truth; the broadcast channel is a
//! live nudge (SSE replays from the store on connect, so a dropped nudge
//! heals). Per session, an `order` lock serializes event sequences between
//! the steering paths (prompt / answer / stop) and the pump task; process
//! death (StdoutClosed) is applied by the pump alone - the single writer
//! for terminal statuses - so a stop can never race a failure into a lie.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock, Weak};
use std::time::{Duration, Instant};

use openremote_core::store::RULE_ALREADY_RUNNING;
use openremote_core::{
    AutomationRule, Decision, DecisionId, DecisionState, Event, EventPayload, Harness, ImageRef,
    Machine, MachineId, MachineStatus, MachineView, McpServerEntry, Origin, ParentLink, Project,
    ProjectId, QueuedMessage, Receipt, RuleId, Session, SessionId, SessionStatus, Store,
    TriggerKind, TurnOutcome, now_ms,
};
use openremote_harness::{DriverEvent, Resolution};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, broadcast, mpsc, oneshot};
use uuid::Uuid;

use crate::images::NewImage;
use crate::ledger::{self, Ledger};
use crate::registry::{Backend, HarnessRegistry, SessionDriver};
use crate::slash;

mod accounts;
mod attention;
mod carry;
mod checks;
mod codex_login;
mod composer;
mod connections;
mod context;
mod dismissed;
mod early;
pub(crate) mod folder_limit;
mod guards;
mod limits;
mod next_app;
pub(crate) mod outside;
mod permissions;
mod reading;
mod suggestions;
mod switch_harness;
mod tasks;
mod titles;
mod to_machines;
mod undelivered;
mod usage;
pub(crate) use attention::waiting_on;
pub use composer::{AgentEntry, CommandEntry, CommandsView, McpServerName};
pub(crate) use composer::{TranscriptPart, transcript_parts};
pub(crate) use early::Wanted;
use guards::*;
pub use guards::{DecisionReply, SupervisorError, WebhookFire, forget_live_settings};
pub use reading::ReadPage;
pub(crate) use reading::work_in;
pub(crate) use tasks::TaskState;
pub(crate) use to_machines::Arrived;
use undelivered::{FORCE_STOP_WAIT, STOP_WAIT};
pub(crate) mod team;
mod tell;
pub use team::{CleanError, DiffAsk, Offer, SpawnRequest, TeamSettings, state_word};
pub(crate) use tell::{Message, Told, Wake};

/// Store conflicts surface as their own shape, not a generic store error.
fn store_error(e: openremote_core::store::StoreError) -> SupervisorError {
    match e {
        openremote_core::store::StoreError::NotFound(m) => SupervisorError::NotFound(m),
        openremote_core::store::StoreError::Conflict(m) => SupervisorError::Conflict(m),
        other => SupervisorError::Store(other),
    }
}

/// A live harness applies a change on its running process, but not while a
/// turn is open: the driver is reading its own screen then, and a write would
/// land between two frames. The daemon's status is the fact the driver cannot
/// see, so the refusal is decided here, before any write.
fn refuse_live_mid_turn(settings_live: bool, status: SessionStatus) -> Option<&'static str> {
    (settings_live
        && matches!(
            status,
            SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
        ))
    .then_some("wait for this turn to finish, then change the model")
}

/// Why a chat on this App cannot be set to the permission word `word`: the
/// App lists the modes it takes, and this is neither one of them nor a word
/// its driver takes as it is. `None` when the word is fine, when it clears
/// the chat's choice, and for an App that lists no modes, whose word stays
/// free text.
/// Why an approval cannot be answered with this word, when the approval
/// lists its choices and the word is none of them. Each App answers in its
/// own words (`allow`, `accept`, `once`), and a word from another App would
/// otherwise reach this one as whatever it makes of a word it does not know.
/// A question is answered in the user's own words and is never refused here.
fn refuse_choice(decision: &Decision, choice: &str) -> Option<String> {
    if decision.kind != openremote_core::DecisionKind::Approval
        || decision.options.is_empty()
        || decision.options.iter().any(|option| option.id == choice)
    {
        return None;
    }
    let choices: Vec<&str> = decision.options.iter().map(|o| o.id.as_str()).collect();
    Some(format!(
        "This approval has no choice \"{choice}\". Its choices: {}.",
        choices.join(", ")
    ))
}

fn refuse_permission_word(
    app_id: &str,
    app_name: &str,
    listed: &[openremote_core::model::PermissionWord],
    word: &str,
) -> Option<String> {
    let word = word.trim();
    if word.is_empty()
        || listed.is_empty()
        || listed.iter().any(|mode| mode.word == word)
        || crate::registry::takes_native_permission(app_id, word)
    {
        return None;
    }
    let modes: Vec<&str> = listed.iter().map(|mode| mode.word.as_str()).collect();
    Some(format!(
        "{app_name} has no permission mode \"{word}\". Its modes: {}.",
        modes.join(", ")
    ))
}

/// Why a chat cannot be set to the effort `effort`: the model it runs is in
/// the App's list, that model names its effort levels, and this is not one.
/// `None` when the effort is fine, when it clears the chat's choice, and
/// whenever the App does not say (a model outside its list, or one with no
/// levels named): the App then has its own word on it.
fn refuse_effort(
    models: &[openremote_harness::ModelDescriptor],
    model: Option<&str>,
    effort: &str,
) -> Option<String> {
    let effort = effort.trim();
    if effort.is_empty() {
        return None;
    }
    let named = |m: &&openremote_harness::ModelDescriptor, wanted: &str| {
        m.model.eq_ignore_ascii_case(wanted)
            || m.display_name
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(wanted))
            || m.resolved_model
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(wanted))
    };
    let chosen = match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(wanted) => models.iter().find(|m| named(m, wanted)),
        None => models.iter().find(|m| m.is_default),
    }?;
    if chosen.reasoning_efforts.is_empty() || chosen.reasoning_efforts.iter().any(|e| e == effort) {
        return None;
    }
    Some(format!(
        "{} has no effort level \"{effort}\". Its levels: {}.",
        chosen.model,
        chosen.reasoning_efforts.join(", ")
    ))
}

/// The process `PATH` with the folder that holds `rma-cli` added at its end,
/// so everything the user already has on `PATH` keeps its precedence.
/// `None` when the folder is already on it, or when the `PATH` cannot be
/// carried as text (it is then left exactly as the chat would inherit it).
fn path_with_cli(current: Option<&std::ffi::OsStr>, cli_dir: &std::path::Path) -> Option<String> {
    let mut entries: Vec<std::path::PathBuf> = current
        .map(|path| std::env::split_paths(path).collect())
        .unwrap_or_default();
    if entries.iter().any(|entry| same_folder(entry, cli_dir)) {
        return None;
    }
    entries.push(cli_dir.to_path_buf());
    std::env::join_paths(entries).ok()?.into_string().ok()
}

fn same_folder(a: &std::path::Path, b: &std::path::Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']))
    } else {
        a == b
    }
}

const CLI_NAME: &str = if cfg!(windows) {
    "rma-cli.exe"
} else {
    "rma-cli"
};

/// Whether `rma-cli` in a chat's shell is the one in `cli_dir`, given the
/// `PATH` the chat would inherit: another one may come first, of another
/// version or another App's making.
fn finds_our_cli(current: Option<&std::ffi::OsStr>, cli_dir: &std::path::Path) -> bool {
    let ours = cli_dir.join(CLI_NAME);
    if !ours.is_file() {
        return false;
    }
    let with_ours = path_with_cli(current, cli_dir).map(std::ffi::OsString::from);
    let Some(path) = with_ours.as_deref().or(current) else {
        return false;
    };
    // cmd, PowerShell and Git Bash each take other endings.
    let names: &[&str] = if cfg!(windows) {
        &[
            "rma-cli.exe",
            "rma-cli.cmd",
            "rma-cli.bat",
            "rma-cli.com",
            "rma-cli.ps1",
            "rma-cli",
        ]
    } else {
        &["rma-cli"]
    };
    let real = std::fs::canonicalize(&ours).ok();
    for folder in std::env::split_paths(path) {
        if same_folder(&folder, cli_dir) {
            return true;
        }
        let first = names.iter().map(|name| folder.join(name));
        if let Some(found) = first.into_iter().find(|file| file.is_file()) {
            // A link to ours is ours.
            return real.is_some() && std::fs::canonicalize(found).ok() == real;
        }
    }
    false
}

/// Run the start of a chat's App on a task of its own and wait for it.
///
/// A start spans a stored `starting` record, a child process and the
/// driver's first answer. The request that asked for it can go away at any
/// moment in between (a client that gave up on a slow start closes its
/// connection, and its handler is dropped with it). Dropped halfway, the
/// start would leave a chat stuck in `starting` that no later request can
/// reach, with its App process still running. On its own task the start
/// always reaches one of its two ends, a running chat or a failed one,
/// whoever is still listening.
async fn outlive_the_caller<T, F>(start: F) -> Result<T, SupervisorError>
where
    T: Send + 'static,
    F: std::future::Future<Output = Result<T, SupervisorError>> + Send + 'static,
{
    match tokio::spawn(start).await {
        Ok(result) => result,
        Err(stopped) => Err(SupervisorError::Harness(format!(
            "the chat's start stopped early: {stopped}"
        ))),
    }
}

/// A new chat's place among the chats whose App is starting, from just
/// before it is recorded until its start ends, however it ends.
struct StartMark {
    supervisor: Arc<Supervisor>,
    id: SessionId,
}

impl StartMark {
    fn new(supervisor: &Arc<Supervisor>, id: SessionId) -> Self {
        lock_recovering(&supervisor.starting).insert(id, false);
        Self {
            supervisor: Arc::clone(supervisor),
            id,
        }
    }

    /// The start is over: whether a stop asked for the chat meanwhile.
    fn finish(self) -> bool {
        lock_recovering(&self.supervisor.starting)
            .remove(&self.id)
            .unwrap_or(false)
    }
}

impl Drop for StartMark {
    fn drop(&mut self) {
        lock_recovering(&self.supervisor.starting).remove(&self.id);
    }
}

/// A chat `record_new_chat` recorded as `starting`, with what the start of
/// its App needs.
pub(crate) struct NewChat {
    pub(crate) id: SessionId,
    backend: Backend,
    binding: Option<crate::models::binding::Bound>,
    account: Option<openremote_harness::AccountLaunch>,
    plan: Option<crate::app_accounts::PlanLease>,
    mark: StartMark,
}

/// A new chat before it is recorded.
struct Draft {
    session: Session,
    backend: Backend,
    binding: Option<crate::models::binding::Bound>,
    account: Option<openremote_harness::AccountLaunch>,
}

/// An App that is up, on its way to its chat.
struct Up {
    driver: SessionDriver,
    rx: mpsc::Receiver<DriverEvent>,
    /// What it said before the chat had it.
    held: VecDeque<DriverEvent>,
    /// What its start has to say in the chat.
    notes: Vec<String>,
    opts: openremote_harness::SpawnOptions,
    grant: Option<openremote_gateway::server::Grant>,
}

/// The resolved CLI behind a backend - every variant holds one, and the
/// sign-in relay drives it with the same resolution the sessions do. A
/// plugin's harness has no CLI the daemon resolved; it signs in through its
/// own setup, so the relay has nothing to drive.
fn backend_resolution(
    backend: &crate::registry::Backend,
) -> Option<&openremote_harness::Resolution> {
    match backend {
        crate::registry::Backend::Claude(r) => Some(r),
        crate::registry::Backend::Codex(r) => Some(r),
        crate::registry::Backend::Grok(r) => Some(r),
        crate::registry::Backend::Pi(r) => Some(r),
        crate::registry::Backend::Opencode(r) => Some(r),
        crate::registry::Backend::Agy(r) => Some(r),
        crate::registry::Backend::Muse(r) => Some(r),
        crate::registry::Backend::Freehand(_)
        | crate::registry::Backend::Plugin(_)
        | crate::registry::Backend::Acp(_) => None,
    }
}

type TurnListener = Box<dyn Fn(SessionId, TurnOutcome) + Send + Sync>;

pub struct Supervisor {
    this: Weak<Self>,
    store: Arc<StdMutex<Store>>,
    sessions: AsyncMutex<HashMap<SessionId, SessionEntry>>,
    events: broadcast::Sender<String>,
    pub(crate) recap: StdMutex<crate::features::recap::LocalRecap>,
    /// Swappable: an install re-probes the machine and trades the set in.
    registry: StdRwLock<HarnessRegistry>,
    /// Whether the start's background checks are still under way. Sent again,
    /// unchanged, each time an App has answered (checks.rs).
    checking: tokio::sync::watch::Sender<bool>,
    check_tickets: AtomicU64,
    app_look: StdMutex<checks::AppLook>,
    /// Where a chat says which App it waits for.
    check_wanted: StdMutex<Option<mpsc::UnboundedSender<String>>>,
    /// Apps found gone, with the last check that had begun by then.
    evicted: StdMutex<Vec<(u64, String)>>,
    check_task: StdMutex<Option<tokio::task::JoinHandle<()>>>,
    /// Live sign-in relays, one per harness: the console polls their view
    /// and feeds the human's answers through.
    signins: StdMutex<HashMap<String, Arc<crate::signin::SignInRun>>>,
    app_accounts: crate::app_accounts::Stores,
    usage_cache: AsyncMutex<Option<(std::time::Instant, Vec<usage::Usage>)>>,
    /// By App and account, the existing sign-in under none.
    last_limits: StdMutex<HashMap<(&'static str, Option<String>), usage::LastLimits>>,
    /// Held while Codex renews a login: one can be renewed only once.
    codex_renewal: AsyncMutex<()>,
    app_signins: StdMutex<HashMap<String, accounts::AccountLogin>>,
    /// The model gateway, started by the first chat that needs it.
    gateway: StdMutex<Option<openremote_gateway::server::Gateway>>,
    /// Whether a ChatGPT plan may be used through the gateway. Unset is no.
    sharing: std::sync::OnceLock<Arc<crate::models::sharing::Sharing>>,
    pub(crate) account_mutations: StdMutex<()>,
    account_gates: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    installing: StdMutex<HashSet<String>>,
    updating: StdMutex<HashSet<String>>,
    app_updates: StdMutex<crate::app_updates::AppUpdateCache>,
    /// The clock's arming memory: the minute each schedule rule last fired
    /// in, so a rule fires once per day. Shared with rule removal - a
    /// deleted rule's entry must go with it - and pruned to the current
    /// day each tick, or the map ratchets with every rule the account
    /// ever had.
    fired: StdMutex<HashMap<RuleId, String>>,
    /// Webhook delivery memory (see `WebhookMemory`): the open route's
    /// own idempotency - hook senders bring no request_id, so the body
    /// they post is all the identity a delivery has.
    webhooks: StdMutex<WebhookMemory>,
    /// Each live session's recent harness stderr:
    /// the bounded ring a session's death quotes into its Failed reason.
    /// Entries ride with the session map entry - created at spawn, gone
    /// at removal - so the map never outlives the session it explains.
    stderr_ring: StdMutex<HashMap<SessionId, VecDeque<String>>>,
    /// What runs in each chat now (tasks.rs). Never stored.
    tasks: StdMutex<HashMap<SessionId, tasks::TaskBoard>>,
    /// A message steered into a harness that cannot take input mid-turn
    /// (one process per prompt): the turn was interrupted for it, and the
    /// turn's end sends it before anything queued.
    steer_next: StdMutex<HashMap<SessionId, Steered>>,
    /// Chats recorded as `starting` whose App is still being started, so
    /// they have no live entry yet, each with whether a stop asked for it
    /// meanwhile. A stop cannot reach such a chat's process; it leaves this
    /// mark, and the start stops the App as soon as it is up.
    starting: StdMutex<HashMap<SessionId, bool>>,
    /// Apps that are up before the first message (early.rs).
    early: early::EarlyStarts,
    /// The daemon's own machine - sessions run here, plugins ride from here.
    this_machine: MachineId,
    /// Each harness's command list per workspace, as the composer's /
    /// menu shows it (composer.rs).
    command_cache: Arc<StdMutex<HashMap<(String, std::path::PathBuf), composer::CachedCommands>>>,
    commands_rev: Arc<std::sync::atomic::AtomicU64>,
    /// Moves when plugins or their catalogs change by themselves, so an open
    /// console reads them again.
    plugins_rev: std::sync::atomic::AtomicU64,
    /// The chats of other Apps on this machine, and which go on here.
    outside: std::sync::OnceLock<Arc<crate::native_chats::NativeChats>>,
    continuing: AsyncMutex<()>,
    command_watch: std::sync::OnceLock<Arc<crate::command_watch::CommandWatch>>,
    /// The command names a running chat last listed, per harness and
    /// workspace. They stand in when the harness has no way to list its
    /// commands before a chat runs (grok names them only on a chat's init).
    listed_commands: StdMutex<HashMap<(String, std::path::PathBuf), Vec<String>>>,
    /// The read-a-chat MCP server (OpenRemote Controls' first tool): this
    /// binary in its `mcp-chat` mode, told the API's port. Unset, chats
    /// run without it (the e2e suites without a daemon binary).
    controls: std::sync::OnceLock<composer::Controls>,
    /// What RMA adds to each message as the harness receives it - never to
    /// what is stored or shown - and what each chat has been told.
    ledger: Arc<Ledger>,
    turn_hooks: std::sync::OnceLock<Arc<dyn TurnHooks>>,
    far_machines: std::sync::OnceLock<Arc<dyn team::far::FarMachines>>,
    /// Told of every chat's turn ends (`set_turn_listener`).
    turn_listener: std::sync::OnceLock<TurnListener>,
    /// What is done when an App's limit stops a chat.
    limits: std::sync::OnceLock<Weak<crate::limits::Limits>>,
    /// `shutdown_all` has begun.
    leaving: AtomicBool,
    /// Chats whose queued message is on its way out of the queue
    /// (`queue_steer`): it is in no list then.
    sending_on: StdMutex<Vec<SessionId>>,
    /// Tool results plugins put other words in the place of, until the App
    /// reports them.
    replaced: Replaced,
    /// What a turn that carries on steered messages was sent.
    continued: std::sync::Mutex<std::collections::HashMap<(SessionId, u64), String>>,
    /// The plugin runtime's ear for a plugin folder replaced here.
    plugin_changed: std::sync::OnceLock<PluginChanged>,
    /// Agent teams: the user's limits and the reports in flight.
    team: team::Team,
    /// Which Apps may guess the user's next message.
    suggestions: suggestions::Suggestions,
    titles: titles::Titles,
    /// Fsynced JSONL WAL for `request_id` mutation receipts.
    receipts: StdMutex<crate::receipts::ReceiptStore>,
    /// Per-repository async locks serializing pre-turn/post-turn git shadow
    /// snapshots and reverts so background post-turn captures never race with
    /// the next turn or a revert on the same repo.
    repo_snapshot_locks: StdMutex<HashMap<std::path::PathBuf, Arc<AsyncMutex<()>>>>,
    /// The shadow indexes kept between those snapshots, one per repository.
    snapshot_indexes: std::path::PathBuf,
    /// The last turn each chat's agent has said or done something in: a
    /// pre-turn snapshot that ends after that may hold the turn's own edits.
    acted: StdMutex<HashMap<SessionId, u64>>,
    /// Pre-turn snapshots still being read, for a stop to end.
    pre_turn_reads: StdMutex<HashMap<SessionId, Vec<tokio::task::AbortHandle>>>,
    /// Shared idle-sleep / resident-process lifecycle tracker attached by `App`.
    lifecycle: std::sync::OnceLock<Arc<StdMutex<crate::lifecycle::LifecycleTracker>>>,
    /// Monotonic workspace revision bumped on structural state changes so the
    /// console can subscribe to `GET /stream` instead of relying solely on
    /// high-frequency polling.
    workspace_rev: std::sync::atomic::AtomicU64,
    workspace_events: broadcast::Sender<u64>,
    /// The chats' pictures: what the user attached, what tools answered
    /// with. A chat's go when the chat does (the store releases them).
    blobs: Arc<openremote_core::blobs::Blobs>,
    /// What agents asked to show, until the App reports the call.
    shown: crate::shown::Pending,
}

/// Whether plugins hear of the tool calls in an App's chats. Codex on a
/// ChatGPT plan runs without RMA's tools, and without this.
pub(crate) fn tells_of_tools(harness: &str, on_plan: bool) -> bool {
    !on_plan
        && matches!(
            harness,
            "claude" | "codex" | "grok" | "opencode" | "pi" | "muse"
        )
}

/// Whether the App's own word for its model is the chat's. On a connection the
/// chat keeps the model the user chose: the App may know it by another name.
fn takes_model_word(session: &Session) -> bool {
    session.endpoint_id.is_none() || session.model.is_none()
}

/// The plugins that hear of a chat's turns (plugin_runtime/hooks.rs).
pub trait TurnHooks: Send + Sync {
    /// Whether any plugin wants to be asked before this chat's messages.
    fn wants_start(&self, id: &SessionId) -> bool;
    /// What those plugins add to the message. It counts as told once the
    /// message has reached the App.
    fn start(
        &self,
        id: SessionId,
        turn: u64,
        text: String,
        origin: Option<Origin>,
        room: HookRoom,
    ) -> futures_util::future::BoxFuture<'static, Vec<ledger::Part>>;
    /// A turn closed. Returns at once; the plugins are told on their own task.
    /// `continued` is what a turn with no message of its own was sent.
    fn ended(&self, id: SessionId, turn: u64, outcome: TurnOutcome, continued: Option<String>);
    /// Whether any plugin wants to know of this chat's tool calls.
    fn wants_tools(&self, id: &SessionId) -> bool;
    /// The tools plugins give this chat's agent and mark read-only.
    fn reading_tools(&self, id: &SessionId) -> Vec<String>;
    /// What those plugins say of one: `deny`, `output`, `context` or nothing.
    fn tool(
        &self,
        id: SessionId,
        turn: u64,
        call: ToolMoment,
    ) -> futures_util::future::BoxFuture<'static, serde_json::Value>;
}

/// A tool call as the chat's App reports it, before it runs or after.
#[derive(serde::Deserialize)]
pub struct ToolMoment {
    pub phase: ToolPhase,
    /// The App's own id for the call.
    #[serde(default)]
    pub call: String,
    /// `name`, `kind`, `input`, and `agent` for a subagent's call.
    pub tool: serde_json::Value,
    /// What the agent would read, after the call.
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    /// Whether the App takes other words in the output's place.
    #[serde(default)]
    pub can_replace: bool,
    /// The App's own word for how it asks before a call.
    #[serde(default)]
    pub mode: Option<String>,
}

/// How long a reply waits for the files it names to be read and kept.
const REPLY_MEDIA_WAIT: Duration = Duration::from_secs(20);

/// What a Grok agent reads in place of a question nobody can answer there.
/// Why a chat failed that was at work when RMA closed.
const CLOSED_AT_WORK: &str = "RMA was closed while this chat was working. Send a message to go on.";
const NOBODY_TO_ASK: &str = "This tool did not run. It needs the user's approval, and this chat's permission mode cannot ask for it. Go on with your other tools.";

/// What tools said before plugins put other words there for the agent, or a
/// note beside them.
#[derive(Default)]
struct Replaced(StdMutex<Vec<((SessionId, String), Kept)>>);

struct Kept {
    /// The tool's own output and what stands in its place.
    swap: Option<(String, String)>,
    note: Option<String>,
}

impl Replaced {
    /// More than any App has calls open at once: a result that never came.
    const KEPT: usize = 64;
    const BYTES: usize = 256 * 1024;

    fn keep(&self, call: (SessionId, String), mut kept: Kept) {
        if let Some((output, _)) = &mut kept.swap {
            if output.len() > Self::BYTES {
                let end = (0..=Self::BYTES)
                    .rev()
                    .find(|&i| output.is_char_boundary(i))
                    .unwrap_or(0);
                output.truncate(end);
                output.push_str("\n...");
            }
        }
        let mut all = lock_recovering(&self.0);
        if all.len() >= Self::KEPT {
            all.remove(0);
        }
        all.push((call, kept));
    }

    /// A chat's turn is over: no more results come for its calls.
    fn forget(&self, id: &SessionId) {
        lock_recovering(&self.0).retain(|((chat, _), _)| chat != id);
    }

    /// The result as the tool gave it. An App reports it as text, or as a
    /// JSON list of the parts the agent was handed.
    fn original(&self, call: (SessionId, String), text: String) -> String {
        let kept = {
            let mut all = lock_recovering(&self.0);
            let Some(at) = all.iter().position(|(key, _)| *key == call) else {
                return text;
            };
            all.remove(at).1
        };
        let is = |part: &Value, words: &str| part["text"].as_str() == Some(words);
        let parts = serde_json::from_str::<Vec<Value>>(&text).ok();
        let ours = |part: &Value| {
            kept.note.as_deref().is_some_and(|note| is(part, note))
                || kept.swap.as_ref().is_some_and(|(_, new)| is(part, new))
        };
        if let Some(mut parts) = parts.filter(|parts| parts.iter().any(ours)) {
            parts.retain(|part| !kept.note.as_deref().is_some_and(|note| is(part, note)));
            if let Some((output, new)) = &kept.swap {
                for part in parts.iter_mut().filter(|part| is(part, new)) {
                    part["text"] = Value::from(output.as_str());
                }
            }
            return Value::from(parts).to_string();
        }
        if let Some((output, _)) = kept.swap {
            return output;
        }
        let own = kept.note.and_then(|note| {
            let own = text.strip_suffix(note.as_str())?;
            Some(own.strip_suffix('\n').unwrap_or(own).to_string())
        });
        own.unwrap_or(text)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolPhase {
    Start,
    End,
}

/// What a message can take from the hooks.
#[derive(Clone, Copy)]
pub struct HookRoom {
    /// The most characters of context.
    pub budget: usize,
    /// Whether the agent has plugins' tools, which `session_start` is about.
    pub tools: bool,
}

enum HookContext {
    Send(Vec<ledger::Part>),
    Dropped,
}

type PluginChanged =
    Box<dyn Fn(String) -> futures_util::future::BoxFuture<'static, ()> + Send + Sync>;

/// A message held for the next turn: its words, who sent it when another
/// agent did, and its pictures, already kept.
struct Steered {
    ticket: Uuid,
    turn: u64,
    already_shown: bool,
    text: String,
    origin: Option<Origin>,
    by: Option<String>,
    images: Vec<ImageRef>,
    delivered: Option<oneshot::Sender<Result<(), SupervisorError>>>,
}

/// Who wrote a message. With neither, the user did.
#[derive(Clone, Copy, Default)]
struct Writer<'a> {
    /// Another agent. The App is told that the words are not the user's.
    origin: Option<&'a Origin>,
    /// A teammate the chat is handed to, by email. The App reads the words as
    /// the user's own: that is what handing a chat over means.
    by: Option<&'a str>,
}

impl<'a> Writer<'a> {
    fn agent(origin: Option<&'a Origin>) -> Self {
        Self { origin, by: None }
    }

    fn teammate(email: &'a str) -> Self {
        Self {
            origin: None,
            by: Some(email),
        }
    }

    fn of(message: &'a QueuedMessage) -> Self {
        Self {
            origin: message.origin.as_ref(),
            by: message.by.as_deref(),
        }
    }
}

/// A message whose place in the chat is written, on its way to the App.
struct Opened {
    /// Set while plugins' hooks hold it.
    held: Option<oneshot::Receiver<()>>,
    /// It joined the turn that was running, and opened none.
    joined: bool,
}

/// One poisoning policy for every mutex that routes through this helper
/// (the store, the sync maps, the schedule's arming, the webhooks'
/// delivery memory): a poisoned lock means a panic escaped while it was
/// held, not that the data inside is unusable, so the guard is recovered
/// instead of lost. The sign-in relay's and the registry's locks keep
/// their own patterns, deliberately. Every store acquisition goes
/// through here: before this was shared, a single panic under the lock
/// would brick every store-backed route until restart while sync kept
/// mutating state the API could no longer read (sync has always
/// recovered this way; this is that policy, shared). A recovered lock
/// may hold half-finished state, which can surface as one bad answer,
/// the better side of the trade against a dead API.
pub(crate) fn lock_recovering<T>(m: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A new chat made from the messages of one a teammate shares.
pub(crate) struct SharedStart {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub fast: bool,
    pub executor: Option<openremote_core::DeviceId>,
    pub title: Option<String>,
    pub messages: Vec<openremote_core::ChatMessage>,
    /// Said under the messages: whose chat they are from.
    pub note: String,
}

/// Configuration options for creating a Bot-bound session (local or synced).
pub struct BotSessionOptions {
    pub harness: String,
    pub workspace: Option<std::path::PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub fast: bool,
    pub executor: Option<openremote_core::DeviceId>,
    pub endpoint_id: Option<String>,
    pub app_account_id: Option<String>,
    pub bot_id: String,
    pub participant_bot_ids: Vec<String>,
    pub brief_mode: Option<String>,
    /// What started the chat when no person did (see `Session::started_by`).
    pub started_by: Option<String>,
    pub title: Option<String>,
}

/// What started a chat when no person did, as its record keeps it (see
/// `Session::started_by`).
struct StartedBy {
    what: String,
    rule: Option<RuleId>,
}

impl Supervisor {
    /// Build the supervisor over an opened store and a probed registry.
    /// The registry is injected so tests can point harnesses at fixture
    /// agents; production passes `HarnessRegistry::probe(&HashMap::new())`.
    pub fn new(store: Arc<StdMutex<Store>>, registry: HarnessRegistry) -> Arc<Self> {
        let (this_machine, data_dir, blobs) = {
            let mut guard = lock_recovering(&store);
            (
                guard.ensure_this_machine(),
                guard.dir().to_path_buf(),
                guard.blobs(),
            )
        };
        let receipts = crate::receipts::ReceiptStore::open(
            data_dir.join("receipts.wal"),
            crate::receipts::ReceiptPolicy::default(),
        )
        .expect("receipt WAL opens");
        let ledger = Arc::new(Ledger::new(Arc::clone(&store)));
        let supervisor = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            store,
            sessions: AsyncMutex::new(HashMap::new()),
            events: broadcast::channel(1024).0,
            recap: StdMutex::new(crate::features::recap::LocalRecap::new(&data_dir)),
            registry: StdRwLock::new(registry),
            checking: tokio::sync::watch::Sender::new(false),
            check_tickets: AtomicU64::new(0),
            app_look: StdMutex::default(),
            check_wanted: StdMutex::new(None),
            evicted: StdMutex::new(Vec::new()),
            check_task: StdMutex::new(None),
            signins: StdMutex::new(HashMap::new()),
            app_accounts: crate::app_accounts::Stores::open(&data_dir),
            usage_cache: AsyncMutex::new(None),
            last_limits: StdMutex::new(HashMap::new()),
            codex_renewal: AsyncMutex::new(()),
            app_signins: StdMutex::new(HashMap::new()),
            account_mutations: StdMutex::new(()),
            account_gates: Default::default(),
            installing: StdMutex::new(HashSet::new()),
            updating: StdMutex::new(HashSet::new()),
            app_updates: StdMutex::new(crate::app_updates::AppUpdateCache::default()),
            fired: StdMutex::new(HashMap::new()),
            webhooks: StdMutex::new(WebhookMemory::default()),
            stderr_ring: StdMutex::new(HashMap::new()),
            tasks: StdMutex::new(HashMap::new()),
            steer_next: StdMutex::new(HashMap::new()),
            starting: StdMutex::new(HashMap::new()),
            early: early::EarlyStarts::default(),
            this_machine,
            command_cache: Arc::new(StdMutex::new(HashMap::new())),
            commands_rev: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            plugins_rev: std::sync::atomic::AtomicU64::new(1),
            outside: std::sync::OnceLock::new(),
            continuing: AsyncMutex::new(()),
            command_watch: std::sync::OnceLock::new(),
            listed_commands: StdMutex::new(HashMap::new()),
            controls: std::sync::OnceLock::new(),
            ledger,
            turn_hooks: Default::default(),
            far_machines: Default::default(),
            gateway: Default::default(),
            sharing: Default::default(),
            turn_listener: Default::default(),
            limits: Default::default(),
            leaving: AtomicBool::new(false),
            sending_on: Default::default(),
            replaced: Default::default(),
            shown: Default::default(),
            continued: Default::default(),
            plugin_changed: std::sync::OnceLock::new(),
            team: team::Team::open(&data_dir),
            suggestions: suggestions::Suggestions::open(&data_dir),
            titles: Default::default(),
            receipts: StdMutex::new(receipts),
            repo_snapshot_locks: StdMutex::new(HashMap::new()),
            snapshot_indexes: data_dir.join("snapshot-index"),
            acted: StdMutex::default(),
            pre_turn_reads: StdMutex::default(),
            lifecycle: std::sync::OnceLock::new(),
            workspace_rev: std::sync::atomic::AtomicU64::new(1),
            workspace_events: broadcast::channel(256).0,
            blobs,
        });
        if tokio::runtime::Handle::try_current().is_ok() {
            supervisor.spawn_presence_ticker(this_machine);
            supervisor.spawn_schedule_engine();
            supervisor.spawn_snapshot_pruner();
        }
        supervisor
    }

    /// Periodically prune expired shadow git snapshot refs
    /// (`refs/openremote/snapshots/...`) across known workspaces and projects.
    fn spawn_snapshot_pruner(self: &Arc<Self>) {
        let supervisor = Arc::clone(self);
        tokio::spawn(async move {
            // Delay the first pass so startup and short test runs stay quiet.
            tokio::time::sleep(Duration::from_secs(60)).await;
            let mut tick = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let kept = supervisor.snapshot_indexes.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let days = crate::snapshots::DEFAULT_MAX_AGE_DAYS;
                    crate::snapshots::prune_indexes(
                        &kept,
                        &std::env::temp_dir(),
                        Duration::from_secs(days * 24 * 60 * 60),
                    );
                })
                .await;
                let roots: Vec<std::path::PathBuf> = {
                    let mut seen = HashSet::new();
                    let mut out = Vec::new();
                    supervisor.with_store(|store| {
                        for session in store.sessions() {
                            if let Some(ws) = session.workspace.as_ref() {
                                if seen.insert(ws.clone()) {
                                    out.push(ws.clone());
                                }
                            }
                        }
                        for project in store.projects() {
                            for folder in &project.folders {
                                if seen.insert(folder.clone()) {
                                    out.push(folder.clone());
                                }
                            }
                        }
                    });
                    out
                };
                let mut pruned_git_roots = HashSet::new();
                for path in roots {
                    if !path.is_dir() {
                        continue;
                    }
                    let Some(place) = crate::git_place::place(&path) else {
                        continue;
                    };
                    let repo = std::path::PathBuf::from(&place.root);
                    let canonical = std::fs::canonicalize(&repo).unwrap_or(repo);
                    if !pruned_git_roots.insert(canonical.clone()) {
                        continue;
                    }
                    let _ = crate::snapshots::prune_old_snapshots(
                        &canonical,
                        crate::snapshots::DEFAULT_MAX_AGE_DAYS,
                    )
                    .await;
                }
            }
        });
    }

    /// The agent's own presence: mark this machine's half-hour slice while
    /// the daemon runs (the uptime band's truth).
    fn spawn_presence_ticker(self: &Arc<Self>, machine: MachineId) {
        let supervisor = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let _ = supervisor.with_store(|s| s.mark_present(&machine));
            }
        });
    }

    fn enrich_harnesses(&self, list: &mut [Harness]) {
        let updating = lock_recovering(&self.updating).clone();
        let cache = lock_recovering(&self.app_updates);
        let is_windows = crate::install::this_os() == crate::install::Os::Windows;
        for harness in list {
            let busy = updating.contains(&harness.id);
            cache.apply_to_harness(harness, busy, is_windows);
        }
    }

    pub fn harnesses(&self) -> Vec<Harness> {
        let mut list = self.registry.read().expect("registry lock").harnesses();
        self.with_store(|s| {
            for harness in &mut list {
                // The store remembers the on/off switch of the six built-in
                // harness plugins. A plugin-provided harness follows its own
                // plugin's record, which the registry probe already applied.
                if harness.plugin.is_none() {
                    harness.enabled = s.builtin_enabled(&harness.id);
                }
            }
        });
        self.enrich_harnesses(&mut list);
        self.suggestions.mark(&mut list);
        list
    }

    /// The models a harness advertises, in its own words, with the
    /// probe's failure kept apart from the answer: `Ok(None)` = the
    /// harness advertises nothing through us (a real answer; the slot
    /// stays reserved), `Ok(Some(list))` = the probe answered (an empty
    /// list is the harness advertising no models), `Err(Driver)` = the
    /// probe failed - transient, a later ask may find the CLI signed in
    /// and booted. The other errors name the harness itself: unknown, or
    /// known but not installed.
    pub async fn models(
        &self,
        harness: &str,
    ) -> Result<Option<Vec<openremote_harness::ModelDescriptor>>, SupervisorError> {
        self.app_confirmed(harness).await;
        let backend = {
            let registry = self.registry.read().expect("registry lock");
            if !registry.harnesses().iter().any(|h| h.id == harness) {
                return Err(SupervisorError::Harness(format!(
                    "harness '{harness}' is not known"
                )));
            }
            registry.backend(harness).cloned()
        };
        // A harness that resolved nowhere (not installed) never got a
        // probe to fail: its answer is its own error, not a catalog.
        let Some(backend) = backend else {
            return Err(SupervisorError::Harness(format!(
                "'{harness}' is not installed on this machine"
            )));
        };
        backend.models().await.map_err(SupervisorError::Driver)
    }

    /// A clone of the harness's backend - never a borrowed guard, so
    /// nothing holds the registry across an await.
    fn backend(&self, id: &str) -> Option<Backend> {
        self.registry
            .read()
            .expect("registry lock")
            .backend(id)
            .cloned()
    }

    /// The version the last probe of this harness found; starts nothing.
    pub(crate) fn harness_version(&self, id: &str) -> Option<String> {
        self.registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .find(|h| h.id == id)?
            .version
    }

    /// Whether the harness slot is fixture-backed (e2e injection) - its
    /// config reads stay with the machine's real harnesses.
    fn is_fixture(&self, id: &str) -> bool {
        self.registry.read().expect("registry lock").is_fixture(id)
    }

    /// Syncs a private chat to the user's other devices: it keeps running
    /// here, now as a synced chat, and every device copies it whole. A plan
    /// account or model connection stays on the executor like any other.
    pub fn sync_session(
        &self,
        id: &SessionId,
        me: openremote_core::DeviceId,
    ) -> Result<Session, SupervisorError> {
        let mut session = self.session(id)?;
        match session.executor {
            Some(runner) if runner == me => {
                self.sync_workers_of(id, me)?;
                return Ok(session);
            }
            Some(_) => {
                return Err(SupervisorError::Conflict(
                    "this chat runs on another device".into(),
                ));
            }
            None => {}
        }
        session.executor = Some(me);
        self.emit_all(id, vec![EventPayload::SessionUpdated { session }])?;
        self.sync_workers_of(id, me)?;
        self.session(id)
    }

    /// A synced chat's workers sync with it, including those it started before.
    fn sync_workers_of(
        &self,
        lead: &SessionId,
        me: openremote_core::DeviceId,
    ) -> Result<(), SupervisorError> {
        for mut worker in self.chats_under(lead) {
            if worker.executor.is_some() {
                continue;
            }
            worker.executor = Some(me);
            let id = worker.id;
            self.emit_all(&id, vec![EventPayload::SessionUpdated { session: worker }])?;
        }
        Ok(())
    }

    /// Tells live listeners about an event that arrived from another
    /// device (a copy of a chat running there).
    pub fn announce(&self, raw: String) {
        let _ = self.events.send(raw);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.events.subscribe()
    }

    pub(crate) fn with_store<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        let mut guard = lock_recovering(&self.store);
        f(&mut guard)
    }

    /// A copy of a chat that runs on another device is only ever read here:
    /// acting on it (above all, resuming it) would start a second runner.
    fn ensure_here(&self, id: &SessionId) -> Result<(), SupervisorError> {
        let (here, moved) = self
            .with_store(|s| {
                s.session(id)
                    .map(|session| (s.executes_here(session), session.moved_to.is_some()))
            })
            .map_err(store_error)?;
        if !here {
            return Err(SupervisorError::Conflict(
                "this chat runs on another device".into(),
            ));
        }
        if moved {
            return Err(SupervisorError::Conflict(
                "This chat moved to another machine. Go on there, or choose to continue it here."
                    .into(),
            ));
        }
        Ok(())
    }

    /// Attach the shared [`crate::lifecycle::LifecycleTracker`] so session
    /// spawns, turn activity, and stops keep process health accurate.
    pub fn set_lifecycle(&self, tracker: Arc<StdMutex<crate::lifecycle::LifecycleTracker>>) {
        let _ = self.lifecycle.set(tracker);
    }

    /// Current monotonic workspace revision number.
    pub fn workspace_rev(&self) -> u64 {
        self.workspace_rev.load(AtomicOrdering::Acquire)
    }

    /// Subscribe to workspace-level revision bumps (`GET /stream`).
    pub fn subscribe_workspace(&self) -> broadcast::Receiver<u64> {
        self.workspace_events.subscribe()
    }

    /// Advance the workspace revision and notify connected `/stream` clients.
    pub fn bump_workspace_rev(&self) -> u64 {
        let next = self.workspace_rev.fetch_add(1, AtomicOrdering::AcqRel) + 1;
        let _ = self.workspace_events.send(next);
        next
    }

    fn sync_lifecycle_events(&self, id: &SessionId, events: &[Event]) {
        let Some(tracker_lock) = self.lifecycle.get() else {
            return;
        };
        let mut tracker = lock_recovering(tracker_lock);
        for event in events {
            let now = event.at.unwrap_or_else(now_ms);
            match &event.payload {
                EventPayload::SessionCreated { session } => {
                    if session.status.is_alive() {
                        tracker.register_running(
                            session.id,
                            &session.harness,
                            session.harness_session_ref.clone(),
                            now,
                        );
                    }
                }
                EventPayload::SessionUpdated { session } => {
                    tracker.set_resume_id(session.id, session.harness_session_ref.clone());
                    tracker.record_activity(session.id, now);
                }
                EventPayload::SessionStatusChanged { status, .. } => match status {
                    SessionStatus::Starting | SessionStatus::Idle => {
                        if !tracker.set_busy(*id, false, now) {
                            if let Ok(sess) = self.session(id) {
                                tracker.register_running(
                                    *id,
                                    &sess.harness,
                                    sess.harness_session_ref,
                                    now,
                                );
                            }
                        }
                    }
                    SessionStatus::Working | SessionStatus::Waiting => {
                        if !tracker.set_busy(*id, true, now) {
                            if let Ok(sess) = self.session(id) {
                                tracker.register_running(
                                    *id,
                                    &sess.harness,
                                    sess.harness_session_ref,
                                    now,
                                );
                                tracker.set_busy(*id, true, now);
                            }
                        }
                    }
                    SessionStatus::Stopped | SessionStatus::Failed => {
                        let is_sleeping = tracker
                            .get(*id)
                            .is_some_and(|a| a.state == crate::lifecycle::SleepState::Sleeping);
                        if !is_sleeping {
                            tracker.remove(*id);
                        }
                    }
                },
                EventPayload::TurnStarted { .. } => {
                    tracker.set_busy(*id, true, now);
                }
                EventPayload::TurnCompleted { .. } => {
                    tracker.set_busy(*id, false, now);
                }
                // An offer to the user keeps no chat awake.
                EventPayload::PromptSuggested { .. } => {}
                _ => {
                    tracker.record_activity(*id, now);
                }
            }
        }
    }

    /// Append a sequence of events atomically (one store lock) and nudge
    /// the live listeners.
    fn emit_all(
        &self,
        id: &SessionId,
        payloads: Vec<EventPayload>,
    ) -> Result<Vec<Event>, SupervisorError> {
        let events = self.with_store(|s| s.append_batch(*id, payloads))?;
        self.publish_batch(id, &events);
        Ok(events)
    }

    /// A chat's stored events, for the hooks told of its turns.
    pub(crate) fn turn_events(&self, id: &SessionId) -> Vec<Event> {
        self.with_store(|s| s.events_after(id, None).unwrap_or_default())
    }

    /// Whether the chat's agent has ever said something. Some Apps give their
    /// words only as fragments.
    fn has_reply(&self, id: &SessionId) -> bool {
        self.turn_events(id)
            .iter()
            .any(|event| match &event.payload {
                EventPayload::MessageAdded { message } => {
                    message.role == openremote_core::MessageRole::Assistant
                }
                EventPayload::MessageDelta { .. } => true,
                _ => false,
            })
    }

    fn publish_batch(&self, id: &SessionId, events: &[Event]) {
        crate::features::recap::record(self, id, events);
        self.note_tasks(id, events);
        if let Some(listener) = self.turn_listener.get() {
            for event in events {
                if let EventPayload::TurnCompleted { coarse, .. } = &event.payload {
                    listener(*id, *coarse);
                }
            }
        }
        if let Some(hooks) = self.turn_hooks.get() {
            for event in events {
                if let EventPayload::TurnCompleted { turn, coarse, .. } = &event.payload {
                    let continued = lock_recovering(&self.continued).remove(&(*id, *turn));
                    self.replaced.forget(id);
                    hooks.ended(*id, *turn, *coarse, continued);
                }
            }
        }
        let mut structural = false;
        for event in events {
            if !matches!(
                event.payload,
                EventPayload::MessageDelta { .. }
                    | EventPayload::ReasoningDelta { .. }
                    | EventPayload::ThinkingTokens { .. }
                    | EventPayload::PromptSuggested { .. }
            ) {
                structural = true;
            }
            let _ = self
                .events
                .send(serde_json::to_string(event).unwrap_or_default());
        }
        self.sync_lifecycle_events(id, events);
        if structural {
            self.bump_workspace_rev();
        }
    }

    pub fn sessions(&self) -> Vec<Session> {
        self.with_store(|s| s.sessions().into_iter().cloned().collect())
    }

    /// Whether a chat works on this computer. One that waits for its user can
    /// go on waiting while the computer sleeps.
    pub(crate) async fn works_here(&self) -> bool {
        let running: Vec<_> = self.sessions.lock().await.keys().copied().collect();
        running.iter().any(|id| {
            self.session(id)
                .is_ok_and(|session| session.status == SessionStatus::Working)
        })
    }

    pub(crate) fn session_index(&self) -> Vec<attention::SessionIndexRow> {
        self.with_store(|store| attention::session_index(store))
    }

    pub fn session(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.with_store(|s| s.session(id).cloned())
            .map_err(|e| SupervisorError::NotFound(e.to_string()))
    }

    pub fn decisions(&self, id: &SessionId) -> Vec<Decision> {
        self.with_store(|s| s.decisions(id).into_iter().cloned().collect())
    }

    pub fn decision(&self, id: &DecisionId) -> Result<Decision, SupervisorError> {
        self.with_store(|s| s.decision(id).cloned())
            .map_err(|e| SupervisorError::NotFound(e.to_string()))
    }

    fn require_no_question(&self, id: &SessionId) -> Result<(), SupervisorError> {
        if self.session(id)?.status.is_alive()
            && self.with_store(|store| {
                store.decisions(id).iter().any(|decision| {
                    // A subagent's question holds up only the subagent.
                    decision.blocks_turn()
                        && !decision.from_subagent()
                        && decision.kind == openremote_core::DecisionKind::Question
                })
            })
        {
            return Err(SupervisorError::Conflict(
                "The App is waiting for an answer. Dismiss the question to send now, or queue the message.".into(),
            ));
        }
        Ok(())
    }

    pub fn receipt(&self, request_id: &str) -> Option<Receipt> {
        let now = openremote_core::now_ms();
        if let Some(entry) = lock_recovering(&self.receipts).get_active(request_id, now) {
            return Some(entry.receipt.clone());
        }
        // Fall back to legacy receipts stored in `state.json` before WAL adoption.
        self.with_store(|s| s.receipt(request_id).cloned())
    }

    /// Record a receipt in the fsynced receipt WAL; `false` means the request
    /// was already seen and the stored outcome stands (never re-execute).
    pub fn record_receipt(&self, receipt: Receipt) -> bool {
        let now = openremote_core::now_ms();
        let mut wal = lock_recovering(&self.receipts);
        if wal.get_active(&receipt.request_id, now).is_none() {
            if let Some(legacy) = self.with_store(|s| s.receipt(&receipt.request_id).cloned()) {
                let progressable = legacy.status == openremote_core::ReceiptStatus::Accepted
                    && receipt.status != openremote_core::ReceiptStatus::Accepted;
                if !progressable {
                    return false;
                }
            }
        }
        wal.upsert_receipt(receipt, crate::receipts::MutationKind::Other, now)
            .unwrap_or(false)
    }

    /// Atomically check `request_id` for dedup/conflict and fsync an `Accepted`
    /// entry to `receipts.wal` before running a mutation.
    pub fn begin_receipt(
        &self,
        request_id: &str,
        kind: crate::receipts::MutationKind,
        session_id: Option<SessionId>,
        payload_hash: Option<String>,
    ) -> Result<crate::receipts::ReceiptOutcome, crate::receipts::ReceiptError> {
        let now = openremote_core::now_ms();
        let mut wal = lock_recovering(&self.receipts);
        if wal.get_active(request_id, now).is_none() {
            if let Some(legacy) = self.with_store(|s| s.receipt(request_id).cloned()) {
                return Ok(crate::receipts::ReceiptOutcome::Duplicate(
                    crate::receipts::ReceiptEntry {
                        created_at: legacy.updated_at,
                        receipt: legacy,
                        kind,
                        payload_hash: None,
                    },
                ));
            }
        }
        wal.begin(request_id, kind, session_id, payload_hash, now)
    }

    /// Mark an accepted receipt `Completed` in `receipts.wal`.
    pub fn complete_receipt(
        &self,
        request_id: &str,
        result: Option<serde_json::Value>,
    ) -> Option<Receipt> {
        let now = openremote_core::now_ms();
        lock_recovering(&self.receipts)
            .complete(request_id, result, now)
            .ok()
            .map(|entry| entry.receipt)
    }

    /// Mark an accepted receipt `Failed` in `receipts.wal`.
    pub fn fail_receipt(&self, request_id: &str, err: impl Into<String>) -> Option<Receipt> {
        let now = openremote_core::now_ms();
        lock_recovering(&self.receipts)
            .fail(request_id, err, now)
            .ok()
            .map(|entry| entry.receipt)
    }

    /// Receipts still in `Accepted` (in-flight or interrupted across restart).
    pub fn uncertain_receipts(&self) -> Vec<crate::receipts::ReceiptEntry> {
        lock_recovering(&self.receipts)
            .uncertain_entries()
            .into_iter()
            .cloned()
            .collect()
    }

    /// Look up the session a pending or stored decision belongs to.
    pub fn decision_session(&self, decision_id: &DecisionId) -> Option<SessionId> {
        self.with_store(|s| s.decision(decision_id).ok().map(|d| d.session_id))
    }

    // ---- machines ----

    /// Every machine as the console sees it: what's really on it, what
    /// runs there, and - for this machine - what could be installed.
    pub fn machines(&self) -> Vec<MachineView> {
        let (harnesses, node_ready) = self.inventory();
        let installing = lock_recovering(&self.installing).clone();
        self.with_store(|s| {
            s.machines()
                .iter()
                .map(|machine| machine_view(s, &harnesses, node_ready, machine, &installing))
                .collect()
        })
    }

    pub fn machine(&self, id: &MachineId) -> Result<MachineView, SupervisorError> {
        let (harnesses, node_ready) = self.inventory();
        let installing = lock_recovering(&self.installing).clone();
        self.with_store(|s| {
            s.machine(id)
                .map(|m| machine_view(s, &harnesses, node_ready, m, &installing))
        })
        .map_err(store_error)
    }

    /// The probed harnesses (enriched with update status) and whether pi's
    /// runtime is here.
    fn inventory(&self) -> (Vec<Harness>, bool) {
        let node_ready = self.registry.read().expect("registry lock").node_ready();
        (self.harnesses(), node_ready)
    }

    /// Add a machine: it lands `waiting` - it comes online when its agent
    /// checks in (the next machines pass), never from this call.
    pub fn create_machine(&self, name: &str, platform: &str) -> Result<Machine, SupervisorError> {
        self.with_store(|s| s.create_machine(name, platform))
            .map_err(store_error)
    }

    pub fn remove_machine(&self, id: &MachineId) -> Result<(), SupervisorError> {
        self.with_store(|s| s.remove_machine(id))
            .map_err(store_error)
    }

    /// Install a harness on this machine: run its owner's installer,
    /// re-probe with the same overrides, and hand back the machine's
    /// refreshed view. The receipt carries the long wait - installers run
    /// minutes. `with_runtime` is the human's go-ahead to set up pi's
    /// Node.js first.
    pub async fn install_harness(
        &self,
        machine_id: &MachineId,
        harness_id: &str,
        with_runtime: bool,
    ) -> Result<MachineView, SupervisorError> {
        let machine = self
            .with_store(|s| s.machine(machine_id).cloned())
            .map_err(store_error)?;
        if !machine.this_machine {
            return Err(SupervisorError::Conflict(format!(
                "{} has not checked in yet",
                machine.name
            )));
        }
        if !lock_recovering(&self.installing).insert(harness_id.to_string()) {
            return Err(SupervisorError::Conflict(
                "this App is already installing on this machine".into(),
            ));
        }
        struct InstallLease<'a>(&'a StdMutex<HashSet<String>>, &'a str);
        impl Drop for InstallLease<'_> {
            fn drop(&mut self) {
                lock_recovering(self.0).remove(self.1);
            }
        }
        let _lease = InstallLease(&self.installing, harness_id);
        self.app_needed(harness_id).await?;
        if harness_id == "pi" {
            self.app_confirmed(crate::app_checks::NODE).await;
        }
        let entry = self
            .registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .find(|h| h.id == harness_id);
        let Some(entry) = entry else {
            return Err(SupervisorError::Harness(format!(
                "harness '{harness_id}' is not known"
            )));
        };
        if entry.available {
            return Err(SupervisorError::Conflict(format!(
                "'{harness_id}' is already installed on {}",
                machine.name
            )));
        }

        let options = crate::install::InstallOptions {
            with_runtime,
            node_ready: self.registry.read().expect("registry lock").node_ready(),
        };
        let output = crate::install::install(harness_id, options)
            .await
            .map_err(|failed| SupervisorError::Harness(format!("install failed: {failed}")))?;

        self.swap_in_fresh_registry().await;

        // An installer that exits cleanly but leaves nothing where this
        // harness is looked for is not an install - say so with its own
        // last words.
        let landed = self
            .registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .any(|h| h.id == harness_id && h.available);
        if !landed {
            return Err(SupervisorError::Harness(format!(
                "the installer finished, but {} wasn't found where OpenRemote looks for it:\n{output}",
                entry.name
            )));
        }

        self.machine(machine_id)
    }

    /// Query upstream release metadata for installed, non-fixture built-in Apps
    /// and cache the latest stable versions on this machine.
    pub async fn check_app_updates(&self, force: bool) -> (Option<i64>, Vec<Harness>) {
        let now = crate::app_updates::checked_now_ms();
        let target_ids: Vec<String> = {
            let registry = self.registry.read().expect("registry lock");
            registry
                .harnesses()
                .into_iter()
                .filter(|h| {
                    h.available
                        && h.plugin.is_none()
                        && crate::app_updates::is_builtin(&h.id)
                        && !registry.is_fixture(&h.id)
                })
                .map(|h| h.id)
                .collect()
        };
        if target_ids.is_empty() {
            let mut cache = lock_recovering(&self.app_updates);
            if force || cache.checked_at_ms.is_none() {
                cache.checked_at_ms = Some(now);
            }
            let at = cache.checked_at_ms;
            drop(cache);
            return (at, self.harnesses());
        }
        {
            let mut cache = lock_recovering(&self.app_updates);
            if cache.checking || (!force && cache.is_fresh(now)) {
                let at = cache.checked_at_ms;
                drop(cache);
                return (at, self.harnesses());
            }
            cache.checking = true;
        }
        struct CheckLease<'a>(&'a StdMutex<crate::app_updates::AppUpdateCache>);
        impl Drop for CheckLease<'_> {
            fn drop(&mut self) {
                lock_recovering(self.0).checking = false;
            }
        }
        let _lease = CheckLease(&self.app_updates);

        let fetched = crate::app_updates::fetch_latest_versions(&target_ids).await;
        let checked_at = crate::app_updates::checked_now_ms();
        {
            let mut cache = lock_recovering(&self.app_updates);
            for (id, version) in fetched {
                cache.latest.insert(id, version);
            }
            cache.checked_at_ms = Some(checked_at);
        }
        self.bump_workspace_rev();
        (Some(checked_at), self.harnesses())
    }

    /// Update an installed built-in App via its owner's update command, then
    /// re-probe the registry and return the updated machine view.
    pub async fn update_harness(
        &self,
        machine_id: &MachineId,
        harness_id: &str,
    ) -> Result<MachineView, SupervisorError> {
        let machine = self
            .with_store(|s| s.machine(machine_id).cloned())
            .map_err(store_error)?;
        if !machine.this_machine {
            return Err(SupervisorError::Conflict(format!(
                "{} has not checked in yet",
                machine.name
            )));
        }
        if lock_recovering(&self.installing).contains(harness_id) {
            return Err(SupervisorError::Conflict(
                "this App is currently installing on this machine".into(),
            ));
        }
        if !lock_recovering(&self.updating).insert(harness_id.to_string()) {
            return Err(SupervisorError::Conflict(
                "this App is already updating on this machine".into(),
            ));
        }
        struct UpdateLease<'a>(&'a StdMutex<HashSet<String>>, &'a str);
        impl Drop for UpdateLease<'_> {
            fn drop(&mut self) {
                lock_recovering(self.0).remove(self.1);
            }
        }
        let _lease = UpdateLease(&self.updating, harness_id);
        self.app_needed(harness_id).await?;

        let target = {
            let registry = self.registry.read().expect("registry lock");
            let entry = registry
                .harnesses()
                .into_iter()
                .find(|h| h.id == harness_id)
                .ok_or_else(|| {
                    SupervisorError::Harness(format!("harness '{harness_id}' is not known"))
                })?;
            if !entry.available {
                return Err(SupervisorError::Conflict(format!(
                    "'{harness_id}' is not installed on {}",
                    machine.name
                )));
            }
            let backend = registry.backend(harness_id).ok_or_else(|| {
                SupervisorError::Harness(format!("'{harness_id}' is not available to the daemon"))
            })?;
            match backend {
                Backend::Claude(res)
                | Backend::Codex(res)
                | Backend::Grok(res)
                | Backend::Pi(res)
                | Backend::Opencode(res)
                | Backend::Agy(res)
                | Backend::Muse(res) => crate::app_updates::UpdateTarget::Resolution(res.clone()),
                Backend::Acp(acp) if acp.config.id == crate::kilo::ID => {
                    crate::app_updates::UpdateTarget::Resolution(acp.resolution.clone())
                }
                Backend::Freehand(fh) => crate::app_updates::UpdateTarget::Freehand(fh.clone()),
                Backend::Plugin(_) | Backend::Acp(_) => {
                    return Err(SupervisorError::Conflict(format!(
                        "'{harness_id}' does not support automatic updates"
                    )));
                }
            }
        };

        let _output = crate::app_updates::run_update(harness_id, &target)
            .await
            .map_err(|failed| SupervisorError::Harness(format!("update failed: {failed}")))?;

        self.swap_in_fresh_registry().await;
        self.bump_workspace_rev();
        self.machine(machine_id)
    }

    /// Run the harness's own login command, relayed. The console streams
    /// the CLI's own words and feeds the human's answers through; when
    /// the CLI exits, the registry is re-probed so the sign-in fact comes
    /// from the harness's own status words. The returned view is the
    /// first beat of the relay.
    pub async fn start_sign_in(
        self: &Arc<Self>,
        harness_id: &str,
        method: Option<crate::signin::CodexSignInMethod>,
        request_id: &str,
    ) -> Result<crate::signin::SignInView, SupervisorError> {
        if !crate::signin::login_supported(harness_id) {
            return Err(SupervisorError::Harness(format!(
                "'{harness_id}' signs in through its own setup - no login command to relay"
            )));
        }
        self.app_needed(harness_id).await?;
        enum SignInKind {
            Pi,
            Freehand(crate::freehand::FreehandTarget),
            Muse(openremote_harness::Resolution),
            Cli(openremote_harness::Resolution),
        }

        let kind = {
            let registry = self.registry.read().expect("registry lock");
            let entry = registry
                .harnesses()
                .into_iter()
                .find(|h| h.id == harness_id)
                .ok_or_else(|| {
                    SupervisorError::Harness(format!("harness '{harness_id}' is not known"))
                })?;
            if !entry.available {
                return Err(SupervisorError::Harness(format!(
                    "'{harness_id}' is not installed on this machine"
                )));
            }
            if registry.is_fixture(harness_id) {
                return Err(SupervisorError::Harness(format!(
                    "'{harness_id}' has no login command to relay"
                )));
            }
            let backend = registry.backend(harness_id).ok_or_else(|| {
                SupervisorError::Harness(format!("'{harness_id}' is not available to the daemon"))
            })?;
            match backend {
                crate::registry::Backend::Pi(_) => SignInKind::Pi,
                crate::registry::Backend::Freehand(target) => SignInKind::Freehand(target.clone()),
                crate::registry::Backend::Muse(resolution) => SignInKind::Muse(resolution.clone()),
                _ => SignInKind::Cli(backend_resolution(backend).cloned().ok_or_else(|| {
                    SupervisorError::Harness(format!(
                        "'{harness_id}' signs in through its own setup, in a terminal"
                    ))
                })?),
            }
        };
        // A settled relay makes room for the fresh one: the old run's view
        // stays answerable (the console may still be showing its last
        // beat), but the new run replaces it in the map.
        if method.is_none()
            && self
                .sign_in_view(harness_id)
                .is_some_and(|view| view.running)
        {
            return Err(SupervisorError::Conflict(format!(
                "a sign-in for '{harness_id}' is already in progress"
            )));
        }

        if matches!(kind, SignInKind::Pi) {
            {
                let _mutation = lock_recovering(&self.account_mutations);
                self.callback_port_free("pi")?;
            }
            let supervisor = Arc::clone(self);
            let run = crate::signin::spawn_pi_chatgpt_login(move || async move {
                supervisor.swap_in_fresh_registry().await;
            })
            .await
            .map_err(SupervisorError::Harness)?;
            self.signins
                .lock()
                .expect("signin lock")
                .insert(harness_id.to_string(), std::sync::Arc::clone(&run));
            return Ok(run.view());
        }

        if let SignInKind::Muse(resolution) = kind {
            let mut signins = lock_recovering(&self.signins);
            // Asked again under the lock, so two requests never both start one.
            if signins
                .get(harness_id)
                .is_some_and(|run| run.view().running)
            {
                return Err(SupervisorError::Conflict(format!(
                    "a sign-in for '{harness_id}' is already in progress"
                )));
            }
            let supervisor = Arc::clone(self);
            let run = crate::signin::spawn_muse_login(resolution, None, move |result| async move {
                if result.is_ok() {
                    supervisor.swap_in_fresh_registry().await;
                }
                result
            });
            signins.insert(harness_id.into(), Arc::clone(&run));
            return Ok(run.view());
        }

        let (run, mut child) = if let (Some(method), SignInKind::Cli(resolution)) = (method, &kind)
        {
            // The CLI's loopback server is shared by the machine and named
            // accounts. Device login may also try to bind it on fallback.
            let _mutation = lock_recovering(&self.account_mutations);
            if method == crate::signin::CodexSignInMethod::BrowserOauth {
                self.callback_port_free("codex")?;
            }
            let mut signins = lock_recovering(&self.signins);
            if let Some(view) = signins.get(harness_id).map(|run| run.view()) {
                if view.run_id.as_deref() == Some(request_id) {
                    return Ok(view);
                }
                if view.running {
                    return Err(SupervisorError::Conflict(format!(
                        "a sign-in for '{harness_id}' is already in progress"
                    )));
                }
            }
            if self.managed_sign_in_conflicts_with(method) {
                return Err(SupervisorError::Conflict(
                    "finish the other Codex sign-in on this machine before using browser sign-in"
                        .into(),
                ));
            }
            let (run, child) =
                crate::signin::spawn_codex_login(resolution, None, method, Some(request_id))
                    .map_err(SupervisorError::Harness)?;
            signins.insert(harness_id.into(), Arc::clone(&run));
            (run, child)
        } else {
            let (run, child) = match kind {
                SignInKind::Freehand(target) => crate::signin::spawn_freehand_login(&target)
                    .map_err(SupervisorError::Harness)?,
                SignInKind::Cli(resolution) => crate::signin::spawn_login(harness_id, &resolution)
                    .await
                    .map_err(SupervisorError::Harness)?,
                SignInKind::Pi | SignInKind::Muse(_) => unreachable!(),
            };
            self.signins
                .lock()
                .expect("signin lock")
                .insert(harness_id.to_string(), std::sync::Arc::clone(&run));
            (run, child)
        };

        // The reaper: the CLI's exit settles the relay, then the registry
        // re-probes so the sign-in fact is the harness's own status words.
        let supervisor = Arc::clone(self);
        let reaper_run = std::sync::Arc::clone(&run);
        tokio::spawn(async move {
            // The login runs until the CLI exits, the human stops it, or
            // the timeout trips. The stop signal stores its permit, so a
            // stop that lands before the reaper reaches its wait still
            // takes effect.
            let stop = reaper_run.stopped();
            // Codex's server outlives the sign-in it runs, so its answer
            // settles this one, not its exit.
            let in_browser = method == Some(crate::signin::CodexSignInMethod::BrowserOauth);
            let timeout = if method.is_some() {
                crate::signin::codex_timeout()
            } else {
                crate::signin::timeout()
            };
            tokio::select! {
                signed_in = reaper_run.codex_finished(), if in_browser => {
                    openremote_harness::kill_tree(&mut child).await;
                    if signed_in {
                        supervisor.swap_in_fresh_registry().await;
                    }
                    reaper_run.finish_managed(if signed_in {
                        Ok(())
                    } else {
                        Err(crate::signin::CodexSignInMethod::BrowserOauth.failure())
                    });
                }
                _ = reaper_run.device_fallback(), if method == Some(crate::signin::CodexSignInMethod::DeviceCode) => {
                    let _ = child.kill().await;
                    reaper_run.finish_managed(Err(crate::signin::CodexSignInMethod::DeviceCode.failure()));
                }
                status = child.wait(), if !in_browser => {
                    if let Some(method) = method {
                        let result = if status.is_ok_and(|status| status.success()) {
                            supervisor.swap_in_fresh_registry().await;
                            Ok(())
                        } else {
                            Err(method.failure())
                        };
                        reaper_run.finish_managed(result);
                        return;
                    }
                    let settled = match status {
                        Ok(status) => crate::signin::settle(&reaper_run, &status),
                        Err(err) => crate::signin::fail(&reaper_run, &err.to_string()),
                    };
                    if settled.ok {
                        supervisor.swap_in_fresh_registry().await;
                    }
                }
                _ = stop => {
                    openremote_harness::kill_tree(&mut child).await;
                    if method.is_some() {
                        reaper_run.finish_managed(Err("Sign-in cancelled.".into()));
                    } else {
                        crate::signin::fail(&reaper_run, "stopped");
                    }
                }
                _ = tokio::time::sleep(timeout) => {
                    let _ = child.kill().await;
                    if method.is_some() {
                        reaper_run.finish_managed(Err("Codex sign-in timed out. Try again.".into()));
                    } else {
                        crate::signin::fail(&reaper_run, "login timed out after ten minutes");
                    }
                }
            }
        });
        Ok(run.view())
    }

    /// The current beat of a harness's sign-in relay - `None` when none
    /// was ever started for it.
    pub fn sign_in_view(&self, harness_id: &str) -> Option<crate::signin::SignInView> {
        self.signins
            .lock()
            .expect("signin lock")
            .get(harness_id)
            .map(|run| run.view())
    }

    /// Feed one line to the harness's own login prompt (claude's pasted
    /// code). The words the CLI prints back arrive through the view. `here`
    /// is this machine's own console.
    pub async fn feed_sign_in(
        &self,
        harness_id: &str,
        line: &str,
        here: bool,
    ) -> Result<(), SupervisorError> {
        let run = self
            .signins
            .lock()
            .expect("signin lock")
            .get(harness_id)
            .cloned()
            .ok_or_else(|| {
                SupervisorError::Conflict(format!("no sign-in is running for '{harness_id}'"))
            })?;
        run.give(line, here)
            .await
            .map_err(SupervisorError::Conflict)
    }

    /// Stop a running sign-in relay - a human who abandoned the browser
    /// flow should not wait out the timeout to try again. Stopping a
    /// relay that already settled is a no-op, not an error.
    pub fn stop_sign_in(&self, harness_id: &str, allow_browser: bool, expected_run: Option<&str>) {
        if let Some(run) = self.signins.lock().expect("signin lock").get(harness_id) {
            let view = run.view();
            if view.visible_to(allow_browser)
                && expected_run.is_none_or(|id| view.run_id.as_deref() == Some(id))
            {
                run.stop();
            }
        }
    }

    pub fn freehand_target(&self) -> Option<crate::freehand::FreehandTarget> {
        let registry = self.registry.read().expect("registry lock");
        match registry.backend(crate::freehand::ID)? {
            crate::registry::Backend::Freehand(target) => Some(target.clone()),
            _ => None,
        }
    }

    pub fn opencode_resolution(&self) -> Option<openremote_harness::Resolution> {
        let registry = self.registry.read().expect("registry lock");
        match registry.backend("opencode")? {
            crate::registry::Backend::Opencode(res) => Some(res.clone()),
            _ => None,
        }
    }

    pub async fn refresh_registry(&self) {
        self.swap_in_fresh_registry().await;
    }

    /// The harness specs the installed plugins declare, read from their
    /// folders. Called at probe time and after any plugin change.
    fn plugin_harnesses(&self) -> Vec<crate::plugins::HarnessSpec> {
        self.with_store(|store| {
            let data_dir = store.dir().to_path_buf();
            crate::plugins::installed_harnesses(&data_dir, &store.installed_plugins())
        })
    }

    pub fn plugins_rev(&self) -> u64 {
        self.plugins_rev.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Plugins or catalogs changed with nobody asking.
    pub fn plugins_changed(&self) {
        self.plugins_rev
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.bump_workspace_rev();
    }

    /// Re-probe after a plugin changed what it provides. Called by the
    /// plugin routes; chats already running keep their driver process.
    pub async fn reprobe_harnesses(&self) {
        self.swap_in_fresh_registry().await;
        // A plugin came, went or switched: its commands with it.
        self.commands_changed();
    }

    /// The installed plugin's spec behind a harness id, when a plugin
    /// provides it. A catalog refresh runs the driver itself, so it needs
    /// the folder and the executable, which only the spec carries.
    pub fn plugin_spec(&self, id: &str) -> Option<crate::plugins::HarnessSpec> {
        match self.backend(id) {
            Some(Backend::Plugin(plugin)) => Some(plugin.spec),
            _ => None,
        }
    }

    /// Whether this harness's driver can change a setting on a running chat.
    /// Read from the probed row, which the plugin's manifest decided, so the
    /// session's own stored word never decides it.
    fn settings_are_live(&self, harness: &str) -> bool {
        self.registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .any(|row| row.id == harness && row.settings_live)
    }

    /// The live chats running a plugin's harnesses, by title. A plugin
    /// update or removal replaces the folder its driver runs from, and
    /// Windows will not rename or delete a folder holding a running image,
    /// so the caller refuses with these instead of a bare access error.
    pub async fn plugin_chats(&self, plugin_id: &str) -> Vec<String> {
        let harnesses: Vec<String> = self
            .registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .filter(|harness| harness.plugin.as_deref() == Some(plugin_id))
            .map(|harness| harness.id)
            .collect();
        if harnesses.is_empty() {
            return Vec::new();
        }
        let ids: Vec<SessionId> = self.sessions.lock().await.keys().cloned().collect();
        let mut chats = Vec::new();
        for id in ids {
            let Ok(session) = self.session(&id) else {
                continue;
            };
            if !harnesses.iter().any(|harness| harness == &session.harness) {
                continue;
            }
            if matches!(
                session.status,
                openremote_core::SessionStatus::Starting
                    | openremote_core::SessionStatus::Working
                    | openremote_core::SessionStatus::Waiting
                    | openremote_core::SessionStatus::Idle
            ) {
                let title = session.title.as_deref().map(str::trim);
                let title = title.filter(|t| !t.is_empty()).unwrap_or("Untitled chat");
                chats.push(title.to_string());
            }
        }
        chats.sort();
        chats
    }

    // ---- MCP servers ----

    pub fn mcp_server_entries(&self) -> Vec<McpServerEntry> {
        self.with_store(|s| s.mcp_servers().into_iter().cloned().collect())
    }

    /// Add an MCP server written by hand, on a machine that has checked
    /// in. The store dedups; the machine's reachability is ruled here.
    pub fn add_mcp_server(
        &self,
        machine_id: &MachineId,
        name: &str,
        detail: &str,
        command: &str,
        needs_key: bool,
        connection: Option<crate::mcp_bridge::Config>,
    ) -> Result<McpServerEntry, SupervisorError> {
        let machine = self
            .with_store(|s| s.machine(machine_id).cloned())
            .map_err(store_error)?;
        if machine.status != MachineStatus::Online {
            return Err(SupervisorError::Conflict(format!(
                "{} has not checked in yet",
                machine.name
            )));
        }
        let server = McpServerEntry {
            connection: connection.as_ref().map(|c| c.settings.clone()),
            id: format!("custom-{}@{}", uuid::Uuid::new_v4(), machine.id),
            catalog_id: None,
            name: name.to_string(),
            detail: detail.to_string(),
            command: command.to_string(),
            machine: machine.id,
            needs_key,
            has_key: false,
            enabled: true,
            created_at: now_ms(),
            updated_at: now_ms(),
        };
        let added = self.with_store(|s| {
            let saved = if let Some(config) = connection {
                if machine.id != self.this_machine {
                    return Err(SupervisorError::Conflict(
                        "Open Settings on the target machine to configure this server.".into(),
                    ));
                }
                Some(config.save(s, &server).map_err(SupervisorError::Conflict)?)
            } else {
                None
            };
            let result = s.add_mcp_server(server).map_err(store_error);
            if result.is_err() {
                for path in saved.into_iter().flatten() {
                    let _ = std::fs::remove_file(path);
                }
            }
            result
        })?;
        self.commands_changed();
        Ok(added)
    }

    /// Where `harness` keeps the state it would otherwise write into a
    /// chat's workspace: a folder of its own inside the data folder, which
    /// is this user's alone. The driver creates what it needs inside.
    fn harness_state_dir(&self, harness: &str) -> std::path::PathBuf {
        self.with_store(|s| s.dir().join("harness-state").join(harness))
    }

    /// Session identity and daemon discovery environment injected into every
    /// spawned harness process so `rma-cli` works seamlessly from any shell
    /// without passing bearer tokens on argv or env.
    fn session_env_for(&self, id: &SessionId, depth: u32) -> Vec<(String, String)> {
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let mut env = vec![
            ("RMA_CHAT_ID".to_string(), id.to_string()),
            ("OPENREMOTE_CHAT_ID".to_string(), id.to_string()),
            (
                "RMA_DATA_DIR".to_string(),
                data_dir.to_string_lossy().into_owned(),
            ),
            ("RMA_TEAM_DEPTH".to_string(), depth.to_string()),
        ];
        if let Some(controls) = self.controls.get() {
            env.push(("RMA_DAEMON_PORT".to_string(), controls.port.to_string()));
            if let Some(dir) = controls.exe.parent() {
                let sibling = dir.join(CLI_NAME);
                if sibling.is_file() {
                    env.push((
                        "RMA_CLI".to_string(),
                        sibling.to_string_lossy().into_owned(),
                    ));
                    // A chat's shell also finds `rma-cli` by name, which is
                    // how the team skill and a worker's brief spell it.
                    if let Some(path) =
                        path_with_cli(openremote_harness::paths::search_path().as_deref(), dir)
                    {
                        env.push(("PATH".to_string(), path));
                    }
                }
            }
        }
        env
    }

    /// Current RMA integration mode on this computer.
    pub fn integration_level(&self) -> openremote_core::IntegrationLevel {
        self.with_store(|s| s.integration_level())
    }

    /// Update and persist this computer's RMA integration mode.
    pub fn set_integration_level(
        &self,
        level: openremote_core::IntegrationLevel,
    ) -> Result<openremote_core::IntegrationLevel, SupervisorError> {
        let updated = self.with_store(|s| s.set_integration_level(level))?;
        self.commands_changed();
        Ok(updated)
    }

    /// What RMA adds to the chats on this computer.
    pub fn agent_context(&self) -> openremote_core::AgentContext {
        self.with_store(|s| s.agent_context())
    }

    /// Update and persist what RMA adds to the chats on this computer.
    pub fn set_agent_context(
        &self,
        value: openremote_core::AgentContext,
    ) -> Result<(), SupervisorError> {
        self.with_store(|s| s.set_agent_context(value))?;
        Ok(())
    }

    /// Whether this chat may set up a server over SSH now: the user turned it
    /// on, and it is a chat of theirs that runs here with RMA's tools. Asked
    /// at every step, so a chat that remembers how cannot go on once it is off.
    pub fn allows_server_setup(&self, id: &SessionId) -> bool {
        let chat = self.with_store(|s| {
            if !s.agent_context().add_servers || s.integration_level().is_direct() {
                return None;
            }
            let chat = s.session(id).ok()?;
            let own = chat.bot_id.is_none() && chat.parent.is_none() && s.executes_here(chat);
            own.then(|| chat.clone())
        });
        chat.is_some_and(|chat| !self.on_plan(&chat))
    }

    /// Whether to tell this chat how to set up a server: it may, and the
    /// command it is told of is the one that came with this RMA.
    pub fn offers_server_setup(&self, id: &SessionId) -> bool {
        self.allows_server_setup(id)
            && self
                .controls
                .get()
                .and_then(|controls| controls.exe.parent())
                .is_some_and(|dir| {
                    finds_our_cli(openremote_harness::paths::search_path().as_deref(), dir)
                })
    }

    /// The folders of the plugins a chat in `workspace` gets that claude
    /// can load - each has Claude's own plugin.json (the install writes one
    /// where Claude parts arrived without it). A chat in a project gets
    /// that project's plugins too, and no other project's.
    fn plugin_dirs(&self, workspace: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
        if self.integration_level().is_direct() {
            return Vec::new();
        }
        self.with_store(|s| {
            let data_dir = s.dir().to_path_buf();
            crate::plugin_runtime::scope::active(s, &data_dir, workspace)
                .into_iter()
                .map(|active| active.dir)
                .filter(|dir| dir.join(".claude-plugin").join("plugin.json").is_file())
                .collect()
        })
    }

    /// How the supervisor tells the plugin runtime that a plugin's folder
    /// changed under it (a command plugin made again): its program stops,
    /// and the next need starts the new one.
    pub fn set_plugin_changed(
        &self,
        changed: impl Fn(String) -> futures_util::future::BoxFuture<'static, ()> + Send + Sync + 'static,
    ) {
        let _ = self.plugin_changed.set(Box::new(changed));
    }

    /// Before a claude chat starts: each enabled plugin installed from a
    /// `command` source runs its approved command again, and a changed
    /// folder replaces the copy. A failure leaves the last copy; the
    /// answer is the notes the chat shows about it.
    async fn rerun_plugin_commands(&self, harness: &str) -> Vec<String> {
        if harness != "claude" || self.integration_level().is_direct() {
            return Vec::new();
        }
        if !self.with_store(|s| s.trust_policy().auto_rerun_plugin_commands) {
            return Vec::new();
        }
        let (data_dir, plugins) = self.with_store(|s| {
            let plugins: Vec<openremote_core::InstalledPlugin> = s
                .installed_plugins()
                .into_iter()
                .filter(|p| p.enabled && p.command.is_some())
                .cloned()
                .collect();
            (s.dir().to_path_buf(), plugins)
        });
        let mut notes = Vec::new();
        for plugin in plugins {
            // Its program stops before the folder is replaced.
            let id = plugin.id();
            let stop = async {
                if let Some(changed) = self.plugin_changed.get() {
                    changed(id).await;
                }
            };
            match crate::plugins::rerun_command(&data_dir, &plugin, stop).await {
                Ok(Some(hash)) => {
                    let mut updated = plugin.clone();
                    updated.resolved = Some(hash);
                    updated.updated_at = now_ms();
                    let _ = self.with_store(|s| s.put_installed_plugin(updated));
                    // The folder was replaced: a program still running the
                    // old copy stops, and the next need starts this one.
                    if let Some(changed) = self.plugin_changed.get() {
                        changed(plugin.id()).await;
                    }
                }
                Ok(None) => {}
                Err(e) => notes.push(format!(
                    "The plugin {}'s command failed ({e}); this chat has its last copy.",
                    plugin.id()
                )),
            }
        }
        notes
    }

    pub fn remove_mcp_server(&self, id: &str) -> Result<(), SupervisorError> {
        self.with_store(|s| {
            s.remove_mcp_server(id)?;
            let _ = std::fs::remove_file(crate::mcp_bridge::config_path(s.dir(), id));
            Ok(())
        })
        .map_err(store_error)?;
        self.commands_changed();
        Ok(())
    }

    pub fn set_mcp_server_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<McpServerEntry, SupervisorError> {
        let entry = self
            .with_store(|s| s.set_mcp_server_enabled(id, enabled))
            .map_err(store_error)?;
        self.commands_changed();
        Ok(entry)
    }

    pub fn acknowledge_mcp_server_key(&self, id: &str) -> Result<McpServerEntry, SupervisorError> {
        self.with_store(|s| s.acknowledge_mcp_server_key(id))
            .map_err(store_error)
    }

    /// The MCP servers a new session on this machine should start: every
    /// enabled plugin whose key (if it needs one) the machine has. A plugin
    /// still waiting on its key acknowledgment doesn't ride - starting it
    /// would just fail.
    fn mcp_servers(
        &self,
        workspace: Option<&std::path::Path>,
    ) -> Vec<openremote_harness::McpServer> {
        let machine = self.this_machine;
        self.with_store(|s| {
            let project = workspace.and_then(|w| crate::plugin_runtime::scope::project_of(s, w));
            s.mcp_servers()
                .iter()
                .filter(|p| p.machine == machine && p.state() == "running")
                .filter_map(|p| {
                    if let Some(config) = &p.connection {
                        if config.project.is_some() && config.project != project {
                            return None;
                        }
                        let path = crate::mcp_bridge::config_path(s.dir(), &p.id);
                        let exe = self
                            .controls
                            .get()
                            .map(|c| c.exe.clone())
                            .or_else(|| std::env::current_exe().ok())?;
                        return Some(openremote_harness::McpServer {
                            id: p.server_id(),
                            command: exe.to_string_lossy().into_owned(),
                            args: vec![
                                "mcp-bridge".into(),
                                path.to_string_lossy().into_owned(),
                                project
                                    .map(|id| id.to_string())
                                    .unwrap_or_else(|| "isolated".into()),
                            ],
                        });
                    }
                    let mut words = p.command.split_whitespace();
                    let command = words.next()?.to_string();
                    Some(openremote_harness::McpServer {
                        id: p.server_id(),
                        command,
                        args: words.map(String::from).collect(),
                    })
                })
                .collect()
        })
    }

    // ---- automations ----

    pub fn rules(&self) -> Vec<AutomationRule> {
        self.with_store(|s| s.rules().into_iter().cloned().collect())
    }

    /// Save a rule (create or edit - the id decides). The workspace must
    /// be real (the same bar POST /sessions holds); a webhook gets its
    /// own key generated on create, kept on edit.
    pub fn save_rule(
        &self,
        mut rule: AutomationRule,
        existing: Option<RuleId>,
        enabled: Option<bool>,
    ) -> Result<AutomationRule, SupervisorError> {
        if let Some(existing) = existing {
            rule.id = existing;
        } else {
            rule.id = RuleId::new();
            rule.created_at = now_ms();
        }
        if rule.name.trim().is_empty() || rule.task.trim().is_empty() {
            return Err(SupervisorError::Conflict(
                "a rule needs a name and a task".into(),
            ));
        }
        if !rule.workspace.is_absolute() || !rule.workspace.is_dir() {
            return Err(SupervisorError::Conflict(
                "the workspace must be an absolute path to an existing directory".into(),
            ));
        }
        // A newly chosen account must be here. One the rule already had may be
        // gone by now, which its next run says; the rule can still be edited.
        if let Some(account) = &rule.app_account_id {
            let kept = existing.is_some_and(|id| {
                self.with_store(|s| {
                    s.rule(&id).is_ok_and(|old| {
                        old.harness == rule.harness && old.app_account_id.as_ref() == Some(account)
                    })
                })
            });
            if !kept && rule.machine == self.this_machine {
                self.account_label(&rule.harness, account)?;
            }
        }
        if rule
            .quiet_minutes
            .is_some_and(|minutes| !(5..=openremote_core::RUN_LONGEST_MINUTES).contains(&minutes))
        {
            return Err(SupervisorError::Conflict(
                "a run can be quiet for 5 to 1440 minutes before it is stopped".into(),
            ));
        }
        match rule.trigger.kind {
            TriggerKind::Schedule => {
                match (
                    rule.trigger.time.as_deref(),
                    rule.trigger.every_minutes,
                    rule.trigger.once_at,
                    rule.trigger.cron.as_deref(),
                ) {
                    (Some(time), None, None, None) => {
                        rule.trigger.time = Some(validate_time(Some(time))?);
                    }
                    (None, Some(minutes), None, None) => {
                        if !(1..=1440).contains(&minutes) {
                            return Err(SupervisorError::Conflict(
                                "a schedule's interval is 1 to 1440 minutes".into(),
                            ));
                        }
                    }
                    (None, None, Some(at), None)
                        if chrono::DateTime::from_timestamp_millis(at).is_some() => {}
                    (None, None, None, Some(cron)) => {
                        rule.trigger.cron = Some(weekly_cron(cron)?);
                    }
                    _ => {
                        return Err(SupervisorError::Conflict(
                            "pick one schedule: a daily time, a time on chosen days, an interval, \
                             or a date and time"
                                .into(),
                        ));
                    }
                }
                rule.trigger.key = None;
            }
            TriggerKind::Webhook => {
                rule.trigger.time = None;
                rule.trigger.every_minutes = None;
                rule.trigger.once_at = None;
                rule.trigger.cron = None;
            }
        }
        self.with_store(|s| {
            let previous = existing.map(|id| s.rule(&id)).transpose()?;
            if let Some(old) = previous {
                rule.enabled = enabled.unwrap_or(old.enabled);
                rule.last_chat = old.last_chat;
                rule.last_run = old.last_run;
                rule.created_at = old.created_at;
                rule.runs.clone_from(&old.runs);
                rule.consecutive_failures = if rule.enabled && !old.enabled {
                    0
                } else {
                    old.consecutive_failures
                };
            }
            if let Some(at) = rule.trigger.once_at {
                if at <= now_ms() && previous.is_none_or(|old| old.trigger.once_at != Some(at)) {
                    return Err(openremote_core::store::StoreError::Conflict(
                        "pick a one-time schedule in the future".into(),
                    ));
                }
            }
            if rule.trigger.kind == TriggerKind::Webhook {
                // Only the daemon can set the key, and an edit keeps it.
                rule.trigger.key = previous
                    .and_then(|old| old.trigger.key.clone())
                    .or_else(|| Some(Uuid::new_v4().to_string()));
            }
            s.save_rule(rule)
        })
        .map_err(store_error)
    }

    pub fn remove_rule(&self, id: &RuleId) -> Result<(), SupervisorError> {
        self.with_store(|s| s.remove_rule(id))
            .map_err(store_error)?;
        // The rule is gone: its arming entry is garbage the clock would
        // otherwise carry for the daemon's lifetime - every rule the
        // account ever deleted, one map entry each.
        lock_recovering(&self.fired).remove(id);
        lock_recovering(&self.webhooks).forget_rule(id);
        Ok(())
    }

    // ---- projects ----

    pub fn projects(&self) -> Vec<Project> {
        self.with_store(|s| s.projects().into_iter().cloned().collect())
    }

    /// Register a project: its folders must be real (the same bar a chat's
    /// own create holds) and registered nowhere else. The folder's basename
    /// is the project's name - never stored, so the disk stays the only
    /// place it lives.
    pub fn save_project(
        &self,
        folders: Vec<std::path::PathBuf>,
    ) -> Result<Project, SupervisorError> {
        if folders.is_empty() {
            return Err(SupervisorError::Conflict("a project needs a folder".into()));
        }
        for folder in &folders {
            if !folder.is_absolute() || !folder.is_dir() {
                return Err(SupervisorError::Conflict(
                    "the folder must be an absolute path to an existing directory".into(),
                ));
            }
        }
        let project = Project {
            id: ProjectId::new(),
            folders,
            created_at: now_ms(),
            updated_at: now_ms(),
        };
        self.with_store(|s| s.save_project(project))
            .map_err(store_error)
    }

    pub fn remove_project(&self, id: &ProjectId) -> Result<(), SupervisorError> {
        self.with_store(|s| s.remove_project(id))
            .map_err(store_error)
    }

    pub fn set_rule_enabled(
        &self,
        id: &RuleId,
        enabled: bool,
    ) -> Result<AutomationRule, SupervisorError> {
        self.with_store(|s| {
            let mut rule = s.rule(id)?.clone();
            if enabled && !rule.enabled {
                rule.consecutive_failures = 0;
            }
            rule.enabled = enabled;
            s.save_rule(rule)
        })
        .map_err(store_error)
    }

    /// Run a rule now - the same path the clock and the webhook take: a
    /// chat opens on the rule's machine with the rule's task.
    pub async fn run_rule(self: &Arc<Self>, id: &RuleId) -> Result<Session, SupervisorError> {
        let rule = self
            .with_store(|s| s.rule(id).cloned())
            .map_err(store_error)?;
        if !rule.enabled {
            return Err(SupervisorError::Conflict("the rule is not enabled".into()));
        }
        self.fire_rule(&rule).await
    }

    /// A webhook arrived: the rule must be a webhook rule, enabled, and
    /// the request must carry the rule's own key. The delivery is then
    /// deduped on (rule id, digest of the raw body) and rate-limited per
    /// rule - the open route has no request_id contract to lean on, and
    /// an answered error is exactly what sends a sender retrying (each
    /// retry fired a fresh chat before this). A refused delivery
    /// answers through, not as an error: errors are for retries.
    pub async fn fire_webhook(
        self: &Arc<Self>,
        id: &RuleId,
        key: Option<&str>,
        raw_body: &[u8],
    ) -> Result<WebhookFire, SupervisorError> {
        let rule = self
            .with_store(|s| s.rule(id).cloned())
            .map_err(store_error)?;
        if rule.trigger.kind != TriggerKind::Webhook {
            return Err(SupervisorError::Conflict("that rule has no webhook".into()));
        }
        if !rule.enabled {
            return Err(SupervisorError::Conflict("the rule is not enabled".into()));
        }
        let expected = rule.trigger.key.clone().unwrap_or_default();
        if expected.is_empty() || !openremote_core::same_secret(key.unwrap_or_default(), &expected)
        {
            return Err(SupervisorError::Conflict(
                "the webhook key does not match".into(),
            ));
        }
        if rule_has_running(&rule) {
            return Ok(WebhookFire::Refused(RULE_ALREADY_RUNNING));
        }
        // The open route's idempotency key: the body the sender brought,
        // hashed. Reservations and refusals happen under the one lock, so
        // two deliveries racing cannot both pass.
        let digest = openremote_cloud::sha256(raw_body);
        let delivery = (rule.id, digest);
        {
            let mut webhooks = lock_recovering(&self.webhooks);
            webhooks.prune();
            if webhooks
                .deliveries
                .get(&delivery)
                .is_some_and(|fired| fired.elapsed() < WEBHOOK_DEDUP_WINDOW)
            {
                return Ok(WebhookFire::Refused(
                    "this delivery already fired - a retry changes nothing",
                ));
            }
            if webhooks
                .cooled
                .get(&rule.id)
                .is_some_and(|fired| fired.elapsed() < WEBHOOK_COOLDOWN)
            {
                return Ok(WebhookFire::Refused(
                    "the rule is cooling down - it fired just now",
                ));
            }
            // Reserve before firing, so a replay that lands while the
            // fire is still in flight is a refusal, not a race through
            // an empty slot.
            webhooks.deliveries.insert(delivery, Instant::now());
            webhooks.cooled.insert(rule.id, Instant::now());
        }
        // The reservation stands whatever the fire does: a failure past
        // the session's creation is the chat's first fact (the rule ran,
        // badly), and a retry storm must not multiply chats just because
        // the first fire failed. The window is the sender's own re-arming
        // - a genuine later delivery is a new one by then.
        match self.fire_rule(&rule).await {
            Ok(chat) => Ok(WebhookFire::Fired(Box::new(chat))),
            Err(SupervisorError::Conflict(message)) if message == RULE_ALREADY_RUNNING => {
                let mut webhooks = lock_recovering(&self.webhooks);
                webhooks.deliveries.remove(&delivery);
                webhooks.cooled.remove(&rule.id);
                Ok(WebhookFire::Refused(RULE_ALREADY_RUNNING))
            }
            Err(err) => Err(err),
        }
    }

    /// The one firing path: create the chat, deliver the task, record the
    /// run. A spawn that fails lands as the chat's first fact - the rule
    /// still ran.
    async fn fire_rule(
        self: &Arc<Self>,
        rule: &AutomationRule,
    ) -> Result<Session, SupervisorError> {
        // Rules run where the agent is online: today that is this machine
        // alone. A rule saved against a waiting machine refuses honestly
        // instead of quietly running here.
        if rule.machine != self.this_machine {
            let name = self
                .with_store(|s| s.machine(&rule.machine).map(|m| m.name.clone()))
                .ok()
                .unwrap_or_else(|| "that machine".to_string());
            return Err(SupervisorError::Conflict(format!(
                "'{name}' hasn't checked in - the rule waits until its agent is online"
            )));
        }
        let run_id = self
            .with_store(|s| s.begin_rule_run(&rule.id))
            .map_err(store_error)?;
        // A client losing its request must not leave a reserved run with
        // neither a chat nor an outcome. Dropping the join handle leaves
        // the launch running on the daemon.
        let supervisor = Arc::clone(self);
        let launch_rule = rule.clone();
        match tokio::spawn(async move { supervisor.launch_rule_run(&launch_rule, run_id).await })
            .await
        {
            Ok(result) => result,
            Err(err) => {
                let why = "the automation could not start";
                let _ = self.with_store(|s| s.fail_rule_run(&rule.id, run_id, why));
                eprintln!(
                    "automation {}: launch task ended unexpectedly: {err}",
                    rule.id
                );
                Err(SupervisorError::Conflict(
                    "the automation could not start".into(),
                ))
            }
        }
    }

    async fn launch_rule_run(
        self: &Arc<Self>,
        rule: &AutomationRule,
        run_id: Uuid,
    ) -> Result<Session, SupervisorError> {
        let result = async {
            let session = self
                .create_session_full(
                    &rule.harness,
                    Some(rule.workspace.clone()),
                    rule.model.clone(),
                    rule.effort.clone(),
                    rule.permission_mode.clone(),
                    false,
                    None,
                    None,
                    rule.app_account_id.clone(),
                    None,
                    Some(run_title(
                        &rule.name,
                        now_ms(),
                        openremote_bots::local_zone(),
                    )),
                    None,
                    Vec::new(),
                    None,
                    Some(StartedBy {
                        what: "automation".into(),
                        rule: Some(rule.id),
                    }),
                )
                .await?;
            self.with_store(|s| s.attach_rule_chat(&rule.id, run_id, session.id))
                .map_err(store_error)?;
            // The chat says why its App could not start, better than a
            // message to it would.
            if session.status == SessionStatus::Failed {
                if let Some(why) = &session.last_error {
                    return Err(SupervisorError::Conflict(why.clone()));
                }
            }
            self.prompt(&session.id, rule.task.trim()).await?;
            Ok(session)
        }
        .await;
        result.map_err(|err| {
            let account = rule.app_account_id.as_deref();
            let err = self.unattended_failure(&rule.harness, account, err);
            let why = err.to_string();
            if let Err(err) = self.with_store(|s| s.fail_rule_run(&rule.id, run_id, &why)) {
                eprintln!("automation {}: could not record failed run: {err}", rule.id);
            }
            err
        })
    }

    /// The clock: the rule's stored run anchors its interval and prevents
    /// a second run of the same day after a restart. In-memory arming also
    /// stops a rejected launch from retrying on every tick that minute.
    fn spawn_schedule_engine(self: &Arc<Self>) {
        let supervisor = Arc::clone(self);
        tokio::spawn(async move {
            let tick_ms = std::env::var("OPENREMOTE_SCHEDULE_TICK_MS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(30_000);
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(tick_ms));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_look = 0;
            let mut asleep = Vec::new();
            loop {
                tick.tick().await;
                let now_minute = current_local_minute();
                let now = now_ms();
                let since = Since { last_look, now };
                note_sleep(&mut asleep, last_look, now, tick_ms as i64);
                last_look = now;
                let zone = openremote_bots::local_zone();
                if let Err(e) = supervisor.with_store(|s| s.settle_rule_runs(now)) {
                    eprintln!("warning: automation runs: {e}");
                }
                supervisor.end_stuck_runs(now, &asleep);
                let due: Vec<AutomationRule> = supervisor
                    .with_store(|s| {
                        s.rules()
                            .into_iter()
                            .filter(|r| schedule_due(r, since, zone))
                            .cloned()
                            .collect::<Vec<AutomationRule>>()
                    })
                    .into_iter()
                    .filter(|rule| {
                        // Already armed for this minute: done for the day.
                        lock_recovering(&supervisor.fired)
                            .get(&rule.id)
                            .is_none_or(|m| m != &now_minute)
                    })
                    .collect();
                for rule in due {
                    lock_recovering(&supervisor.fired).insert(rule.id, now_minute.clone());
                    // An App that is slow to start holds up no other rule.
                    let supervisor = Arc::clone(&supervisor);
                    tokio::spawn(async move {
                        match supervisor.fire_rule(&rule).await {
                            Ok(session) => eprintln!(
                                "automation '{}': fired on the clock, chat {}",
                                rule.name, session.id
                            ),
                            Err(err) => eprintln!("automation '{}': fire failed: {err}", rule.name),
                        }
                    });
                }
                // A day turned: an arming entry from an earlier day can
                // never match again (the engine arms per day), so it is
                // garbage the moment the day changes.
                let today = now_minute.split(' ').next().unwrap_or_default();
                prune_fired(&mut lock_recovering(&supervisor.fired), today);
            }
        });
    }

    /// End the runs that take too long, so that the rule's next one can
    /// start. The run is recorded first: the stop would end it as interrupted.
    fn end_stuck_runs(self: &Arc<Self>, now: i64, asleep: &[(i64, i64)]) {
        for stuck in self.with_store(|s| s.stuck_rule_runs(now, asleep)) {
            if stuck.quiet.iter().any(|chat| self.waits_for_command(chat)) {
                continue;
            }
            let recorded = self.with_store(|s| s.fail_rule_run(&stuck.rule, stuck.run, &stuck.why));
            if let Err(e) = recorded {
                eprintln!("warning: automation {}: {e}", stuck.rule);
                continue;
            }
            let Some(chat) = stuck.chat else { continue };
            let _ = self.append_note(&chat, stuck.why);
            // One App that is slow to go holds up no other rule.
            let supervisor = Arc::clone(self);
            tokio::spawn(async move {
                if let Err(e) = supervisor.stop(&chat).await {
                    eprintln!("warning: automation chat {chat} did not stop: {e}");
                }
            });
        }
    }

    /// Drop a chat whose App never started and in which nothing was said.
    pub(crate) fn forget_unused(&self, id: &SessionId) {
        match self.with_store(|s| s.forget_unused(id)) {
            Ok(true) => {
                self.bump_workspace_rev();
            }
            Ok(false) => {}
            Err(e) => eprintln!("warning: chat {id}: {e}"),
        }
    }

    // ---- session lifecycle ----

    /// Where a project-less chat runs: the home folder, the place the OS
    /// already means by "nowhere in particular".
    pub(crate) fn home_dir() -> std::path::PathBuf {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
    }

    /// Create a session and spawn its harness driver. The session exists
    /// even when the spawn fails - the failure is the session's first fact.
    /// A chat without a workspace (no project) runs in the home folder.
    // Nine parameters, one per fact a caller decides when it starts a chat. A struct
    // would be the tidier signature and also a change to every caller and test; the
    // lint is a style rule, so it is allowed here with the reason rather than silenced.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_session(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
    ) -> Result<Session, SupervisorError> {
        self.create_session_in(
            harness,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            None,
            None,
            None,
        )
        .await
    }

    /// Create a local or synced session bound to an RMA Bot (`bot_id`), so the
    /// bot's capped brief and self-scoped MCP tools attach automatically.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_bot_session(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        bot_id: String,
    ) -> Result<Session, SupervisorError> {
        self.create_bot_session_with_options(BotSessionOptions {
            harness: harness.to_string(),
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            bot_id,
            participant_bot_ids: Vec::new(),
            brief_mode: None,
            started_by: None,
            title: None,
        })
        .await
    }

    /// Create a local or synced Bot session with optional group participants,
    /// brief mode (`interactive` | `look_around` | `memory_upkeep`), and title.
    pub async fn create_bot_session_with_options(
        self: &Arc<Self>,
        opts: BotSessionOptions,
    ) -> Result<Session, SupervisorError> {
        self.create_session_full(
            &opts.harness,
            opts.workspace,
            opts.model,
            opts.effort,
            opts.permission_mode,
            opts.fast,
            opts.executor,
            opts.endpoint_id,
            opts.app_account_id,
            None,
            opts.title,
            Some(opts.bot_id),
            opts.participant_bot_ids,
            opts.brief_mode,
            opts.started_by.map(|what| StartedBy { what, rule: None }),
        )
        .await
    }

    /// `create_session`, for a chat that starts out somewhere: in a team (it
    /// is born with its parent, so no copy of it ever shows it on its own)
    /// and under a name its starter gave it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_session_in(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
    ) -> Result<Session, SupervisorError> {
        self.create_session_full(
            harness,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            parent,
            title,
            bot_id,
            Vec::new(),
            None,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_session_full(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
        participant_bot_ids: Vec<String>,
        brief_mode: Option<String>,
        started_by: Option<StartedBy>,
    ) -> Result<Session, SupervisorError> {
        let this = Arc::clone(self);
        let harness = harness.to_string();
        outlive_the_caller(async move {
            this.create_and_start(
                &harness,
                workspace,
                model,
                effort,
                permission_mode,
                fast,
                executor,
                endpoint_id,
                app_account_id,
                parent,
                title,
                bot_id,
                participant_bot_ids,
                brief_mode,
                started_by,
            )
            .await
        })
        .await
    }

    /// Record a new chat as `starting` and start its App. Between the two
    /// the chat exists with no process behind it yet, so this runs to its
    /// end once begun (see [`outlive_the_caller`]).
    #[allow(clippy::too_many_arguments)]
    async fn create_and_start(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        mut model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
        participant_bot_ids: Vec<String>,
        brief_mode: Option<String>,
        started_by: Option<StartedBy>,
    ) -> Result<Session, SupervisorError> {
        let plain = parent.is_none()
            && title.is_none()
            && bot_id.is_none()
            && participant_bot_ids.is_empty()
            && brief_mode.is_none()
            && started_by.is_none();
        if plain {
            let wanted = Wanted {
                harness: harness.to_string(),
                workspace: workspace.clone(),
                model: model.clone(),
                effort: effort.clone(),
                permission_mode: permission_mode.clone(),
                fast,
                executor,
                endpoint_id: endpoint_id.clone(),
                app_account_id: app_account_id.clone(),
            };
            if let Some((session, up)) = self.take_early(&wanted).await {
                let id = session.id;
                let mark = StartMark::new(self, id);
                self.emit_all(&id, vec![EventPayload::SessionCreated { session }])?;
                self.hand_over(&id, mark, Ok(up), None).await?;
                return self.session(&id);
            }
        }
        let (endpoint_id, app_account_id) =
            self.chatgpt_mode(harness, endpoint_id, app_account_id)?;
        let plan = self.plan_lease(app_account_id.as_deref()).await?;
        if let Some(plan) = &plan {
            let available = Self::plan_catalog(plan).await?;
            let picked = model.as_deref().map(str::trim).filter(|id| !id.is_empty());
            if let Some(picked) = picked {
                if !available.iter().any(|entry| entry.model == picked) {
                    return Err(SupervisorError::Conflict(
                        "Choose a model available to this ChatGPT plan.".into(),
                    ));
                }
            } else {
                model = available.first().map(|entry| entry.model.clone());
                if model.is_none() {
                    return Err(SupervisorError::Conflict(
                        "Choose a model available to this ChatGPT plan.".into(),
                    ));
                }
            }
        }
        self.app_needed(harness).await?;
        let new = self.record_new_chat(
            SessionId::new(),
            harness,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            parent,
            title,
            bot_id,
            participant_bot_ids,
            brief_mode,
            started_by,
            plan,
        )?;
        self.start_new_chat(new).await
    }

    /// `record_new_chat` for a chat that starts out somewhere, as
    /// `create_session_in` makes one: a team's worker is recorded while its
    /// team's other starts wait, and started once they need not.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_chat_in(
        self: &Arc<Self>,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
    ) -> Result<NewChat, SupervisorError> {
        self.record_new_chat(
            SessionId::new(),
            harness,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            parent,
            title,
            bot_id,
            Vec::new(),
            None,
            None,
            None,
        )
    }

    /// The same for a worker another machine sent, under the id it gave it.
    #[allow(clippy::too_many_arguments)]
    fn record_worker(
        self: &Arc<Self>,
        id: SessionId,
        app: &str,
        workspace: Option<std::path::PathBuf>,
        (model, effort): (Option<String>, Option<String>),
        permission_mode: Option<String>,
        me: openremote_core::DeviceId,
        parent: ParentLink,
        title: String,
    ) -> Result<NewChat, SupervisorError> {
        self.record_new_chat(
            id,
            app,
            workspace,
            model,
            effort,
            permission_mode,
            false,
            Some(me),
            None,
            None,
            Some(parent),
            Some(title),
            None,
            Vec::new(),
            None,
            None,
            None,
        )
    }

    /// Record a new chat as `starting`: from here it is in every list, and
    /// a stop of it is kept for its start (see `ask_start_to_stop`). The
    /// caller goes on with `start_new_chat` whatever happens.
    #[allow(clippy::too_many_arguments)]
    fn record_new_chat(
        self: &Arc<Self>,
        id: SessionId,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
        participant_bot_ids: Vec<String>,
        brief_mode: Option<String>,
        started_by: Option<StartedBy>,
        plan: Option<crate::app_accounts::PlanLease>,
    ) -> Result<NewChat, SupervisorError> {
        let Draft {
            session,
            backend,
            binding,
            account,
        } = self.draft_new_chat(
            id,
            harness,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            executor,
            endpoint_id,
            app_account_id,
            parent,
            title,
            bot_id,
            participant_bot_ids,
            brief_mode,
            started_by,
            plan.is_some(),
        )?;
        // Marked before it is recorded: a stop that finds the chat in the
        // list has somewhere to leave its word.
        let mark = StartMark::new(self, id);
        self.emit_all(&id, vec![EventPayload::SessionCreated { session }])?;
        Ok(NewChat {
            id,
            backend,
            binding,
            account,
            plan,
            mark,
        })
    }

    /// The new chat as it would be recorded now, and what its start needs.
    #[allow(clippy::too_many_arguments)]
    fn draft_new_chat(
        &self,
        id: SessionId,
        harness: &str,
        workspace: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        executor: Option<openremote_core::DeviceId>,
        endpoint_id: Option<String>,
        app_account_id: Option<String>,
        parent: Option<ParentLink>,
        title: Option<String>,
        bot_id: Option<String>,
        participant_bot_ids: Vec<String>,
        brief_mode: Option<String>,
        started_by: Option<StartedBy>,
        on_plan: bool,
    ) -> Result<Draft, SupervisorError> {
        // A custom model id is free text in the harness's own spelling -
        // the only bar is shape, never the catalog. An empty pick means
        // unpicked, never a model named "".
        let model = match model.map(|m| m.trim().to_string()) {
            Some(m) if m.is_empty() => None,
            Some(m) => {
                openremote_core::model::validate_model_id(&m).map_err(SupervisorError::Conflict)?;
                Some(m)
            }
            None => None,
        };
        let connection_id = endpoint_id
            .as_deref()
            .filter(|id| *id != openremote_core::APP_SOURCE);
        let account = self.account_launch(harness, app_account_id.as_deref(), connection_id)?;
        let permission_mode = if on_plan {
            Some("plan".into())
        } else {
            permission_mode
        };
        let fast = fast && !on_plan;
        let Some(backend) = self.backend(harness) else {
            return Err(SupervisorError::Harness(format!(
                "harness '{harness}' is not available"
            )));
        };
        let connection = if account.is_some() {
            None
        } else {
            self.new_chat_connection(harness, endpoint_id.as_deref())?
        };
        // Unpicked on a connection, it is the connection's first.
        let model = model.or_else(|| {
            let first = connection.as_ref()?.first_chat_model()?;
            Some(first.to_string())
        });
        // Claude Code's own names can mean something to a server that lists no
        // models. No other App's can.
        let apps_own = connection.is_none() || harness == "claude";
        // A picked model is the user's; unpicked, the harness's own config
        // says what a fresh chat runs (grok's config.toml, agy's settings,
        // claude's priority chain) - its words, replaced by the wire's
        // first-turn truth. A fixture-backed backend is not the harness:
        // the machine's real config never leaks into an injected one.
        // An effort default rides along the same way - the user's word
        // when given, the harness's own pairing otherwise.
        let (model, effort) = match (model, effort) {
            (Some(picked), user_effort) => (Some(picked), user_effort),
            (None, user_effort) if apps_own && !self.is_fixture(harness) => {
                // The harness's own default pairing - a real backend's
                // default_model() names its model, a fixture's absence
                // leaves both unpicked.
                match backend.default_model(account.as_ref().map(|a| a.home.as_path())) {
                    Some((dm, de)) => (Some(dm), user_effort.or(de)),
                    None => (None, user_effort),
                }
            }
            (None, user_effort) => (None, user_effort),
        };
        let binding = connection
            .as_ref()
            .map(|connection| self.bind(&id, harness, connection, model.as_deref()))
            .transpose()?;
        // A worker named after its brief has only a placeholder.
        let title_source = title.as_deref().map(|title| match &parent {
            Some(link) if openremote_core::title_is_from(title, &link.brief) => {
                openremote_core::TitleSource::FirstMessage
            }
            _ => openremote_core::TitleSource::User,
        });
        let session = Session {
            id,
            harness: harness.to_string(),
            app_account_id,
            workspace,
            status: SessionStatus::Starting,
            model,
            endpoint_id: connection.map(|connection| connection.id),
            effort,
            permission_mode,
            harness_session_ref: None,
            created_at: now_ms(),
            updated_at: now_ms(),
            last_prompt_at: None,
            last_error: None,
            next_turn: 0,
            fast,
            approved_tools: Vec::new(),
            executor,
            title,
            title_source,
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            carry_transcript: None,
            next_app: None,
            bot_id,
            participant_bot_ids,
            brief_mode,
            started_by: started_by.as_ref().map(|by| by.what.clone()),
            rule_id: started_by.and_then(|by| by.rule),
            imported_from: None,
            pinned: false,
            limit: None,
            moved_to: None,
            moving_to: None,
            parent,
        };
        Ok(Draft {
            session,
            backend,
            binding,
            account,
        })
    }

    /// Start the App of a chat `record_new_chat` recorded: it ends running,
    /// failed, or (asked to stop meanwhile) stopped with its App gone.
    pub(crate) async fn start_new_chat(
        self: &Arc<Self>,
        new: NewChat,
    ) -> Result<Session, SupervisorError> {
        let NewChat {
            id,
            backend,
            binding,
            account,
            plan,
            mark,
        } = new;
        let current = self.session(&id)?;
        let up = self.bring_up(&current, backend, binding, account, plan.as_ref());
        let up = up.await;
        self.hand_over(&id, mark, up, plan.as_ref()).await?;
        self.session(&id)
    }

    fn start_options(
        &self,
        session: &Session,
        endpoint: Option<openremote_harness::EndpointBinding>,
        account: Option<openremote_harness::AccountLaunch>,
        plan: Option<&crate::app_accounts::PlanLease>,
    ) -> Result<openremote_harness::SpawnOptions, SupervisorError> {
        let (id, harness) = (&session.id, session.harness.as_str());
        let depth = session.parent.as_ref().map_or(0, |p| p.depth);
        let opts = openremote_harness::SpawnOptions {
            cwd: session.workspace.clone().unwrap_or_else(Self::home_dir),
            model: session.model.clone(),
            endpoint,
            effort: session.effort.clone(),
            permission_mode: session.permission_mode.clone(),
            resume: None,
            fork: false,
            include_deltas: true,
            fast: session.fast,
            mcp_servers: self.mcp_servers_for(id, harness, session.workspace.as_deref()),
            plugin_dirs: self.plugin_dirs(session.workspace.as_deref()),
            allowed_tools: self.allowed_tools(id, harness),
            state_dir: Some(self.harness_state_dir(harness)),
            account,
            codex_plan_token: plan.map(|lease| lease.token.clone()),
            extra_env: self.session_env_for(id, depth),
            tool_hook: self.tool_hook_for(id, harness, plan.is_some()),
            folder_limit: None,
            prompt_suggestions: self.wants_suggestions(session),
        };
        self.limit_to_folder(session, opts)
    }

    /// Bring up the App of a new chat, which the chat takes with `hand_over`.
    async fn bring_up(
        &self,
        session: &Session,
        backend: Backend,
        binding: Option<crate::models::binding::Bound>,
        account: Option<openremote_harness::AccountLaunch>,
        plan: Option<&crate::app_accounts::PlanLease>,
    ) -> Result<Up, (Vec<String>, SupervisorError)> {
        let harness = session.harness.as_str();
        // Neither needs the other, and both can take a while.
        let (notes, confirmed) = tokio::join!(
            self.rerun_plugin_commands(harness),
            self.confirm_account(harness, session.app_account_id.as_deref()),
        );
        if let Err(lost) = confirmed {
            return Err((notes, lost));
        }
        let (endpoint, grant) = binding.map_or((None, None), |b| (Some(b.endpoint), b.grant));
        let opts = match self.start_options(session, endpoint, account, plan) {
            Ok(opts) => opts,
            Err(why) => return Err((notes, why)),
        };
        match backend.spawn(opts.clone()).await {
            Ok((driver, rx)) => Ok(Up {
                driver,
                rx,
                held: VecDeque::new(),
                notes,
                opts,
                grant,
            }),
            Err(e) => Err((notes, folder_limit::start_failed(e))),
        }
    }

    /// Give a recorded chat the App brought up for it.
    async fn hand_over(
        self: &Arc<Self>,
        id: &SessionId,
        mark: StartMark,
        up: Result<Up, (Vec<String>, SupervisorError)>,
        plan: Option<&crate::app_accounts::PlanLease>,
    ) -> Result<(), SupervisorError> {
        let id = *id;
        let notes = match &up {
            Ok(up) => &up.notes,
            Err((notes, _)) => notes,
        };
        if !notes.is_empty() {
            let notes = notes.iter().cloned();
            self.emit_all(
                &id,
                notes.map(|text| EventPayload::NoteAdded { text }).collect(),
            )?;
        }
        let current = self.session(&id)?;
        match up {
            Ok(up) => {
                let Up {
                    mut driver,
                    rx,
                    held,
                    opts,
                    grant,
                    ..
                } = up;
                let mut sessions = self.sessions.lock().await;
                // Under the map's lock: a stop that finds no entry and then
                // no mark knows the entry is in place.
                if mark.finish() {
                    // Stopped while it started: the stop already settled the
                    // chat, and its App goes before it is ever reachable.
                    drop(sessions);
                    drop(rx);
                    let _ = driver.shutdown().await;
                } else {
                    let entry = SessionEntry::new(driver, current.permission_mode.clone());
                    let generation = {
                        let mut process = lock_recovering(&entry.process);
                        process.plan_generation = plan.map(|lease| lease.generation);
                        process.tool_hook = opts.tool_hook.is_some();
                        process.folder_limited = opts.folder_limit.is_some();
                        process.grant = grant;
                        process.generation
                    };
                    sessions.insert(id, entry);
                    drop(sessions);
                    self.spawn_pump_after(id, generation, held, rx);
                    // What was queued while it started.
                    self.drain_soon(&id);
                    // The account can have gone, or have another key, before
                    // the chat was in the list. It says so itself, stopped.
                    let _ = self.leave_lost_account(&id, opts.account.as_ref()).await;
                }
            }
            Err((_, e)) => {
                let stopped = mark.finish();
                let reason = e.to_string();
                // Lazy eviction: a spawn that failed
                // while the resolved files are gone means the harness was
                // uninstalled since the probe - stop offering it until a
                // re-probe instead of failing every create with a raw OS
                // error while the console keeps listing it.
                self.evict_harness_if_gone(&current.harness);
                // A chat stopped while it started stays stopped.
                if !stopped {
                    let mut payloads = vec![EventPayload::SessionStatusChanged {
                        status: SessionStatus::Failed,
                        reason: Some(reason),
                    }];
                    payloads.extend(self.hold_payload(&id));
                    self.emit_all(&id, payloads)?;
                }
            }
        }
        Ok(())
    }

    /// Send a prompt: turn + user message events, then the envelope.
    pub async fn prompt(&self, id: &SessionId, text: &str) -> Result<(), SupervisorError> {
        self.prompt_as(id, text, Writer::default(), &[]).await
    }

    /// Rebind a conversation to another Bot and broadcast `session.updated` to
    /// live listeners. The next message carries the new Bot's brief, since it
    /// is not the one the chat was told.
    pub fn set_session_bot(
        &self,
        id: &SessionId,
        bot_id: Option<String>,
    ) -> Result<Session, SupervisorError> {
        let updated = self
            .with_store(|s| s.set_session_bot(id, bot_id))
            .map_err(store_error)?;
        self.emit_all(
            id,
            vec![EventPayload::SessionUpdated {
                session: updated.clone(),
            }],
        )?;
        Ok(updated)
    }

    /// Update the participant Bot list on a multi-Bot Group Conversation and
    /// broadcast `session.updated`.
    pub fn set_session_participants(
        &self,
        id: &SessionId,
        participant_bot_ids: Vec<String>,
    ) -> Result<Session, SupervisorError> {
        let updated = self
            .with_store(|s| s.set_session_participants(id, participant_bot_ids))
            .map_err(store_error)?;
        self.emit_all(
            id,
            vec![EventPayload::SessionUpdated {
                session: updated.clone(),
            }],
        )?;
        Ok(updated)
    }

    /// Update a Bot session's brief execution mode (`interactive`, `look_around`,
    /// or `memory_upkeep`). The next message carries the new mode's brief; the
    /// mode the chat already has changes nothing.
    pub fn set_session_brief_mode(
        &self,
        id: &SessionId,
        brief_mode: Option<String>,
    ) -> Result<Session, SupervisorError> {
        let updated = self
            .with_store(|s| s.set_session_brief_mode(id, brief_mode))
            .map_err(store_error)?;
        self.emit_all(
            id,
            vec![EventPayload::SessionUpdated {
                session: updated.clone(),
            }],
        )?;
        Ok(updated)
    }

    /// Append an attributed informational note directly to a session's event
    /// stream without re-running the asking model.
    pub fn append_note(&self, id: &SessionId, text: String) -> Result<(), SupervisorError> {
        self.emit_all(id, vec![EventPayload::NoteAdded { text }])?;
        Ok(())
    }

    /// Atomically persist an imported historical conversation (`SessionCreated`
    /// plus its `MessageAdded` transcript) into the store and notify listeners.
    pub fn import_session(
        &self,
        session: Session,
        messages: Vec<openremote_core::ChatMessage>,
    ) -> Result<Session, SupervisorError> {
        let id = session.id;
        let mut payloads = Vec::with_capacity(1 + messages.len());
        payloads.push(EventPayload::SessionCreated { session });
        for message in messages {
            payloads.push(EventPayload::MessageAdded { message });
        }
        self.emit_all(&id, payloads)?;
        self.session(&id)
    }

    /// A new chat that starts with what a teammate's shared chat said. It is
    /// made as any new chat is, and stays stopped: the next message starts its
    /// App and carries what is here as context.
    pub(crate) fn start_from_shared(&self, start: SharedStart) -> Result<Session, SupervisorError> {
        let id = SessionId::new();
        let draft = self.draft_new_chat(
            id,
            &start.harness,
            None,
            start.model,
            start.effort,
            start.permission_mode,
            start.fast,
            start.executor,
            None,
            None,
            None,
            start.title,
            None,
            Vec::new(),
            None,
            None,
            false,
        )?;
        let mut session = draft.session;
        session.status = SessionStatus::Stopped;
        session.next_turn = start.messages.last().map_or(0, |last| last.turn + 1);
        // The chat's own first event, and then the messages.
        session.carry_transcript = Some(1 + start.messages.len() as u64);
        let mut events = vec![EventPayload::SessionCreated { session }];
        events.extend(
            start
                .messages
                .into_iter()
                .map(|message| EventPayload::MessageAdded { message }),
        );
        events.push(EventPayload::NoteAdded { text: start.note });
        self.emit_all(&id, events)?;
        self.session(&id)
    }

    /// A message with pictures (the composer's attachments): kept for the
    /// chat first, so its event can name them, then sent like any prompt.
    pub async fn prompt_with(
        &self,
        id: &SessionId,
        text: &str,
        images: Vec<NewImage>,
    ) -> Result<(), SupervisorError> {
        let kept = self.keep_images(id, &images)?;
        self.prompt_as(id, text, Writer::default(), &kept).await
    }

    /// A message from a teammate this chat is handed to. A stopped chat starts
    /// again first.
    pub(crate) async fn prompt_by(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        email: &str,
    ) -> Result<(), SupervisorError> {
        self.ensure_here(id)?;
        refuse_moving(id)?;
        if !self.session(id)?.status.is_alive() {
            self.resume(id).await?;
        }
        self.prompt_as(id, text, Writer::teammate(email), &[]).await
    }

    /// A message another agent sent (a lead's brief to its worker): the chat
    /// shows whose it is, and the harness reads it behind a line saying it
    /// did not come from the user.
    pub async fn prompt_from(
        &self,
        id: &SessionId,
        text: &str,
        origin: &Origin,
    ) -> Result<(), SupervisorError> {
        self.prompt_as(id, text, Writer::agent(Some(origin)), &[])
            .await
    }

    /// A prompt whose pictures are already kept.
    async fn prompt_as(
        &self,
        id: &SessionId,
        text: &str,
        writer: Writer<'_>,
        images: &[ImageRef],
    ) -> Result<(), SupervisorError> {
        self.ensure_here(id)?;
        self.wake_if_asleep(id).await?;
        // The App picked during the last reply answers this one.
        self.settle_next_app(id).await?;
        let entry = self.entry(id).await?;
        let order = entry.order.lock().await;
        // It began to fall asleep just now.
        if entry.stopping.load(AtomicOrdering::SeqCst) && self.sleeps(id) {
            drop(order);
            return Box::pin(self.prompt_as(id, text, writer, images)).await;
        }
        if lock_recovering(&self.steer_next).contains_key(id) {
            return Err(SupervisorError::Conflict(
                "A message is already waiting for this turn to stop.".into(),
            ));
        }
        self.prompt_with_order(id, &entry, order, text, writer, images)
            .await
    }

    async fn prompt_with_order(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        order: tokio::sync::MutexGuard<'_, ()>,
        text: &str,
        writer: Writer<'_>,
        images: &[ImageRef],
    ) -> Result<(), SupervisorError> {
        if entry.stopping.load(AtomicOrdering::SeqCst) {
            return Err(SupervisorError::Conflict("The chat is stopping.".into()));
        }
        // The App's own commands are routed before anything is written: a
        // refused one leaves no turn behind (slash.rs).
        let steering = {
            let driver = entry.driver.lock().await;
            driver.steers_mid_turn()
        } && self.turn_running(id)?;
        let verdict = match writer.origin {
            Some(_) => slash::Verdict::Send,
            None => self.slash_verdict(id, text, steering)?,
        };
        if let slash::Verdict::Refuse(why) = verdict {
            return Err(SupervisorError::Conflict(why));
        }
        // Built before anything is written: a picture that can't be read
        // leaves no turn behind.
        let pictures = self.harness_images(entry, images).await?;
        self.bind_prompt_permission(id, entry).await?;
        let opened = self
            .open_prompt_locked(id, entry, text, writer, images)
            .await?;
        drop(order);
        let sent = match verdict {
            slash::Verdict::Driver { action, args } => {
                self.run_command_turn(id, entry, action, &args).await
            }
            _ => {
                self.send_prompt_text(id, entry, text, writer.origin, pictures, opened)
                    .await
            }
        };
        if steering && sent.is_ok() {
            self.end_waits_of(id);
        }
        sent
    }

    /// How a message that starts with one of its App's own commands runs
    /// here: sent, run through the App's protocol, or refused.
    fn slash_verdict(
        &self,
        id: &SessionId,
        text: &str,
        steering: bool,
    ) -> Result<slash::Verdict, SupervisorError> {
        if slash::leading(text).is_none() {
            return Ok(slash::Verdict::Send);
        }
        let session = self.session(id)?;
        let cwd = session.workspace.clone().unwrap_or_else(Self::home_dir);
        let listed = self.listed_commands(&session.harness, &cwd);
        let app = self.harness_name(&session.harness);
        Ok(slash::verdict(
            &session.harness,
            &app,
            text,
            steering,
            |name| listed.contains(name),
        ))
    }

    /// Run one of the App's own commands through its protocol, inside the
    /// turn already opened for it. One the App runs as a turn ends when the
    /// App says so; one that answers at once closes its turn here, with
    /// what it said as a note, and lets the queue move. A failed call says
    /// why in the chat and fails only its own turn.
    async fn run_command_turn(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        action: &str,
        args: &str,
    ) -> Result<(), SupervisorError> {
        let ran = {
            let mut driver = entry.driver.lock().await;
            let leave = entry.leave.notified();
            tokio::pin!(leave);
            leave.as_mut().enable();
            if entry.stopping.load(AtomicOrdering::SeqCst) {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = leave => return Ok(()),
                ran = driver.run_command(action, args) => ran,
            }
        };
        let mut payloads = Vec::new();
        let order = entry.order.lock().await;
        match ran {
            Ok(openremote_harness::CommandRun::Turn) => return Ok(()),
            Ok(openremote_harness::CommandRun::Done(note)) => {
                if let Some(text) = note {
                    payloads.push(EventPayload::NoteAdded { text });
                }
                payloads.push(EventPayload::TurnCompleted {
                    turn: self.current_turn(id),
                    outcome: "success".to_string(),
                    coarse: TurnOutcome::Completed,
                });
            }
            Err(e) => {
                payloads.push(EventPayload::DaemonError {
                    message: e.to_string(),
                });
                payloads.extend(self.open_turn_boundary(id));
            }
        }
        if self
            .session(id)
            .map(|s| s.status.is_alive())
            .unwrap_or(false)
        {
            payloads.push(EventPayload::SessionStatusChanged {
                status: self.resting_status(id),
                reason: None,
            });
        }
        let ended = self.current_turn(id);
        self.emit_all(id, payloads)?;
        self.spawn_post_turn_snapshot(*id, ended);
        drop(order);
        self.drain_queue(id).await
    }

    /// Refuse a message's pictures when the chat's harness reads none, in
    /// a sentence naming the app. The routes ask this before they write
    /// anything for the message (its receipt, the chats it mentions).
    pub fn refuse_pictures(
        &self,
        id: &SessionId,
        images: &[NewImage],
    ) -> Result<(), SupervisorError> {
        if images.is_empty() {
            return Ok(());
        }
        let harness = self.session(id)?.harness;
        let reads_pictures = self
            .registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .find(|h| h.id == harness)
            .is_some_and(|h| h.honors.attachments);
        if !reads_pictures {
            return Err(SupervisorError::Conflict(format!(
                "{} doesn't read pictures - send the message without them",
                self.harness_name(&harness)
            )));
        }
        Ok(())
    }

    /// Keep a message's pictures for its chat, refusing them first where
    /// the harness reads none - before anything is kept or written.
    fn keep_images(
        &self,
        id: &SessionId,
        images: &[NewImage],
    ) -> Result<Vec<ImageRef>, SupervisorError> {
        if images.is_empty() {
            return Ok(Vec::new());
        }
        self.ensure_here(id)?;
        self.refuse_pictures(id, images)?;
        crate::images::keep(&self.blobs, *id, images).map_err(|e| SupervisorError::Store(e.into()))
    }

    /// A message's kept pictures in the form its harness's wire takes.
    async fn harness_images(
        &self,
        entry: &SessionEntry,
        images: &[ImageRef],
    ) -> Result<Vec<openremote_harness::Image>, SupervisorError> {
        if images.is_empty() {
            return Ok(Vec::new());
        }
        let as_files = entry.driver.lock().await.reads_image_files();
        images
            .iter()
            .map(|image| crate::images::for_harness(&self.blobs, image, as_files))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| SupervisorError::Store(e.into()))
    }

    /// The chats' pictures.
    pub fn blobs(&self) -> Arc<openremote_core::blobs::Blobs> {
        Arc::clone(&self.blobs)
    }

    pub fn shown(&self) -> &crate::shown::Pending {
        &self.shown
    }

    /// The folders a chat's replies may load pictures and sound from: its
    /// own, the one RMA keeps for it, and where programs put passing files.
    pub fn places_of(&self, session: &Session) -> Vec<std::path::PathBuf> {
        let own = self.with_store(|s| openremote_core::store::session_dir(s.dir(), &session.id));
        session
            .workspace
            .iter()
            .cloned()
            .chain([own, std::env::temp_dir()])
            .collect()
    }

    /// A picture an App made for the user, as a card of its own.
    fn made_picture(&self, made: &ImageRef) -> openremote_core::Shown {
        let size = self
            .blobs
            .get_part(&made.blob, 0, 0)
            .ok()
            .flatten()
            .map_or(0, |(_, _, size)| size);
        let kind = openremote_core::blobs::extension(&made.mime);
        openremote_core::Shown::Media {
            media: openremote_core::MediaRef {
                blob: made.blob.clone(),
                mime: made.mime.clone(),
                name: format!("picture.{kind}"),
                size,
                caption: None,
                source: None,
            },
        }
    }

    /// The local pictures, sound and video a reply names, kept beside it.
    async fn media_of_reply(&self, id: &SessionId, text: &str) -> Vec<openremote_core::MediaRef> {
        if !text.contains("![") {
            return Vec::new();
        }
        let Ok(session) = self.session(id) else {
            return Vec::new();
        };
        let roots = self.places_of(&session);
        let (blobs, text, id) = (self.blobs(), text.to_string(), *id);
        let read = tokio::task::spawn_blocking(move || {
            crate::media::of_reply(&blobs, id, &text, session.workspace.as_deref(), &roots)
        });
        // The reply waits for its files, but not for a disk that never answers.
        match tokio::time::timeout(REPLY_MEDIA_WAIT, read).await {
            Ok(Ok(media)) => media,
            _ => Vec::new(),
        }
    }

    /// A prompt's turn and message events, written under the session's
    /// order lock the caller holds - so taking a message off the queue
    /// and opening its turn is one step no other prompt can split.
    async fn open_prompt_locked(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        text: &str,
        writer: Writer<'_>,
        images: &[ImageRef],
    ) -> Result<Opened, SupervisorError> {
        self.require_no_question(id)?;
        self.refuse_pointless(id, text)?;
        // The Working gate: a driver that runs one
        // process per prompt cannot take a second while a turn is open -
        // `send_prompt` would spawn a second process, replace the first
        // Child un-killed, and interleave two turns' frames under the
        // newest turn number. The driver advertises the semantics itself
        // (`per_prompt_process`), so the check follows the flag, never a
        // harness id. The answer is Conflict, not an error about the chat:
        // the turn is in flight and the console lands the message where
        // the user reads it. Inside the order lock so two racing prompts
        // see the first one's Working before either bumps the turn; the
        // driver lock is released before the gate answers (send_prompt
        // below re-locks it - the mutex is not reentrant).
        // Stdin-carrying harnesses (claude/codex/pi/opencode) answer false
        // and keep their behavior - the harness queues or interleaves on
        // its own wire, as it always has.
        let (per_prompt_process, steers_mid_turn) = {
            let driver = entry.driver.lock().await;
            (driver.per_prompt_process(), driver.steers_mid_turn())
        };
        let turn_open = self.turn_running(id)?;
        if per_prompt_process && turn_open {
            return Err(SupervisorError::Conflict(
                "a turn is still running on this chat - this harness takes \
                 one prompt at a time; wait for the turn to finish or stop \
                 the chat"
                    .into(),
            ));
        }
        // A message that steers a working turn belongs to that turn: the
        // harness folds it into the run in progress and answers once, so a
        // new turn here would never complete - and every frame after it
        // (the tool results of the turn still running) would be filed
        // under the wrong turn.
        let steering = steers_mid_turn && turn_open;
        if writer.origin.is_none() {
            self.user_acted(id);
        }
        let (turn, turn_start_seq) = if steering {
            (self.current_turn(id), None)
        } else {
            self.limit_over(id);
            let (turn, seq) = self.begin_prompt_turn(id)?;
            (turn, Some(seq))
        };
        let message = EventPayload::MessageAdded {
            message: openremote_core::ChatMessage {
                id: Uuid::new_v4().to_string(),
                turn,
                role: openremote_core::MessageRole::User,
                text: text.to_string(),
                origin: writer.origin.cloned(),
                by: writer.by.map(str::to_string),
                images: images.to_vec(),
                media: Vec::new(),
            },
        };
        let payloads = if steering {
            vec![message]
        } else {
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
                message,
            ]
        };
        self.emit_all(id, payloads)?;
        // Git reads the project beside the message, never ahead of it.
        if let Some(seq) = turn_start_seq {
            self.spawn_pre_turn_snapshot(id, turn, seq);
        }
        // Native steering sends straight into the current run. Keep the
        // user's follow-ups together until that run answers or is stopped.
        if steering && writer.origin.is_none() {
            let mut process = lock_recovering(&entry.process);
            let pending = process.pending_steers.get_or_insert_with(|| Steered {
                ticket: Uuid::new_v4(),
                turn,
                already_shown: true,
                text: String::new(),
                origin: None,
                by: None,
                images: Vec::new(),
                delivered: None,
            });
            if !pending.text.is_empty() && !text.is_empty() {
                pending.text.push_str("\n\n");
            }
            pending.text.push_str(text);
            pending.images.extend_from_slice(images);
        }
        // Only a message that opens a turn on an idle chat is held: one that
        // joins a running turn goes straight on.
        let held = match turn_open {
            true => None,
            false => self.hold_for_hooks(id, entry, text),
        };
        Ok(Opened {
            held,
            joined: steering,
        })
    }

    /// The next turn's number, and where in the chat's log it starts.
    fn begin_prompt_turn(&self, id: &SessionId) -> Result<(u64, u64), SupervisorError> {
        self.ledger.set_stopped(id, false);
        // A rewound chat counts its turns from an earlier number again.
        lock_recovering(&self.acted).remove(id);
        let turn_start_seq = self.with_store(|s| s.next_seq(id));
        let turn = self.with_store(|s| s.bump_turn(id))?;
        Ok((turn, turn_start_seq))
    }

    /// A harness's name as the harness spells it, for words the user reads.
    fn harness_name(&self, id: &str) -> String {
        self.registry
            .read()
            .expect("registry lock")
            .harnesses()
            .into_iter()
            .find(|h| h.id == id)
            .map(|h| h.name)
            .unwrap_or_else(|| id.to_string())
    }

    /// What RMA adds to chats' messages, and what each has been told.
    pub fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// The plugins told of chats' turns, from here on.
    pub fn set_turn_hooks(&self, hooks: Arc<dyn TurnHooks>) {
        let _ = self.turn_hooks.set(hooks);
    }

    /// What plugins say of a tool call the chat's agent is making or has made.
    pub(crate) async fn tool_moment(&self, id: &SessionId, call: ToolMoment) -> serde_json::Value {
        let Some(hooks) = self.turn_hooks.get() else {
            return serde_json::json!({});
        };
        if self.grok_would_stop(id, &call) {
            return serde_json::json!({"deny": NOBODY_TO_ASK});
        }
        let (key, output) = ((*id, call.call.clone()), call.output.clone());
        let reply = hooks.tool(*id, self.current_turn(id), call).await;
        // Codex and Grok report the tool's own words by themselves. Pi and
        // OpenCode report a note too, which Claude Code keeps apart.
        let app = self.session(id).map(|s| s.harness).unwrap_or_default();
        let words = |key: &str| reply[key].as_str().map(String::from);
        let kept = Kept {
            swap: words("output")
                .filter(|_| matches!(app.as_str(), "claude" | "opencode" | "pi"))
                .map(|new| (output.unwrap_or_default(), new)),
            note: words("context").filter(|_| matches!(app.as_str(), "opencode" | "pi")),
        };
        if kept.swap.is_some() || kept.note.is_some() {
            self.replaced.keep(key, kept);
        }
        reply
    }

    /// Whether plugins are to be asked about a message that opens a turn:
    /// if so, the mark an interrupt takes, and its other end for the send.
    /// Made under the order lock, so no interrupt can fall between the turn
    /// opening and the mark.
    fn hold_for_hooks(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        text: &str,
    ) -> Option<oneshot::Receiver<()>> {
        let hooks = self.turn_hooks.get()?;
        let said = text.trim_start();
        if said.is_empty() || said.starts_with('/') || !hooks.wants_start(id) {
            return None;
        }
        let (cancel, cancelled) = oneshot::channel();
        lock_recovering(&entry.hooking).replace(cancel);
        Some(cancelled)
    }

    /// End the turn of a message still with the hooks: the App has not had
    /// it, so there is nothing to interrupt. The turn it ended, if there was
    /// one. The caller holds the order lock.
    async fn drop_held(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
    ) -> Result<Option<u64>, SupervisorError> {
        if lock_recovering(&entry.hooking).take().is_none() {
            return Ok(None);
        }
        // Follow-ups waiting behind it are stopped with it.
        entry.cancels.fetch_add(1, AtomicOrdering::SeqCst);
        lock_recovering(&entry.process).pending_steers = None;
        let ended = self.current_turn(id);
        let mut payloads = self.open_turn_boundary_with(id, TurnOutcome::Interrupted);
        payloads.push(EventPayload::SessionStatusChanged {
            status: self.resting_status(id),
            reason: None,
        });
        self.emit_all(id, payloads)?;
        self.spawn_post_turn_snapshot(*id, ended);
        Ok(Some(ended))
    }

    /// Ask the plugins what to add to a held message, outside the chat's
    /// locks so a slow one never holds up an interrupt or a stop.
    async fn hook_context(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        cancelled: oneshot::Receiver<()>,
        text: &str,
        origin: Option<&Origin>,
    ) -> HookContext {
        let Some(hooks) = self.turn_hooks.get() else {
            return HookContext::Send(Vec::new());
        };
        // A chat that could not be started again with the hooks yet has no
        // plugin's tools either: words about them wait until it is.
        let without = !lock_recovering(&entry.process).tool_hook
            && self.session(id).is_ok_and(|s| {
                let on_plan = self.on_plan(&s);
                self.tool_hook_for(id, &s.harness, on_plan).is_some()
            });
        let room = {
            let driver = entry.driver.lock().await;
            HookRoom {
                budget: ledger::context_room(driver.prompt_on_argv()),
                tools: driver.rides_mcp() && !without,
            }
        };
        let turn = self.current_turn(id);
        let context = tokio::select! {
            biased;
            _ = cancelled => return HookContext::Dropped,
            context = hooks.start(*id, turn, text.to_string(), origin.cloned(), room) => context,
        };
        // Whoever takes the mark wins: an interrupt that got there first has
        // already closed the turn.
        if lock_recovering(&entry.hooking).take().is_none()
            || entry.stopping.load(AtomicOrdering::SeqCst)
        {
            return HookContext::Dropped;
        }
        HookContext::Send(context)
    }

    /// Write a prompt whose turn is already open to the harness. A failed
    /// write settles that turn (and the session, when the process died).
    async fn send_prompt_text(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        text: &str,
        origin: Option<&Origin>,
        images: Vec<openremote_harness::Image>,
        opened: Opened,
    ) -> Result<(), SupervisorError> {
        let Opened { held, joined } = opened;
        // Messages of one chat reach its App in the order they were sent,
        // however long the hooks take over one of them.
        let cancels = entry.cancels.load(AtomicOrdering::SeqCst);
        let sending = entry.sending.lock().await;
        if entry.cancels.load(AtomicOrdering::SeqCst) != cancels {
            return Ok(());
        }
        let context = match held {
            None => Vec::new(),
            Some(cancelled) => match self.hook_context(id, entry, cancelled, text, origin).await {
                HookContext::Send(context) => context,
                // Interrupted or stopped while the hooks ran: nothing is sent.
                HookContext::Dropped => return Ok(()),
            },
        };
        // A chat on a ChatGPT plan runs without RMA's tools.
        let on_plan = self.session(id).is_ok_and(|s| self.on_plan(&s));
        let given = self.controls.get().is_some() && !self.integration_level().is_direct();
        let mut driver = entry.driver.lock().await;
        let takes = ledger::Takes {
            tools: driver.rides_mcp() && given && !on_plan,
            argv: driver.prompt_on_argv(),
        };
        // What the chat's agent has not been told goes around the words; the
        // transcript keeps the message as the user wrote it.
        let mut message = self.ledger.compose(id, text, origin, takes, context);
        let prompt = openremote_harness::Prompt {
            text: std::mem::take(&mut message.text),
            images,
        };
        // A stop does not wait for an App that is not answering: the message
        // is given up on, and the stop settles its turn.
        let sent = {
            let leave = entry.leave.notified();
            tokio::pin!(leave);
            leave.as_mut().enable();
            if entry.stopping.load(AtomicOrdering::SeqCst) {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = leave => return Ok(()),
                sent = driver.send_prompt(&prompt) => sent,
            }
        };
        drop(driver);
        if sent.is_ok() {
            self.ledger.owed_arrived(id, text);
            // Not while the turn is being closed: the two write the chat's
            // row, and whether the history it carried is spent, one by one.
            let _order = match message.carries() {
                true => Some(entry.order.lock().await),
                false => None,
            };
            let spent = self.ledger.delivered(id, message);
            if spent {
                self.settle_carry(id);
            }
            self.wants_title(id);
        }
        if let Err(e) = sent {
            if joined && self.session(id).is_ok_and(|s| s.status.is_alive()) {
                drop(sending);
                let order = entry.order.lock().await;
                // The turn it was meant for ended while it was on its way:
                // it gets one of its own.
                if !self.turn_running(id)?
                    && !self.ledger.is_stopped(id)
                    && !entry.stopping.load(AtomicOrdering::SeqCst)
                    && self.session(id)?.status.is_alive()
                {
                    return Box::pin(self.go_on_with(
                        id,
                        entry,
                        order,
                        text,
                        origin,
                        prompt.images,
                    ))
                    .await;
                }
                self.refused_mid_turn(id, entry, text, &e)?;
                return Err(e.into());
            }
            // The turn's existence is already durable: a write that
            // failed must not leave it open forever. The boundary rides
            // through open_turn_boundary (a no-op when the turn is
            // already closed) and the status only lands while the
            // session is still alive, because the process death behind
            // the failed write also fires the pump's StdoutClosed -
            // whichever of the two settles first is the record, and
            // the loser appends nothing on top of it.
            let _order = entry.order.lock().await;
            let mut payloads = self.open_turn_boundary(id);
            if self
                .session(id)
                .map(|s| s.status.is_alive())
                .unwrap_or(false)
            {
                payloads.push(EventPayload::SessionStatusChanged {
                    status: SessionStatus::Failed,
                    reason: Some(e.to_string()),
                });
            }
            self.capture_post_turn_for_payloads(id, &payloads).await;
            self.emit_all(id, payloads)?;
            // A harness whose spawn failed while its files are gone
            // also ends its slot (lazy eviction's print-mode path).
            let harness = self.session(id).map(|s| s.harness).ok();
            if let Some(harness) = harness {
                self.evict_harness_if_gone(&harness);
            }
            return Err(e.into());
        }
        Ok(())
    }

    /// Change model, effort, fast or the next turn's permission, in the harness's own
    /// words. Codex, Pi, and OpenCode v2 apply a model on the running
    /// thread. A harness that only accepts the change at process start
    /// keeps the same conversation: the word is stored, and an idle
    /// process is restarted onto it. A turn that is still working has to
    /// finish first.
    pub async fn update_settings(
        self: &Arc<Self>,
        id: &SessionId,
        settings: openremote_harness::SessionSettings,
    ) -> Result<Session, SupervisorError> {
        if settings.model.is_none()
            && settings.effort.is_none()
            && settings.fast.is_none()
            && settings.permission_mode.is_none()
        {
            return self.session(id);
        }
        self.ensure_here(id)?;
        let _change = Moving::reserve(id)?;
        self.check_settings(&self.session(id)?, &settings).await?;
        if let Some(mode) = settings.permission_mode.as_deref() {
            openremote_core::validate_argv_word(mode).map_err(SupervisorError::Conflict)?;
            if settings.model.is_none() && settings.effort.is_none() && settings.fast.is_none() {
                let order = self.order_of(id).await;
                let updated = {
                    let _guard = match &order {
                        Some(order) => Some(order.lock().await),
                        None => None,
                    };
                    self.store_settings(id, &settings)?
                };
                // Answering takes the order lock itself.
                self.allow_after_bypass(id).await;
                self.workers_follow(&updated).await;
                return Ok(updated);
            }
        }
        let session = self.session(id)?;
        // A live driver applies the change to the process it already runs,
        // which it can only do between turns. Decided from the probed row
        // and the session's status before any driver write.
        if let Some(message) =
            refuse_live_mid_turn(self.settings_are_live(&session.harness), session.status)
        {
            return Err(SupervisorError::Conflict(message.into()));
        }
        // A start-time harness has no live wire. The stored word still
        // changes; an idle process is restarted onto it below so the
        // user does not have to stop and resume by hand.
        let entry = self.entry(id).await;
        let restart = if entry.is_ok() && session.endpoint_id.is_some() && settings.model.is_some()
        {
            // On a connection the process was set up for its one model.
            if matches!(
                session.status,
                SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
            ) {
                return Err(SupervisorError::Conflict(
                    "wait for this turn to finish, then change the model".into(),
                ));
            }
            true
        } else if let Ok(entry) = entry {
            // Strip the start-time field before the driver sees it: the
            // live wire carries only what a harness can apply now.
            let mut live = settings.clone();
            live.permission_mode = None;
            if self.settings_are_live(&session.harness) {
                return self
                    .apply_live_settings(id, &session, &entry, &settings, &live)
                    .await;
            }
            match entry.driver.lock().await.apply_settings(&live).await {
                Ok(()) => false,
                Err(openremote_harness::DriverError::Harness(message))
                    if message.contains("when the chat starts") =>
                {
                    if matches!(
                        session.status,
                        openremote_core::SessionStatus::Starting
                            | openremote_core::SessionStatus::Working
                            | openremote_core::SessionStatus::Waiting
                    ) {
                        return Err(SupervisorError::Conflict(
                            "wait for this turn to finish, then change the model".into(),
                        ));
                    }
                    true
                }
                Err(error) => return Err(error.into()),
            }
        } else if session.status.is_alive() {
            return Err(SupervisorError::Conflict(
                "the chat is starting - try again in a moment".into(),
            ));
        } else {
            false
        };
        let updated = self.store_settings(id, &settings)?;
        if restart {
            // Same conversation, new process. Resume passes the model
            // just stored. A stop that already settled is still resumable.
            self.stop_for(id, StopFor::Restart).await?;
            return self.resume_here(id, false).await;
        }
        Ok(updated)
    }

    /// Hold a settings change against what the chat's App says it takes,
    /// before anything is stored. A permission mode outside the App's own
    /// would only fail when the App next starts, taking the chat down with
    /// it, and an effort the model does not have would stay on the chat
    /// while the App ignores it. A model id stays free text: an App runs
    /// models its list does not name.
    async fn check_settings(
        &self,
        session: &Session,
        settings: &openremote_harness::SessionSettings,
    ) -> Result<(), SupervisorError> {
        if let Some(account) = session
            .app_account_id
            .as_deref()
            .filter(|account| self.is_plan_account(account))
        {
            if settings.fast == Some(true)
                || settings
                    .permission_mode
                    .as_deref()
                    .is_some_and(|mode| mode != "plan")
            {
                return Err(SupervisorError::Conflict(
                    "Fast mode and coding tools are unavailable in the ChatGPT plan preview."
                        .into(),
                ));
            }
            let effort = settings.effort.as_deref().filter(|e| !e.trim().is_empty());
            if settings.model.is_some() || effort.is_some() {
                let models = self.plan_models(account).await?;
                if let Some(model) = settings.model.as_deref() {
                    if !models.iter().any(|entry| entry.model == model) {
                        return Err(SupervisorError::Conflict(
                            "Choose a model available to this ChatGPT plan.".into(),
                        ));
                    }
                }
                let model = settings.model.as_deref().or(session.model.as_deref());
                if let Some(reason) =
                    effort.and_then(|effort| refuse_effort(&models, model, effort))
                {
                    return Err(SupervisorError::Conflict(reason));
                }
            }
            return Ok(());
        }
        if let Some(word) = settings.permission_mode.as_deref() {
            let row = self
                .registry
                .read()
                .expect("registry lock")
                .harnesses()
                .into_iter()
                .find(|row| row.id == session.harness);
            if let Some(reason) = row.and_then(|row| {
                refuse_permission_word(&row.id, &row.name, &row.permission_modes, word)
            }) {
                return Err(SupervisorError::Conflict(reason));
            }
        }
        if let Some(effort) = settings.effort.as_deref().filter(|e| !e.trim().is_empty()) {
            if let Some(models) = self.team_models(&session.harness).await {
                let model = settings.model.as_deref().or(session.model.as_deref());
                if let Some(reason) = refuse_effort(&models, model, effort) {
                    return Err(SupervisorError::Conflict(reason));
                }
            }
        }
        Ok(())
    }

    /// Validate and store a settings change, then tell the console.
    fn store_settings(
        &self,
        id: &SessionId,
        settings: &openremote_harness::SessionSettings,
    ) -> Result<Session, SupervisorError> {
        let updated = self
            .with_store(|s| {
                // A custom model id is free text in the harness's own
                // spelling - shape-checked here so a stopped chat's stored
                // change is already valid when resume passes it.
                if let Some(model) = settings.model.as_deref() {
                    let trimmed = model.trim();
                    if !trimmed.is_empty() {
                        openremote_core::model::validate_model_id(trimmed)
                            .map_err(openremote_core::store::StoreError::Conflict)?;
                    }
                }
                // Kilo's reasoning levels belong to the selected model.
                // A model-only change must not carry a stale level into resume.
                let session = s.session(id)?;
                let effort = settings.effort.clone().or_else(|| {
                    (session.harness == crate::kilo::ID
                        && settings.model.is_some()
                        && settings.model != session.model)
                        .then(String::new)
                });
                s.update_session_settings(
                    id,
                    settings.model.clone(),
                    effort,
                    settings.fast,
                    settings.permission_mode.clone(),
                )
            })
            .map_err(store_error)?;
        self.emit_all(
            id,
            vec![EventPayload::SessionUpdated {
                session: updated.clone(),
            }],
        )?;
        Ok(updated)
    }

    /// A live harness's change, in the one order a refusal cannot undercut:
    /// the change is validated and stored first, then the values before it
    /// are held, and only then is the driver written to. The live wire has
    /// no acknowledgement; a `settings_refused` (handled on the pump) puts
    /// the held values back, and it can only arrive after the write, by
    /// which time the store already holds the change it undoes. A write that
    /// fails reached no driver, so it is undone here and nothing is held.
    async fn apply_live_settings(
        &self,
        id: &SessionId,
        session: &Session,
        entry: &SessionEntry,
        settings: &openremote_harness::SessionSettings,
        live: &openremote_harness::SessionSettings,
    ) -> Result<Session, SupervisorError> {
        let prior = PriorSettings {
            model: session.model.clone(),
            effort: session.effort.clone(),
            fast: session.fast,
        };
        // A change that fails validation or the store write holds nothing.
        let updated = self.store_settings(id, settings)?;
        lock_recovering(prior_live_settings()).insert(*id, prior.clone());
        let written = entry.driver.lock().await.apply_settings(live).await;
        if let Err(error) = written {
            forget_live_settings(id);
            if let Ok(restored) = self.with_store(|s| {
                s.restore_session_settings(id, prior.model, prior.effort, prior.fast)
            }) {
                let _ = self.emit_all(id, vec![EventPayload::SessionUpdated { session: restored }]);
            }
            return Err(error.into());
        }
        Ok(updated)
    }

    /// Interrupt the running turn (the harness cancels; its boundary event
    /// follows).
    pub async fn interrupt(&self, id: &SessionId) -> Result<(), SupervisorError> {
        self.ensure_here(id)?;
        self.user_acted(id);
        let entry = self.entry(id).await?;
        // An interrupt usually means "wait, not that": the queue holds
        // until the user resumes it, instead of firing the next message.
        let order = entry.order.lock().await;
        self.hold_queue(id)?;
        self.ledger.set_stopped(id, true);
        if let Some(ended) = self.drop_held(id, &entry).await? {
            drop(order);
            self.refuse_subagent_requests(id, false).await;
            self.team_held_turn_interrupted(id, ended).await;
            self.after_turn(id, ended).await;
            return Ok(());
        }
        if lock_recovering(&self.steer_next).contains_key(id) {
            return Ok(());
        }
        if !self.ask_to_stop(&entry).await? {
            // It answers nothing: only ending it stops what it does.
            drop(order);
            let message = format!(
                "{} did not react to Stop, so RMA closed it. Your next message starts it again.",
                self.app_of(id)
            );
            let turn = self.current_turn(id);
            self.stop_only(id).await?;
            self.emit_all(id, vec![EventPayload::DaemonError { message }])?;
            // A worker's lead hears that it was cut short.
            self.team_held_turn_interrupted(id, turn).await;
            return Ok(());
        }
        let pending = lock_recovering(&entry.process).pending_steers.take();
        if let Some(pending) = pending {
            let ticket = pending.ticket;
            lock_recovering(&self.steer_next).insert(*id, pending);
            self.expect_turn_end(id, ticket);
        }
        drop(order);
        self.refuse_subagent_requests(id, false).await;
        Ok(())
    }

    /// Stop the session: kill the driver, then wait for the pump to drain
    /// what the harness already said - the transcript's tail must land
    /// before the entry goes. Returns the session as it settled (stopped,
    /// or failed if the process died first).
    pub async fn stop_only(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.stop_driver(id, StopFor::Wish).await
    }

    async fn stop_driver(&self, id: &SessionId, why: StopFor) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        if why == StopFor::Wish {
            self.user_acted(id);
        }
        let for_app_switch = why == StopFor::AppSwitch;
        let entry = match self.entry(id).await {
            Ok(entry) => entry,
            Err(missing) => {
                // A chat whose App is still starting has no process to stop
                // yet: it is stopped now, and its App as soon as it is up.
                if !for_app_switch && self.ask_start_to_stop(id) {
                    if why == StopFor::Wish {
                        self.ledger.set_stopped(id, true);
                    }
                    self.hold_queue(id)?;
                    if self.session(id)?.status.is_alive() {
                        self.emit_all(
                            id,
                            vec![EventPayload::SessionStatusChanged {
                                status: SessionStatus::Stopped,
                                reason: None,
                            }],
                        )?;
                    }
                    return self.session(id);
                }
                // Or its start ended just now: its entry goes in before its
                // mark comes off.
                self.entry(id).await.map_err(|_| missing)?
            }
        };
        {
            let _order = entry.order.lock().await;
            if for_app_switch {
                self.ensure_app_switch_is_quiet(id, true)?;
            }
            if entry.stopping.load(AtomicOrdering::SeqCst) {
                return Err(SupervisorError::Conflict(
                    "The chat is already stopping.".into(),
                ));
            }
            if why == StopFor::Idle {
                // Looked at again now that no message can come in between.
                self.ensure_app_switch_is_quiet(id, true)?;
                if !crate::idle_sleep::at_rest(&self.session(id)?) {
                    return Err(SupervisorError::Conflict("The chat is in use.".into()));
                }
                // Said before the stop, which would forget the chat.
                if let Some(tracker) = self.lifecycle.get() {
                    lock_recovering(tracker).mark_sleeping(*id, None, now_ms());
                }
            }
            self.hold_queue(id)?;
            entry.stopping.store(true, AtomicOrdering::SeqCst);
            if why == StopFor::Wish {
                self.ledger.set_stopped(id, true);
            }
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut sessions = self.sessions.lock().await;
            if let Some(e) = sessions.get_mut(id) {
                e.done = Some(tx);
            }
        }
        self.end_app(&entry, STOP_WAIT).await?;
        // The pump answering at any point below is the true quiescence:
        // it drained to StdoutClosed and settled the session itself
        // (stopped, or failed - a process that died before the kill).
        // The fallback after the drain wait is for the driver with no
        // live process at all (print-mode harnesses between prompts) or a
        // drain wedged past all bounds - settle what remains and remove
        // the entry unconditionally (a stale entry keeps a dead session
        // answerable).
        let drained = self.drain_pump_quiescence(id, rx).await;
        if let Some(session) = drained {
            return Ok(session);
        }
        let settled_here = self.settle_stopped(id, &entry).await;
        if !settled_here {
            // The pump settled the entry itself while the fallback
            // waited on the order lock - its events are the record.
            return self.session(id);
        }
        self.sessions.lock().await.remove(id);
        if let Some(waiting) = self.hold_waiting(id) {
            self.emit_all(id, vec![waiting])?;
        }
        lock_recovering(&self.stderr_ring).remove(id);
        forget_live_settings(id);
        self.session(id)
    }

    /// Force-stop an unresponsive session immediately without waiting on the
    /// 10-second pump drain window: kills the driver, settles the session
    /// `Stopped` with a synthetic interrupted boundary if a turn was open,
    /// retires pending decisions, and removes the live entry.
    pub async fn force_stop_only(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        self.ledger.set_stopped(id, true);
        let mut entry = self.entry(id).await.ok();
        // A chat whose App is still starting is settled below, and its App
        // stopped as soon as it is up; one whose start just ended has its
        // entry by now.
        if entry.is_none() && !self.ask_start_to_stop(id) {
            entry = self.entry(id).await.ok();
        }
        let entry = match entry {
            Some(entry) => entry,
            None => {
                // Already absent from the live map: still ensure stored status
                // settles cleanly if a previous stop left it alive.
                let mut payloads = self.open_turn_boundary_with(id, TurnOutcome::Interrupted);
                if let Ok(session) = self.session(id) {
                    if session.status.is_alive() {
                        payloads.push(EventPayload::SessionStatusChanged {
                            status: SessionStatus::Stopped,
                            reason: Some("forced stop".into()),
                        });
                    }
                }
                payloads.extend(self.hold_waiting(id));
                if !payloads.is_empty() {
                    let _ = self.emit_all(id, payloads);
                }
                let _ = self.with_store(|s| s.retire_pending(id));
                lock_recovering(&self.stderr_ring).remove(id);
                forget_live_settings(id);
                return self.session(id);
            }
        };
        entry.stopping.store(true, AtomicOrdering::SeqCst);
        if let Some(waiting) = self.hold_waiting(id) {
            let _ = self.emit_all(id, vec![waiting]);
        }
        let _ = self.end_app(&entry, FORCE_STOP_WAIT).await;
        // Take a bounded short lock on `entry.order` (500ms) so a responsive
        // pump can finish its in-flight event cleanly; if wedged, force-settle
        // anyway so the user is never stuck behind an unresponsive process.
        let _order = tokio::time::timeout(Duration::from_millis(500), entry.order.lock()).await;
        let removed = self.sessions.lock().await.remove(id).is_some();
        if removed {
            let mut payloads = self.open_turn_boundary_with(id, TurnOutcome::Interrupted);
            if let Ok(session) = self.session(id) {
                if session.status.is_alive() {
                    payloads.push(EventPayload::SessionStatusChanged {
                        status: SessionStatus::Stopped,
                        reason: Some("forced stop".into()),
                    });
                }
            }
            if !payloads.is_empty() {
                let _ = self.emit_all(id, payloads);
            }
            let _ = self.with_store(|s| s.retire_pending(id));
        }
        lock_recovering(&self.stderr_ring).remove(id);
        forget_live_settings(id);
        self.session(id)
    }

    /// Watch the pump finish its backlog: the transcript's seq is the
    /// drain's own progress signal, so wait until it stops moving (the
    /// pump is quiet) or the generous bound passes - never a flat clock
    /// that either races a slow drain or stalls a quiet one. Returns the
    /// pump's settled session when it answered during the wait.
    async fn drain_pump_quiescence(
        &self,
        id: &SessionId,
        mut rx: oneshot::Receiver<Session>,
    ) -> Option<Session> {
        let bound = tokio::time::Instant::now() + STOP_DRAIN_BOUND;
        let mut last_seq = self.with_store(|s| s.next_seq(id));
        let mut quiet = tokio::time::Instant::now() + STOP_DRAIN_QUIET;
        loop {
            // The pump answering at any point is the true quiescence: it
            // applied StdoutClosed (or found the entry gone). Either way
            // the store holds the settled truth and there is nothing left
            // to wait for.
            match rx.try_recv() {
                Ok(session) => return Some(session),
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                    // The pump dropped its end without settling (it was
                    // removed some other way); the store is the truth.
                    return self.session(id).ok();
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
            }
            if tokio::time::Instant::now() >= bound {
                return None;
            }
            tokio::time::sleep(STOP_DRAIN_SLICE).await;
            let seq = self.with_store(|s| s.next_seq(id));
            if seq != last_seq {
                last_seq = seq;
                quiet = tokio::time::Instant::now() + STOP_DRAIN_QUIET;
            } else if tokio::time::Instant::now() >= quiet {
                return None;
            }
        }
    }

    /// The stop fallback's settle: append a boundary
    /// for the turn the transcript left open, settle the status, retire
    /// the decisions - the same events the pump's own StdoutClosed path
    /// writes, the single-writer rule bent only because the pump just
    /// proved it will not write. Returns whether the fallback settled
    /// (false = the pump settled the entry itself after all, and its
    /// events are the record).
    async fn settle_stopped(&self, id: &SessionId, entry: &SessionEntry) -> bool {
        // The order lock bounds the wait: a wedged pump could hold it.
        // On timeout the entry is still removed by the caller - a
        // stalled drain must not keep a dead session answerable - but
        // without events from us; the pump may still be mid-backlog and
        // its own StdoutClosed settle wins when it lands.
        let Ok(_order) = tokio::time::timeout(STOP_SETTLE_LOCK, entry.order.lock()).await else {
            return true;
        };
        if self.sessions.lock().await.get(id).is_none() {
            // The pump settled after all (it raced the drain's quiet
            // call) - its events are the record, ours would duplicate.
            return false;
        }
        self.end_pre_turn_reads(id);
        let mut payloads = self.open_turn_boundary_with(id, TurnOutcome::Interrupted);
        if let Ok(session) = self.session(id) {
            if session.status.is_alive() {
                payloads.push(EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped,
                    reason: None,
                });
            }
        }
        self.capture_post_turn_for_payloads(id, &payloads).await;
        let _ = self.emit_all(id, payloads);
        let _ = self.with_store(|s| s.retire_pending(id));
        true
    }

    /// A synthetic boundary for the turn the transcript left open, if
    /// any. The current turn is `next_turn - 1` (bump_turn hands out the
    /// pre-increment number, so turn 0 is real); whether it is open is
    /// decided by the last turn-scoped event in the log - a completed
    /// boundary for it closes it, its own start leaves it open, and
    /// everything after the last turn event (messages, notes, status
    /// changes, daemon errors) belongs to that turn either way. Reading
    /// only the last event's kind would misjudge both directions: a
    /// closed turn whose error note landed last would close twice, and
    /// an answered decision's working status after the start would read
    /// as closed while the turn runs on.
    fn open_turn_boundary(&self, id: &SessionId) -> Vec<EventPayload> {
        self.open_turn_boundary_with(id, TurnOutcome::Failed)
    }

    fn open_turn_boundary_with(&self, id: &SessionId, coarse: TurnOutcome) -> Vec<EventPayload> {
        if self.current_turn_open(id) != Some(true) {
            return Vec::new();
        }
        vec![EventPayload::TurnCompleted {
            turn: self.current_turn(id),
            outcome: if coarse == TurnOutcome::Interrupted {
                "interrupted"
            } else {
                "failed"
            }
            .into(),
            coarse,
        }]
    }

    /// Whether the chat's current turn is still open, by the transcript.
    /// `None` when it never says so.
    fn current_turn_open(&self, id: &SessionId) -> Option<bool> {
        self.with_store(|s| s.current_turn_open(id))
    }

    /// Whether a turn is running. A chat can also wait for a person with no
    /// turn open: a subagent goes on after the turn that started it, and asks.
    fn turn_running(&self, id: &SessionId) -> Result<bool, SupervisorError> {
        Ok(match self.session(id)?.status {
            SessionStatus::Working => true,
            SessionStatus::Waiting => self.current_turn_open(id) != Some(false),
            _ => false,
        })
    }

    /// Where a chat rests once its turn is over: idle, unless a subagent it
    /// left working still waits for an answer.
    fn resting_status(&self, id: &SessionId) -> SessionStatus {
        if self
            .decisions(id)
            .iter()
            .any(|d| d.from_subagent() && d.blocks_turn())
        {
            SessionStatus::Waiting
        } else {
            SessionStatus::Idle
        }
    }

    /// The status a chat goes back to when the last request it waited on is
    /// settled.
    fn settled_status(&self, id: &SessionId) -> SessionStatus {
        if self.current_turn_open(id) == Some(false) {
            SessionStatus::Idle
        } else {
            SessionStatus::Working
        }
    }

    /// Say no to what the chat's subagents still ask, or only to their
    /// questions, so none of them waits for an answer the user no longer means
    /// to give. A request that cannot be turned down (its App has no word for
    /// it, or no longer knows it) is closed here all the same: nothing else
    /// would end it, and the chat would go on waiting.
    async fn refuse_subagent_requests(&self, id: &SessionId, questions_only: bool) {
        for decision in self.decisions(id) {
            if !decision.from_subagent()
                || decision.state != DecisionState::Pending
                || (questions_only && decision.kind != openremote_core::DecisionKind::Question)
            {
                continue;
            }
            // A no would be remembered for every chat. This only ends the wait.
            if team::far::machine_asked(&decision).is_none() {
                let refused = match guards::refusal(&decision) {
                    Some(no) => self.answer_decision(&decision.id, no).await.map(|_| ()),
                    None => Err(SupervisorError::Conflict("it takes no refusal".into())),
                };
                let Err(err) = refused else { continue };
                eprintln!("session {id}: could not turn a subagent's request down: {err}");
            }
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            if let Some(harness_ref) = &decision.harness_ref {
                if let Err(err) = self.close_request(id, harness_ref) {
                    eprintln!("session {id}: could not close a subagent's request: {err}");
                }
            }
        }
    }

    /// Whether the user chose Bypass permissions while the App still runs with
    /// what the chat had before. The App takes it from its next turn on; until
    /// then it goes on asking for what the user has already allowed. An App
    /// that runs with Bypass and asks all the same means to ask.
    async fn bypass_waits(&self, id: &SessionId) -> bool {
        let bypass = |word: Option<&str>| {
            word.and_then(permissions::shared_word)
                == Some(openremote_core::model::PERMISSION_BYPASS)
        };
        if !self
            .session(id)
            .is_ok_and(|session| bypass(session.permission_mode.as_deref()))
        {
            return false;
        }
        let Ok(entry) = self.entry(id).await else {
            return false;
        };
        let running = lock_recovering(&entry.process).permission.clone();
        !bypass(running.as_deref())
    }

    /// Allow what the chat's App asked before the user chose Bypass
    /// permissions, so the turn goes on instead of waiting for an answer the
    /// user has just given.
    async fn allow_after_bypass(&self, id: &SessionId) {
        if !self.bypass_waits(id).await {
            return;
        }
        for decision in self.decisions(id) {
            if decision.state == DecisionState::Pending {
                self.allow_one_after_bypass(id, &decision.id).await;
            }
        }
    }

    async fn allow_one_after_bypass(&self, id: &SessionId, decision: &DecisionId) {
        // The choice may have been taken back since.
        if !self.bypass_waits(id).await {
            return;
        }
        let Some(yes) = self
            .decision(decision)
            .ok()
            .as_ref()
            .and_then(guards::one_time_yes)
        else {
            return;
        };
        if let Err(err) = self
            .answer_decision(decision, DecisionReply::Choice(yes))
            .await
        {
            eprintln!("session {id}: could not allow a request after Bypass: {err}");
        }
    }

    /// Close a request nobody can answer any more. The last one a chat waited
    /// on lets it go on. The caller holds the chat's order lock.
    fn close_request(&self, id: &SessionId, harness_ref: &str) -> Result<(), SupervisorError> {
        let decisions = self.decisions(id);
        let Some(closed) = decisions.iter().rev().find(|decision| {
            decision.state == DecisionState::Pending
                && decision.harness_ref.as_deref() == Some(harness_ref)
        }) else {
            return Ok(());
        };
        let mut events = vec![EventPayload::DecisionRetired {
            decision_id: closed.id,
            by: self.dismissed_by(id, closed),
        }];
        if closed.blocks_turn()
            && !decisions
                .iter()
                .any(|other| other.id != closed.id && other.blocks_turn())
            && self.session(id)?.status == SessionStatus::Waiting
        {
            events.push(EventPayload::SessionStatusChanged {
                status: self.settled_status(id),
                reason: None,
            });
        }
        self.emit_all(id, events).map(|_| ())
    }

    /// Lazy eviction's gate: only a spawn whose io
    /// kind is NotFound means the resolved files are gone - every other
    /// failure (a locked file, a permissions blip, a protocol timeout)
    /// keeps the harness offered. The look is cheap (metadata, never a
    /// run) and the backend is only dropped when the look agrees.
    fn evict_harness_if_gone(&self, harness: &str) {
        let resolution = {
            let registry = self.registry.read().expect("registry lock");
            let Some(backend) = registry.backend(harness) else {
                return;
            };
            match backend_resolution(backend) {
                Some(resolution) => resolution.clone(),
                // A plugin harness's driver lives inside its plugin folder;
                // removing or updating the plugin already re-probes, so a
                // failed spawn here is not a file that went missing under a
                // registry that still points at it.
                None => return,
            }
        };
        let gone = match &resolution {
            // An unavailable slot is already evicted; nothing to do.
            Resolution::Unavailable => return,
            Resolution::Executable(path) => !path.is_file(),
            Resolution::NodeScript { node, script } => !node.is_file() || !script.is_file(),
        };
        if gone {
            self.evict_app(harness);
            eprintln!(
                "harness '{harness}' failed to spawn and its files are gone - marked unavailable until a re-probe"
            );
        }
    }

    /// The daemon is exiting: sweep every live session
    /// through the same bounded drain stop uses, so harness children do
    /// not outlive the daemon (opencode serve children have null stdin
    /// and never see EOF). All at once: one App that hangs must not use up
    /// the time the others have. The whole sweep is bounded by the caller,
    /// and the store's own reconcile heals whatever the bound cuts off.
    pub async fn shutdown_all(self: &Arc<Self>) {
        self.leaving.store(true, AtomicOrdering::SeqCst);
        self.stop_app_checks().await;
        self.end_early_start().await;
        let ids: Vec<SessionId> = self.sessions.lock().await.keys().copied().collect();
        let mut chats = tokio::task::JoinSet::new();
        for id in ids {
            let supervisor = Arc::clone(self);
            chats.spawn(async move { supervisor.shut_down(&id).await });
        }
        while chats.join_next().await.is_some() {}
        self.put_reports_away().await;
    }

    async fn shut_down(&self, id: &SessionId) {
        let entry = {
            let sessions = self.sessions.lock().await;
            sessions.get(id).map(|e| Arc::clone(&e.driver))
        };
        let Some(driver) = entry else { return };
        let _ = driver.lock().await.shutdown().await;
        // Drain with the same quiescence evidence stop uses: the
        // transcript's tail lands before the process goes, and a
        // quiet session (a print-mode harness between prompts, no
        // process, nothing draining) is recognized by its seq
        // stopping - not by burning the whole bound.
        let bound = tokio::time::Instant::now() + STOP_DRAIN_BOUND;
        let mut last_seq = self.with_store(|s| s.next_seq(id));
        let mut quiet = tokio::time::Instant::now() + STOP_DRAIN_QUIET;
        loop {
            let settled = self
                .session(id)
                .map(|s| !s.status.is_alive())
                .unwrap_or(true);
            if settled || tokio::time::Instant::now() >= bound {
                break;
            }
            tokio::time::sleep(STOP_DRAIN_SLICE).await;
            let seq = self.with_store(|s| s.next_seq(id));
            if seq != last_seq {
                last_seq = seq;
                quiet = tokio::time::Instant::now() + STOP_DRAIN_QUIET;
            } else if tokio::time::Instant::now() >= quiet {
                break;
            }
        }
    }

    /// Resume a stopped/failed session on its harness's own conversation
    /// (claude `--resume=<id>`, codex `thread/resume`, pi `--session`, …).
    pub async fn resume(self: &Arc<Self>, id: &SessionId) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        // The user's writing started it already (early.rs): this goes on
        // with that App once it is up.
        let woken = self.woken(id).await;
        self.keeps_awake(id);
        if woken {
            self.ledger.set_stopped(id, false);
            return self.session(id);
        }
        if self.session(id)?.next_app.is_some() {
            self.settle_next_app(id).await?;
            // The move may have started the App already.
            let session = self.session(id)?;
            if session.status.is_alive() {
                return Ok(session);
            }
        }
        let _change = Moving::reserve(id)?;
        self.resume_here(id, true).await
    }

    /// The resume itself, for whoever holds the chat's move slot. `goes_on`:
    /// someone goes on with the chat. A restart with other settings or in a
    /// new folder leaves it as stopped as it was.
    async fn resume_here(
        self: &Arc<Self>,
        id: &SessionId,
        goes_on: bool,
    ) -> Result<Session, SupervisorError> {
        let this = Arc::clone(self);
        let id = *id;
        outlive_the_caller(async move { this.start_again(&id, goes_on).await }).await
    }

    /// Start a stopped chat's App again on the conversation it had.
    async fn start_again(
        self: &Arc<Self>,
        id: &SessionId,
        goes_on: bool,
    ) -> Result<Session, SupervisorError> {
        let session = self.session(id)?;
        if session.status.is_alive() {
            return Err(SupervisorError::Conflict(format!(
                "session {id} is already running"
            )));
        }
        // Stopped while its first start was under way: that App is not
        // gone yet, and two would answer for one chat.
        if self.is_starting(id) {
            return Err(SupervisorError::Conflict(
                "The chat is still stopping.".into(),
            ));
        }
        if session.carry_transcript.is_none() && session.next_turn > 0 {
            self.refuse_open_elsewhere(&session).await?;
            self.catch_up_outside(id).await?;
        }
        // A chat that moved where its harness's conversation couldn't follow
        // starts a fresh one there; its next message carries the chat so far
        // (carry.rs).
        let harness_ref = match session.carry_transcript {
            Some(_) => {
                // A fresh conversation has been told nothing.
                self.ledger.started_over(id);
                None
            }
            // A chat stopped before its first message has nothing to go
            // back to and nothing to lose: it starts a fresh conversation.
            // Codex and Pi name one at once and save it with that message.
            None if session.next_turn == 0 => None,
            None => Some(session.harness_session_ref.clone().ok_or_else(|| {
                SupervisorError::Conflict(
                    "the harness never reported a conversation to resume".to_string(),
                )
            })?),
        };
        // The plugins and the account need nothing from each other.
        let account = session.app_account_id.as_deref();
        let ready = async {
            let plan = self.plan_lease(account).await?;
            self.app_needed(&session.harness).await?;
            self.confirm_account(&session.harness, account).await?;
            Ok::<_, SupervisorError>(plan)
        };
        let (notes, plan) = tokio::join!(self.rerun_plugin_commands(&session.harness), ready);
        let plan = plan?;
        let (backend, opts, grant) = self.relaunch_options(&session, harness_ref, plan.as_ref())?;
        let tool_hook = opts.tool_hook.is_some();
        let folder_limited = opts.folder_limit.is_some();
        let started = opts.account.clone();
        let (driver, rx) = match backend.spawn(opts).await {
            Ok(pair) => pair,
            Err(e) => {
                // Lazy eviction: a resume that fails
                // while the resolved files are gone is the same uninstall
                // a create would see.
                self.evict_harness_if_gone(&session.harness);
                return Err(folder_limit::start_failed(e));
            }
        };
        let entry = SessionEntry::new(driver, session.permission_mode);
        let generation = {
            let mut process = lock_recovering(&entry.process);
            process.plan_generation = plan.as_ref().map(|lease| lease.generation);
            process.tool_hook = tool_hook;
            process.folder_limited = folder_limited;
            process.grant = grant;
            process.generation
        };
        self.sessions.lock().await.insert(*id, entry);
        if goes_on {
            self.ledger.set_stopped(id, false);
        }
        let mut events = vec![EventPayload::SessionStatusChanged {
            status: SessionStatus::Starting,
            reason: None,
        }];
        events.extend(
            notes
                .into_iter()
                .map(|text| EventPayload::NoteAdded { text }),
        );
        self.emit_all(id, events)?;
        self.spawn_pump(*id, generation, rx);
        self.leave_lost_account(id, started.as_ref()).await?;
        self.session(id)
    }

    fn relaunch_options(
        &self,
        session: &Session,
        resume: Option<String>,
        plan: Option<&crate::app_accounts::PlanLease>,
    ) -> Result<
        (
            Backend,
            openremote_harness::SpawnOptions,
            Option<openremote_gateway::server::Grant>,
        ),
        SupervisorError,
    > {
        let backend = self.backend(&session.harness).ok_or_else(|| {
            SupervisorError::Harness(format!("harness '{}' is not available", session.harness))
        })?;
        let account = self.account_launch(
            &session.harness,
            session.app_account_id.as_deref(),
            session.endpoint_id.as_deref(),
        )?;
        let connection = if account.is_some() {
            None
        } else {
            self.chat_connection(session)?
        };
        let bound = connection
            .map(|c| self.bind(&session.id, &session.harness, &c, session.model.as_deref()))
            .transpose()?;
        let (endpoint, grant) = bound.map_or((None, None), |b| (Some(b.endpoint), b.grant));
        let depth = session.parent.as_ref().map_or(0, |p| p.depth);
        let opts = self.limit_to_folder(
            session,
            openremote_harness::SpawnOptions {
                cwd: session.workspace.clone().unwrap_or_else(Self::home_dir),
                model: session.model.clone(),
                endpoint,
                effort: session.effort.clone(),
                permission_mode: session.permission_mode.clone(),
                fork: resume.is_some() && self.starts_as_copy(session),
                resume,
                include_deltas: true,
                fast: session.fast,
                mcp_servers: self.mcp_servers_for(
                    &session.id,
                    &session.harness,
                    session.workspace.as_deref(),
                ),
                plugin_dirs: self.plugin_dirs(session.workspace.as_deref()),
                allowed_tools: self.allowed_tools(&session.id, &session.harness),
                state_dir: Some(self.harness_state_dir(&session.harness)),
                account,
                codex_plan_token: plan.map(|lease| lease.token.clone()),
                extra_env: self.session_env_for(&session.id, depth),
                tool_hook: self.tool_hook_for(&session.id, &session.harness, plan.is_some()),
                folder_limit: None,
                prompt_suggestions: self.wants_suggestions(session),
            },
        )?;
        Ok((backend, opts, grant))
    }

    /// Called under the session order lock before opening or dequeuing a turn.
    async fn bind_prompt_permission(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
    ) -> Result<(), SupervisorError> {
        let session = self.session(id)?;
        let generation = lock_recovering(&entry.process).generation;
        if entry.stopping.load(AtomicOrdering::SeqCst)
            || !session.status.is_alive()
            || !self.is_current_process(id, generation).await
        {
            return Err(SupervisorError::Conflict(
                "the chat is no longer running".into(),
            ));
        }
        let busy = self.turn_running(id)?;
        // A source that was removed or turned off takes no more turns, even
        // from an App that still knows its address.
        if !busy {
            self.chat_connection(&session)?;
        }
        // Never interrupt an in-flight turn to rotate credentials. Before
        // the next turn, refresh once per account and resume at the saved
        // thread if the running app-server holds an older access token.
        let plan = if busy {
            None
        } else {
            self.plan_lease(session.app_account_id.as_deref()).await?
        };
        // The bot may have been given the limit, or let out of it, since this
        // process started. Words can't join a turn that runs without it.
        let limited = self.folder_limited(&session)?;
        let limit_changed = lock_recovering(&entry.process).folder_limited != limited;
        if busy && limited && limit_changed {
            return Err(SupervisorError::Conflict(
                "This bot is now limited to its folder. Queue the message, or stop the reply first."
                    .into(),
            ));
        }
        // An added account that is signed out takes no more turns.
        if !busy && plan.is_none() {
            if let Some(why) = self.account_lost(&session).await {
                return Err(SupervisorError::Conflict(why));
            }
            if self.account_in_doubt(&session) {
                self.recheck_account(&session).await?;
            }
        }
        // What the original App added since is not in this process's memory.
        let missed = if busy || session.carry_transcript.is_some() || session.next_turn == 0 {
            false
        } else {
            let this = self.this.upgrade().expect("live supervisor");
            this.missed_outside(&session).await?
        };
        // It may have raised the turn the chat is at.
        let session = if missed { self.session(id)? } else { session };
        let new_plan_generation = plan.as_ref().map(|lease| lease.generation);
        let needs_rotation = new_plan_generation.is_some()
            && lock_recovering(&entry.process).plan_generation != new_plan_generation;
        // A plugin turned on since this process started wants to know of its
        // tool calls: the chat goes on from here with it, between turns and
        // only where there is a conversation to go back to. An App saves one
        // with the first message it gets, and a message stopped before that
        // left a turn all the same: a reply is the proof. Grok starts a
        // process for each message and needs none.
        let tool_hook = (!busy
            && !limited
            && !lock_recovering(&entry.process).tool_hook
            && (session.harness_session_ref.is_some() || session.next_turn == 0))
            .then(|| {
                let on_plan = self.on_plan(&session);
                self.tool_hook_for(id, &session.harness, on_plan)
            })
            .flatten()
            .filter(|_| session.next_turn == 0 || session.harness == "grok" || self.has_reply(id));
        // Each message starts its own Grok, and plugins may have changed.
        if !busy && session.harness == "grok" {
            let allowed = self.allowed_tools(id, &session.harness);
            if let SessionDriver::Grok(grok) = &mut *entry.driver.lock().await {
                grok.set_allowed_tools(allowed);
            }
        }
        if lock_recovering(&entry.process).permission == session.permission_mode
            && !needs_rotation
            && !missed
            && !limit_changed
            && !lock_recovering(&entry.process).signed_out
            && tool_hook.is_none()
        {
            return Ok(());
        }
        let mut driver = entry.driver.lock().await;
        if busy {
            // Steering belongs to the current turn. Opening any other
            // turn on this process would use the previous permission.
            if driver.steers_mid_turn() {
                return Ok(());
            }
            return Err(SupervisorError::Conflict(
                "a reply is in progress - queue the message to use the new permission".into(),
            ));
        }
        if let SessionDriver::Grok(grok) = &mut *driver {
            grok.set_next_permission(session.permission_mode.clone());
            let mut process = lock_recovering(&entry.process);
            process.permission = session.permission_mode;
            if tool_hook.is_some() {
                grok.set_tool_hook(tool_hook);
                process.tool_hook = true;
            }
            return Ok(());
        }
        if let SessionDriver::Agy(agy) = &mut *driver {
            agy.set_next_permission(session.permission_mode.clone());
            lock_recovering(&entry.process).permission = session.permission_mode;
            return Ok(());
        }
        // As in `start_again`: a fork, or a chat that moved, has not reached
        // this App yet. What the App named at its start holds nothing, and it
        // refuses to go back to it. The next message carries the chat so far.
        let starts_fresh = session.carry_transcript.is_some();
        // As before any start on an added account.
        if plan.is_none() {
            self.recheck_account(&session).await?;
        }
        if starts_fresh {
            self.ledger.started_over(id);
        }
        let conversation = session
            .harness_session_ref
            .clone()
            .filter(|_| session.next_turn > 0 && !starts_fresh);
        let (backend, opts, grant) =
            self.relaunch_options(&session, conversation, plan.as_ref())?;
        let tool_hook = opts.tool_hook.is_some();
        let folder_limited = opts.folder_limit.is_some();
        let supervisor = self.this.upgrade().expect("live supervisor");
        driver.shutdown().await?;
        let (replacement, rx) = match backend.spawn(opts).await {
            Ok(pair) => pair,
            Err(error) => {
                self.evict_harness_if_gone(&session.harness);
                self.emit_all(
                    id,
                    vec![EventPayload::SessionStatusChanged {
                        status: SessionStatus::Failed,
                        reason: Some(error.to_string()),
                    }],
                )?;
                self.settle_terminal_locked(id, false).await?;
                return Err(folder_limit::start_failed(error));
            }
        };
        let generation = Uuid::new_v4();
        *driver = replacement;
        *lock_recovering(&entry.process) = ProcessBinding {
            generation,
            permission: session.permission_mode,
            pending_steers: None,
            retry_told: None,
            plan_generation: new_plan_generation,
            tool_hook,
            signed_out: false,
            folder_limited,
            grant,
        };
        forget_live_settings(id);
        lock_recovering(&self.stderr_ring).remove(id);
        supervisor.take_over(id, generation, rx)
    }

    /// Read the process that now runs the chat, then settle what the one
    /// before it held. In that order: a failed write must not leave a live
    /// process that nobody listens to. The caller holds the chat's order lock,
    /// so nothing the new process says is applied before the old is settled.
    fn take_over(
        self: &Arc<Self>,
        id: &SessionId,
        generation: Uuid,
        rx: mpsc::Receiver<DriverEvent>,
    ) -> Result<(), SupervisorError> {
        self.spawn_pump(*id, generation, rx);
        self.forget_replaced_process(id)
    }

    /// What the process just replaced held went with it: its open requests can
    /// no longer be answered, and Claude Code's grants for the chat are gone.
    fn forget_replaced_process(&self, id: &SessionId) -> Result<(), SupervisorError> {
        self.forget_tasks(id);
        let mut payloads: Vec<EventPayload> = self
            .decisions(id)
            .iter()
            .filter(|d| d.state == DecisionState::Pending)
            .map(|d| EventPayload::DecisionRetired {
                decision_id: d.id,
                by: None,
            })
            .collect();
        let had_grants = !self.session(id)?.approved_tools.is_empty();
        self.with_store(|s| s.retire_pending(id))?;
        let session = self.session(id)?;
        if had_grants && session.approved_tools.is_empty() {
            payloads.push(EventPayload::SessionUpdated {
                session: session.clone(),
            });
        }
        if session.status == SessionStatus::Waiting {
            payloads.push(EventPayload::SessionStatusChanged {
                status: SessionStatus::Idle,
                reason: None,
            });
        }
        if !payloads.is_empty() {
            self.emit_all(id, payloads)?;
        }
        Ok(())
    }

    /// Move a chat into `project`, one of this machine's projects, or out of
    /// every project with `None` - it then works in the home folder.
    ///
    /// A chat with a turn in flight is refused: the turn would be cut off
    /// mid-work. A chat whose harness is up but idle stops and starts again in
    /// the new folder, ready for its next message; a stopped one starts there
    /// when it is resumed. The chat's own transcript is the daemon's and does
    /// not move with it; the harness's conversation is the harness's to find
    /// again, and a move never rewrites its files.
    pub async fn move_chat(
        self: &Arc<Self>,
        id: &SessionId,
        project: Option<&ProjectId>,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let target = match project {
            None => None,
            Some(project) => {
                let folders = self
                    .with_store(|s| s.project(project).map(|p| p.folders.clone()))
                    .map_err(|_| {
                        SupervisorError::NotFound(
                            "that project isn't registered on this machine".into(),
                        )
                    })?;
                let session = self.session(id)?;
                if session
                    .workspace
                    .as_ref()
                    .is_some_and(|folder| folders.contains(folder))
                {
                    return Ok(session);
                }
                let folder = folders.first().cloned().ok_or_else(|| {
                    SupervisorError::Conflict("that project has no folder".into())
                })?;
                if !folder.is_dir() {
                    return Err(SupervisorError::Conflict(format!(
                        "{} isn't a folder on this machine any more",
                        folder.display()
                    )));
                }
                Some(folder)
            }
        };
        self.move_chat_to_folder(id, target).await
    }

    /// Move a chat into `target` (a folder on this machine), or into the
    /// home folder when `target` is None, with the same rules as moving it
    /// between projects: a running turn refuses, an idle App restarts there,
    /// and the conversation follows. A chat leaving its own worktree takes
    /// this path back to the folder it came from.
    pub async fn move_chat_to_folder(
        self: &Arc<Self>,
        id: &SessionId,
        target: Option<std::path::PathBuf>,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        if let Some(folder) = &target {
            if !folder.is_dir() {
                return Err(SupervisorError::Conflict(format!(
                    "{} isn't a folder on this machine any more",
                    folder.display()
                )));
            }
        }
        if self.session(id)?.workspace == target {
            return self.session(id);
        }
        // A turn that opens while the project is looked up still wins: the
        // rule runs again under the move slot, just before the stop.
        refuse_busy(&self.session(id)?, self.entry(id).await.is_ok())?;
        let _moving = Moving::reserve(id)?;
        let live = self.entry(id).await.is_ok();
        refuse_busy(&self.session(id)?, live)?;
        if live {
            match self.stop_for(id, StopFor::Restart).await {
                // Stopped by someone else meanwhile: just as quiet.
                Ok(_) | Err(SupervisorError::NotFound(_)) => {}
                Err(err) => return Err(err),
            }
        }
        let before = self.session(id)?;
        // The harness's own conversation follows where it can (carry.rs);
        // where it can't, the chat's next message carries the chat so far.
        let follows = self.follows(&before, target.as_deref()).await;
        let mut note = move_note(&before, target.as_deref());
        if !follows {
            if let Some(left) = self.left_behind_note(&before) {
                note.push_str(&left);
            }
        }
        let session = self
            .with_store(|s| {
                let carry_from = s.next_seq(id);
                s.set_session_workspace(id, target.clone())?;
                if follows {
                    s.set_carry_transcript(id, None, false)
                } else {
                    // The harness granted its tools to the conversation that
                    // stays behind.
                    s.set_carry_transcript(id, Some(carry_from), true)
                }
            })
            .map_err(store_error)?;
        self.emit_all(
            id,
            vec![
                EventPayload::NoteAdded { text: note },
                EventPayload::SessionUpdated {
                    session: session.clone(),
                },
            ],
        )?;
        if live {
            if let Err(err) = self.resume_here(id, false).await {
                // The move stands: the chat says why it could not start in the
                // new folder, and Resume tries again.
                let _ = self.emit_all(
                    id,
                    vec![EventPayload::SessionStatusChanged {
                        status: SessionStatus::Failed,
                        reason: Some(format!("couldn't start in the new folder: {err}")),
                    }],
                );
            }
        }
        self.session(id)
    }

    /// Answer a pending decision: route it to the harness with its own
    /// correlation id and choice word, record it, and let the turn continue
    /// (or settle, when the choice interrupts it).
    pub async fn answer_decision(
        &self,
        decision_id: &DecisionId,
        answer: DecisionReply,
    ) -> Result<Decision, SupervisorError> {
        self.answer_decision_by(decision_id, answer, None).await
    }

    /// As [`Self::answer_decision`], for the teammate `by` this chat is handed
    /// to: the chat shows who answered.
    pub(crate) async fn answer_decision_by(
        &self,
        decision_id: &DecisionId,
        answer: DecisionReply,
        by: Option<&str>,
    ) -> Result<Decision, SupervisorError> {
        let decision = self.decision(decision_id)?;
        self.ensure_here(&decision.session_id)?;
        if decision.state != DecisionState::Pending {
            return Err(SupervisorError::Conflict(
                "the decision is no longer pending".into(),
            ));
        }
        // It holds for every agent of this computer, not only for the chat
        // that was handed on.
        if by.is_some() && team::far::machine_asked(&decision).is_some() {
            return Err(SupervisorError::Conflict(
                "Only the owner of this chat can say which machines its agents use.".into(),
            ));
        }
        let harness_ref = decision.harness_ref.clone().ok_or_else(|| {
            SupervisorError::Conflict("the decision has no harness reference".into())
        })?;
        let session_id = decision.session_id;
        let entry = self.entry(&session_id).await?;

        // The order lock is held ACROSS the answer write: the harness's
        // consequence events (tool results, turn completion) arrive on the
        // pump while we emit, and without this the pump can grab the lock
        // first - recording the consequence before the answer itself. The
        // write never needs the pump, so holding across it is deadlock-free.
        let _order = entry.order.lock().await;
        if self.decision(decision_id)?.state != DecisionState::Pending {
            return Err(SupervisorError::Conflict(
                "the decision is no longer pending".into(),
            ));
        }
        let (choice, reply) = answer.for_decision(&decision)?;
        if let Some(refusal) = refuse_choice(&decision, &choice) {
            return Err(SupervisorError::Conflict(refusal));
        }
        let other_blocking = self.with_store(|store| {
            store
                .decisions(&session_id)
                .iter()
                .any(|decision| decision.id != *decision_id && decision.blocks_turn())
        });
        let answered = match team::far::machine_asked(&decision) {
            // RMA's own question, which the App knows nothing of.
            Some(machine) => {
                self.machine_answered(&machine, &choice)?;
                Ok(openremote_harness::AnswerOutcome::default())
            }
            None => {
                entry
                    .driver
                    .lock()
                    .await
                    .answer(
                        &harness_ref,
                        &choice,
                        &decision.harness_request,
                        decision.tool_name.as_deref(),
                    )
                    .await
            }
        };
        let outcome = match answered {
            // The App settled it and the word of that was lost. No turn's end
            // closes a subagent's request, so it is closed here.
            Err(openremote_harness::DriverError::NotFound(err)) if decision.from_subagent() => {
                eprintln!("session {session_id}: a subagent's request is gone: {err}");
                self.close_request(&session_id, &harness_ref)?;
                return Err(SupervisorError::Conflict(
                    "The App no longer waits for this answer, so the request is closed.".into(),
                ));
            }
            answered => answered?,
        };
        {
            let mut payloads = vec![EventPayload::DecisionResponded {
                decision_id: *decision_id,
                choice,
                reply,
                by: by.map(str::to_string),
            }];
            // The harness's own session-scope word granted the tool for the
            // rest of the chat - record it and let the fresh session ride
            // out so the console renders "«tool» allowed for this chat".
            if let Some(tool) = &outcome.session_grant {
                self.with_store(|s| s.note_approved_tool(&session_id, tool))?;
                if let Ok(session) = self.session(&session_id) {
                    payloads.push(EventPayload::SessionUpdated { session });
                }
            }
            // Choices that continue the turn move the session back to
            // working; interrupting choices let the boundary event settle it.
            // A subagent's choice interrupts only the subagent's own turn.
            if (!outcome.interrupts_turn || decision.from_subagent())
                && decision.blocks_turn()
                && !other_blocking
                && self.session(&session_id)?.status == SessionStatus::Waiting
            {
                payloads.push(EventPayload::SessionStatusChanged {
                    status: self.settled_status(&session_id),
                    reason: None,
                });
            }
            self.emit_all(&session_id, payloads)?;
        }
        // The queue waited for the answer when no turn runs to end.
        if !self.turn_running(&session_id)? {
            self.drain_soon(&session_id);
        }
        self.decision(decision_id)
    }

    /// Ask a chat whose App is still starting to stop once it is up. False
    /// when no start of that chat is under way.
    fn ask_start_to_stop(&self, id: &SessionId) -> bool {
        match lock_recovering(&self.starting).get_mut(id) {
            Some(asked) => {
                *asked = true;
                true
            }
            None => false,
        }
    }

    /// Whether a chat's App is still starting.
    fn is_starting(&self, id: &SessionId) -> bool {
        lock_recovering(&self.starting).contains_key(id)
    }

    async fn entry(&self, id: &SessionId) -> Result<SessionEntry, SupervisorError> {
        let sessions = self.sessions.lock().await;
        let entry = sessions
            .get(id)
            .ok_or_else(|| SupervisorError::NotFound(format!("session {id} is not running")))?;
        Ok(SessionEntry {
            driver: Arc::clone(&entry.driver),
            process: Arc::clone(&entry.process),
            order: Arc::clone(&entry.order),
            stopping: Arc::clone(&entry.stopping),
            leave: Arc::clone(&entry.leave),
            sending: Arc::clone(&entry.sending),
            cancels: Arc::clone(&entry.cancels),
            hooking: Arc::clone(&entry.hooking),
            done: None,
        })
    }

    // ---- the queue: messages that wait for the running turn to end ----

    /// The event that holds a waiting queue, when there is one to hold.
    fn hold_payload(&self, id: &SessionId) -> Option<EventPayload> {
        let session = self.session(id).ok()?;
        (!session.queue.is_empty() && !session.queue_paused).then_some(EventPayload::QueueChanged {
            queue: session.queue,
            paused: true,
        })
    }

    fn hold_queue(&self, id: &SessionId) -> Result<(), SupervisorError> {
        match self.hold_payload(id) {
            Some(payload) => self.emit_all(id, vec![payload]).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Write the queue as it now stands. An empty queue is never held.
    fn emit_queue(
        &self,
        id: &SessionId,
        queue: Vec<QueuedMessage>,
        paused: bool,
    ) -> Result<(), SupervisorError> {
        let paused = paused && !queue.is_empty();
        self.emit_all(id, vec![EventPayload::QueueChanged { queue, paused }])
            .map(|_| ())
    }

    /// The session's order lock while a driver is live. A stopped chat
    /// has no pump to race, so its queue changes need none.
    async fn order_of(&self, id: &SessionId) -> Option<Arc<AsyncMutex<()>>> {
        self.sessions
            .lock()
            .await
            .get(id)
            .map(|e| Arc::clone(&e.order))
    }

    /// Queue a message behind the running turn. A chat with no turn
    /// running takes it at once.
    pub async fn queue_add(&self, id: &SessionId, text: &str) -> Result<Session, SupervisorError> {
        self.queue_add_with(id, text, Vec::new()).await
    }

    /// Queue a message with pictures: they are kept at once, and the queue
    /// holds where they are.
    pub async fn queue_add_with(
        &self,
        id: &SessionId,
        text: &str,
        images: Vec<NewImage>,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        self.queue_add_as(id, text, Writer::default(), images).await
    }

    /// Queue a message from a teammate this chat is handed to.
    pub(crate) async fn queue_add_by(
        &self,
        id: &SessionId,
        text: &str,
        email: &str,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        self.queue_add_as(id, text, Writer::teammate(email), Vec::new())
            .await
    }

    /// Queue a message another agent sent: it waits behind the running
    /// turn like any other, and the chat shows whose it is.
    pub async fn queue_add_from(
        &self,
        id: &SessionId,
        text: &str,
        origin: Origin,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        self.queue_add_as(id, text, Writer::agent(Some(&origin)), Vec::new())
            .await
    }

    async fn queue_add_as(
        &self,
        id: &SessionId,
        text: &str,
        writer: Writer<'_>,
        images: Vec<NewImage>,
    ) -> Result<Session, SupervisorError> {
        let from_agent = writer.origin.is_some();
        if !from_agent {
            self.user_acted(id);
        }
        // A command that can't run here is refused now, not when its turn
        // comes and nobody is looking.
        if !from_agent {
            if let slash::Verdict::Refuse(why) = self.slash_verdict(id, text, false)? {
                return Err(SupervisorError::Conflict(why));
            }
        }
        self.wake_if_asleep(id).await?;
        {
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            let kept = self.keep_images(id, &images)?;
            let session = self.session(id)?;
            let mut queue = session.queue;
            queue.push(QueuedMessage {
                id: Uuid::new_v4().to_string(),
                text: text.to_string(),
                at: now_ms(),
                origin: writer.origin.cloned(),
                by: writer.by.map(str::to_string),
                images: kept,
            });
            self.emit_queue(id, queue, session.queue_paused)?;
        }
        self.wake_waits_of(id);
        // The message is kept either way, and the chat says what went wrong.
        // Told that it failed, the user would write it a second time. An
        // agent reads no notes, so it is told.
        let sent = self.drain_queue(id).await;
        if from_agent {
            sent?;
        }
        // With no App up, no turn will end and send it on. One that is still
        // starting sends it once it is up.
        if self.entry(id).await.is_err() && !self.is_starting(id) && self.entry(id).await.is_err() {
            self.hold_queue(id)?;
        }
        self.session(id)
    }

    /// Take one message out of the queue. Already gone is fine: two
    /// devices removing the same message agree.
    pub async fn queue_remove(
        &self,
        id: &SessionId,
        item: &str,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        {
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            let session = self.session(id)?;
            if let Some(message) = session.queue.iter().find(|m| m.id == item) {
                self.ledger.owed_removed(id, &message.text);
                let queue = session.queue.into_iter().filter(|m| m.id != item).collect();
                self.emit_queue(id, queue, session.queue_paused)?;
            }
        }
        self.session(id)
    }

    /// Steer: put a message into the running turn now. Claude and codex
    /// fold it into the turn; pi and opencode take it on their own wire.
    /// A harness that runs one process per prompt cannot take input
    /// mid-turn, so the turn is interrupted and the message runs next.
    /// With nothing running it simply sends - starting a stopped chat
    /// first.
    pub async fn steer(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
    ) -> Result<(), SupervisorError> {
        self.steer_as(id, text, Writer::default(), &[], false).await
    }

    /// Steer a message with pictures, kept first.
    pub async fn steer_with(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        images: Vec<NewImage>,
        dismiss_questions: bool,
    ) -> Result<(), SupervisorError> {
        let kept = self.keep_images(id, &images)?;
        self.steer_as(id, text, Writer::default(), &kept, dismiss_questions)
            .await
    }

    /// Steer a message from a teammate this chat is handed to.
    pub(crate) async fn steer_by(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        email: &str,
        dismiss_questions: bool,
    ) -> Result<(), SupervisorError> {
        self.steer_as(id, text, Writer::teammate(email), &[], dismiss_questions)
            .await
    }

    /// Steer a message another agent sent into the running turn.
    pub async fn steer_from(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        origin: &Origin,
    ) -> Result<(), SupervisorError> {
        self.steer_as(id, text, Writer::agent(Some(origin)), &[], false)
            .await
    }

    /// Steer a message whose pictures are already kept.
    async fn steer_as(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        writer: Writer<'_>,
        images: &[ImageRef],
        dismiss_questions: bool,
    ) -> Result<(), SupervisorError> {
        self.ensure_here(id)?;
        refuse_moving(id)?;
        if !self.session(id)?.status.is_alive() {
            self.resume(id).await?;
        }
        let entry = self.entry(id).await?;
        // A subagent's question holds up only the subagent, so dismissing it
        // is no reason to cut the chat's own turn short.
        if dismiss_questions {
            self.refuse_subagent_requests(id, true).await;
        }
        let order = entry.order.lock().await;
        if entry.stopping.load(AtomicOrdering::SeqCst) {
            // One that falls asleep has no turn to steer: it is woken.
            if self.sleeps(id) {
                drop(order);
                return self.prompt_as(id, text, writer, images).await;
            }
            return Err(SupervisorError::Conflict("The chat is stopping.".into()));
        }
        let (per_prompt, steers_mid_turn) = {
            let driver = entry.driver.lock().await;
            (driver.per_prompt_process(), driver.steers_mid_turn())
        };
        // A message still with the hooks is replaced outright: its App has
        // nothing to interrupt yet.
        if per_prompt || !steers_mid_turn {
            self.drop_held(id, &entry).await?;
        }
        let turn_open = self.turn_running(id)?;
        let dismiss = if dismiss_questions && turn_open {
            let decisions = self.decisions(id);
            let question = decisions.iter().any(|d| {
                d.state == DecisionState::Pending
                    && !d.from_subagent()
                    && d.kind == openremote_core::DecisionKind::Question
            });
            if question
                && decisions.iter().any(|d| {
                    d.blocks_turn()
                        && !d.from_subagent()
                        && d.kind != openremote_core::DecisionKind::Question
                })
            {
                return Err(SupervisorError::Conflict(
                    "Respond to the pending approval before sending now.".into(),
                ));
            }
            question
        } else {
            false
        };
        if !dismiss {
            self.require_no_question(id)?;
        }
        if turn_open && (dismiss || per_prompt || !steers_mid_turn) {
            // Validate slash commands and image support before interrupting
            // the running turn so a refusal leaves the active turn intact.
            if let slash::Verdict::Refuse(why) = self.slash_verdict(id, text, false)? {
                return Err(SupervisorError::Conflict(why));
            }
            self.harness_images(&entry, images).await?;
            let (delivered, receiver) = if dismiss {
                let (tx, rx) = oneshot::channel();
                (Some(tx), Some(rx))
            } else {
                (None, None)
            };
            let ticket = Uuid::new_v4();
            {
                let mut next = lock_recovering(&self.steer_next);
                if next.contains_key(id) {
                    return Err(SupervisorError::Conflict(
                        "A message is already waiting for this turn to stop.".into(),
                    ));
                }
                next.insert(
                    *id,
                    Steered {
                        ticket,
                        turn: self.current_turn(id),
                        already_shown: false,
                        text: text.to_string(),
                        origin: writer.origin.cloned(),
                        by: writer.by.map(str::to_string),
                        images: images.to_vec(),
                        delivered,
                    },
                );
            }
            let asked = match self.ask_to_stop(&entry).await {
                Ok(true) => Ok(()),
                Ok(false) => Err(SupervisorError::Conflict(format!(
                    "{} does not react, so your message was not sent. Stop the chat to start it again.",
                    self.app_of(id)
                ))),
                Err(err) => Err(err),
            };
            if let Err(err) = asked {
                lock_recovering(&self.steer_next).remove(id);
                return Err(err);
            }
            if receiver.is_none() {
                self.expect_turn_end(id, ticket);
            }
            drop(order);
            if let Some(mut receiver) = receiver {
                // A driver can accept an interrupt but never report its
                // boundary. Expire only work not yet claimed by after_turn.
                let result = match tokio::time::timeout(Duration::from_secs(10), &mut receiver)
                    .await
                {
                    Ok(result) => result,
                    Err(_) => {
                        let removed = {
                            let mut pending = lock_recovering(&self.steer_next);
                            if pending.get(id).is_some_and(|m| m.ticket == ticket) {
                                pending.remove(id).is_some()
                            } else {
                                false
                            }
                        };
                        if removed {
                            return Err(SupervisorError::Conflict("The App did not stop waiting for an answer. Your message was not sent.".into()));
                        }
                        receiver.await
                    }
                };
                return result.map_err(|_| {
                    SupervisorError::Conflict(
                        "The App stopped before your message could be sent.".into(),
                    )
                })?;
            }
            return Ok(());
        }
        drop(order);
        self.prompt_as(id, text, writer, images).await
    }

    /// Steer one queued message: it leaves the queue and goes in now. If
    /// it could not go in, it goes back to the front of the queue.
    pub async fn queue_steer(
        self: &Arc<Self>,
        id: &SessionId,
        item: &str,
    ) -> Result<(), SupervisorError> {
        self.ensure_here(id)?;
        let _sending_on = tell::SendingOn::new(self, id);
        let message = {
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            self.require_no_question(id)?;
            let session = self.session(id)?;
            let Some(message) = session.queue.iter().find(|m| m.id == item).cloned() else {
                return Err(SupervisorError::NotFound(format!("queued message {item}")));
            };
            let queue = session.queue.into_iter().filter(|m| m.id != item).collect();
            self.emit_queue(id, queue, session.queue_paused)?;
            if self.ledger.is_pointless(id, &message.text) {
                return Ok(());
            }
            message
        };
        if let Err(err) = self
            .steer_as(
                id,
                &message.text,
                Writer::of(&message),
                &message.images,
                false,
            )
            .await
        {
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            if let Ok(session) = self.session(id) {
                let mut queue = session.queue;
                queue.insert(0, message);
                let _ = self.emit_queue(id, queue, session.queue_paused);
            }
            return Err(err);
        }
        Ok(())
    }

    /// Release a held queue and send its next message. A stopped or
    /// failed chat starts again first.
    pub async fn queue_resume(
        self: &Arc<Self>,
        id: &SessionId,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        refuse_moving(id)?;
        if !self.session(id)?.status.is_alive() {
            self.resume(id).await?;
        }
        {
            let order = self.order_of(id).await;
            let _guard = match &order {
                Some(o) => Some(o.lock().await),
                None => None,
            };
            let session = self.session(id)?;
            self.emit_queue(id, session.queue, false)?;
        }
        self.drain_queue(id).await?;
        self.session(id)
    }

    /// Send the next queued message when nothing is running and the queue
    /// isn't held. Taking it off the queue and opening its turn happen
    /// under one lock, so two turn ends never fire the same slot twice.
    ///
    /// A message that cannot go in stays in the queue, which is then held.
    pub async fn drain_queue(&self, id: &SessionId) -> Result<(), SupervisorError> {
        let sent = self.send_next_queued(id).await;
        if let Err(why) = &sent {
            self.undelivered(id, None, why).await;
        }
        sent
    }

    async fn send_next_queued(&self, id: &SessionId) -> Result<(), SupervisorError> {
        let Ok(entry) = self.entry(id).await else {
            return Ok(());
        };
        let order = entry.order.lock().await;
        let session = self.session(id)?;
        // A chat about to move sends nothing on until it has (next_app.rs).
        if session.queue_paused
            || session.next_app.is_some()
            || entry.stopping.load(AtomicOrdering::SeqCst)
            || lock_recovering(&self.steer_next).contains_key(id)
            || session.queue.is_empty()
            || !session.status.is_alive()
            || self.turn_running(id)?
            // Its answer sends the queue on.
            || self.require_no_question(id).is_err()
        {
            return Ok(());
        }
        let mut queue = session.queue;
        // What RMA had to say can lose its point while it waits.
        let waiting = queue.len();
        while queue
            .first()
            .is_some_and(|m| self.ledger.is_pointless(id, &m.text))
        {
            queue.remove(0);
        }
        if queue.is_empty() {
            return self.emit_queue(id, queue, false);
        }
        if queue.len() != waiting {
            self.emit_queue(id, queue.clone(), false)?;
        }
        let whole = queue.clone();
        // Workers' reports queued one after another are read in one turn.
        let reports = queue.iter().take_while(|m| team::joins_a_batch(m)).count();
        let next = if reports > 1 {
            team::one_turn_of(queue.drain(..reports).collect(), &|origin| {
                self.whole_report(&origin.chat, origin.message)
            })
        } else {
            queue.remove(0)
        };
        // Built before the queue changes: a picture that can't be read
        // leaves the message where it was.
        let pictures = self.harness_images(&entry, &next.images).await?;
        self.bind_prompt_permission(id, &entry).await?;
        self.emit_queue(id, queue, false)?;
        let opened = match self
            .open_prompt_locked(id, &entry, &next.text, Writer::of(&next), &next.images)
            .await
        {
            Ok(opened) => opened,
            Err(why) => {
                self.emit_queue(id, whole, true)?;
                return Err(why);
            }
        };
        drop(order);
        // A queued command was checked when it was queued; one the App runs
        // through its protocol goes that way now.
        if next.origin.is_none() {
            if let slash::Verdict::Driver { action, args } =
                self.slash_verdict(id, &next.text, false)?
            {
                return Box::pin(self.run_command_turn(id, &entry, action, &args)).await;
            }
        }
        self.send_prompt_text(
            id,
            &entry,
            &next.text,
            next.origin.as_ref(),
            pictures,
            opened,
        )
        .await
    }

    /// A turn ended: a steered message goes first, then the App picked for the
    /// next message takes over, then the queue.
    async fn after_turn(&self, id: &SessionId, ended_turn: u64) {
        let Ok(entry) = self.entry(id).await else {
            return;
        };
        let order = entry.order.lock().await;
        let steered = {
            let mut next = lock_recovering(&self.steer_next);
            if next
                .get(id)
                .is_some_and(|pending| pending.turn != ended_turn)
            {
                return;
            }
            next.remove(id)
        };
        let sent = match steered {
            Some(pending) if pending.already_shown => {
                let sent = self.continue_steers(id, &entry, order, pending).await;
                if let Err(why) = &sent {
                    self.undelivered(id, None, why).await;
                }
                sent
            }
            Some(Steered {
                text,
                origin,
                by,
                images,
                delivered,
                ..
            }) => {
                let writer = Writer {
                    origin: origin.as_ref(),
                    by: by.as_deref(),
                };
                let result = self
                    .prompt_with_order(id, &entry, order, &text, writer, &images)
                    .await;
                if let Some(delivered) = delivered {
                    let _ = delivered.send(result);
                    return;
                }
                if let Err(why) = &result {
                    // Its own turn is the sign that the chat shows it.
                    let back = (self.current_turn(id) == ended_turn).then(|| QueuedMessage {
                        id: Uuid::new_v4().to_string(),
                        text,
                        at: now_ms(),
                        origin,
                        by,
                        images,
                    });
                    self.undelivered(id, back, why).await;
                }
                result
            }
            None => {
                drop(order);
                match self.settle_next_app(id).await {
                    Ok(()) => self.drain_queue(id).await,
                    Err(error) => Err(error),
                }
            }
        };
        if let Err(err) = sent {
            eprintln!("session {id}: queue: {err}");
            self.team_unsent(id, ended_turn, &err.to_string()).await;
        }
    }

    // These messages are already in the transcript. Start one fresh turn
    // without posting them a second time or touching the paused queue.
    async fn continue_steers(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        order: tokio::sync::MutexGuard<'_, ()>,
        pending: Steered,
    ) -> Result<(), SupervisorError> {
        if entry.stopping.load(AtomicOrdering::SeqCst)
            || !self.session(id)?.status.is_alive()
            || self.turn_running(id)?
            || self.current_turn(id) != pending.turn
        {
            return Ok(());
        }
        let pictures = self.harness_images(entry, &pending.images).await?;
        self.go_on_with(id, entry, order, &pending.text, None, pictures)
            .await
    }

    /// Start a turn for words the transcript already has.
    async fn go_on_with(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        order: tokio::sync::MutexGuard<'_, ()>,
        text: &str,
        origin: Option<&Origin>,
        pictures: Vec<openremote_harness::Image>,
    ) -> Result<(), SupervisorError> {
        self.bind_prompt_permission(id, entry).await?;
        self.refuse_pointless(id, text)?;
        let (turn, turn_start_seq) = self.begin_prompt_turn(id)?;
        self.emit_all(
            id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
            ],
        )?;
        self.spawn_pre_turn_snapshot(id, turn, turn_start_seq);
        // This turn adds no message of its own; the hooks are told the
        // words it carries on with.
        if self.turn_hooks.get().is_some() {
            lock_recovering(&self.continued).insert((*id, turn), text.to_string());
        }
        let opened = Opened {
            held: self.hold_for_hooks(id, entry, text),
            joined: false,
        };
        drop(order);
        self.send_prompt_text(id, entry, text, origin, pictures, opened)
            .await
    }

    // ---- the pump: driver events → store events → broadcast ----

    async fn is_current_process(&self, id: &SessionId, generation: Uuid) -> bool {
        self.sessions
            .lock()
            .await
            .get(id)
            .is_some_and(|entry| lock_recovering(&entry.process).generation == generation)
    }

    fn spawn_pump(
        self: &Arc<Self>,
        id: SessionId,
        generation: Uuid,
        rx: mpsc::Receiver<DriverEvent>,
    ) {
        self.spawn_pump_after(id, generation, VecDeque::new(), rx);
    }

    /// `spawn_pump`, for an App that has said `held` already.
    fn spawn_pump_after(
        self: &Arc<Self>,
        id: SessionId,
        generation: Uuid,
        mut held: VecDeque<DriverEvent>,
        mut rx: mpsc::Receiver<DriverEvent>,
    ) {
        let supervisor = Arc::clone(self);
        tokio::spawn(async move {
            let mut saw_close = false;
            while let Some(event) = match held.pop_front() {
                Some(event) => Some(event),
                None => rx.recv().await,
            } {
                let (order, stopping) = {
                    let sessions = supervisor.sessions.lock().await;
                    match sessions.get(&id) {
                        Some(entry) => (
                            Arc::clone(&entry.order),
                            entry.stopping.load(AtomicOrdering::SeqCst),
                        ),
                        None => break, // stopped and reaped; nothing left to say
                    }
                };
                if matches!(event, DriverEvent::StdoutClosed) {
                    saw_close = true;
                }
                let turn_ended = matches!(event, DriverEvent::TurnCompleted { .. });
                let guard = order.lock().await;
                if !supervisor.is_current_process(&id, generation).await {
                    return; // replaced at a turn boundary
                }
                let ended_turn = turn_ended.then(|| supervisor.current_turn(&id));
                if turn_ended {
                    if let Ok(entry) = supervisor.entry(&id).await {
                        lock_recovering(&entry.process).pending_steers = None;
                    }
                }
                if let DriverEvent::Initialized {
                    permission_mode, ..
                } = &event
                {
                    if let Ok(entry) = supervisor.entry(&id).await {
                        let mut process = lock_recovering(&entry.process);
                        if process.permission.is_none() {
                            process.permission = permission_mode.clone();
                        }
                    }
                }
                // What the lead of a worker hears of this event is worked
                // out before the event is applied.
                let team_end = supervisor.team_ending(&id, &event, stopping);
                if let Err(err) = supervisor.pump_one(&id, event).await {
                    eprintln!("session {id}: pump error: {err}");
                }
                drop(guard);
                // What waits for the turn's end goes next - a steered
                // message first, then the queue. Its own task: sending
                // takes the order lock the pump just released, and the
                // pump must keep reading the harness meanwhile.
                if let Some(ended_turn) = ended_turn {
                    let supervisor = Arc::clone(&supervisor);
                    tokio::spawn(async move { supervisor.after_turn(&id, ended_turn).await });
                }
                // A worker's report to its lead, likewise on its own task.
                if let Some(end) = team_end {
                    let supervisor = Arc::clone(&supervisor);
                    tokio::spawn(async move { supervisor.team_turn_ended(&id, end).await });
                }
            }
            // The channel ended: the driver dropped
            // its senders. With StdoutClosed applied, the pump_one above
            // settled and removed the entry; without it (a driver that
            // ended its channel without reporting - an opencode watcher
            // that just returned), the entry is a zombie holding a dead
            // session answerable. Remove it and settle what is left.
            if !saw_close {
                supervisor.settle_process_gone(&id, generation).await;
            }
        });
    }

    async fn pump_one(
        self: &Arc<Self>,
        id: &SessionId,
        event: DriverEvent,
    ) -> Result<(), SupervisorError> {
        if matches!(
            &event,
            DriverEvent::OfSubagent(_)
                | DriverEvent::ToolStarted { .. }
                | DriverEvent::ToolResult { .. }
                | DriverEvent::ApprovalRequested { .. }
                | DriverEvent::WentOn
                | DriverEvent::TurnCompleted { .. }
        ) || event.is_words()
        {
            let turn = self.current_turn(id);
            lock_recovering(&self.acted).insert(*id, turn);
        }
        // A subagent's words show in the chat like its own agent's, and say
        // nothing about what that agent has read.
        let event = match event {
            DriverEvent::OfSubagent(event) => *event,
            event => {
                if event.is_words() {
                    self.own_words(id);
                    self.speaks_again(id);
                } else if matches!(event, DriverEvent::ToolStarted { .. }) {
                    self.speaks_again(id);
                }
                event
            }
        };
        match event {
            // Unwrapped above, and never one in another.
            DriverEvent::OfSubagent(_) => {}
            DriverEvent::Initialized {
                session_ref,
                model,
                permission_mode,
            } => {
                let conversation = session_ref.clone();
                let changed = self.with_store(|s| {
                    let session = s.session(id)?;
                    let model = model.filter(|_| takes_model_word(session));
                    // This process may have started before the latest choice.
                    // Its echo may fill a missing default, but never undo a choice.
                    let permission_mode = if session.permission_mode.is_none() {
                        permission_mode
                    } else {
                        None
                    };
                    s.note_session(id, Some(session_ref), model, permission_mode)
                })?;
                self.ledger.began(id, &conversation);
                // A slow-booting harness may deliver init after a prompt
                // already moved the session to working - init only settles
                // a session that is still starting.
                if matches!(
                    self.session(id).map(|s| s.status),
                    Ok(SessionStatus::Starting)
                ) {
                    self.emit_all(
                        id,
                        vec![EventPayload::SessionStatusChanged {
                            status: SessionStatus::Idle,
                            reason: None,
                        }],
                    )?;
                }
                // A model the console didn't have (the first init's echo of
                // a default it now runs) rides as an update - the poll
                // otherwise delays it.
                if changed {
                    if let Ok(session) = self.session(id) {
                        self.emit_all(id, vec![EventPayload::SessionUpdated { session }])?;
                    }
                }
            }
            DriverEvent::CommandsListed { names } => {
                self.note_command_names(id, &names);
            }
            DriverEvent::TurnNamed { id: turn } => {
                if let Some(chats) = self.outside.get() {
                    chats.own_turn(id, turn);
                }
            }
            DriverEvent::TitleReported { title } => self.title_reported(id, &title),
            DriverEvent::ModelReported { model } => {
                // A mid-conversation model fact (opencode's step-start):
                // fold it into the session and tell the console. A repeat
                // of what the session already says is not an event.
                let noted = self.with_store(|s| {
                    let model = s.session(id).is_ok_and(takes_model_word).then_some(model);
                    s.note_session(id, None, model, None)
                })?;
                if noted {
                    if let Ok(session) = self.session(id) {
                        self.emit_all(id, vec![EventPayload::SessionUpdated { session }])?;
                    }
                }
            }
            DriverEvent::SettingsRefused { message } => {
                // The driver would not take a live change, and said why in one
                // sentence. It lands in the transcript as a note so the user
                // reads the reason where they asked for the change. The change
                // was stored when it was written, so it is undone here: the
                // chip and a later resume keep what the harness actually runs.
                let prior = lock_recovering(prior_live_settings()).remove(id);
                if let Some(prior) = prior {
                    let restored = self
                        .with_store(|s| {
                            s.restore_session_settings(id, prior.model, prior.effort, prior.fast)
                        })
                        .map_err(store_error)?;
                    self.emit_all(id, vec![EventPayload::SessionUpdated { session: restored }])?;
                }
                self.emit_all(id, vec![EventPayload::DaemonError { message }])?;
            }
            DriverEvent::AssistantText { text } => {
                let turn = self.current_turn(id);
                let media = self.media_of_reply(id, &text).await;
                self.emit_all(
                    id,
                    vec![EventPayload::MessageAdded {
                        message: openremote_core::ChatMessage {
                            id: Uuid::new_v4().to_string(),
                            turn,
                            role: openremote_core::MessageRole::Assistant,
                            text,
                            origin: None,
                            by: None,
                            images: Vec::new(),
                            media,
                        },
                    }],
                )?;
            }
            DriverEvent::TextDelta { text } => {
                let turn = self.current_turn(id);
                self.emit_all(id, vec![EventPayload::MessageDelta { turn, text }])?;
            }
            DriverEvent::ReasoningText { text } => {
                let turn = self.current_turn(id);
                self.emit_all(id, vec![EventPayload::ReasoningAdded { turn, text }])?;
            }
            DriverEvent::ReasoningDelta { text } => {
                let turn = self.current_turn(id);
                self.emit_all(id, vec![EventPayload::ReasoningDelta { turn, text }])?;
            }
            DriverEvent::ThinkingTokens { tokens } => {
                // The turn this number belongs to, from the same fold the
                // turn-scoped siblings above read: it lets a reader replace a
                // re-reported turn's tally instead of adding to it. The first
                // turn is 0, so the wire field is `Option<u64>`: `Some(0)` is
                // that first turn and `None` is an older daemon that did not
                // say, and a reader must tell the two apart.
                let turn = Some(self.current_turn(id));
                self.emit_all(id, vec![EventPayload::ThinkingTokens { tokens, turn }])?;
            }
            DriverEvent::ToolStarted {
                name,
                input,
                tool_use_id,
                parent_call_id,
            } => {
                let turn = self.current_turn(id);
                self.emit_all(
                    id,
                    vec![EventPayload::ToolStarted {
                        turn,
                        name,
                        input,
                        call_id: call_id_of(tool_use_id),
                        parent_call_id: parent_call_id.and_then(call_id_of),
                    }],
                )?;
            }
            DriverEvent::ToolResult {
                tool_use_id,
                name,
                text,
                is_error,
                images,
                parent_call_id,
            } => {
                let turn = self.current_turn(id);
                // A screenshot's bytes go to the blob store; the event
                // only names it.
                let images = crate::images::keep_tool_images(&self.blobs, *id, &images);
                if let Some(newest) = images.last() {
                    self.shown.note_picture(*id, newest);
                }
                // The user reads what the tool really said.
                let text = self.replaced.original((*id, tool_use_id.clone()), text);
                let mut shown = self.shown.take(id, &text);
                if name == openremote_codex::IMAGE_TOOL {
                    shown.extend(images.iter().map(|made| self.made_picture(made)));
                }
                let own = parent_call_id.is_none();
                self.emit_all(
                    id,
                    vec![EventPayload::ToolResult {
                        turn,
                        name,
                        output: Value::String(text),
                        is_error,
                        images,
                        shown,
                        call_id: call_id_of(tool_use_id),
                        parent_call_id: parent_call_id.and_then(call_id_of),
                    }],
                )?;
                if own {
                    self.own_call_ended(id);
                }
            }
            DriverEvent::ApprovalRequested { approval } => {
                // The driver built the spec with the harness's own words.
                let mut request = approval.request;
                if request["openremote_question_v1"] == true {
                    request["openremote_question_v2"] = serde_json::json!(true);
                }
                let decision = Decision {
                    id: DecisionId::new(),
                    session_id: *id,
                    turn: self.current_turn(id),
                    kind: approval.spec.kind,
                    state: DecisionState::Pending,
                    harness_request: request,
                    harness_ref: Some(approval.harness_ref),
                    tool_name: approval.spec.tool_name,
                    options: approval.spec.options,
                    created_at: now_ms(),
                    answer: None,
                };
                let blocking = decision.blocks_turn();
                let decision_id = decision.id;
                let mut events = vec![EventPayload::DecisionRequested { decision }];
                if blocking {
                    events.push(EventPayload::SessionStatusChanged {
                        status: SessionStatus::Waiting,
                        reason: None,
                    });
                }
                self.emit_all(id, events)?;
                // Its own task: the pump holds the order lock an answer takes.
                if self.bypass_waits(id).await {
                    let supervisor = Arc::clone(self);
                    let id = *id;
                    tokio::spawn(async move {
                        supervisor.allow_one_after_bypass(&id, &decision_id).await;
                    });
                }
            }
            DriverEvent::WentOn => {
                // Work with no turn around it would land on a chat that
                // reads idle, and end a turn that was over already.
                if self.session(id)?.status == SessionStatus::Idle {
                    let (turn, _) = self.begin_prompt_turn(id)?;
                    self.emit_all(
                        id,
                        vec![
                            EventPayload::SessionStatusChanged {
                                status: SessionStatus::Working,
                                reason: None,
                            },
                            EventPayload::TurnStarted { turn },
                        ],
                    )?;
                }
            }
            DriverEvent::Task(report) => self.task_report(id, report),
            DriverEvent::DecisionClosed { harness_ref } => {
                self.close_request(id, &harness_ref)?;
            }
            DriverEvent::TurnCompleted {
                subtype,
                coarse,
                is_error,
                error_message,
            } => {
                let turn = self.current_turn(id);
                let replied = coarse == TurnOutcome::Completed && !is_error;
                let failed = matches!(coarse, TurnOutcome::Failed);
                let steering = {
                    let mut next = lock_recovering(&self.steer_next);
                    // A natural completion can beat Stop. Never repeat a
                    // steer that finished in the original turn.
                    if coarse != TurnOutcome::Interrupted
                        && next.get(id).is_some_and(|s| s.already_shown)
                    {
                        next.remove(id);
                    }
                    next.contains_key(id)
                };
                // Ahead of the status below, which the chat in it still lacks.
                let mut payloads = self.close_dismissed(id);
                if coarse != TurnOutcome::Completed {
                    payloads.extend(self.conversation_never_began(id));
                }
                payloads.extend([
                    EventPayload::TurnCompleted {
                        turn,
                        outcome: subtype,
                        coarse,
                    },
                    EventPayload::SessionStatusChanged {
                        status: self.resting_status(id),
                        reason: None,
                    },
                ]);
                let limit_text = (failed && !steering)
                    .then(|| error_message.clone().or_else(|| self.last_words(id, turn)))
                    .flatten();
                let mut held = false;
                // A failed turn explains itself: the harness's own message
                // lands in the transcript as a note.
                if let Some(message) = error_message {
                    payloads.push(EventPayload::DaemonError { message });
                }
                // A failed turn holds the queue, like an interrupt does -
                // unless the turn ended because a message was steered in.
                if failed && !steering {
                    let hold = self.hold_payload(id);
                    held = hold.is_some();
                    payloads.extend(hold);
                }
                self.emit_all(id, payloads)?;
                if replied {
                    self.note_model_replied(id);
                    self.turn_was_good(id);
                    self.wants_better_title(id);
                } else if let Some(text) = limit_text {
                    self.failed_at_limit(id, &text, held);
                }
                self.steers_over(id);
                self.spawn_post_turn_snapshot(*id, turn);
            }
            DriverEvent::ContextUsed { used, window } => {
                self.emit_all(id, vec![EventPayload::ContextUsed { used, window }])?;
            }
            DriverEvent::TurnCost { cost_usd } => {
                // Same turn identity as the thinking tokens, so money and
                // tokens are replaced per turn together; `Some(0)` is the
                // first turn, not "not said".
                let turn = Some(self.current_turn(id));
                self.emit_all(id, vec![EventPayload::UsageCost { cost_usd, turn }])?;
            }
            DriverEvent::SignedOut => self.chat_signed_out(id).await?,
            DriverEvent::PromptSuggested { text } => self.suggested(id, &text)?,
            DriverEvent::Problem { message } => {
                self.emit_all(id, vec![EventPayload::DaemonError { message }])?;
            }
            DriverEvent::Retrying { reason, wait_ms } => {
                self.tell_retry(id, &reason, wait_ms).await?;
                self.retries_at_limit(id, &reason, wait_ms);
            }
            DriverEvent::Compacted => {
                // The harness compacted its own conversation - the
                // transcript says so where it happened.
                self.ledger.compacted(id);
                self.emit_all(
                    id,
                    vec![EventPayload::NoteAdded {
                        text: "This session was compacted before this message.".to_string(),
                    }],
                )?;
            }
            DriverEvent::Stderr { line } => {
                // The bounded ring: the harness's last
                // words must outlive the eprintln - the session's death
                // quotes them into its Failed reason.
                // Colour codes an App wrote for a terminal are noise in a
                // session record, so the kept line is plain text.
                let mut bounded = openremote_harness::without_ansi(&line);
                if bounded.chars().count() > STDERR_LINE_BOUND {
                    // One runaway line must not ride into the session
                    // record whole; keep the head, which is where a
                    // harness puts the reason.
                    bounded = bounded.chars().take(STDERR_LINE_BOUND).collect();
                    bounded.push_str(" ...");
                }
                {
                    let mut rings = lock_recovering(&self.stderr_ring);
                    let ring = rings.entry(*id).or_default();
                    ring.push_back(bounded);
                    while ring.len() > STDERR_RING_LINES {
                        ring.pop_front();
                    }
                }
                eprintln!("session {id} harness stderr: {line}");
            }
            DriverEvent::StdoutClosed => {
                let stopping = {
                    let sessions = self.sessions.lock().await;
                    sessions
                        .get(id)
                        .map(|e| e.stopping.load(AtomicOrdering::SeqCst))
                        .unwrap_or(true)
                };
                self.settle_terminal_locked(id, stopping).await?;
            }
        }
        Ok(())
    }

    /// The StdoutClosed settle, the pump's single-writer path.
    /// `stopping` is read while the entry still exists; the boundary is
    /// appended before the status so the transcript closes its open
    /// turn first, and no dangling open turn survives a death. The
    /// status itself only lands while the session is still alive: the
    /// failed-write arm of `prompt` can settle the session first, and a
    /// terminal status is a fact, not an opinion to state twice. The
    /// stderr ring's tail splices into the Failed
    /// reason and goes with the entry.
    async fn settle_terminal_locked(
        &self,
        id: &SessionId,
        stopping: bool,
    ) -> Result<(), SupervisorError> {
        // RMA is closing and takes the App with it. As after a crash, only a
        // chat it cut off in its work has failed.
        let stopping = stopping || (self.is_leaving() && !self.turn_running(id).unwrap_or(false));
        self.end_pre_turn_reads(id);
        let mut payloads: Vec<EventPayload> = if stopping {
            self.open_turn_boundary_with(id, TurnOutcome::Interrupted)
        } else {
            self.open_turn_boundary(id)
        };
        payloads.extend(self.hold_waiting(id));
        let alive = self
            .session(id)
            .map(|s| s.status.is_alive())
            .unwrap_or(false);
        if alive {
            payloads.push(if stopping {
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped,
                    reason: None,
                }
            } else {
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Failed,
                    reason: Some(self.death_reason(id)),
                }
            });
        }
        self.capture_post_turn_for_payloads(id, &payloads).await;
        self.emit_all(id, payloads)?;
        let retired = self.with_store(|s| s.retire_pending(id))?;
        if retired > 0 {
            eprintln!("session {id}: retired {retired} pending decision(s) with the process");
        }
        let done = {
            let mut sessions = self.sessions.lock().await;
            sessions.remove(id).and_then(|e| e.done)
        };
        lock_recovering(&self.stderr_ring).remove(id);
        self.forget_tasks(id);
        forget_live_settings(id);
        if let Some(tx) = done {
            if let Ok(session) = self.session(id) {
                let _ = tx.send(session);
            }
        }
        Ok(())
    }

    /// A driver that ended its channel without reporting StdoutClosed:
    /// the pump's loop above found the channel
    /// closed on entry - the entry is a zombie against a dead driver.
    /// Same settle as StdoutClosed, minus the order lock the loop's
    /// caller may already hold: this path runs outside pump_one.
    async fn settle_process_gone(&self, id: &SessionId, generation: Uuid) {
        let entry = {
            let sessions = self.sessions.lock().await;
            sessions.get(id).map(|e| Arc::clone(&e.order))
        };
        let Some(order) = entry else {
            return; // already settled and removed
        };
        let guard = order.lock().await;
        if !self.is_current_process(id, generation).await {
            return;
        }
        let stopping = self
            .entry(id)
            .await
            .is_ok_and(|entry| entry.stopping.load(AtomicOrdering::SeqCst));
        let team_end = self.team_ending(id, &DriverEvent::StdoutClosed, stopping);
        if let Err(err) = self.settle_terminal_locked(id, stopping).await {
            eprintln!("session {id}: zombie settle failed: {err}");
        }
        drop(guard);
        if let Some(end) = team_end {
            self.team_turn_ended(id, end).await;
        }
    }

    /// The reason a dying session records: the harness's own last stderr
    /// words when it has them, the generic fact
    /// otherwise. The ring's last few lines, joined - a reason is a
    /// sentence, not a log.
    fn death_reason(&self, id: &SessionId) -> String {
        if self.is_leaving() {
            return CLOSED_AT_WORK.to_string();
        }
        let tail: Vec<String> = {
            let rings = lock_recovering(&self.stderr_ring);
            rings
                .get(id)
                .map(|ring| {
                    ring.iter()
                        .rev()
                        .take(STDERR_REASON_LINES)
                        .cloned()
                        .rev()
                        .collect()
                })
                .unwrap_or_default()
        };
        if tail.is_empty() {
            "harness process exited".to_string()
        } else {
            format!(
                "harness process exited; its last words: {}",
                tail.join(" | ")
            )
        }
    }

    /// Say that the App waits for its model, so the chat does not just look
    /// busy. An App tries many times: the same reason is told once a turn, and
    /// again when the wait gets long.
    async fn tell_retry(
        &self,
        id: &SessionId,
        reason: &str,
        wait_ms: Option<u64>,
    ) -> Result<(), SupervisorError> {
        let entry = self.entry(id).await?;
        let minutes = wait_ms.map_or(0, |ms| ms.div_ceil(60_000));
        let long = wait_ms.is_some_and(|ms| ms >= 60_000);
        let mut reason: String = reason.split_whitespace().collect::<Vec<_>>().join(" ");
        if reason.chars().count() > STDERR_LINE_BOUND {
            reason = reason.chars().take(STDERR_LINE_BOUND).collect();
            reason.push_str(" ...");
        }
        // Attempts and times change with every try, and say nothing new.
        let same: String = reason.chars().filter(|c| !c.is_ascii_digit()).collect();
        let told = (self.current_turn(id), format!("{long} {same}"));
        {
            let mut process = lock_recovering(&entry.process);
            if process.retry_told.as_ref() == Some(&told) {
                return Ok(());
            }
            process.retry_told = Some(told);
        }
        let app = self.app_of(id);
        let mut text = format!("{app} got no answer from its model and is trying again: {reason}");
        if long {
            if !text.ends_with(['.', '!', '?']) {
                text.push('.');
            }
            text.push_str(&format!(" The next try is in about {minutes} min."));
        }
        self.emit_all(id, vec![EventPayload::NoteAdded { text }])?;
        Ok(())
    }

    fn current_turn(&self, id: &SessionId) -> u64 {
        self.with_store(|s| {
            s.session(id)
                .map(|s| s.next_turn.saturating_sub(1))
                .unwrap_or(0)
        })
    }

    // ---- per-turn shadow snapshots and local chat fork ----

    fn repo_snapshot_lock(&self, repo_root: &std::path::Path) -> Arc<AsyncMutex<()>> {
        let canonical =
            std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        let mut locks = lock_recovering(&self.repo_snapshot_locks);
        Arc::clone(
            locks
                .entry(canonical)
                .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
        )
    }

    /// Whether the chat's agent has said or done nothing in `turn` yet, and
    /// the turn is still open: the project is as the message found it.
    fn turn_untouched(&self, id: &SessionId, turn: u64) -> bool {
        let acted = lock_recovering(&self.acted).get(id).copied();
        acted.is_none_or(|acted| acted < turn)
            && self.current_turn(id) == turn
            && self.turn_running(id).unwrap_or(false)
    }

    /// Read the project as a turn found it, beside the message that opened
    /// the turn: a large project takes Git longer than the user waits.
    fn spawn_pre_turn_snapshot(&self, id: &SessionId, turn: u64, turn_start_seq: u64) {
        let Some(supervisor) = self.this.upgrade() else {
            return;
        };
        let chat = *id;
        let task = tokio::spawn(async move {
            supervisor
                .capture_pre_turn_snapshot(&chat, turn, turn_start_seq)
                .await;
        });
        let mut reads = lock_recovering(&self.pre_turn_reads);
        let reads = reads.entry(*id).or_default();
        reads.retain(|read| !read.is_finished());
        reads.push(task.abort_handle());
    }

    /// A chat being stopped lets go of its folder, which may be deleted next.
    fn end_pre_turn_reads(&self, id: &SessionId) {
        for read in lock_recovering(&self.pre_turn_reads)
            .remove(id)
            .unwrap_or_default()
        {
            read.abort();
        }
    }

    /// Best-effort pre-turn shadow tree capture for chats bound to an explicit
    /// git workspace. Project-less chats (home directory) are skipped so we
    /// never snapshot an entire user profile. Non-git workspaces short-circuit
    /// without spawning `git`. Failures are logged and never fail the turn.
    ///
    /// The agent is at work meanwhile, so the snapshot counts only when it
    /// ended before the agent said or did anything: a later one could hold
    /// the turn's own edits, and reverting to it would keep them. It is read
    /// to its end all the same, since the index it leaves makes the next quick.
    async fn capture_pre_turn_snapshot(&self, id: &SessionId, turn: u64, turn_start_seq: u64) {
        let workspace =
            self.with_store(|s| s.session(id).ok().and_then(|sess| sess.workspace.clone()));
        let Some(workspace) = workspace else {
            return;
        };
        let Some(place) = crate::git_place::place(&workspace) else {
            return;
        };
        let repo_lock = self.repo_snapshot_lock(&place.root);
        let turn_key = format!("{turn}-pre");
        let capture = async {
            let _repo_guard = repo_lock.lock().await;
            let Some(root) = crate::snapshots::resolve_repo_root(&workspace).await? else {
                return Ok(None);
            };
            let index = crate::snapshots::kept_index(&self.snapshot_indexes, &root);
            if index.exists() && !self.turn_untouched(id, turn) {
                return Ok(None);
            }
            let tree = crate::snapshots::capture_working_tree(&root, Some(&index)).await?;
            if !self.turn_untouched(id, turn) {
                return Ok(None);
            }
            crate::snapshots::pin_snapshot(&root, tree, &id.to_string(), &turn_key)
                .await
                .map(Some)
        };
        let limit = crate::snapshots::BACKGROUND_CAPTURE_TIMEOUT;
        match tokio::time::timeout(limit, capture).await {
            Ok(Ok(Some(captured))) => {
                let record = openremote_core::model::TurnSnapshot {
                    session_id: *id,
                    turn,
                    repo_root: captured.repo_root,
                    pre_turn_tree_sha: captured.tree_sha,
                    pre_turn_ref: Some(captured.ref_name),
                    post_turn_tree_sha: None,
                    post_turn_ref: None,
                    created_at: now_ms(),
                    completed_at: None,
                    turn_start_seq: Some(turn_start_seq),
                };
                if let Err(err) = self.with_store(|s| s.record_pre_turn_snapshot(record)) {
                    eprintln!(
                        "session {id}: failed to save pre-turn snapshot for turn {turn}: {err}"
                    );
                }
                // The turn ended while the tree was being pinned.
                if !self.turn_running(id).unwrap_or(false) || self.current_turn(id) != turn {
                    self.spawn_post_turn_snapshot(*id, turn);
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(err)) => {
                eprintln!("session {id}: pre-turn snapshot skipped for turn {turn}: {err}");
            }
            Err(_) => {
                eprintln!("session {id}: pre-turn snapshot timed out for turn {turn}");
            }
        }
    }

    /// Spawn a background post-turn shadow snapshot so `pump_one` and
    /// `entry.order` are never blocked up to 5 seconds waiting on `git`.
    /// Serialized per canonical repository via `repo_snapshot_lock`.
    fn spawn_post_turn_snapshot(&self, id: SessionId, turn: u64) {
        let Some(supervisor) = self.this.upgrade() else {
            return;
        };
        let has_pending = self.with_store(|s| {
            s.turn_snapshot(&id, turn)
                .ok()
                .is_some_and(|snap| snap.post_turn_tree_sha.is_none())
        });
        if !has_pending {
            return;
        }
        tokio::spawn(async move {
            let limit = crate::snapshots::BACKGROUND_CAPTURE_TIMEOUT;
            supervisor
                .capture_post_turn_snapshot(&id, turn, limit)
                .await;
        });
    }

    /// Best-effort post-turn shadow tree capture when a pre-turn snapshot was
    /// recorded for `(id, turn)` and has not been finalized yet.
    async fn capture_post_turn_snapshot(&self, id: &SessionId, turn: u64, limit: Duration) {
        let repo_root = self.with_store(|s| {
            s.turn_snapshot(id, turn)
                .ok()
                .filter(|snap| snap.post_turn_tree_sha.is_none())
                .map(|snap| snap.repo_root)
        });
        let Some(repo_root) = repo_root else {
            return;
        };
        let repo_lock = self.repo_snapshot_lock(&repo_root);
        let chat_key = id.to_string();
        let turn_key = format!("{turn}-post");
        let index = crate::snapshots::kept_index(&self.snapshot_indexes, &repo_root);
        // The wait for other snapshots of this project counts too.
        let capture = async {
            let _repo_guard = repo_lock.lock().await;
            crate::snapshots::capture_snapshot_in_repo(
                &repo_root,
                Some(&index),
                &chat_key,
                &turn_key,
            )
            .await
        };
        match tokio::time::timeout(limit, capture).await {
            // The next message did not wait for this: what its turn has
            // already changed is not this turn's.
            Ok(Ok(_))
                if lock_recovering(&self.acted)
                    .get(id)
                    .is_some_and(|acted| *acted > turn) =>
            {
                eprintln!("session {id}: post-turn snapshot came too late for turn {turn}");
            }
            Ok(Ok(captured)) => {
                if let Err(err) = self.with_store(|s| {
                    s.record_post_turn_snapshot(
                        id,
                        turn,
                        captured.tree_sha,
                        Some(captured.ref_name),
                        now_ms(),
                    )
                }) {
                    eprintln!(
                        "session {id}: failed to save post-turn snapshot for turn {turn}: {err}"
                    );
                }
            }
            Ok(Err(err)) => {
                eprintln!("session {id}: post-turn snapshot skipped for turn {turn}: {err}");
            }
            Err(_) => {
                eprintln!("session {id}: post-turn snapshot timed out for turn {turn}");
            }
        }
    }

    async fn capture_post_turn_for_payloads(&self, id: &SessionId, payloads: &[EventPayload]) {
        for payload in payloads {
            if let EventPayload::TurnCompleted { turn, .. } = payload {
                let limit = crate::snapshots::CAPTURE_TIMEOUT;
                self.capture_post_turn_snapshot(id, *turn, limit).await;
            }
        }
    }

    /// Recorded per-turn git snapshots for a chat on this device.
    pub fn turn_snapshots(
        &self,
        id: &SessionId,
    ) -> Result<Vec<openremote_core::model::TurnSnapshot>, SupervisorError> {
        self.with_store(|s| s.turn_snapshots(id))
            .map_err(store_error)
    }

    /// One recorded turn snapshot for a chat on this device.
    pub fn turn_snapshot(
        &self,
        id: &SessionId,
        turn: u64,
    ) -> Result<openremote_core::model::TurnSnapshot, SupervisorError> {
        self.with_store(|s| s.turn_snapshot(id, turn))
            .map_err(store_error)
    }

    /// Restore the working tree to a turn's pre-turn shadow snapshot and, when
    /// `mode` is [`crate::snapshots::RevertMode::FilesAndRewind`], stop any
    /// idle harness process and truncate the local chat's transcript before
    /// that turn.
    pub async fn revert_turn(
        self: &Arc<Self>,
        id: &SessionId,
        turn: u64,
        mode: crate::snapshots::RevertMode,
        force: bool,
    ) -> Result<crate::snapshots::RevertOutcome, SupervisorError> {
        self.ensure_here(id)?;
        refuse_moving(id)?;
        let _reverting = {
            let mut active = lock_recovering(reverting_chats());
            if !active.insert(*id) {
                return Err(SupervisorError::Conflict(
                    "a revert is already in progress for this chat".into(),
                ));
            }
            Reverting(*id)
        };
        refuse_moving(id)?;
        let session = self.session(id)?;
        let live = self.entry(id).await.is_ok();
        if matches!(
            session.status,
            SessionStatus::Working | SessionStatus::Waiting
        ) || (session.status == SessionStatus::Starting && !live)
        {
            return Err(SupervisorError::Conflict(
                "a turn is running in this chat - wait for it to finish, or stop it, before reverting"
                    .into(),
            ));
        }
        if mode == crate::snapshots::RevertMode::FilesAndRewind && session.executor.is_some() {
            return Err(SupervisorError::Conflict(
                "cannot rewind a synced chat's transcript - use files_only or fork the chat instead"
                    .into(),
            ));
        }
        let snapshot = self.turn_snapshot(id, turn)?;
        let canonical_repo = std::fs::canonicalize(&snapshot.repo_root)
            .unwrap_or_else(|_| snapshot.repo_root.clone());
        // Wait for any in-flight background post-turn snapshot on this repo so
        // `post_turn_tree_sha` is fresh before checking dirty conflicts.
        let repo_lock = self.repo_snapshot_lock(&canonical_repo);
        let _repo_snap_guard = repo_lock.lock().await;
        let snapshot = self.turn_snapshot(id, turn)?;
        let _reverting_repo = {
            let mut active = lock_recovering(reverting_repos());
            if !active.insert(canonical_repo.clone()) {
                return Err(SupervisorError::Conflict(
                    "another revert is already modifying this repository".into(),
                ));
            }
            RevertingRepo(canonical_repo.clone())
        };
        if !force {
            let shared_busy = self.with_store(|store| {
                store.sessions().into_iter().any(|other| {
                    if other.id == *id || !store.executes_here(other) {
                        return false;
                    }
                    if !matches!(
                        other.status,
                        SessionStatus::Working | SessionStatus::Waiting
                    ) {
                        return false;
                    }
                    let Some(ws) = other.workspace.as_ref() else {
                        return false;
                    };
                    let other_repo = crate::git_place::place(ws)
                        .map(|p| p.root)
                        .unwrap_or_else(|| ws.clone());
                    let other_canon = std::fs::canonicalize(&other_repo).unwrap_or(other_repo);
                    other_canon == canonical_repo
                })
            });
            if shared_busy {
                return Err(SupervisorError::Conflict(
                    "another active chat is running in this repository - wait for it to finish or pass force=true to revert anyway"
                        .into(),
                ));
            }
        }
        let outcome = match crate::snapshots::restore_snapshot(
            &snapshot.repo_root,
            Some(&crate::snapshots::kept_index(
                &self.snapshot_indexes,
                &snapshot.repo_root,
            )),
            &snapshot.pre_turn_tree_sha,
            snapshot.post_turn_tree_sha.as_deref(),
            force,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(err) => return Ok(crate::snapshots::RevertOutcome::SnapshotError(err)),
        };
        match outcome {
            crate::snapshots::RestoreOutcome::Conflict(conflict) => {
                Ok(crate::snapshots::RevertOutcome::Conflict(conflict))
            }
            crate::snapshots::RestoreOutcome::Restored(report) => {
                if mode == crate::snapshots::RevertMode::FilesAndRewind {
                    if self.entry(id).await.is_ok() {
                        match self.stop(id).await {
                            Ok(_) | Err(SupervisorError::NotFound(_)) => {}
                            Err(err) => return Err(err),
                        }
                    }
                    let (rewound_session, removed_events) = self
                        .with_store(|s| s.rewind_session_before_turn(id, turn))
                        .map_err(store_error)?;
                    self.ledger.started_over(id);
                    forget_live_settings(id);
                    Ok(crate::snapshots::RevertOutcome::Reverted {
                        report,
                        session: Box::new(rewound_session),
                        rewound: true,
                        removed_events,
                    })
                } else {
                    Ok(crate::snapshots::RevertOutcome::Reverted {
                        report,
                        session: Box::new(self.session(id)?),
                        rewound: false,
                        removed_events: 0,
                    })
                }
            }
        }
    }

    /// Fork an existing chat before `before_message_id` into a new local
    /// stopped chat in the same workspace with `harness_session_ref` cleared.
    pub fn fork_chat_before_message(
        &self,
        id: &SessionId,
        before_message_id: &str,
        exclusive: bool,
    ) -> Result<openremote_core::store::ForkedSession, SupervisorError> {
        // Settled before there is a copy: accounts that can't be read right
        // now fail the fork instead of taking the account off it.
        let source = self.session(id)?;
        let known = match source.app_account_id.as_deref() {
            Some(account) => self.knows_account(&source.harness, account)?,
            None => true,
        };
        let mut forked = self
            .with_store(|s| s.fork_chat_before_message(id, before_message_id, exclusive))
            .map_err(store_error)?;
        if !known {
            self.drop_account(&mut forked.session)?;
        }
        if let Ok(events) = self.with_store(|s| s.events_after(&forked.session.id, None)) {
            for event in &events {
                if let Ok(raw) = serde_json::to_string(event) {
                    let _ = self.events.send(raw);
                }
            }
        }
        Ok(forked)
    }

    /// A copied chat may name an account of the machine the original runs on.
    /// This one cannot run it, so the copy goes on without it and says so. A
    /// deleted account stays named: the chat then stops and says why.
    fn drop_account(&self, session: &mut Session) -> Result<(), SupervisorError> {
        session.app_account_id = None;
        let events = vec![
            EventPayload::SessionUpdated {
                session: session.clone(),
            },
            EventPayload::NoteAdded {
                text: "The original chat runs on an account of another machine. This copy uses the App's existing sign-in here.".into(),
            },
        ];
        self.with_store(|store| store.append_batch(session.id, events))
            .map_err(store_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
