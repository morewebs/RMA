//! Agent teams: a chat's agent starts other chats as workers - on any
//! installed harness - and works with them. A team is a tree of ordinary
//! chats: a worker is a chat in the sidebar like any other, and the user can
//! open, steer, stop or take it over.
//!
//! The daemon owns the facts, not the agents: who started whom (the
//! session's `parent`), what each may do (the user's limits), and where a
//! worker's words go (its report, pushed to its lead when its turn ends).
//! An agent sees and controls only its own descendants and reports only to
//! its own parent; everything else is "no such agent in your team".

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use openremote_core::model::PERMISSION_MANUAL;
use openremote_core::{
    EventPayload, Harness, Origin, ParentLink, QueuedMessage, Session, SessionId, SessionStatus,
    TurnOutcome, now_ms, title_from,
};
use openremote_harness::{DriverEvent, ModelDescriptor};
use openremote_machine::git::Links;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::Notify;

use super::{ReadPage, Supervisor, SupervisorError, lock_recovering};

mod diff;
pub(crate) mod far;
mod worktrees;

pub use diff::DiffAsk;
use far::LeadAct;

/// A final report pushed into the lead's conversation. The original
/// message stays in the worker transcript.
const REPORT_EXCERPT: usize = 4_000;
/// All report bodies in a wait, combined. Team status is rendered separately.
const WAIT_EXCERPTS: usize = 12_000;
/// Progress notes wake the lead; direct handoffs intentionally allow more.
const NOTE_LIMIT: usize = 4_000;
const MESSAGE_LIMIT: usize = 20_000;
/// Messages from one agent that may wait in a worker's queue at once: each
/// is a turn of the worker's own, paid for when it comes.
const QUEUED_PER_SENDER: usize = 3;
const BRIEF_LIMIT: usize = 30_000;
/// Mid-way notes closer than this are refused: each one can wake an idle lead.
const NOTE_GAP: Duration = Duration::from_secs(15);
/// The longest one wait may take, in seconds: `WAIT_LONG` where the App is
/// known to hold a tool call that long, `WAIT_CLAUDE` on Claude Code, which
/// moves an MCP call to the background after 120, else `WAIT_SHORT`, since
/// some Apps give a call up after 60.
const WAIT_LONG: u64 = 240;
const WAIT_CLAUDE: u64 = 110;
const WAIT_SHORT: u64 = 40;
/// What a caller's own limit on a request leaves for the answer to arrive.
const WAIT_MARGIN: u64 = 15;
/// How long a harness's model list is trusted.
const MODELS_FRESH: Duration = Duration::from_secs(600);
const MODELS_PATIENCE: Duration = Duration::from_secs(8);

/// Reports buffered per lead during a short coalescing burst.
const COALESCE_WINDOW: Duration = Duration::from_millis(120);
/// Maximum characters of changed-files summary appended to a completion report.
const REPORT_DIFF_LIMIT: usize = 1_000;
/// Maximum length of an idempotency `start_id`.
const MAX_START_ID_LEN: usize = 128;

fn default_workspace_mode() -> String {
    "inherit".to_string()
}

fn default_true() -> bool {
    true
}

/// What the user lets teams do. Kept in `agents.json` in the data folder,
/// per computer: the daemon that runs a lead enforces them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamSettings {
    /// Whether agents are given the team tools at all.
    pub tools: bool,
    /// How deep a team goes: the user's chat is depth 0, its workers 1.
    pub max_depth: u32,
    /// Running workers one agent may have.
    pub max_children: u32,
    /// Running agents in one team, the whole tree.
    pub max_live: u32,
    /// Stopping a lead stops the workers still running under it.
    pub stop_with_lead: bool,
    /// The harnesses a worker may use; none named means every installed one.
    pub harnesses: Vec<String>,
    /// The permission word workers run with, per harness. A harness not
    /// named runs workers with the permission of the chat that starts them,
    /// or with its own default where it has no such mode.
    pub permissions: BTreeMap<String, String>,
    /// Whether agents may start workers on the user's other machines, by the
    /// machine's id. The user is asked about one that is not named.
    pub machines: BTreeMap<String, bool>,
    /// Workers under one lead may message each other.
    pub sideways: bool,
    /// Default worker workspace isolation (`"inherit"` or `"worktree"`).
    #[serde(default = "default_workspace_mode")]
    pub default_workspace: String,
    /// Remove a worker's worktree once the worker has stopped, when nothing
    /// else works in it and git shows it holds nothing new.
    #[serde(default)]
    pub auto_clean_worktrees: bool,
    /// Expose consolidated context-lean `agents_query` / `agents_act` tools.
    #[serde(default = "default_true")]
    pub compact_tools: bool,
}

impl Default for TeamSettings {
    fn default() -> Self {
        Self {
            tools: true,
            max_depth: 2,
            max_children: 4,
            max_live: 8,
            stop_with_lead: true,
            harnesses: Vec::new(),
            permissions: BTreeMap::new(),
            machines: BTreeMap::new(),
            sideways: false,
            default_workspace: default_workspace_mode(),
            auto_clean_worktrees: false,
            compact_tools: true,
        }
    }
}

impl TeamSettings {
    /// Change what the console named; `null` puts a setting back to its
    /// default. A value of the wrong kind refuses the whole change.
    fn change(&mut self, patch: &Map<String, Value>) -> Result<(), String> {
        let mut next = self.clone();
        let defaults = Self::default();
        let number = |key: &str, value: &Value, lo: u32, hi: u32| {
            value
                .as_u64()
                .map(|n| (n as u32).clamp(lo, hi))
                .ok_or_else(|| format!("{key} is a whole number from {lo} to {hi}"))
        };
        let flag = |key: &str, value: &Value| {
            value
                .as_bool()
                .ok_or_else(|| format!("{key} is true or false"))
        };
        for (key, value) in patch {
            let reset = value.is_null();
            match key.as_str() {
                "tools" => {
                    next.tools = if reset {
                        defaults.tools
                    } else {
                        flag(key, value)?
                    }
                }
                "stop_with_lead" => {
                    next.stop_with_lead = if reset {
                        defaults.stop_with_lead
                    } else {
                        flag(key, value)?
                    }
                }
                "sideways" => {
                    next.sideways = if reset {
                        defaults.sideways
                    } else {
                        flag(key, value)?
                    }
                }
                "default_workspace" => {
                    next.default_workspace = if reset {
                        defaults.default_workspace.clone()
                    } else {
                        let mode = value
                            .as_str()
                            .map(|s| s.trim().to_ascii_lowercase())
                            .ok_or("default_workspace is \"inherit\" or \"worktree\"")?;
                        if mode != "inherit" && mode != "worktree" {
                            return Err(
                                "default_workspace must be \"inherit\" or \"worktree\"".into()
                            );
                        }
                        mode
                    }
                }
                "auto_clean_worktrees" => {
                    next.auto_clean_worktrees = if reset {
                        defaults.auto_clean_worktrees
                    } else {
                        flag(key, value)?
                    }
                }
                "compact_tools" => {
                    next.compact_tools = if reset {
                        defaults.compact_tools
                    } else {
                        flag(key, value)?
                    }
                }
                "max_depth" => {
                    next.max_depth = if reset {
                        defaults.max_depth
                    } else {
                        number(key, value, 1, 4)?
                    }
                }
                "max_children" => {
                    next.max_children = if reset {
                        defaults.max_children
                    } else {
                        number(key, value, 1, 8)?
                    }
                }
                "max_live" => {
                    next.max_live = if reset {
                        defaults.max_live
                    } else {
                        number(key, value, 1, 16)?
                    }
                }
                "harnesses" => {
                    next.harnesses = if reset {
                        Vec::new()
                    } else {
                        value
                            .as_array()
                            .ok_or("harnesses is a list of harness ids")?
                            .iter()
                            .map(|h| {
                                h.as_str()
                                    .map(str::to_string)
                                    .ok_or("harnesses is a list of harness ids")
                            })
                            .collect::<Result<_, _>>()?
                    }
                }
                "permissions" => {
                    next.permissions = if reset {
                        BTreeMap::new()
                    } else {
                        let named = value
                            .as_object()
                            .ok_or("permissions names a word per harness")?;
                        named
                            .iter()
                            .filter(|(_, word)| !word.is_null())
                            .map(|(harness, word)| {
                                word.as_str()
                                    .map(|w| (harness.clone(), w.to_string()))
                                    .ok_or("permissions names a word per harness")
                            })
                            .collect::<Result<_, _>>()?
                    }
                }
                // Only those named change: an answer in a chat may have come
                // since the console read the others.
                "machines" if reset => next.machines.clear(),
                "machines" => {
                    let wrong = "machines says true, false or null per machine";
                    for (machine, allowed) in value.as_object().ok_or(wrong)? {
                        if allowed.is_null() {
                            next.machines.remove(machine);
                        } else {
                            let allowed = allowed.as_bool().ok_or(wrong)?;
                            next.machines.insert(machine.clone(), allowed);
                        }
                    }
                }
                _ => {}
            }
        }
        // A deeper team than the limit on its whole tree is no deeper.
        next.max_live = next.max_live.max(next.max_children);
        *self = next;
        Ok(())
    }
}

/// A report on its way to a lead that is not reading it yet.
#[derive(Clone, Debug)]
struct Pending {
    from: SessionId,
    title: String,
    /// The words as the lead reads them: a line saying whose report it is,
    /// then the body.
    text: String,
    /// May wake an idle lead. A failure may not: it is for the user to see.
    queueable: bool,
    /// A note the worker sent mid-way, not the report of a turn's end.
    note: bool,
    /// The worker's message it was made from, as a read numbers it.
    message: Option<usize>,
}

impl Pending {
    /// Whether this report, newer and still unread, takes the place of an
    /// earlier one from `from`. Any report stands for the notes sent before
    /// it. A final report is one task's result: only a report made from the
    /// same message takes its place, never the result of the next task.
    fn replaces(&self, from: &SessionId, note: bool, message: Option<usize>) -> bool {
        self.from == *from
            && (note || (!self.note && self.message.is_some() && self.message == message))
    }

    fn replaces_pending(&self, older: &Pending) -> bool {
        self.replaces(&older.from, older.note, older.message)
    }

    fn replaces_queued(&self, older: &QueuedMessage) -> bool {
        older
            .origin
            .as_ref()
            .is_some_and(|o| o.report && self.replaces(&o.chat, o.note, o.message))
    }
}

/// Whether a queued message is a worker's report that can share one turn
/// of the lead's with the reports queued beside it.
pub(super) fn joins_a_batch(message: &QueuedMessage) -> bool {
    message.images.is_empty() && message.origin.as_ref().is_some_and(|o| o.report)
}

/// Reports queued one after another, sent to the lead as one message: one
/// turn reads them all. Each keeps its own line saying whose it is, cut to
/// its share of what a wait would hand over.
/// `whole` gives the line that ends one cut short, for where it is from.
pub(super) fn one_turn_of(
    reports: Vec<QueuedMessage>,
    whole: &dyn Fn(&Origin) -> String,
) -> QueuedMessage {
    let count = reports.len();
    let mut workers: Vec<(SessionId, String)> = Vec::new();
    for origin in reports.iter().filter_map(|m| m.origin.as_ref()) {
        if !workers.iter().any(|(id, _)| *id == origin.chat) {
            workers.push((origin.chat, origin.title.clone()));
        }
    }
    let per_report = (WAIT_EXCERPTS / count.max(1)).min(REPORT_EXCERPT);
    let (head, title) = match workers.as_slice() {
        [(_, title)] => (
            format!("{count} reports from your worker \"{title}\":"),
            title.clone(),
        ),
        _ => (
            format!("Reports from {} workers:", workers.len()),
            format!("{} workers", workers.len()),
        ),
    };
    let body = reports
        .iter()
        .map(|m| {
            excerpt(&m.text, per_report, || {
                m.origin.as_ref().map(whole).unwrap_or_default()
            })
        })
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    let first = reports.first();
    QueuedMessage {
        id: first.map_or_else(|| uuid::Uuid::new_v4().to_string(), |m| m.id.clone()),
        text: format!("{head}\n\n{body}"),
        at: first.map_or_else(now_ms, |m| m.at),
        origin: Some(Origin {
            kind: "agent".into(),
            chat: workers.first().map_or_else(SessionId::new, |(id, _)| *id),
            title,
            report: true,
            note: reports
                .iter()
                .all(|m| m.origin.as_ref().is_some_and(|o| o.note)),
            message: None,
        }),
        by: None,
        images: Vec::new(),
    }
}

/// How many waits a message steered into a turn ends when nothing shows that
/// its agent has read it. Two, because an agent can ask for two waits in one
/// step, and it reads the message only after both. Not more, because the wait
/// can be a subagent's inside a call the chat's own agent still has open: the
/// message is not for the subagent, which would wait again and again.
const WAITS_ENDED_PER_MESSAGE: u32 = 2;

/// The messages put into a chat's running turn, and how many of them count as
/// read by its agent. RMA cannot see when an App hands one to its model, and
/// Apps differ in the order of their events, so this is a bounded rule: a
/// message is read once the agent speaks or thinks after a result that came
/// after the message, or once it has ended `WAITS_ENDED_PER_MESSAGE` waits.
///
/// Being wrong is cheap both ways. An App that gives its words late, or not
/// at all, has one more wait end early. One that does not mark a subagent's
/// words can have a message count as read too soon: a wait then runs its
/// normal time, and the App still delivers the message.
#[derive(Default)]
struct Steers {
    turn: u64,
    put: u64,
    read: u64,
    /// A tool call of the agent's own has ended since the last message.
    answered: bool,
    /// The waits that have ended for the messages now unread.
    ended: u32,
}

impl Steers {
    fn put(&mut self) {
        self.put += 1;
        self.answered = false;
        self.ended = 0;
    }

    /// The chat's own agent speaks or thinks. After a result that is a new
    /// model step, which has what was put in before the result. A result or
    /// a new call alone is not: an App can run the calls of one step one by one.
    fn words(&mut self) {
        if self.answered {
            self.read = self.put;
            self.answered = false;
        }
    }

    /// Whether a wait that began when `read` messages were read ends now.
    /// Waits that run at the same time all end, each by the `read` it began
    /// with. Each also counts as one: two that end together are the two waits
    /// of one step, and any more were running already, so none starts over.
    fn ends_wait(&mut self, read: u64) -> bool {
        if self.put <= read {
            return false;
        }
        self.ended += 1;
        if self.ended >= WAITS_ENDED_PER_MESSAGE {
            self.read = self.put;
        }
        true
    }
}

/// What was put into a chat's turn, from nothing when the turn is a new one.
fn steers_of<'a>(book: &'a mut Book, chat: &SessionId, turn: u64) -> &'a mut Steers {
    let steers = book.steered.entry(*chat).or_default();
    if steers.turn != turn {
        *steers = Steers {
            turn,
            ..Steers::default()
        };
    }
    steers
}

#[derive(Default)]
struct Book {
    /// `agents_wait` calls in flight, per lead.
    waiting: HashMap<SessionId, usize>,
    /// Reports for a lead's next look: those handed to a wait that is
    /// running, and failures, which nobody queues.
    mailbox: HashMap<SessionId, Vec<Pending>>,
    notifiers: HashMap<SessionId, Arc<Notify>>,
    /// Reports waiting for a short burst-coalescing flush to an idle lead.
    coalesce_queue: HashMap<SessionId, Vec<Pending>>,
    coalesce_active: HashSet<SessionId>,
    /// When each member last reported (a finished turn or a note), ms.
    last_report: HashMap<SessionId, i64>,
    /// When each worker last sent a mid-way note.
    last_note: HashMap<SessionId, Instant>,
    /// Workers whose turn has ended and whose report is still being put
    /// together (it reads the worker's worktree first). A wait that sees
    /// the worker settle holds on for these.
    reports_due: HashMap<SessionId, u32>,
    /// The last turn of each worker whose end its App reported.
    closed: HashMap<SessionId, u64>,
    /// The state each worker had when its lead was last told of it, by lead.
    told: HashMap<SessionId, HashMap<SessionId, &'static str>>,
    /// The messages in a lead's queue that a wait has already ended for.
    noticed: HashMap<SessionId, HashSet<String>>,
    /// Messages put into a chat's running turn, whether or not it waits.
    steered: HashMap<SessionId, Steers>,
}

/// What a harness said about its models, and when.
type Seen = (Instant, Option<Vec<ModelDescriptor>>);

/// The team machinery's own state: the user's limits, the reports in
/// flight, and what is known about the harnesses' models.
pub(super) struct Team {
    file: PathBuf,
    settings: StdMutex<TeamSettings>,
    book: StdMutex<Book>,
    models: StdMutex<HashMap<String, Seen>>,
    /// Starting a worker is one step at a time within a team: the limits
    /// are checked and the worker exists before the team's next start is
    /// checked. Teams, keyed by their top chat, never wait for each other.
    spawn_gates: StdMutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    /// Counts stops of whole branches, so a start can tell whether its
    /// branch was stopped after it began.
    stop_seq: AtomicU64,
    /// The chats whose branch was last stopped, and at which count. A
    /// worker still starting under one of them, too new for that stop to
    /// see, stops itself once it exists.
    tree_stops: StdMutex<HashMap<SessionId, u64>>,
    /// Worker starts by the chat that asked and the key it asked by, under
    /// way or ended within `RETRY_WINDOW`: asking again finds them.
    starts: StdMutex<HashMap<(SessionId, String), Arc<Start>>>,
    /// Workers on their way to another machine, each after its lead.
    leaving: StdMutex<Vec<(SessionId, SessionId)>>,
    /// What this machine has told its leads of their workers elsewhere.
    told: far::Told,
}

/// A team's turn to start a worker: its other starts wait until it ends.
struct SpawnTurn<'a> {
    gates: &'a StdMutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    root: SessionId,
    gate: Arc<tokio::sync::Mutex<()>>,
    held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl<'a> SpawnTurn<'a> {
    async fn take(
        gates: &'a StdMutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
        root: SessionId,
    ) -> Self {
        // Gates are handed out only under the map's lock, so a count taken
        // under it says truly whether another start holds or waits on one.
        // A gate only the map has (its start gave up while waiting) goes.
        let gate = {
            let mut map = lock_recovering(gates);
            map.retain(|_, gate| Arc::strong_count(gate) > 1);
            Arc::clone(map.entry(root).or_default())
        };
        let held = Some(Arc::clone(&gate).lock_owned().await);
        Self {
            gates,
            root,
            gate,
            held,
        }
    }
}

impl Drop for SpawnTurn<'_> {
    fn drop(&mut self) {
        self.held.take();
        let mut gates = lock_recovering(self.gates);
        // Only the map and this turn have it: no other start is waiting.
        if Arc::strong_count(&self.gate) == 2 {
            gates.remove(&self.root);
        }
    }
}

/// How long a start's caller waits for its end before it is answered with
/// what the start has come to: well inside the minute an App gives one tool
/// call, so the App hears back instead of giving up and asking again.
const SPAWN_ANSWER: Duration = Duration::from_secs(40);
/// How long an ended start is still found by asking for it again: an App
/// that gave up on a start asks again within its own timeout.
const RETRY_WINDOW: Duration = Duration::from_secs(60);
/// How long an ended start gives a caller still listening to take its end.
const HEARD_WITHIN: Duration = Duration::from_secs(2);

const STILL_STARTING: &str = "Its App is still starting; it gets its brief once it is up. If it cannot start or take its brief, you get a report.";
const STILL_QUEUED: &str = "This start is still waiting for its team's other starts or preparing its worktree, so its worker has no id yet. It goes on without you: ask for the same start again (the same start_id, or the same arguments) to get its worker rather than a second one.";

/// One worker start, from its request to its end, for the caller that
/// asked and for any that ask again for the same start.
struct Start {
    progress: tokio::sync::watch::Sender<Progress>,
    /// Whether a caller took the start's end.
    heard: AtomicBool,
    /// What the lead hears of a failed end that no caller took.
    report: StdMutex<Option<Pending>>,
    /// When the start ended.
    ended: StdMutex<Option<Instant>>,
}

/// What a start has come to.
#[derive(Clone, Debug)]
enum Progress {
    /// Waiting for its team's turn, checking, or preparing the folder: what
    /// its caller is told of it.
    Pending(String),
    /// The worker is recorded and its App is starting: the answer so far.
    Created(Value),
    /// The start ended, with the worker it made if it made one.
    Done(Option<SessionId>, Result<String, String>),
}

impl Start {
    fn new() -> Self {
        Self {
            progress: tokio::sync::watch::Sender::new(Progress::Pending(STILL_QUEUED.into())),
            heard: AtomicBool::new(false),
            report: StdMutex::new(None),
            ended: StdMutex::new(None),
        }
    }

    /// Still worth finding: under way, or ended within `RETRY_WINDOW`.
    fn lasts(&self) -> bool {
        lock_recovering(&self.ended).is_none_or(|at| at.elapsed() < RETRY_WINDOW)
    }

    /// There is no worker yet, and `note` says why.
    fn goes_on(&self, note: String) {
        self.progress.send_replace(Progress::Pending(note));
    }

    fn created(&self, answer: Value) {
        self.progress.send_replace(Progress::Created(answer));
    }

    fn report_failure(&self, report: Pending) {
        *lock_recovering(&self.report) = Some(report);
    }

    /// The start's end, and whether a caller took it: one still waiting
    /// is given a moment to.
    async fn end(&self, worker: Option<SessionId>, result: Result<String, String>) -> bool {
        self.progress.send_replace(Progress::Done(worker, result));
        *lock_recovering(&self.ended) = Some(Instant::now());
        let deadline = Instant::now() + HEARD_WITHIN;
        while !self.heard.load(AtomicOrdering::SeqCst)
            && self.progress.receiver_count() > 0
            && Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.heard.load(AtomicOrdering::SeqCst)
    }

    /// What the start has come to within `limit`: its end, or else the
    /// worker it has recorded so far, or else that it is still under way.
    async fn answer_within(&self, limit: Duration) -> Progress {
        let mut seen = self.progress.subscribe();
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let now = seen.borrow_and_update().clone();
            if matches!(now, Progress::Done(..)) {
                self.heard.store(true, AtomicOrdering::SeqCst);
                return now;
            }
            match tokio::time::timeout_at(deadline, seen.changed()).await {
                Ok(Ok(())) => {}
                // Out of time (the sender lives as long as this start).
                _ => return now,
            }
        }
    }
}

/// How a start's part under its team's turn ended.
enum Begun {
    /// An earlier start with this start_id made the worker: its answer.
    Replayed(SessionId, String),
    /// The worker is recorded; its App is still to start.
    Recorded(Box<Recorded>),
}

/// A worker its start has recorded, and what the rest of the start needs.
struct Recorded {
    new: super::NewChat,
    lead: Session,
    depth: u32,
    harness: Harness,
    title: String,
    workspace_mode: &'static str,
    worker_workspace: Option<PathBuf>,
    created_wt: Option<WorktreeCreated>,
    data_dir: PathBuf,
}

/// Who a worker works for and on what, as its brief says it.
struct Hired<'a> {
    lead: SessionId,
    lead_title: &'a str,
    /// The lead's App, as people know it.
    lead_app: &'a str,
    /// The worker's own App.
    app: &'a str,
    workspace: Option<&'a Path>,
    branch: Option<&'a str>,
    /// How deep the worker is in its team.
    depth: u32,
    /// The machine its lead is on when that is another one, and whether files
    /// kept with Git LFS are missing from its folder.
    apart: Option<(&'a str, bool)>,
    brief: &'a str,
}

/// Why a recorded worker did not come to work.
enum Unstarted {
    /// It was stopped, with its team or by itself.
    Stopped,
    Failed(String),
}

/// Take back the worktree a start made for a worker that did not come to
/// be, and the branch when the start made it. The worker never had its
/// brief, so nothing in the folder is work.
async fn drop_worktree(data_dir: &Path, created: Option<&WorktreeCreated>) {
    let Some(wt) = created else {
        return;
    };
    let made = wt
        .made_branch
        .then_some((wt.branch.as_str(), wt.base_sha.as_str()));
    if let Err(why) = take_back_worktree(data_dir, &wt.repo, &wt.path, made).await {
        eprintln!(
            "openremote-daemon: a worker's start failed, and its worktree {} could not all be taken back: {why}",
            wt.path.display()
        );
    }
}

impl Team {
    pub(super) fn open(dir: &Path) -> Self {
        let file = dir.join("agents.json");
        let settings = std::fs::read_to_string(&file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            settings: StdMutex::new(settings),
            book: StdMutex::new(Book::default()),
            models: StdMutex::new(HashMap::new()),
            spawn_gates: StdMutex::new(HashMap::new()),
            stop_seq: AtomicU64::new(0),
            tree_stops: StdMutex::new(HashMap::new()),
            starts: StdMutex::new(HashMap::new()),
            leaving: StdMutex::new(Vec::new()),
            told: far::Told::open(dir),
        }
    }
}

/// What an agent asks for when it starts a worker.
#[derive(Debug, Default, Deserialize)]
pub struct SpawnRequest {
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub brief: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub permission: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub base_branch: Option<String>,
    #[serde(default)]
    pub start_id: Option<String>,
    #[serde(default)]
    pub machine: Option<String>,
}

/// A message of one agent to another, and how it reaches it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Sent {
    text: String,
    steer: bool,
    release: bool,
    /// Whether the sender leads the one it is for.
    own: bool,
}

/// The chats of one team, as a snapshot: who is whose.
struct Tree {
    by_id: HashMap<SessionId, Session>,
    children: HashMap<SessionId, Vec<SessionId>>,
}

impl Tree {
    fn new(sessions: Vec<Session>) -> Self {
        let mut children: HashMap<SessionId, Vec<(i64, SessionId)>> = HashMap::new();
        for session in &sessions {
            if let Some(parent) = &session.parent {
                children
                    .entry(parent.chat)
                    .or_default()
                    .push((parent.spawned_at, session.id));
            }
        }
        let children = children
            .into_iter()
            .map(|(parent, mut list)| {
                list.sort();
                (parent, list.into_iter().map(|(_, id)| id).collect())
            })
            .collect();
        Self {
            by_id: sessions.into_iter().map(|s| (s.id, s)).collect(),
            children,
        }
    }

    fn get(&self, id: &SessionId) -> Option<&Session> {
        self.by_id.get(id)
    }

    fn depth(&self, id: &SessionId) -> u32 {
        self.get(id)
            .and_then(|s| s.parent.as_ref())
            .map_or(0, |p| p.depth)
    }

    /// Everything under a chat, parents before their own workers.
    fn descendants(&self, id: &SessionId) -> Vec<&Session> {
        let mut seen = HashSet::from([*id]);
        let mut order = Vec::new();
        let mut frontier = vec![*id];
        while !frontier.is_empty() {
            let mut next = Vec::new();
            for parent in frontier {
                for child in self.children.get(&parent).into_iter().flatten() {
                    if seen.insert(*child) {
                        if let Some(session) = self.get(child) {
                            order.push(session);
                            next.push(*child);
                        }
                    }
                }
            }
            frontier = next;
        }
        order
    }

    /// The chat at the top of the tree this one is in.
    fn root(&self, id: &SessionId) -> SessionId {
        let mut at = *id;
        for _ in 0..16 {
            match self
                .get(&at)
                .and_then(|s| s.parent.as_ref())
                .filter(|p| self.by_id.contains_key(&p.chat))
            {
                Some(parent) => at = parent.chat,
                None => break,
            }
        }
        at
    }
}

/// A chat's name as the team knows it.
fn name_of(session: &Session) -> String {
    session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("Untitled chat")
        .to_string()
}

/// A worker whose approval is pending waits for the user, not for its lead.
const WAITS_FOR_USER: &str = "waiting for the user";

/// How long closing RMA waits for reports still being put together.
const PUT_AWAY_WAIT: Duration = Duration::from_secs(3);

/// How long a worker waits for the user before its lead's wait ends to say so.
const WAITS_FOR_USER_GRACE: Duration = Duration::from_secs(2);

/// The word for where an agent stands.
pub fn state_word(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Starting | SessionStatus::Working => "working",
        SessionStatus::Waiting => WAITS_FOR_USER,
        SessionStatus::Idle => "idle",
        SessionStatus::Failed => "failed",
        SessionStatus::Stopped => "stopped",
    }
}

/// The line a shortened note ends with.
const NOTE_HINT: &str = "\n[Shortened; ask the worker for the omitted details.]";

/// How every line that ends a shortened text begins.
const SHORTENED: &str = "\n[Shortened; ";

/// The line a shortened report ends with: the exact read that gives the
/// message it was cut from, by the tool the lead is listed (`compact`:
/// `agents_query`, else `agents_read`).
fn read_hint(compact: bool, worker: &SessionId, message: Option<usize>) -> String {
    let at = message
        .map(|number| format!(", before:{}, tail:1", number + 1))
        .unwrap_or_default();
    let read = crate::team::how_to_with(compact, "read", &format!("agent:\"{worker}\"{at}"))
        .unwrap_or_default();
    format!("{SHORTENED}{read} has it whole.]")
}

/// Keep the sender and the end, where a conclusion is. A wait can shorten
/// a report already excerpted for delivery: it keeps the line that one ended
/// with, which names the message it came from.
fn excerpt(text: &str, limit: usize, whole: impl FnOnce() -> String) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let (head, body) = text.split_once('\n').unwrap_or(("", text));
    let body = body.trim_start();
    let earlier = body
        .rfind(SHORTENED)
        .filter(|at| body.ends_with(']') && !body[at + 1..].contains('\n'));
    let (body, hint) = match earlier {
        Some(at) => (&body[..at], body[at..].to_string()),
        None if head.starts_with("Note from ") => (body, NOTE_HINT.to_string()),
        None => (body, whole()),
    };
    let keep = limit.saturating_sub(head.chars().count() + hint.chars().count() + 1);
    let start = body
        .char_indices()
        .rev()
        .nth(keep.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    let tail = if keep == 0 { "" } else { &body[start..] };
    format!("{head}\n{tail}{hint}")
}

/// One short line, for a title or a status.
fn one_line(text: &str, limit: usize) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    line.chars().take(limit).collect()
}

/// How a worker's turn ended, as its lead hears of it.
#[derive(Clone, Debug)]
pub(super) enum End {
    /// The harness closed the turn: completed, interrupted, or failed.
    Turn {
        turn: u64,
        coarse: TurnOutcome,
        reason: Option<String>,
    },
    /// The process died under an open turn.
    Died { turn: u64, reason: String },
    /// The chat was stopped under an open turn.
    Stopped { turn: u64 },
    /// What it was to do next never reached its App.
    Unsent { turn: u64, reason: String },
}

/// What a stop of a branch did to one of its members.
#[derive(Clone, Debug, Serialize)]
pub struct StoppedMember {
    pub id: SessionId,
    pub title: String,
    /// `stopped`, `not_running`, or `failed`.
    pub outcome: &'static str,
    /// Why a member did not stop, in words a person can read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl StoppedMember {
    fn stopped(id: SessionId, title: String) -> Self {
        Self {
            id,
            title,
            outcome: "stopped",
            reason: None,
        }
    }

    fn not_running(id: SessionId, title: String) -> Self {
        Self {
            id,
            title,
            outcome: "not_running",
            reason: None,
        }
    }

    fn failed(id: SessionId, title: String, reason: String) -> Self {
        Self {
            id,
            title,
            outcome: "failed",
            reason: Some(reason),
        }
    }
}

/// A stop of a branch: each member it reached, roots first.
#[derive(Clone, Debug, Default)]
pub struct TreeStop {
    pub members: Vec<StoppedMember>,
}

impl TreeStop {
    /// How many it stopped.
    pub fn stopped(&self) -> usize {
        self.members
            .iter()
            .filter(|m| m.outcome == "stopped")
            .count()
    }

    /// How it went, for the agent that asked: `words` for those it stopped,
    /// and each one it did not.
    fn said(&self, words: String) -> Result<String, String> {
        let left = self.members.iter().filter_map(|member| {
            let why = member.reason.as_deref()?;
            Some(format!("\"{}\" did not stop: {why}", member.title))
        });
        let left: Vec<String> = left.collect();
        match (left.is_empty(), self.stopped()) {
            (true, _) => Ok(words),
            (false, 0) => Err(left.join("\n")),
            (false, _) => Ok(format!("{words}\n{}", left.join("\n"))),
        }
    }
}

impl Supervisor {
    // ---- the user's limits ----

    pub fn team_settings(&self) -> TeamSettings {
        lock_recovering(&self.team.settings).clone()
    }

    /// Apply a change from the console and keep it.
    pub fn change_team_settings(
        &self,
        patch: &Map<String, Value>,
    ) -> Result<TeamSettings, SupervisorError> {
        let mut settings = lock_recovering(&self.team.settings);
        let mut next = settings.clone();
        next.change(patch).map_err(SupervisorError::Conflict)?;
        let raw = serde_json::to_vec_pretty(&next).expect("settings serialize");
        openremote_core::fsx::write_private(&self.team.file, &raw)
            .map_err(|e| SupervisorError::Conflict(format!("settings were not saved: {e}")))?;
        *settings = next.clone();
        Ok(next)
    }

    // ---- what a chat is offered ----

    /// Which of the team tools a chat gets. A chat that can start workers
    /// gets all of them; one that has workers but can start no more, or has
    /// a lead, gets only what it can use.
    pub(crate) fn team_offer(&self, id: &SessionId) -> Offer {
        if self.integration_level().is_direct() {
            return Offer::default();
        }
        let settings = self.team_settings();
        if !settings.tools {
            return Offer::default();
        }
        let tree = Tree::new(self.sessions());
        let Some(session) = tree.get(id) else {
            return Offer::default();
        };
        // A worker would do what a read-only chat may not: it starts none,
        // and sets none to work, but may still read its workers and report.
        let read_only = read_only(session);
        let deeper = tree.depth(id) < settings.max_depth && !self.led_from_afar(session);
        let spawn = !read_only && deeper;
        let has_workers = tree.children.contains_key(id);
        Offer {
            spawn,
            manage: spawn || has_workers,
            report: session.parent.is_some(),
            sideways: !read_only && settings.sideways && session.parent.is_some(),
            read_only,
        }
    }

    /// The team capabilities beyond the entry tools for a staged chat.
    pub(crate) fn team_gates(&self, id: &SessionId) -> (bool, bool) {
        let settings = self.team_settings();
        if !settings.tools {
            return (false, false);
        }
        self.with_store(|s| {
            let workers = s
                .sessions()
                .into_iter()
                .any(|c| c.parent.as_ref().is_some_and(|p| p.chat == *id));
            let sideways = settings.sideways && s.session(id).is_ok_and(|c| c.parent.is_some());
            (workers, sideways)
        })
    }

    // ---- the tools ----

    /// `agents_harnesses`: what a worker can run on.
    pub async fn team_harnesses(
        self: &Arc<Self>,
        caller: &SessionId,
        model_catalog_for: Option<&str>,
    ) -> Result<String, String> {
        self.live_caller(caller)?;
        let lead = self.session(caller).map_err(|e| e.to_string())?;
        let settings = self.team_settings();
        let mut lines = Vec::new();
        let harnesses = match model_catalog_for {
            Some(id) => vec![self.worker_harness(id, &settings, &lead)?],
            None => self.worker_harnesses(&settings, &lead),
        };
        let asked: Vec<_> = harnesses
            .iter()
            .map(|h| (h.id.as_str(), worker_account(&lead, &h.id)))
            .collect();
        let limits = self.limits_in_words(&asked).await;
        for (harness, limit) in harnesses.iter().zip(limits) {
            let mut line = format!("- {} ({}), limit: {limit}", harness.id, harness.name);
            if model_catalog_for.is_some() {
                let account = worker_account(&lead, &harness.id);
                let models = self.team_models_on(&harness.id, account).await;
                match &models {
                    Some(list) if !list.is_empty() => {
                        let shown: Vec<String> = list
                            .iter()
                            .map(|m| {
                                let efforts = if m.reasoning_efforts.is_empty() {
                                    String::new()
                                } else {
                                    format!(" [effort: {}]", m.reasoning_efforts.join(", "))
                                };
                                let default = if m.is_default { " (default)" } else { "" };
                                format!("{}{default}{efforts}", m.model)
                            })
                            .collect();
                        line.push_str(&format!("\n  models: {}", shown.join("; ")));
                    }
                    _ => line.push_str("\n  models: it picks its own default"),
                }
            }
            match self.worker_permission(harness, &settings) {
                Some(word) => line.push_str(&format!(
                    "\n  permission: workers run with \"{word}\", as the user set; you cannot change it"
                )),
                None => line.push_str(&match (
                    self.leads_permission(&lead, harness),
                    harness.default_permission.as_deref(),
                ) {
                    (Some(word), _) => format!(
                        "\n  permission: workers run with \"{word}\", as this chat does; you cannot change it"
                    ),
                    (None, Some(word)) => {
                        format!("\n  permission: workers run with its default (\"{word}\")")
                    }
                    (None, None) => "\n  permission: workers run with its default".to_string(),
                }),
            }
            lines.push(line);
        }
        if lines.is_empty() {
            return Err(
                "No harness is available for workers: none is installed and signed in, or the user has allowed none in Settings > Worker chats."
                    .into(),
            );
        }
        Ok(format!(
            "Harnesses you can start a worker on:\n{}",
            lines.join("\n")
        ))
    }

    /// `agents_spawn`: start a worker. Answers once the worker has its
    /// brief, or after `SPAWN_ANSWER` with the id of a worker whose App is
    /// still starting (it gets its brief once it is up, and a start that
    /// fails from there reaches the lead as a report).
    ///
    /// The start runs on a task of its own: a caller that gives up on it
    /// (an App's timeout, its MCP server stopped with it, a terminal's
    /// patience) cannot cut it in half. Asking again for the same start,
    /// by its start_id or without one by the same arguments in the same
    /// turn of the lead, finds it under way or done rather than starting a
    /// second worker.
    pub async fn team_spawn(
        self: &Arc<Self>,
        caller: &SessionId,
        request: SpawnRequest,
    ) -> Result<String, String> {
        // A stop of the caller's branch from here on reaches this start.
        let began = self.team.stop_seq.load(AtomicOrdering::SeqCst);
        let start_id = normalize_start_id(request.start_id.as_deref())?;
        let key = match &start_id {
            Some(id) => format!("id:{id}"),
            None => self.implicit_start_key(caller, &request),
        };
        let (start, joined) = self.find_or_begin_start(caller, &key);
        if !joined {
            let this = Arc::clone(self);
            let caller = *caller;
            let running = Arc::clone(&start);
            tokio::spawn(async move {
                let (worker, result) = this
                    .run_start(&caller, request, start_id, began, &running)
                    .await;
                this.end_start(&caller, &key, &running, worker, result)
                    .await;
            });
        }
        match start.answer_within(SPAWN_ANSWER).await {
            // Asked again: the worker as it is now.
            Progress::Done(Some(worker), Ok(answer)) if joined => Ok(self
                .session(&worker)
                .map(|existing| self.replay_answer(&existing))
                .unwrap_or(answer)),
            Progress::Done(_, result) => result,
            Progress::Created(answer) => Ok(answer.to_string()),
            Progress::Pending(note) => Ok(json!({"status": "queued", "note": note}).to_string()),
        }
    }

    /// The key a start is found by when it was given no start_id: the same
    /// arguments from the same chat in the same turn are the same start.
    fn implicit_start_key(&self, caller: &SessionId, request: &SpawnRequest) -> String {
        let turn = self.session(caller).map(|s| s.next_turn).unwrap_or(0);
        let fields = json!([
            turn,
            request.harness.trim(),
            request.brief.trim(),
            request.title,
            request.model,
            request.effort,
            request.permission,
            request.workspace,
            request.branch,
            request.base_branch,
            request.machine,
        ]);
        format!(
            "auto:{}",
            crate::receipts::hash_payload(fields.to_string().as_bytes())
        )
    }

    /// The start a caller asks for again, under way or done within
    /// `RETRY_WINDOW`; or a new one, which the caller then runs.
    fn find_or_begin_start(&self, caller: &SessionId, key: &str) -> (Arc<Start>, bool) {
        let mut starts = lock_recovering(&self.team.starts);
        starts.retain(|_, start| start.lasts());
        let key = (*caller, key.to_string());
        if let Some(start) = starts.get(&key) {
            return (Arc::clone(start), true);
        }
        let start = Arc::new(Start::new());
        starts.insert(key, Arc::clone(&start));
        (start, false)
    }

    /// A start has ended. One that failed is forgotten, so asking again
    /// tries again. A failure that no caller heard of (it gave up, or was
    /// answered while the start still waited its turn or its App started)
    /// reaches the lead as a report.
    async fn end_start(
        &self,
        caller: &SessionId,
        key: &str,
        start: &Arc<Start>,
        worker: Option<SessionId>,
        result: Result<String, String>,
    ) {
        if result.is_err() {
            let mut starts = lock_recovering(&self.team.starts);
            let key = (*caller, key.to_string());
            if starts.get(&key).is_some_and(|s| Arc::ptr_eq(s, start)) {
                starts.remove(&key);
            }
        }
        let heard = start.end(worker, result).await;
        let report = lock_recovering(&start.report).take();
        if let (false, Some(report)) = (heard, report) {
            self.deliver(caller, report).await;
        }
    }

    /// What a spawn answer says of the report to come, so that a lead with
    /// nothing else to do ends its turn rather than polls.
    fn report_ahead(&self, lead: &SessionId) -> &'static str {
        if self.session(lead).is_ok_and(|s| s.queue_paused) {
            "Your own queue is held, so its report stays there until the user releases it. Wait for the worker if you need the report now."
        } else {
            "Its report reaches you as a message when it finishes. End your turn if you have nothing else to do."
        }
    }

    /// The refusal of one more agent in a team that has as many as the user
    /// allows. An agent that finished still counts until it is stopped, so the
    /// caller is told which of its own are idle, not to wait for them.
    fn team_limit(
        &self,
        tree: &Tree,
        caller: &SessionId,
        running: u32,
        settings: &TeamSettings,
    ) -> String {
        let how = |action| crate::team::how_to(settings.compact_tools, action).unwrap_or_default();
        let idle: Vec<String> = tree
            .descendants(caller)
            .into_iter()
            .filter(|s| self.word_for(s) == state_word(SessionStatus::Idle))
            .take(5)
            .map(|s| format!("\"{}\" ({})", name_of(s), s.id))
            .collect();
        let next = if idle.is_empty() {
            format!(
                "Wait for your own workers to finish and stop them ({}), do the work yourself, or say in your report what is left.",
                how("stop")
            )
        } else {
            format!(
                "These of yours are idle and still count: {}. Give one the work ({}), or stop it ({}).",
                idle.join(", "),
                how("message"),
                how("stop")
            )
        };
        format!(
            "This team already has {running} agents open, which is the limit ({}). {next}",
            settings.max_live
        )
    }

    /// The answer for a start asked for again whose worker already exists.
    fn replay_answer(&self, existing: &Session) -> String {
        let mode = existing
            .parent
            .as_ref()
            .and_then(|p| p.workspace_mode.as_deref())
            .unwrap_or("inherit");
        let mut answer = json!({
            "agent": existing.id.to_string(),
            "title": name_of(existing),
            "harness": existing.harness,
            "workspace_mode": mode,
            "replayed": true,
            "status": self.word_for(existing),
        });
        // A retry must not read as a fresh start when the worker it
        // already started has stopped, failed, or never got its brief.
        let briefed = existing.next_turn > 0
            || existing.status == SessionStatus::Starting
            || self.is_starting(&existing.id);
        let compact = self.team_settings().compact_tools;
        let message = crate::team::how_to(compact, "message").unwrap_or_default();
        // Only the compact tools can resume a worker.
        let resume = crate::team::how_to(compact, "resume");
        if !briefed {
            let send = match (existing.status.is_alive(), resume) {
                (true, _) => format!("Send it one with {message}, or"),
                (false, Some(resume)) => {
                    format!("Resume it with {resume} and send it one with {message}, or")
                }
                (false, None) => "Instead,".to_string(),
            };
            answer["note"] = json!(format!(
                "This start already started \"{}\", which is {}, but its brief never reached it, so it has no task. {send} use a new start_id to start another worker.",
                name_of(existing),
                self.word_for(existing)
            ));
        } else if existing.status.is_alive() {
            if existing.status != SessionStatus::Idle {
                if let Some(parent) = existing.parent.as_ref() {
                    answer["next"] = json!(self.report_ahead(&parent.chat));
                }
            }
        } else {
            let resume = resume
                .map(|resume| format!("Resume it with {resume}, or use"))
                .unwrap_or_else(|| "Use".into());
            answer["note"] = json!(format!(
                "This start already started \"{}\", which is {}. {resume} a new start_id to start another worker.",
                name_of(existing),
                self.word_for(existing)
            ));
        }
        if let Some(ws) = existing.workspace.as_ref() {
            answer["workspace"] = json!(ws.to_string_lossy());
        }
        if let Some(branch) = existing
            .parent
            .as_ref()
            .and_then(|p| p.worktree_branch.as_deref())
        {
            answer["branch"] = json!(branch);
        }
        answer.to_string()
    }

    /// A start, on its own task: the checks, the worktree and the worker's
    /// record while it is its team's turn, then its App's start and its
    /// brief. Returns the worker it made, if any, and the start's answer.
    async fn run_start(
        self: &Arc<Self>,
        caller: &SessionId,
        request: SpawnRequest,
        start_id: Option<String>,
        began: u64,
        start: &Start,
    ) -> (Option<SessionId>, Result<String, String>) {
        match self.far_machine(request.machine.as_deref()) {
            Ok(None) => {}
            Ok(Some(machine)) => {
                let sent = self.start_far(caller, &request, start_id, began, start, &machine);
                return match sent.await {
                    Ok((worker, answer)) => (Some(worker), Ok(answer)),
                    Err(why) => {
                        start.report_failure(self.refusal_report(caller, &request, &why));
                        (None, Err(why))
                    }
                };
            }
            Err(refused) => return (None, Err(refused)),
        }
        let begun = match self.begin_start(caller, &request, start_id, began).await {
            Ok(Begun::Replayed(worker, answer)) => return (Some(worker), Ok(answer)),
            Ok(Begun::Recorded(begun)) => *begun,
            Err(refused) => {
                start.report_failure(self.refusal_report(caller, &request, &refused));
                return (None, Err(refused));
            }
        };
        let Recorded {
            new,
            lead,
            depth,
            harness,
            title,
            workspace_mode,
            worker_workspace,
            created_wt,
            data_dir,
        } = begun;
        let worker_id = new.id;
        let mut answer = json!({
            "agent": worker_id.to_string(),
            "title": title,
            "harness": harness.id,
            "workspace_mode": workspace_mode,
        });
        if let Some(ws) = worker_workspace.as_ref() {
            answer["workspace"] = json!(ws.to_string_lossy());
        }
        let mut notes = Vec::new();
        if let Some(wt) = created_wt.as_ref() {
            answer["branch"] = json!(wt.branch);
            notes.extend(wt.notes.iter().cloned());
        }
        if !notes.is_empty() {
            answer["note"] = json!(notes.join(" "));
        }
        answer["next"] = json!(self.report_ahead(caller));
        let mut starting = answer.clone();
        starting["status"] = json!("starting");
        starting["note"] = json!(
            std::iter::once(STILL_STARTING.to_string())
                .chain(notes)
                .collect::<Vec<_>>()
                .join(" ")
        );
        start.created(starting);

        let hired = Hired {
            lead: *caller,
            lead_title: &name_of(&lead),
            lead_app: &self.harness_name(&lead.harness),
            app: &harness.name,
            workspace: worker_workspace.as_deref(),
            branch: created_wt.as_ref().map(|wt| wt.branch.as_str()),
            depth: depth + 1,
            apart: None,
            brief: request.brief.trim(),
        };
        // A stop of its team that came while it started: one that found it
        // starting (its App is gone already), or one too early to see it.
        let stopped = || {
            let lead_gone = self.session(caller).map_or(true, |s| !s.status.is_alive());
            self.branch_stopped_since(caller, began)
                || (lead_gone && self.team_settings().stop_with_lead)
        };
        let Err(why) = self.bring_worker_up(new, &hired, &stopped).await else {
            return (Some(worker_id), Ok(answer.to_string()));
        };
        drop_worktree(&data_dir, created_wt.as_ref()).await;
        let why = match why {
            Unstarted::Stopped => stopped_while_starting(&title),
            Unstarted::Failed(why) => {
                start.report_failure(self.start_report(&worker_id, &title, &harness.name, &why));
                why
            }
        };
        (Some(worker_id), Err(why))
    }

    /// Start a recorded worker's App and give it its brief. `stopped` says
    /// whether the user stopped its team meanwhile. A worker that does not
    /// come to work is left stopped or failed, and its worktree to the caller.
    async fn bring_worker_up(
        self: &Arc<Self>,
        new: super::NewChat,
        hired: &Hired<'_>,
        stopped: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<(), Unstarted> {
        let worker = self
            .start_new_chat(new)
            .await
            .map_err(|e| Unstarted::Failed(format!("The worker could not be created: {e}")))?;
        if worker.status == SessionStatus::Stopped || stopped() {
            if worker.status.is_alive() {
                let _ = self.stop_only(&worker.id).await;
            }
            return Err(Unstarted::Stopped);
        }
        if !worker.status.is_alive() {
            return Err(Unstarted::Failed(format!(
                "The {} worker could not start: {}. It is in the user's chat list as a failed chat.",
                hired.app,
                worker
                    .last_error
                    .as_deref()
                    .unwrap_or("its harness did not start")
            )));
        }
        // Pi and Grok ask before `agents_act`, and nobody watches a worker: it
        // is briefed with `rma-cli team`.
        let rides_mcp = !asks_before_team_tools(&worker.harness)
            && match self.entry(&worker.id).await {
                Ok(entry) => entry.driver.lock().await.rides_mcp(),
                Err(_) => false,
            };
        let settings = self.team_settings();
        // A worker the user runs read-only starts and messages no one.
        let acts = !read_only(&worker);
        let words = worker_brief(
            hired,
            // What this worker really has: the team tools ride MCP on
            // harnesses that carry it, and `rma-cli team` works in any shell.
            BriefTools {
                report: settings.tools,
                rides_mcp,
                spawn: acts
                    && settings.tools
                    && hired.depth < settings.max_depth
                    && hired.apart.is_none(),
                // Those beside it are on its lead's machine.
                sideways: acts
                    && rides_mcp
                    && settings.tools
                    && settings.sideways
                    && hired.apart.is_none(),
                compact: settings.compact_tools,
            },
        );
        let origin = Origin {
            kind: "agent".into(),
            chat: hired.lead,
            title: hired.lead_title.to_string(),
            report: false,
            note: false,
            message: None,
        };
        if let Err(e) = self.prompt_from(&worker.id, &words, &origin).await {
            // A worker with no brief is no worker.
            let _ = self.stop_only(&worker.id).await;
            if stopped() {
                return Err(Unstarted::Stopped);
            }
            return Err(Unstarted::Failed(format!(
                "The worker started but could not take its brief ({e}); it was stopped."
            )));
        }
        Ok(())
    }

    /// What the lead hears of a start that was refused after its call had been
    /// answered. There is no worker to report, so it comes from the lead's own
    /// chat.
    fn refusal_report(&self, lead: &SessionId, request: &SpawnRequest, why: &str) -> Pending {
        let title = request
            .title
            .as_deref()
            .map(|t| one_line(t, 60))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| title_from(&request.brief));
        Pending {
            from: *lead,
            text: format!("The worker \"{title}\" was not started. {why}"),
            title,
            queueable: true,
            note: false,
            message: None,
        }
    }

    /// What the lead hears of a start that failed once its worker existed,
    /// when nobody was there to answer.
    fn start_report(&self, worker: &SessionId, title: &str, app: &str, why: &str) -> Pending {
        Pending {
            from: *worker,
            title: title.to_string(),
            text: format!(
                "Report from your worker \"{title}\" ({app}, id {worker}): its start failed. {why} Investigate the failure or ask the user rather than blindly retrying."
            ),
            queueable: true,
            note: false,
            message: None,
        }
    }

    /// A start's part while it is its team's turn: the user's limits as
    /// they are now, the model, the worktree, and the worker's record. The
    /// team's next start waits only for this, not for the App.
    async fn begin_start(
        self: &Arc<Self>,
        caller: &SessionId,
        request: &SpawnRequest,
        start_id: Option<String>,
        began: u64,
    ) -> Result<Begun, String> {
        // Before this start's turn, so nobody else waits for the check.
        let wanted = request.harness.trim();
        let app = self
            .harnesses()
            .into_iter()
            .find(|h| h.id.eq_ignore_ascii_case(wanted));
        if let Some(app) = app {
            self.app_needed(&app.id)
                .await
                .map_err(|err| err.to_string())?;
        }
        // A chat's team never changes: its top chat is known before the
        // turn, and the team is read again once it is this start's turn.
        let root = Tree::new(self.sessions()).root(caller);
        let _one_at_a_time = SpawnTurn::take(&self.team.spawn_gates, root).await;
        // Read now, not when the start was asked for: a limit the user
        // lowered while it waited its turn holds for it.
        let settings = self.team_settings();
        let lead = self.may_start(caller, began, &settings)?;
        let tree = Tree::new(self.sessions());
        if let Some(existing) = started_as(&tree, caller, start_id.as_deref()) {
            return Ok(Begun::Replayed(existing.id, self.replay_answer(existing)));
        }
        let depth = tree.depth(caller);
        refuse_start(request, depth, &settings)?;
        let explicit_ws = request
            .workspace
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty());
        let workspace_mode = match explicit_ws {
            Some("inherit") => "inherit",
            Some("worktree") => "worktree",
            Some(other) => {
                return Err(format!(
                    "workspace \"{other}\" is not valid. Use \"inherit\" (shared folder) or \"worktree\" (isolated git worktree)."
                ));
            }
            None => {
                if settings.default_workspace == "worktree"
                    && lead
                        .workspace
                        .as_deref()
                        .and_then(crate::git_place::place)
                        .is_some()
                {
                    "worktree"
                } else {
                    "inherit"
                }
            }
        };
        let harness = self.worker_harness(&request.harness, &settings, &lead)?;
        self.refuse_crowd(&tree, caller, &settings)?;
        let permission = self.permission_for(request, &lead, &harness, &settings)?;
        let account = worker_account(&lead, &harness.id);
        let (model, effort) = self
            .check_model(
                &harness,
                account,
                request.model.as_deref(),
                request.effort.as_deref(),
            )
            .await?;

        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let created_wt = if workspace_mode == "worktree" {
            let lead_ws = lead.workspace.as_deref().ok_or_else(|| {
                "Cannot create an isolated worktree: this chat has no workspace folder.".to_string()
            })?;
            Some(
                create_worker_worktree(
                    &data_dir,
                    lead_ws,
                    request.branch.as_deref(),
                    request.base_branch.as_deref(),
                )
                .await?,
            )
        } else {
            None
        };
        let worker_workspace = created_wt
            .as_ref()
            .map(|wt| wt.start.clone())
            .or_else(|| lead.workspace.clone());

        let title = request
            .title
            .as_deref()
            .map(|t| one_line(t, 60))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| title_from(&request.brief));
        let parent = ParentLink {
            chat: *caller,
            depth: depth + 1,
            role: Some("worker".into()),
            brief: request.brief.trim().chars().take(200).collect(),
            spawned_at: now_ms(),
            start_id,
            workspace_mode: Some(workspace_mode.to_string()),
            worktree_branch: created_wt.as_ref().map(|wt| wt.branch.clone()),
            worktree_base: created_wt.as_ref().map(|wt| wt.base_sha.clone()),
            worktree_repo: created_wt.as_ref().map(|wt| wt.repo.clone()),
            device: None,
        };
        let new = match self.record_chat_in(
            &harness.id,
            worker_workspace.clone(),
            model,
            effort,
            permission,
            false,
            // A synced lead's workers sync with it, and run here.
            lead.executor,
            // A worker never borrows its lead's model endpoint. It is on its
            // lead's account when it runs the same App, and else on the
            // App's existing sign-in.
            None,
            account.map(String::from),
            Some(parent),
            Some(title.clone()),
            None,
        ) {
            Ok(new) => new,
            Err(e) => {
                drop_worktree(&data_dir, created_wt.as_ref()).await;
                return Err(format!("The worker could not be created: {e}"));
            }
        };
        Ok(Begun::Recorded(Box::new(Recorded {
            new,
            lead,
            depth,
            harness,
            title,
            workspace_mode,
            worker_workspace,
            created_wt,
            data_dir,
        })))
    }

    /// The chat that starts a worker, if it may start any now.
    fn may_start(
        &self,
        caller: &SessionId,
        began: u64,
        settings: &TeamSettings,
    ) -> Result<Session, String> {
        if !settings.tools {
            return Err("Team tools are turned off in Settings > Worker chats.".into());
        }
        let lead = self.live_caller(caller)?;
        refuse_read_only(&lead, "start workers")?;
        // The limits of a team are kept where its lead runs, which would not
        // see these in time.
        if self.led_from_afar(&lead) {
            return Err(
                "You cannot start workers: your lead is on another machine and starts all of its team. Do the work yourself, or say in your report what you need."
                    .into(),
            );
        }
        if self.branch_stopped_since(caller, began) {
            return Err(STOPPED_BEFORE_START.into());
        }
        Ok(lead)
    }

    /// How many workers run under `lead`, and agents in the team it is in.
    /// Those on their way to another machine count too, and those on a machine
    /// that is out of reach do not.
    fn running(&self, tree: &Tree, lead: &SessionId) -> (u32, u32) {
        let alive = |s: &&Session| s.status.is_alive() && !self.team.told.is_out(&s.id);
        let root = tree.root(lead);
        let beside = tree.children.get(lead).into_iter().flatten();
        let mut beside = beside.filter_map(|c| tree.get(c)).filter(alive).count();
        let mut all = tree.descendants(&root).into_iter().filter(alive).count();
        for (its_lead, worker) in lock_recovering(&self.team.leaving).iter() {
            if tree.get(worker).is_none() && tree.root(its_lead) == root {
                all += 1;
                beside += usize::from(its_lead == lead);
            }
        }
        (beside as u32, all as u32)
    }

    /// The limits, each saying what to do instead.
    fn refuse_crowd(
        &self,
        tree: &Tree,
        caller: &SessionId,
        settings: &TeamSettings,
    ) -> Result<(), String> {
        let (mine, running) = self.running(tree, caller);
        if mine >= settings.max_children {
            return Err(children_limit(mine, settings));
        }
        if running >= settings.max_live {
            return Err(self.team_limit(tree, caller, running, settings));
        }
        Ok(())
    }

    /// A worker runs with the word the user set for its harness, else with
    /// what the user gave its lead; a lead can name it but never change it.
    fn permission_for(
        &self,
        request: &SpawnRequest,
        lead: &Session,
        harness: &Harness,
        settings: &TeamSettings,
    ) -> Result<Option<String>, String> {
        let permission = self
            .worker_permission(harness, settings)
            .or_else(|| self.leads_permission(lead, harness));
        if let Some(asked) = request
            .permission
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let allowed = permission
                .clone()
                .or_else(|| harness.default_permission.clone());
            if allowed.as_deref() != Some(asked) {
                return Err(match allowed {
                    Some(word) => format!(
                        "Workers on {} run with \"{word}\", which the user chose; you cannot give one \"{asked}\". Leave permission out.",
                        harness.id
                    ),
                    None => format!(
                        "{} has no permission words to choose from. Leave permission out.",
                        harness.name
                    ),
                });
            }
        }
        Ok(permission)
    }

    /// `agents_list`: the caller's own team.
    pub fn team_list(&self, caller: &SessionId) -> Result<String, String> {
        self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let me = tree.get(caller).ok_or("this chat is gone")?;
        let depth = tree.depth(caller);
        let mut out = Vec::new();
        out.push(format!(
            "You are \"{}\", {} (depth {depth} of a team that goes {} deep).",
            name_of(me),
            self.harness_name(&me.harness),
            settings.max_depth
        ));
        if let Some(parent) = me.parent.as_ref().and_then(|p| tree.get(&p.chat)) {
            out.push(format!(
                "Lead: {} - \"{}\" ({}, {}).",
                parent.id,
                name_of(parent),
                self.harness_name(&parent.harness),
                self.word_for(parent)
            ));
        } else if let Some(link) = &me.parent {
            let other = link.device.filter(|_| self.led_from_afar(me));
            if let Some(machine) = other {
                out.push(format!(
                    "Lead: {}, on {}. It reads what you report and the last message of each of your turns.",
                    link.chat,
                    self.machine_state(&machine)
                ));
            }
        }
        if let Some(parent) = me.parent.as_ref().and_then(|p| tree.get(&p.chat)) {
            if settings.sideways {
                let siblings: Vec<_> = tree
                    .children
                    .get(&parent.id)
                    .into_iter()
                    .flatten()
                    .filter(|id| *id != caller)
                    .filter_map(|id| tree.get(id))
                    .filter(|sibling| self.within_reach(sibling))
                    .collect();
                if !siblings.is_empty() {
                    out.push("Siblings you can message:".into());
                    for sibling in siblings {
                        out.push(self.member_line(sibling, &tree, depth));
                    }
                }
            }
        }
        let team = tree.descendants(caller);
        if team.is_empty() {
            out.push("You have no workers.".into());
        } else {
            out.push("Your workers:".into());
            for member in &team {
                out.push(self.member_line(member, &tree, depth));
            }
        }
        self.states_told(caller, &team);
        Ok(out.join("\n"))
    }

    /// `agents_read`: what one of the caller's workers did, a page at a time
    /// from its newest message back.
    pub fn team_read(
        &self,
        caller: &SessionId,
        agent: &str,
        page: ReadPage,
    ) -> Result<String, String> {
        self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let member = self.member(&tree, caller, agent, &settings, false)?;
        let events = self
            .with_store(|s| s.events_after(&member.id, None))
            .map_err(|e| e.to_string())?;
        // The same pages the read-a-chat tool gives, shorter when no number
        // of messages is named, with the worker's state ahead of them.
        Ok(format!(
            "{} - {}
{}",
            self.harness_name(&member.harness),
            self.word_for(member),
            super::reading::page(member, &events, page, true)
        ))
    }

    /// How long a wait for `caller` takes: what was asked, within what its App
    /// holds a tool call for and what the one asking holds its request for
    /// (`holds_s`; one that does not say is an older client, which gives up
    /// sooner). By default as long as it may, since a report or a message for
    /// the lead ends it at once.
    pub fn wait_seconds(
        &self,
        caller: &SessionId,
        asked: Option<u64>,
        holds_s: Option<u64>,
    ) -> u64 {
        let app = self
            .session(caller)
            .map_or(WAIT_SHORT, |lead| longest_wait(&lead.harness));
        let held = holds_s.map_or(WAIT_SHORT, |held| held.saturating_sub(WAIT_MARGIN));
        let most = app.min(held).max(1);
        asked.unwrap_or(most).clamp(1, most)
    }

    /// `agents_wait`: until targeted worker(s) report, a message comes for the
    /// lead, or the time is up. `timeout_s` is what `wait_seconds` answered.
    pub async fn team_wait(
        self: &Arc<Self>,
        caller: &SessionId,
        timeout_s: Option<u64>,
        agent: Option<&str>,
        wait_mode: Option<&str>,
        outside_turn: bool,
    ) -> Result<String, String> {
        let lead = self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let team: HashSet<SessionId> = match agent.map(str::trim).filter(|a| !a.is_empty()) {
            Some(wanted) => {
                let target = self.member(&tree, caller, wanted, &settings, false)?;
                // A worker's worker reports to the worker that started it,
                // never to this wait.
                if let Some(own) = target
                    .parent
                    .as_ref()
                    .filter(|p| p.chat != *caller)
                    .and_then(|p| tree.get(&p.chat))
                {
                    return Err(format!(
                        "\"{}\" reports to \"{}\" ({}), not to you: wait on that one instead.",
                        name_of(target),
                        name_of(own),
                        own.id
                    ));
                }
                HashSet::from([target.id])
            }
            None => tree.descendants(caller).iter().map(|s| s.id).collect(),
        };
        if team.is_empty() {
            return Ok("You have no workers to wait for. Start one first.".into());
        }
        let wait_all = matches!(
            wait_mode.map(|m| m.trim().to_ascii_lowercase()).as_deref(),
            Some("all")
        );
        if let Some(mode) = wait_mode.map(str::trim).filter(|m| !m.is_empty()) {
            if !mode.eq_ignore_ascii_case("any") && !mode.eq_ignore_ascii_case("all") {
                return Err("wait_mode must be \"any\" or \"all\".".into());
            }
        }
        let timeout = Duration::from_secs(timeout_s.unwrap_or(WAIT_SHORT).clamp(1, WAIT_LONG));
        // A targeted worker is still at it, or its turn has ended and its
        // report is being put together (it reads the worker's worktree
        // first, which on a big repository takes a while).
        let active = |tree: &Tree| {
            self.any_report_due(&team)
                || team.iter().any(|id| {
                    !self.team.told.is_out(id)
                        && tree.get(id).is_some_and(|s| {
                            (s.status == SessionStatus::Starting && !self.awaits_words(s))
                                || self.turn_running(id).unwrap_or(false)
                        })
                })
        };
        let mut user_wanted_since: Option<Instant> = None;
        // A wait the lead's agent makes runs inside its turn, and ends with
        // it. One from outside a turn (a script, or `rma-cli team` in a
        // terminal) has no turn to end: it waits for the report itself. The
        // caller says which it is, because the lead's status cannot: a
        // report that reached the lead as a message starts a turn of the
        // lead's own, and a terminal's wait is still not part of it.
        let in_a_turn = !outside_turn
            && matches!(
                lead.status,
                SessionStatus::Working | SessionStatus::Waiting | SessionStatus::Starting
            );
        let turn = self.current_turn(caller);
        // From here on a report for this lead comes to this wait, and what
        // the wait takes goes back to the lead if no answer carries it.
        let mut guard = WaitGuard::new(self, *caller);
        // One steered in just before this wait is as unread as one that
        // comes during it.
        let read = self.steers_read(caller, turn);
        // What already waits: reports queued behind this very turn, and
        // failures nobody queued.
        guard.hold(self.take_queued_reports(caller, &team).await);
        guard.hold(self.take_mailbox_for(caller, &team));
        if !guard.held.is_empty() && (!wait_all || !active(&tree)) {
            return Ok(self.wait_answer(caller, guard.hand_over(), None));
        }
        if !active(&tree) {
            return Ok(self.wait_answer(
                caller,
                guard.hand_over(),
                Some(
                    "None of the targeted workers has a turn running, so there is nothing to wait for."
                        .into(),
                ),
            ));
        }
        let deadline = Instant::now() + timeout;
        let notify = Arc::clone(&guard.notify);
        loop {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            // The lead's own turn ended meanwhile (the user interrupted or
            // stopped it): an answer would go nowhere, so nothing more is
            // taken for it. What this wait took goes back to the queue,
            // held as an interrupt holds what is queued. A turn that simply
            // finished (its App went on without the answer) holds nothing.
            let still_in_turn = self
                .session(caller)
                .map(|s| {
                    matches!(
                        s.status,
                        SessionStatus::Working | SessionStatus::Waiting | SessionStatus::Starting
                    )
                })
                .unwrap_or(false)
                && self.current_turn(caller) == turn;
            if in_a_turn && !still_in_turn {
                // On a task of its own: a stop can drop this call while it
                // waits its turn at the lead's queue, and the reports must
                // still get there.
                let supervisor = Arc::clone(self);
                let chat = *caller;
                let held = guard.hand_over();
                let hold = !self.turn_finished(caller, turn);
                let _ = tokio::spawn(async move {
                    supervisor.queue_reports_as(&chat, held, hold).await;
                })
                .await;
                return Ok("Your turn ended while you were waiting; your workers' reports reach you as messages.".into());
            }
            // Reports handed to this wait, and any that reached the queue
            // instead (put back by a wait that ended as this one began).
            guard.hold(self.take_mailbox_for(caller, &team));
            guard.hold(self.take_queued_reports(caller, &team).await);
            if !wait_all && !guard.held.is_empty() {
                return Ok(self.wait_answer(caller, guard.hand_over(), None));
            }
            // Everyone targeted ended without a report for this wait (the
            // user stopped them): a report may still be a moment behind the
            // status that made it.
            if !active(&Tree::new(self.sessions())) {
                tokio::time::sleep(Duration::from_millis(400)).await;
                guard.hold(self.take_mailbox_for(caller, &team));
                guard.hold(self.take_queued_reports(caller, &team).await);
                let note = guard
                    .held
                    .is_empty()
                    .then(|| "None of your targeted workers has a turn running any more.".into());
                return Ok(self.wait_answer(caller, guard.hand_over(), note));
            }
            // Nor is it left to wait for what only the user can give. Each
            // worker ends one wait for this, not every wait after it.
            if self.newly_waits_for_user(caller, &team) {
                let since = user_wanted_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= WAITS_FOR_USER_GRACE {
                    let note = "This wait ended early: a worker needs the user's approval or answer before it goes on. Tell the user, or wait again.";
                    return Ok(self.wait_answer(caller, guard.hand_over(), Some(note.into())));
                }
            } else {
                user_wanted_since = None;
            }
            // A message for the lead is not kept waiting behind its own wait.
            if in_a_turn {
                let note = if self.with_steers(caller, turn, |steers| steers.ends_wait(read)) {
                    Some("This wait ended early: a new message for you follows this answer.")
                } else if self.new_in_queue(caller) {
                    Some(
                        "This wait ended early: a message is queued for you and reaches you when your turn ends.",
                    )
                } else {
                    None
                };
                if let Some(note) = note {
                    return Ok(self.wait_answer(caller, guard.hand_over(), Some(note.into())));
                }
            }
            let now = Instant::now();
            if now >= deadline {
                let note = if guard.held.is_empty() {
                    let due = if self.any_report_due(&team) {
                        "; a report is still being put together"
                    } else {
                        ""
                    };
                    // A report that reaches a held queue once this turn
                    // ends waits there: only a wait or the user takes it.
                    let own_held = self.session(caller).is_ok_and(|s| s.queue_paused);
                    Some(if outside_turn {
                        format!(
                            "Nothing new in {} seconds{due}. Wait again to keep waiting.",
                            timeout.as_secs()
                        )
                    } else if own_held {
                        format!(
                            "Nothing new in {} seconds{due}. Wait again to keep waiting: your own queue is held, so a report that reaches it after your turn ends waits there until the user releases it.",
                            timeout.as_secs()
                        )
                    } else {
                        format!(
                            "Nothing new in {} seconds{due}. Wait again, or end your turn: reports reach you as messages.",
                            timeout.as_secs()
                        )
                    })
                } else {
                    Some(format!(
                        "Timed out after {} seconds with partial reports; some targeted workers are still running.",
                        timeout.as_secs()
                    ))
                };
                return Ok(self.wait_answer(caller, guard.hand_over(), note));
            }
            let slice = (deadline - now).min(Duration::from_secs(1));
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(slice) => {}
            }
        }
    }

    /// `agents_report`: a note from a worker to the chat that started it.
    pub async fn team_report(
        &self,
        caller: &SessionId,
        text: &str,
        status: Option<&str>,
    ) -> Result<String, String> {
        let worker = self.live_caller(caller)?;
        let Some(parent) = worker.parent.as_ref() else {
            return Err("You have no lead to report to: this chat was started by the user. Say it in your reply instead.".into());
        };
        // A lead on another machine may be a chat this one has no copy of.
        let lead = self.session(&parent.chat).ok();
        if !lead
            .as_ref()
            .map_or(parent.device.is_some(), |l| l.status.is_alive())
        {
            return Err("The chat that started you is not running any more. Finish your task and say the result in your final message.".into());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err("A note needs words.".into());
        }
        if text.chars().count() > NOTE_LIMIT {
            return Err(format!(
                "A note is at most {NOTE_LIMIT} characters. Keep it short; your final message is the full report."
            ));
        }
        {
            let mut book = lock_recovering(&self.team.book);
            if let Some(last) = book.last_note.get(caller) {
                if last.elapsed() < NOTE_GAP {
                    return Err(format!(
                        "You sent a note a moment ago. Wait at least {} seconds between notes, and put the rest in your final message.",
                        NOTE_GAP.as_secs()
                    ));
                }
            }
            book.last_note.insert(*caller, Instant::now());
            book.last_report.insert(*caller, now_ms());
        }
        let status = status.map(|s| one_line(s, 40)).filter(|s| !s.is_empty());
        let head = format!(
            "Note from your worker \"{}\" ({}, id {}){}:",
            name_of(&worker),
            self.harness_name(&worker.harness),
            worker.id,
            status
                .as_deref()
                .map(|s| format!(" - {s}"))
                .unwrap_or_default()
        );
        let note = Pending {
            from: worker.id,
            title: name_of(&worker),
            text: format!("{head}\n\n{text}"),
            queueable: true,
            note: true,
            message: None,
        };
        self.report_to_lead(&worker, note).await;
        Ok(match lead {
            Some(lead) => format!("Sent to \"{}\".", name_of(&lead)),
            None => "Sent to your lead.".into(),
        })
    }

    /// `agents_message`: words from the caller to a worker (or, where the
    /// user allows it, a sibling). `mode` is `queue` (the default: behind
    /// its turn), `steer` (into its turn, or at once when it has none) or
    /// `release` (behind its turn, with what its held queue keeps sent on).
    ///
    /// An interrupt, a stop or a failed turn holds a worker's queue: nothing
    /// queued runs until the queue is released. A message queued behind a
    /// hold would never run, so it is refused with the ways to send it; the
    /// answer never says a worker started when it did not.
    pub async fn team_message(
        self: &Arc<Self>,
        caller: &SessionId,
        agent: &str,
        text: &str,
        mode: Option<&str>,
    ) -> Result<String, String> {
        let sender = self.live_caller(caller)?;
        refuse_read_only(&sender, "message other agents")?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, true)?.clone();
        let text = text.trim();
        if text.is_empty() {
            return Err("A message needs words.".into());
        }
        if text.chars().count() > MESSAGE_LIMIT {
            return Err(format!("A message is at most {MESSAGE_LIMIT} characters."));
        }
        let (steer, release) = match mode.map(str::trim).filter(|m| !m.is_empty()) {
            None | Some("queue") => (false, false),
            Some("steer") => (true, false),
            Some("release") => (false, true),
            Some(other) => {
                return Err(format!(
                    "mode \"{other}\" is not one of \"queue\", \"steer\" or \"release\"."
                ));
            }
        };
        // Resuming and releasing a queue are for the worker's own leads,
        // never a sibling's.
        let own = tree.descendants(caller).iter().any(|s| s.id == target.id);
        let sent = Sent {
            text: text.to_string(),
            steer,
            release,
            own,
        };
        if let Some(machine) = self.machine_of(&target) {
            return self
                .ask_far(caller, &target, machine, LeadAct::Message(sent))
                .await;
        }
        let from = (*caller, name_of(&sender));
        self.message_member(from, target, sent, settings.compact_tools)
            .await
    }

    /// Give a worker or sibling on this machine a message `from` another chat
    /// of its team.
    async fn message_member(
        self: &Arc<Self>,
        from: (SessionId, String),
        target: Session,
        sent: Sent,
        compact: bool,
    ) -> Result<String, String> {
        let Sent {
            text,
            steer,
            release,
            own,
        } = sent;
        let text = text.as_str();
        let name = name_of(&target);
        if !target.status.is_alive() {
            // Resuming keeps the worker's conversation and worktree; only
            // the compact tools offer it.
            let next = match crate::team::how_to(compact, "resume").filter(|_| own) {
                Some(resume) => {
                    format!("{resume} brings it back with its conversation, then message it")
                }
                None => format!(
                    "start a new worker with {} if the work goes on",
                    crate::team::how_to(compact, "spawn").unwrap_or_default()
                ),
            };
            return Err(format!(
                "\"{name}\" is {} and takes no messages; {next}.",
                self.word_for(&target)
            ));
        }
        if release && !own {
            return Err(format!(
                "Only the agents that lead \"{name}\" can release its queue. Send with mode \"steer\" to have it read your message now."
            ));
        }
        let held = target.queue_paused && !target.queue.is_empty();
        let waiting = target.queue.len();
        if held && !steer && !release {
            let ways = if own {
                "Send it again with mode \"release\" to send them and then yours, or with mode \"steer\" to send yours now ahead of them."
            } else {
                "Send it again with mode \"steer\" to send yours now ahead of them."
            };
            return Err(format!(
                "\"{name}\"'s queue is held after an interrupt, a stop or a failed turn: {waiting} message(s) wait in it and none runs until it is released, so yours was not sent. {ways}"
            ));
        }
        let mine = target
            .queue
            .iter()
            .filter(|m| {
                m.origin
                    .as_ref()
                    .is_some_and(|o| o.chat == from.0 && !o.report)
            })
            .count();
        if !steer && !release && mine >= QUEUED_PER_SENDER {
            return Err(format!(
                "{mine} of your messages already wait in \"{name}\"'s queue, each a turn of its own, so this one was not sent. Wait for it to read them, or send with mode \"steer\" to put it into its turn now."
            ));
        }
        let origin = Origin {
            kind: "agent".into(),
            chat: from.0,
            title: from.1,
            report: false,
            note: false,
            message: None,
        };
        let busy = self.turn_running(&target.id).unwrap_or(false);
        // With no turn running and the queue held, a steer is the message
        // that runs now, past what the queue holds.
        let sent = if steer && (busy || held) {
            self.steer_from(&target.id, text, &origin).await
        } else {
            let queued = self.queue_add_from(&target.id, text, origin).await;
            match queued {
                Ok(_) if release && held => self.queue_resume(&target.id).await.map(|_| ()),
                other => other.map(|_| ()),
            }
        };
        sent.map_err(|e| format!("The message was not delivered: {e}"))?;
        let held_now = self
            .session(&target.id)
            .is_ok_and(|s| s.queue_paused && !s.queue.is_empty());
        Ok(if steer && busy {
            format!("Sent into \"{name}\"'s turn that is running.")
        } else if steer && held {
            format!(
                "\"{name}\" started on your message; the {waiting} message(s) held in its queue still wait."
            )
        } else if release && held && busy {
            format!(
                "Released \"{name}\"'s queue: when its turn ends it reads the {waiting} message(s) held there, then yours."
            )
        } else if release && held {
            format!(
                "Released \"{name}\"'s queue: it started on the {waiting} message(s) held there and reads yours after them."
            )
        } else if held_now {
            // Its turn failed or was interrupted just as the message went in.
            let how = if own {
                "Send another with mode \"release\" to send what it holds."
            } else {
                "Only its lead can release it."
            };
            format!(
                "\"{name}\"'s queue was held just as your message reached it, so it waits there. {how}"
            )
        } else if busy {
            format!("\"{name}\" is working; it reads your message when its turn ends.")
        } else {
            format!("\"{name}\" was idle; it started on your message.")
        })
    }

    /// `agents_stop`: stop one of the caller's workers and what it started.
    pub async fn team_stop(&self, caller: &SessionId, agent: &str) -> Result<String, String> {
        self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, false)?.clone();
        let stop = self.stop_tree(&target.id, true).await;
        self.auto_clean_soon(&target.id);
        stop.said(match stop.stopped() {
            0 => format!("\"{}\" was not running.", name_of(&target)),
            1 => format!("Stopped \"{}\".", name_of(&target)),
            n => format!(
                "Stopped \"{}\" and the {} workers under it.",
                name_of(&target),
                n - 1
            ),
        })
    }

    /// Every chat under this one, workers of workers included.
    pub(super) fn chats_under(&self, id: &SessionId) -> Vec<Session> {
        let tree = Tree::new(self.sessions());
        tree.descendants(id).into_iter().cloned().collect()
    }

    /// Stop every running worker under the caller without stopping the caller.
    pub async fn team_stop_all(&self, caller: &SessionId) -> Result<String, String> {
        self.live_caller(caller)?;
        let stop = self.stop_tree(caller, false).await;
        self.auto_clean_soon(caller);
        stop.said(match stop.stopped() {
            0 => "No workers to stop: none is running or idle.".into(),
            1 => "Stopped 1 worker.".into(),
            n => format!("Stopped {n} workers."),
        })
    }

    /// Interrupt a busy worker's active turn while keeping its session alive.
    pub async fn team_interrupt(&self, caller: &SessionId, agent: &str) -> Result<String, String> {
        self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, false)?.clone();
        if let Some(machine) = self.machine_of(&target) {
            return self
                .ask_far(caller, &target, machine, LeadAct::Interrupt)
                .await;
        }
        self.interrupt_member(&target).await
    }

    async fn interrupt_member(&self, target: &Session) -> Result<String, String> {
        self.interrupt(&target.id)
            .await
            .map_err(|e| format!("Could not interrupt \"{}\": {e}", name_of(target)))?;
        Ok(format!(
            "Interrupted \"{}\".{}",
            name_of(target),
            self.held_note(&target.id)
        ))
    }

    /// What an answer about a worker adds when its queue is held: the
    /// messages there run only once it is released.
    fn held_note(&self, worker: &SessionId) -> String {
        match self.session(worker) {
            Ok(s) if s.queue_paused && !s.queue.is_empty() => format!(
                " The {} message(s) queued for it are held and do not run: message it with mode \"release\" to send them on.",
                s.queue.len()
            ),
            _ => String::new(),
        }
    }

    /// Resume a stopped or failed worker so it can accept follow-up messages.
    ///
    /// A worker brought back counts as one started: the resume takes its
    /// team's turn, as a start does, and goes on only within what the user
    /// allows now - the limits on running workers, the depth, and the Apps
    /// workers may use. It comes back with no more permission than the user
    /// now sets for workers on its App.
    pub async fn team_resume(
        self: &Arc<Self>,
        caller: &SessionId,
        agent: &str,
    ) -> Result<String, String> {
        refuse_read_only(&self.live_caller(caller)?, "resume workers")?;
        // Held until the worker counts as running, so a start or another
        // resume in the same team cannot pass the same limit beside it.
        let root = Tree::new(self.sessions()).root(caller);
        let _one_at_a_time = SpawnTurn::take(&self.team.spawn_gates, root).await;
        self.live_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, false)?.clone();
        if target.status.is_alive() {
            if self.team.told.call_off_stop(&target.id) {
                return Ok(format!(
                    "\"{}\" goes on: its machine had not heard yet that it should stop.",
                    name_of(&target)
                ));
            }
            return Ok(format!(
                "\"{}\" is already {} ({}).",
                name_of(&target),
                self.word_for(&target),
                target.id
            ));
        }
        self.may_come_back(&tree, caller, &target, &settings)?;
        let permission = settings.permissions.get(&target.harness).cloned();
        if let Some(machine) = self.machine_of(&target) {
            let act = LeadAct::Resume { permission };
            return self.ask_far(caller, &target, machine, act).await;
        }
        self.resume_member(&target, permission, settings.compact_tools)
            .await
    }

    /// Bring a stopped worker of this machine back, with no more permission
    /// than `permission`, the word the user set for workers on its App.
    async fn resume_member(
        self: &Arc<Self>,
        target: &Session,
        permission: Option<String>,
        compact: bool,
    ) -> Result<String, String> {
        // A cleaned worker's folder is gone: its App would start nowhere.
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        if let Ok(place) = worker_worktree(&data_dir, target) {
            if !place.top.is_dir() {
                return Err(match place.branch {
                    Some(branch) => format!(
                        "\"{}\"'s worktree was removed (branch {branch} kept), so it cannot resume. To go on with its work, spawn a new worker with base_branch \"{branch}\".",
                        name_of(target)
                    ),
                    None => format!(
                        "\"{}\"'s worktree was removed (its branch kept), so it cannot resume.",
                        name_of(target)
                    ),
                });
            }
        }
        let apps = self.harnesses();
        let app = apps.iter().find(|app| app.id == target.harness);
        let word = app
            .zip(permission)
            .and_then(|(app, word)| known_word(app, &word));
        if let Some(word) = word {
            let had = target.permission_mode.as_deref();
            if had != Some(word.as_str()) && !allows_less(had, &word) {
                let change = openremote_harness::SessionSettings {
                    permission_mode: Some(word),
                    ..Default::default()
                };
                self.store_settings(&target.id, &change)
                    .map_err(|e| format!("Could not resume \"{}\": {e}", name_of(target)))?;
            }
        }
        let resumed = self
            .resume(&target.id)
            .await
            .map_err(|e| format!("Could not resume \"{}\": {e}", name_of(target)))?;
        let next = if resumed.queue.is_empty() {
            let message = crate::team::how_to(compact, "message");
            format!(
                " It does nothing until it gets a message: say what to go on with ({}).",
                message.unwrap_or_default()
            )
        } else {
            self.held_note(&resumed.id)
        };
        Ok(format!(
            "Resumed \"{}\" ({}, {}).{next}",
            name_of(&resumed),
            self.harness_name(&resumed.harness),
            self.word_for(&resumed),
        ))
    }

    /// Whether a stopped worker may run again under the user's settings as
    /// they are now, as a new one could start: its App still allowed for
    /// workers, its depth within the limit, and room under its lead and in
    /// its team.
    fn may_come_back(
        &self,
        tree: &Tree,
        caller: &SessionId,
        target: &Session,
        settings: &TeamSettings,
    ) -> Result<(), String> {
        let name = name_of(target);
        let cannot = |why: String| {
            format!(
                "\"{name}\" runs on {}, which workers cannot use now, so it cannot resume. {why}",
                self.harness_name(&target.harness)
            )
        };
        if let Some(machine) = self.machine_of(target) {
            // Whether its App is ready is for that machine to say.
            let apps = &settings.harnesses;
            if !apps.is_empty() && !apps.contains(&target.harness) {
                return Err(cannot(String::new()).trim_end().to_string());
            }
            if self.machine_answer(&machine) == Some(false) {
                return Err(format!(
                    "\"{name}\" runs on {}, where the user does not allow workers any more, so it cannot resume.",
                    self.machine_name(&machine)
                ));
            }
        } else {
            self.worker_harness(&target.harness, settings, target)
                .map_err(cannot)?;
        }
        let depth = tree.depth(&target.id);
        if depth > settings.max_depth {
            return Err(format!(
                "\"{name}\" is {depth} steps below the user's own chat, deeper than the user's limit of {} (Settings > Worker chats), so it cannot resume.",
                settings.max_depth
            ));
        }
        let lead = target.parent.as_ref().map_or(*caller, |p| p.chat);
        let (beside, running) = self.running(tree, &lead);
        if beside >= settings.max_children {
            return Err(if lead == *caller {
                children_limit(beside, settings)
            } else {
                format!(
                    "\"{}\" already has {beside} worker(s) running, which is the limit ({}), so \"{name}\" cannot resume under it.",
                    tree.get(&lead).map(name_of).unwrap_or_default(),
                    settings.max_children
                )
            });
        }
        if running >= settings.max_live {
            return Err(self.team_limit(tree, caller, running, settings));
        }
        Ok(())
    }

    /// What a worker changed: against its worktree's base when it has one,
    /// else everything uncommitted in the folder it shares.
    pub async fn team_diff(
        &self,
        caller: &SessionId,
        agent: &str,
        ask: DiffAsk,
    ) -> Result<String, String> {
        self.known_caller(caller)?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, false)?.clone();
        let mut diff = self.diff_member(caller, &target, ask).await?;
        // A chance to get what did not come with its report.
        if let Ok(Some(brought)) = self.bring_work(&target).await {
            diff.push_str(&format!("\n\n{}", brought.line()));
        }
        Ok(diff)
    }

    /// What a worker changed, wherever it runs.
    async fn diff_member(
        &self,
        lead: &SessionId,
        target: &Session,
        ask: DiffAsk,
    ) -> Result<String, String> {
        if let Some(machine) = self.machine_of(target) {
            return self
                .ask_far(lead, target, machine, LeadAct::Diff(ask))
                .await;
        }
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let Some(ws) = worker_tree(&data_dir, target) else {
            return Err(format!("\"{}\" has no workspace folder.", name_of(target)));
        };
        self.diff_of(target, &ws, &ask).await
    }

    async fn diff_of(&self, worker: &Session, ws: &Path, ask: &DiffAsk) -> Result<String, String> {
        let parent = worker.parent.as_ref();
        // In a shared folder git cannot say whose a change is; the worker's
        // own edit calls say some of it.
        let shared = parent.is_none_or(|p| p.workspace_mode.as_deref() != Some("worktree"));
        let edited = if shared {
            let events = self
                .with_store(|s| s.events_after(&worker.id, None))
                .map_err(|e| e.to_string())?;
            Some(super::reading::edited_files(worker, &events))
        } else {
            None
        };
        diff::render(
            &diff::Changes {
                title: &name_of(worker),
                ws,
                branch: parent.and_then(|p| p.worktree_branch.as_deref()),
                base: parent.and_then(|p| p.worktree_base.as_deref()),
                edited,
            },
            ask,
        )
        .await
    }

    /// Remove a finished worker's isolated git worktree after verifying ownership and path bounds.
    /// A lead that has stopped can still clean up after its workers.
    pub async fn team_clean(
        &self,
        caller: &SessionId,
        agent: &str,
        force: bool,
    ) -> Result<String, String> {
        refuse_read_only(&self.known_caller(caller)?, "remove a worker's worktree")?;
        let settings = self.team_settings();
        let tree = Tree::new(self.sessions());
        let target = self.member(&tree, caller, agent, &settings, false)?.clone();
        self.clean_worker(caller, &target, force)
            .await
            .map_err(|e| e.message().to_string())
    }

    /// Remove a worker's worktree, wherever it is.
    async fn clean_worker(
        &self,
        lead: &SessionId,
        target: &Session,
        force: bool,
    ) -> Result<String, CleanError> {
        match self.machine_of(target) {
            Some(machine) => self.clean_far(lead, target, machine, force).await,
            None => self.clean_member(target, force).await,
        }
    }

    /// Remove a worker's worktree. An idle worker is stopped first: its App
    /// still runs in that folder, and a worker without its folder cannot go
    /// on. Work that is on no branch is kept unless `force` says to discard
    /// it, and so is a worktree git cannot read.
    ///
    /// The worktree is read before anyone is stopped, so a clean held back
    /// leaves the worker as it was, and read again once nothing of the
    /// worker's runs: that second look decides. A turn that begins while
    /// git reads holds the clean back rather than being stopped by it (a
    /// turn counts from the moment it is numbered, before its App hears of
    /// it, since opening one can take a while).
    async fn clean_member(&self, target: &Session, force: bool) -> Result<String, CleanError> {
        let name = name_of(target);
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let place = worker_worktree(&data_dir, target).map_err(CleanError::Refused)?;
        let recorded = place
            .branch
            .as_deref()
            .map(|b| format!("branch {b}"))
            .unwrap_or_else(|| "its branch".into());
        let turns = self.clean_may_start(target, &place.top)?;
        if !force {
            unsaved_refusal(&name, &recorded, &unsaved_work(&place.top).await, false)?;
            if self.clean_may_start(target, &place.top)? != turns {
                return Err(CleanError::Refused(format!(
                    "\"{name}\" began a turn while its worktree was being read; nothing was stopped or removed. Clean again once it is done."
                )));
            }
        }
        let stopped = self.stop_tree(&target.id, true).await.stopped() > 0;
        if !force && self.branch_turns(&target.id) != turns {
            return Err(CleanError::Refused(format!(
                "\"{name}\" began a turn just as it was stopped for the clean; that turn was stopped and the worktree kept. Look at what it holds, then clean again."
            )));
        }
        let unsaved = unsaved_work(&place.top).await;
        if !force {
            unsaved_refusal(&name, &recorded, &unsaved, stopped)?;
        }
        // Nothing may have come back to the folder while git read it: a
        // resume, or a chat opened there.
        if let Some(user) = live_in(&self.sessions(), &place.top) {
            return Err(CleanError::Refused(format!(
                "\"{}\" is {} in that worktree; stop it before cleaning.",
                name_of(user),
                self.word_for(user)
            )));
        }
        let removal = remove_worker_worktree(&data_dir, &place.repo, &place.top, 12)
            .await
            .map_err(CleanError::Refused)?;
        let mut notes = vec![format!("{recorded} preserved")];
        match &unsaved {
            Ok(unsaved) => {
                if let Some(on) = unsaved
                    .branch
                    .as_deref()
                    .filter(|on| Some(*on) != place.branch.as_deref())
                {
                    notes.push(format!("its work is on branch {on}, also kept"));
                }
                if unsaved.uncommitted > 0 {
                    notes.push(format!(
                        "{} uncommitted change(s) discarded",
                        unsaved.uncommitted
                    ));
                }
                if unsaved.unreachable > 0 {
                    notes.push(format!(
                        "{} commit(s) on no branch discarded (HEAD was {})",
                        unsaved.unreachable, unsaved.head
                    ));
                }
                if !unsaved.inside.is_empty() {
                    notes.push(format!(
                        "the Git repositories inside it went too: {}",
                        one_line(&unsaved.inside.join(", "), 200)
                    ));
                }
            }
            Err(_) => notes.push("git could not read it, so whatever it held was discarded".into()),
        }
        if stopped {
            notes.push("the worker was stopped first".into());
        }
        Ok(match removal {
            Removal::Removed => format!(
                "Removed worktree {} for \"{name}\" ({}).",
                place.top.display(),
                notes.join("; ")
            ),
            Removal::AlreadyGone => {
                format!("The worktree for \"{name}\" was already removed ({recorded} preserved).")
            }
        })
    }

    /// The turns `id` and the workers under it have begun, by chat.
    fn branch_turns(&self, id: &SessionId) -> HashMap<SessionId, u64> {
        let tree = Tree::new(self.sessions());
        std::iter::once(*id)
            .chain(tree.descendants(id).iter().map(|s| s.id))
            .filter_map(|member| tree.get(&member).map(|s| (member, s.next_turn)))
            .collect()
    }

    /// Whether a clean of `target`'s worktree may go on now, and if so the
    /// turns its branch has begun. The worker and the workers it started
    /// are stopped by the clean, so none of them may be mid-turn; any other
    /// live chat in the folder holds the clean back.
    fn clean_may_start(
        &self,
        target: &Session,
        top: &Path,
    ) -> Result<HashMap<SessionId, u64>, CleanError> {
        let name = name_of(target);
        let sessions = self.sessions();
        let tree = Tree::new(sessions.clone());
        let branch = std::iter::once(target.id)
            .chain(tree.descendants(&target.id).iter().map(|s| s.id))
            .collect::<HashSet<_>>();
        let busy = sessions
            .iter()
            .filter(|s| branch.contains(&s.id))
            .find(|s| {
                matches!(
                    s.status,
                    SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
                )
            });
        if let Some(busy) = busy {
            let who = if busy.id == target.id {
                format!("\"{name}\" is")
            } else {
                format!("\"{}\", a worker under \"{name}\", is", name_of(busy))
            };
            return Err(CleanError::Refused(format!(
                "{who} still {}; stop or wait for it before cleaning its worktree.",
                self.word_for(busy)
            )));
        }
        let outside: Vec<Session> = sessions
            .into_iter()
            .filter(|s| !branch.contains(&s.id))
            .collect();
        if let Some(user) = live_in(&outside, top) {
            return Err(CleanError::Refused(format!(
                "\"{}\" also works in \"{name}\"'s worktree and is {}; stop it before cleaning.",
                name_of(user),
                self.word_for(user)
            )));
        }
        Ok(branch
            .iter()
            .filter_map(|member| tree.get(member).map(|s| (*member, s.next_turn)))
            .collect())
    }

    /// HTTP helper for the console UI to read a worker's diff.
    pub async fn worker_diff(
        &self,
        lead: &SessionId,
        worker: &SessionId,
        ask: DiffAsk,
    ) -> Result<Value, SupervisorError> {
        let tree = Tree::new(self.sessions());
        let settings = self.team_settings();
        let member = self
            .member(&tree, lead, &worker.to_string(), &settings, false)
            .map_err(SupervisorError::NotFound)?
            .clone();
        let branch = member
            .parent
            .as_ref()
            .and_then(|p| p.worktree_branch.as_deref());
        let text = self
            .diff_member(lead, &member, ask)
            .await
            .map_err(SupervisorError::Conflict)?;
        Ok(json!({
            "worker": member.id.to_string(),
            "branch": branch,
            "diff": text,
        }))
    }

    /// HTTP helper for the console UI to remove a worker's isolated git worktree.
    pub async fn clean_worker_worktree(
        &self,
        lead: &SessionId,
        worker: &SessionId,
        force: bool,
    ) -> Result<Value, CleanError> {
        let tree = Tree::new(self.sessions());
        let settings = self.team_settings();
        let member = self
            .member(&tree, lead, &worker.to_string(), &settings, false)
            .map_err(CleanError::Refused)?
            .clone();
        let message = self.clean_worker(lead, &member, force).await?;
        Ok(json!({
            "worker": member.id.to_string(),
            "message": message,
        }))
    }

    // ---- the user's side ----

    /// Stop a chat's whole branch: everything under it that runs, workers
    /// still starting included, and the chat itself with `include_self`.
    /// Roots go first, a level at a time, so no worker stopped here can wake
    /// a lead that is about to stop; and no stop made here reports "was
    /// stopped" to anyone. A worker whose start is under way but not yet
    /// recorded stops itself once it is (see `branch_stopped_since`).
    pub async fn stop_tree(&self, id: &SessionId, include_self: bool) -> TreeStop {
        self.note_branch_stop(id);
        let tree = Tree::new(self.sessions());
        let mut levels: Vec<Vec<Session>> = Vec::new();
        if include_self {
            levels.extend(tree.get(id).map(|chat| vec![chat.clone()]));
        }
        // Parents come before their own workers: one level per depth.
        let mut depth = None;
        for member in tree.descendants(id) {
            if !member.status.is_alive() {
                continue;
            }
            let at = tree.depth(&member.id);
            if depth != Some(at) {
                levels.push(Vec::new());
                depth = Some(at);
            }
            if let Some(level) = levels.last_mut() {
                level.push(member.clone());
            }
        }
        let mut members = Vec::new();
        for level in levels {
            // A level together: each stop waits for its chat's last words
            // to land, and one by one would outlast the console's patience.
            members.extend(
                futures_util::future::join_all(level.iter().map(|m| self.stop_member(m))).await,
            );
        }
        TreeStop { members }
    }

    /// Stop one member of a branch, saying how it went.
    async fn stop_member(&self, member: &Session) -> StoppedMember {
        let name = name_of(member);
        if !member.status.is_alive() {
            return StoppedMember::not_running(member.id, name);
        }
        if self.machine_of(member).is_some() {
            return self.stop_far(member, false).await;
        }
        match self.stop_only(&member.id).await {
            Ok(_) => StoppedMember::stopped(member.id, name),
            Err(SupervisorError::NotFound(_)) => StoppedMember::not_running(member.id, name),
            // Another stop of the same chat got there first.
            Err(SupervisorError::Conflict(why)) if why.contains("already stopping") => {
                StoppedMember::stopped(member.id, name)
            }
            Err(e) => StoppedMember::failed(member.id, name, e.to_string()),
        }
    }

    /// The branch under `id` is being stopped: a start in it that began
    /// before now stops its worker once it exists.
    fn note_branch_stop(&self, id: &SessionId) {
        let seq = self.team.stop_seq.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        lock_recovering(&self.team.tree_stops).insert(*id, seq);
    }

    /// Whether the branch of `chat`, or of a chat above it, was stopped
    /// after the count `began`: a worker started for `chat` since then is
    /// one that stop could not see.
    fn branch_stopped_since(&self, chat: &SessionId, began: u64) -> bool {
        let mut line = vec![*chat];
        while line.len() < 16 {
            match self
                .session(&line[line.len() - 1])
                .ok()
                .and_then(|s| s.parent)
            {
                Some(parent) => line.push(parent.chat),
                None => break,
            }
        }
        let stops = lock_recovering(&self.team.tree_stops);
        line.iter()
            .any(|at| stops.get(at).is_some_and(|seq| *seq > began))
    }

    /// Stop a chat, with the workers it still has running when the user's
    /// setting says a lead takes its team down with it, and tell the lead
    /// it was stopped when it was in the middle of a turn.
    ///
    /// On a task of its own: a stop cut off halfway (a client that gave up
    /// on it) would leave the team running under a stopped lead, and a
    /// second stop finds the lead already down.
    pub async fn stop(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.stop_for(id, super::StopFor::Wish).await
    }

    /// The same, for a chat that RMA may start again at once.
    pub(super) async fn stop_for(
        &self,
        id: &SessionId,
        why: super::StopFor,
    ) -> Result<Session, SupervisorError> {
        let Some(this) = self.this.upgrade() else {
            return self.stop_here(id, why).await;
        };
        let id = *id;
        super::outlive_the_caller(async move { this.stop_here(&id, why).await }).await
    }

    async fn stop_here(
        &self,
        id: &SessionId,
        why: super::StopFor,
    ) -> Result<Session, SupervisorError> {
        let working = self
            .session(id)
            .map(|s| matches!(s.status, SessionStatus::Working | SessionStatus::Waiting))
            .unwrap_or(false);
        let turn = self.current_turn(id);
        if working {
            self.report_due(id);
        }
        let stopped = self.stop_driver(id, why).await;
        // It starts again at once with other settings or in another folder,
        // and its workers go on meanwhile.
        let over = why != super::StopFor::Restart;
        // The team goes before the lead's own report is put together (that
        // reads its worktree), and goes too when the lead was down already.
        if over && self.team_settings().stop_with_lead && self.ensure_here(id).is_ok() {
            self.stop_tree(id, false).await;
        }
        match &stopped {
            Ok(_) if working => self.team_turn_ended(id, End::Stopped { turn }).await,
            Err(_) if working => self.report_made(id),
            _ => {}
        }
        if over {
            self.auto_clean_soon(id);
        }
        stopped
    }

    /// Force-stop an unresponsive chat immediately (and its running workers
    /// when `stop_with_lead` is enabled), bypassing graceful drain waits.
    /// On a task of its own, like `stop`.
    pub async fn force_stop(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        let Some(this) = self.this.upgrade() else {
            return self.force_stop_here(id).await;
        };
        let id = *id;
        super::outlive_the_caller(async move { this.force_stop_here(&id).await }).await
    }

    async fn force_stop_here(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        let working = self
            .session(id)
            .map(|s| matches!(s.status, SessionStatus::Working | SessionStatus::Waiting))
            .unwrap_or(false);
        let turn = self.current_turn(id);
        if working {
            self.report_due(id);
        }
        let stopped = self.force_stop_only(id).await;
        if self.team_settings().stop_with_lead && self.ensure_here(id).is_ok() {
            self.force_stop_branch(id, false).await;
        }
        match &stopped {
            Ok(_) if working => self.team_turn_ended(id, End::Stopped { turn }).await,
            Err(_) if working => self.report_made(id),
            _ => {}
        }
        self.auto_clean_soon(id);
        stopped
    }

    /// With the user's auto-clean on, remove the worktrees of `id` and the
    /// workers under it that a stop has left unused and unchanged. On its
    /// own task, so a stop never waits on git, and one worktree after
    /// another in the order the workers started.
    pub(crate) fn auto_clean_soon(&self, id: &SessionId) {
        if !self.team_settings().auto_clean_worktrees {
            return;
        }
        let Some(supervisor) = self.this.upgrade() else {
            return;
        };
        let tree = Tree::new(self.sessions());
        let ids: Vec<SessionId> = std::iter::once(*id)
            .chain(tree.descendants(id).iter().map(|s| s.id))
            .collect();
        tokio::spawn(async move {
            for id in ids {
                supervisor.auto_clean(&id).await;
            }
        });
    }

    /// Remove a worker's worktree when that provably loses nothing: no live
    /// chat works in it (an idle worker is live, and its lead may still give
    /// it work), git read it, and it holds no change, no commit past the
    /// worker's base and no commit off every branch. Anything less leaves
    /// it for the lead or the user to clean.
    async fn auto_clean(&self, id: &SessionId) -> bool {
        let Ok(worker) = self.session(id) else {
            return false;
        };
        let Some(base) = worker.parent.as_ref().and_then(|p| p.worktree_base.clone()) else {
            return false;
        };
        self.remove_unused_worktree(&worker, Some(&base)).await
    }

    /// A deleted chat's worktree goes with it, as nothing in RMA can reach it
    /// any more. Its commits stay on their branch, and a folder with changes no
    /// commit holds stays where it is.
    pub(crate) fn clean_deleted_soon(&self, worker: Session) {
        let Some(supervisor) = self.this.upgrade() else {
            return;
        };
        if let Some((far, folder)) = self.far_work_of(&worker) {
            tokio::spawn(far.let_go(worker.id, folder));
            return;
        }
        tokio::spawn(async move { supervisor.remove_unused_worktree(&worker, None).await });
    }

    /// Remove a worktree no live chat works in and that holds no unsaved
    /// work, nor, with `base`, any commit past it.
    async fn remove_unused_worktree(&self, worker: &Session, base: Option<&str>) -> bool {
        // One that is on another machine is that machine's.
        if self.runs_elsewhere(worker) {
            return false;
        }
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let Ok(place) = worker_worktree(&data_dir, worker) else {
            return false;
        };
        if !place.top.is_dir() || live_in(&self.sessions(), &place.top).is_some() {
            return false;
        }
        if !unsaved_work(&place.top)
            .await
            .is_ok_and(|unsaved| unsaved.nothing())
        {
            return false;
        }
        // Commits on its branch are work the lead may want to look at there.
        if let Some(base) = base {
            let range = format!("{base}..HEAD");
            let ahead = run_git_in_worktree(&place.top, &["rev-list", "--count", &range]).await;
            if !ahead.is_ok_and(|count| count.trim() == "0") {
                return false;
            }
        }
        // Nothing may have come back to the folder while git read it.
        if live_in(&self.sessions(), &place.top).is_some() {
            return false;
        }
        remove_worker_worktree(&data_dir, &place.repo, &place.top, 12)
            .await
            .is_ok()
    }

    // ---- reports ----

    /// What the lead of a worker hears when its turn ends, worked out
    /// before the event is applied (the death reason is in the stderr
    /// ring only until the chat settles). `None` for a chat with no lead.
    pub(super) fn team_ending(
        &self,
        id: &SessionId,
        event: &DriverEvent,
        stopping: bool,
    ) -> Option<End> {
        // Only the two events that can end a turn look at the store: this
        // runs for every event a harness streams.
        if !matches!(
            event,
            DriverEvent::TurnCompleted { .. } | DriverEvent::StdoutClosed
        ) {
            return None;
        }
        let session = self.session(id).ok()?;
        session.parent.as_ref()?;
        let turn = self.current_turn(id);
        let end = match event {
            // A turn cut short to make way for a steered message: the
            // worker goes on with it, and that turn's end is the report.
            // So does one RMA continues after a limit. One cut short by a
            // stop is reported by the stop.
            DriverEvent::TurnCompleted {
                coarse: TurnOutcome::Interrupted,
                ..
            } if stopping
                || lock_recovering(&self.steer_next)
                    .get(id)
                    .is_some_and(|steered| steered.turn == turn)
                || self.ends_turn_to_go_on(id, turn) =>
            {
                None
            }
            DriverEvent::TurnCompleted {
                coarse,
                error_message,
                subtype,
                ..
            } => Some(End::Turn {
                turn,
                coarse: *coarse,
                reason: error_message
                    .clone()
                    .or_else(|| (*coarse == TurnOutcome::Failed).then(|| subtype.clone())),
            }),
            DriverEvent::StdoutClosed
                // One left waiting after its turn has been reported.
                if !stopping && self.turn_running(id).unwrap_or(false) =>
            {
                Some(End::Died {
                    turn,
                    reason: self.death_reason(id),
                })
            }
            _ => None,
        };
        // Said before the event settles the worker: a wait that sees it
        // settled then knows its report is still on the way, and a stop
        // racing this end knows the turn is already reported.
        if end.is_some() {
            self.report_due(id);
            lock_recovering(&self.team.book).closed.insert(*id, turn);
        }
        end
    }

    /// A worker interrupted before its App had the message: no driver event
    /// will report it.
    pub(super) async fn team_held_turn_interrupted(&self, id: &SessionId, turn: u64) {
        if self.session(id).map_or(true, |s| s.parent.is_none()) {
            return;
        }
        self.report_due(id);
        lock_recovering(&self.team.book).closed.insert(*id, turn);
        self.team_turn_ended(
            id,
            End::Turn {
                turn,
                coarse: TurnOutcome::Interrupted,
                reason: None,
            },
        )
        .await;
    }

    /// The word for where a worker stands. One whose App is up and names its
    /// conversation only with its next message (Claude Code, Grok) reads as
    /// starting until then, but it is idle: nothing happens without a message.
    fn word_for(&self, member: &Session) -> &'static str {
        if self.awaits_words(member) {
            return state_word(SessionStatus::Idle);
        }
        state_word(member.status)
    }

    /// Whether a chat reads as starting only because nobody has written to it
    /// since its App came back. One that never had a turn is still to get its
    /// brief.
    fn awaits_words(&self, member: &Session) -> bool {
        member.status == SessionStatus::Starting
            && member.next_turn > 0
            && !self.is_starting(&member.id)
    }

    /// Whether one of these workers waits for the user and its lead has not
    /// been told yet.
    fn newly_waits_for_user(&self, lead: &SessionId, team: &HashSet<SessionId>) -> bool {
        let waiting: Vec<SessionId> = team
            .iter()
            .filter(|id| {
                self.session(id)
                    .is_ok_and(|s| s.status == SessionStatus::Waiting)
            })
            .copied()
            .collect();
        let book = lock_recovering(&self.team.book);
        let told = book.told.get(lead);
        waiting
            .iter()
            .any(|id| told.and_then(|told| told.get(id)).copied() != Some(WAITS_FOR_USER))
    }

    /// What a worker was to do next did not reach its App, and nobody who
    /// could tell its lead was there to hear it. `ended` is the turn before.
    pub(super) async fn team_unsent(&self, id: &SessionId, ended: u64, why: &str) {
        if self.session(id).map_or(true, |s| s.parent.is_none()) {
            return;
        }
        let turn = self.current_turn(id);
        {
            let mut book = lock_recovering(&self.team.book);
            // Its App went down with the message, and that is reported.
            if turn != ended && book.closed.get(id) == Some(&turn) {
                return;
            }
            book.closed.insert(*id, turn);
        }
        self.report_due(id);
        let reason = why.to_string();
        self.team_turn_ended(id, End::Unsent { turn, reason }).await;
    }

    /// How many workers under this one are still at it, or about to report.
    fn at_work_under(&self, id: &SessionId) -> usize {
        Tree::new(self.sessions())
            .descendants(id)
            .into_iter()
            .filter(|s| {
                self.turn_running(&s.id).unwrap_or(false)
                    || self.is_starting(&s.id)
                    || self.any_report_due(&HashSet::from([s.id]))
            })
            .count()
    }

    /// Before RMA closes: every report on its way gets to its lead's queue,
    /// which is saved, and is there when RMA opens again.
    pub(super) async fn put_reports_away(&self) {
        let deadline = Instant::now() + PUT_AWAY_WAIT;
        loop {
            let (busy, leads) = {
                let book = lock_recovering(&self.team.book);
                for notify in book.notifiers.values() {
                    notify.notify_waiters();
                }
                let leads: Vec<SessionId> = book
                    .mailbox
                    .keys()
                    .chain(book.coalesce_queue.keys())
                    .copied()
                    .collect();
                let busy =
                    !book.reports_due.is_empty() || book.waiting.values().any(|count| *count > 0);
                (busy, leads)
            };
            if !busy && leads.is_empty() {
                return;
            }
            let late = Instant::now() >= deadline;
            if !busy || late {
                for lead in leads {
                    let mut reports = self.take_mailbox(&lead);
                    let burst = lock_recovering(&self.team.book)
                        .coalesce_queue
                        .remove(&lead);
                    reports.extend(burst.unwrap_or_default());
                    self.queue_reports_as(&lead, reports, true).await;
                }
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// A report for this worker is about to be made: `team_turn_ended`
    /// takes the mark back when it has handed the report over.
    fn report_due(&self, id: &SessionId) {
        *lock_recovering(&self.team.book)
            .reports_due
            .entry(*id)
            .or_insert(0) += 1;
    }

    fn report_made(&self, id: &SessionId) {
        let mut book = lock_recovering(&self.team.book);
        if let Some(due) = book.reports_due.get_mut(id) {
            *due = due.saturating_sub(1);
            if *due == 0 {
                book.reports_due.remove(id);
            }
        }
    }

    fn any_report_due(&self, team: &HashSet<SessionId>) -> bool {
        let book = lock_recovering(&self.team.book);
        team.iter().any(|id| {
            book.reports_due.contains_key(id)
                || (self.team.told.is_due(id)
                    // Stopped with its team, it reports nothing.
                    && self.session(id).is_ok_and(|s| s.status != SessionStatus::Stopped))
        })
    }

    /// A worker's turn ended: its report goes to the chat that started it.
    /// Finished, interrupted, stopped, and failed turns can all wake an idle
    /// lead so failures never stall a waiting workflow silently; failure
    /// reports carry explicit guidance not to blindly loop-retry.
    ///
    /// The caller has said a report is due (`team_ending`, or `report_due`
    /// for a stop): this takes the mark back however it ends.
    pub(super) async fn team_turn_ended(&self, id: &SessionId, end: End) {
        self.report_turn_end(id, end).await;
        self.report_made(id);
    }

    async fn report_turn_end(&self, id: &SessionId, end: End) {
        let Ok(worker) = self.session(id) else { return };
        let Some(parent) = worker.parent.as_ref() else {
            return;
        };
        let turn = match &end {
            End::Turn { turn, .. }
            | End::Died { turn, .. }
            | End::Stopped { turn }
            | End::Unsent { turn, .. } => *turn,
        };
        // The App closed this turn itself just before the stop landed: its
        // own end is the report.
        if matches!(end, End::Stopped { .. })
            && lock_recovering(&self.team.book).closed.get(id) == Some(&turn)
        {
            return;
        }
        let (word, reason, failed) = match &end {
            End::Turn {
                coarse: TurnOutcome::Completed,
                ..
            } => ("finished its turn".to_string(), None, false),
            End::Turn {
                coarse: TurnOutcome::Interrupted,
                ..
            } => (
                "was interrupted before it finished".to_string(),
                None,
                false,
            ),
            End::Turn { reason, .. } => ("failed".to_string(), reason.clone(), true),
            End::Died { reason, .. } => ("failed".to_string(), Some(reason.clone()), true),
            End::Stopped { .. } => ("was stopped before it finished".to_string(), None, false),
            End::Unsent { reason, .. } => (
                "did not get the next message it was sent".to_string(),
                Some(reason.clone()),
                true,
            ),
        };
        let compact = self.team_settings().compact_tools;
        // Its last words answer the task before the one it never got.
        let last = match &end {
            End::Unsent { .. } => None,
            _ => self.last_reply(id, Some(turn)),
        };
        let mut head = format!(
            "Report from your worker \"{}\" ({}, id {}): {word}",
            name_of(&worker),
            self.harness_name(&worker.harness),
            worker.id
        );
        if let Some(reason) = reason {
            // The reason usually ends its own sentence.
            let reason = one_line(&reason, 300);
            head.push_str(&format!(" - {}", reason.trim_end_matches('.')));
        }
        head.push('.');
        if failed {
            head.push_str(" Investigate the failure or ask the user rather than blindly retrying.");
        }
        let under = self.at_work_under(id);
        if under > 0 && worker.status.is_alive() {
            head.push_str(&format!(
                " {under} of the workers it started {} still at work, so this is not its last word: it reports again after them.",
                if under == 1 { "is" } else { "are" }
            ));
        }
        let body = last
            .as_ref()
            .map(|(_, text)| text.trim())
            .unwrap_or("(it left no final message)");
        let mut full_body = body.to_string();
        if parent.workspace_mode.as_deref() == Some("worktree") {
            if let (Some(ws), Some(base)) =
                (worker.workspace.as_deref(), parent.worktree_base.as_deref())
            {
                let data_dir = self.with_store(|s| s.dir().to_path_buf());
                let ws = &worktree_top(&data_dir, ws);
                let branch_label = parent.worktree_branch.as_deref().unwrap_or("worktree");
                let more = crate::team::how_to_with(compact, "diff", &format!("agent:\"{id}\""))
                    .map(|diff| format!("\n[Cut here; {diff} has the rest.]"))
                    .unwrap_or_else(|| "\n[Cut here.]".into());
                match git_worktree_summary(ws, base, &more).await {
                    Ok(Some(summary)) => full_body.push_str(&format!(
                        "\n\nWorktree changes ({branch_label}):\n{summary}"
                    )),
                    Ok(None) => {}
                    // Silence would read as "nothing changed".
                    Err(why) => full_body.push_str(&format!(
                        "\n\nWorktree changes ({branch_label}) could not be read (git: {}).",
                        one_line(&why, 200).trim_end_matches('.')
                    )),
                }
            }
        }
        lock_recovering(&self.team.book)
            .last_report
            .insert(*id, now_ms());
        let message = last.as_ref().map(|(number, _)| *number);
        let report = Pending {
            from: *id,
            title: name_of(&worker),
            text: excerpt(&format!("{head}\n\n{full_body}"), REPORT_EXCERPT, || {
                read_hint(compact, id, message)
            }),
            queueable: true,
            note: false,
            message,
        };
        self.report_to_lead(&worker, report).await;
    }

    /// The last thing a chat's agent said, in a turn when one is named, with
    /// the number a read gives that message.
    fn last_reply(&self, id: &SessionId, turn: Option<u64>) -> Option<(usize, String)> {
        let events = self.with_store(|s| s.events_after(id, None)).ok()?;
        super::reading::last_reply(&events, turn)
    }

    /// The line that ends a worker's report cut short after it was delivered.
    /// `message` is the one it was made from: the worker may have said more
    /// since.
    pub(super) fn whole_report(&self, worker: &SessionId, message: Option<usize>) -> String {
        read_hint(self.team_settings().compact_tools, worker, message)
    }

    /// Whether a chat's turn came to its own end, not to an interrupt, a
    /// stop or a failure.
    fn turn_finished(&self, id: &SessionId, turn: u64) -> bool {
        self.with_store(|s| s.events_after(id, None))
            .is_ok_and(|events| {
                events.iter().rev().any(|event| {
                    matches!(
                        &event.payload,
                        EventPayload::TurnCompleted {
                            turn: ended,
                            coarse: TurnOutcome::Completed,
                            ..
                        } if *ended == turn
                    )
                })
            })
    }

    /// Look again, now, at what the waits of a lead wait for.
    pub(super) fn wake_waits_of(&self, lead: &SessionId) {
        if let Some(notify) = lock_recovering(&self.team.book).notifiers.get(lead) {
            notify.notify_waiters();
        }
    }

    /// A message went into a chat's running turn: its waits end, so that the
    /// agent reads it now and not once they run out. A wait that begins
    /// while it is unread ends at once (`Steers`).
    pub(super) fn end_waits_of(&self, lead: &SessionId) {
        let turn = self.current_turn(lead);
        self.with_steers(lead, turn, Steers::put);
        self.wake_waits_of(lead);
    }

    fn with_steers<T>(
        &self,
        chat: &SessionId,
        turn: u64,
        change: impl FnOnce(&mut Steers) -> T,
    ) -> T {
        change(steers_of(&mut lock_recovering(&self.team.book), chat, turn))
    }

    /// How many of the messages put into this turn count as read.
    fn steers_read(&self, chat: &SessionId, turn: u64) -> u64 {
        self.with_steers(chat, turn, |steers| steers.read)
    }

    /// A tool call of the chat's own agent, not of a subagent's, ended.
    pub(super) fn own_call_ended(&self, chat: &SessionId) {
        if let Some(steers) = lock_recovering(&self.team.book).steered.get_mut(chat) {
            steers.answered = true;
        }
    }

    /// The chat's own agent, not a subagent, wrote or thought something.
    pub(super) fn own_words(&self, chat: &SessionId) {
        if let Some(steers) = lock_recovering(&self.team.book).steered.get_mut(chat) {
            steers.words();
        }
    }

    /// The chat's turn is over, and what was put into it with it.
    pub(super) fn steers_over(&self, lead: &SessionId) {
        lock_recovering(&self.team.book).steered.remove(lead);
    }

    /// Whether a message waits in a lead's queue that no wait has ended for
    /// yet. Its own workers' reports are what a wait is for, and a held queue
    /// sends nothing on when the turn ends. Each message ends one wait only,
    /// so a lead can still wait for its workers with one queued behind it.
    fn new_in_queue(&self, lead: &SessionId) -> bool {
        let Ok(session) = self.session(lead) else {
            return false;
        };
        if session.queue_paused || session.queue.is_empty() {
            return false;
        }
        let tree = Tree::new(self.sessions());
        let team: HashSet<SessionId> = tree.descendants(lead).iter().map(|s| s.id).collect();
        let waiting: HashSet<String> = session
            .queue
            .into_iter()
            .filter(|m| {
                !m.origin
                    .as_ref()
                    .is_some_and(|o| o.report && team.contains(&o.chat))
            })
            .map(|m| m.id)
            .collect();
        let mut book = lock_recovering(&self.team.book);
        let seen = book.noticed.entry(*lead).or_default();
        let new = waiting.iter().any(|id| !seen.contains(id));
        *seen = waiting;
        new
    }

    /// Hand a report to a lead: to the wait it has running, else queued
    /// behind its turn (an idle lead starts on it at once). Reports from
    /// workers that finish together are queued together, so one turn of
    /// the lead's reads them all.
    async fn deliver(&self, lead: &SessionId, pending: Pending) {
        let should_flush = {
            let mut book = lock_recovering(&self.team.book);
            let waiting = book.waiting.get(lead).copied().unwrap_or(0) > 0;
            if waiting || !pending.queueable {
                let list = book.mailbox.entry(*lead).or_default();
                list.retain(|p| !pending.replaces_pending(p));
                list.push(pending);
                if let Some(notify) = book.notifiers.get(lead) {
                    notify.notify_waiters();
                }
                return;
            }
            let buf = book.coalesce_queue.entry(*lead).or_default();
            buf.retain(|p| !pending.replaces_pending(p));
            buf.push(pending);
            book.coalesce_active.insert(*lead)
        };
        if !should_flush {
            return;
        }
        let other_active = Tree::new(self.sessions())
            .descendants(lead)
            .into_iter()
            .any(|s| {
                matches!(
                    s.status,
                    SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
                )
            });
        if other_active {
            tokio::time::sleep(COALESCE_WINDOW).await;
        }
        let drained = {
            let mut book = lock_recovering(&self.team.book);
            book.coalesce_active.remove(lead);
            let drained = book.coalesce_queue.remove(lead).unwrap_or_default();
            let waiting_now = book.waiting.get(lead).copied().unwrap_or(0) > 0;
            if waiting_now && !drained.is_empty() {
                let list = book.mailbox.entry(*lead).or_default();
                for item in drained {
                    list.retain(|p| !item.replaces_pending(p));
                    list.push(item);
                }
                if let Some(notify) = book.notifiers.get(lead) {
                    notify.notify_waiters();
                }
                Vec::new()
            } else {
                drained
            }
        };
        self.queue_reports(lead, drained).await;
    }

    /// Queue reports behind the lead's turn, one item per report, and send
    /// them on together. A lead that is not running keeps them in its
    /// queue, held, as a stop holds anything already queued: the user
    /// sends them on by releasing the queue.
    async fn queue_reports(&self, lead: &SessionId, reports: Vec<Pending>) {
        self.queue_reports_as(lead, reports, false).await;
    }

    /// Queue reports, and with `hold` hold the queue: for reports the lead's
    /// turn had already taken when the user interrupted it.
    async fn queue_reports_as(&self, lead: &SessionId, reports: Vec<Pending>, hold: bool) {
        if reports.is_empty() || self.session(lead).is_err() {
            return;
        }
        if let Err(e) = self.queue_reports_now(lead, reports, hold).await {
            eprintln!("team: a report for chat {lead} was not delivered: {e}");
            return;
        }
        if let Err(e) = self.drain_queue(lead).await {
            eprintln!("team: chat {lead} did not start on its reports: {e}");
        }
        let running =
            self.session(lead).is_ok_and(|s| s.status.is_alive()) && self.entry(lead).await.is_ok();
        if !running {
            let _ = self.hold_queue(lead);
        }
    }

    async fn queue_reports_now(
        &self,
        lead: &SessionId,
        reports: Vec<Pending>,
        hold: bool,
    ) -> Result<(), SupervisorError> {
        self.ensure_here(lead)?;
        let order = self.order_of(lead).await;
        let _guard = match &order {
            Some(o) => Some(o.lock().await),
            None => None,
        };
        let session = self.session(lead)?;
        let mut queue = session.queue;
        for pending in reports {
            queue.retain(|m| !pending.replaces_queued(m));
            queue.push(QueuedMessage {
                id: uuid::Uuid::new_v4().to_string(),
                text: pending.text,
                at: now_ms(),
                origin: Some(Origin {
                    kind: "agent".into(),
                    chat: pending.from,
                    title: pending.title,
                    report: true,
                    note: pending.note,
                    message: pending.message,
                }),
                by: None,
                images: Vec::new(),
            });
        }
        self.emit_queue(lead, queue, session.queue_paused || hold)
    }

    /// A chat is deleted: what the team's books kept about it goes with it.
    /// A wait still running for it keeps its own count and notifier.
    pub fn team_forget(&self, id: &SessionId) {
        self.team.told.forget(id);
        let mut book = lock_recovering(&self.team.book);
        book.last_report.remove(id);
        book.last_note.remove(id);
        book.mailbox.remove(id);
        book.coalesce_queue.remove(id);
        book.reports_due.remove(id);
        book.closed.remove(id);
        book.told.remove(id);
        book.noticed.remove(id);
        book.steered.remove(id);
        for states in book.told.values_mut() {
            states.remove(id);
        }
        if !book.waiting.contains_key(id) {
            book.notifiers.remove(id);
        }
        drop(book);
        lock_recovering(&self.team.tree_stops).remove(id);
    }

    fn take_mailbox(&self, lead: &SessionId) -> Vec<Pending> {
        lock_recovering(&self.team.book)
            .mailbox
            .remove(lead)
            .unwrap_or_default()
    }

    fn take_mailbox_for(&self, lead: &SessionId, team: &HashSet<SessionId>) -> Vec<Pending> {
        let mut book = lock_recovering(&self.team.book);
        let Some(list) = book.mailbox.get_mut(lead) else {
            return Vec::new();
        };
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for item in list.drain(..) {
            // A start that was refused has no worker to come from.
            if team.contains(&item.from) || item.from == *lead {
                taken.push(item);
            } else {
                kept.push(item);
            }
        }
        if kept.is_empty() {
            book.mailbox.remove(lead);
        } else {
            *list = kept;
        }
        taken
    }

    /// The reports of a lead's team that are waiting in its queue: taken
    /// out of it, for a wait that is about to give them to it directly.
    async fn take_queued_reports(
        &self,
        lead: &SessionId,
        team: &HashSet<SessionId>,
    ) -> Vec<Pending> {
        let order = self.order_of(lead).await;
        let _guard = match &order {
            Some(o) => Some(o.lock().await),
            None => None,
        };
        let Ok(session) = self.session(lead) else {
            return Vec::new();
        };
        let (taken, kept): (Vec<_>, Vec<_>) = session.queue.into_iter().partition(|m| {
            m.origin
                .as_ref()
                .is_some_and(|o| o.report && team.contains(&o.chat))
        });
        if taken.is_empty() {
            return Vec::new();
        }
        if self.emit_queue(lead, kept, session.queue_paused).is_err() {
            return Vec::new();
        }
        taken
            .into_iter()
            .filter_map(|m| {
                let origin = m.origin?;
                Some(Pending {
                    from: origin.chat,
                    title: origin.title,
                    text: m.text,
                    queueable: true,
                    note: origin.note,
                    message: origin.message,
                })
            })
            .collect()
    }

    /// Put reports a wait never read back where an idle or busy lead gets
    /// them: queued, as if no wait had run.
    async fn flush_mailbox(&self, lead: &SessionId) {
        let waiting = lock_recovering(&self.team.book)
            .waiting
            .get(lead)
            .copied()
            .unwrap_or(0)
            > 0;
        if waiting {
            return;
        }
        let (queueable, failures): (Vec<_>, Vec<_>) = self
            .take_mailbox(lead)
            .into_iter()
            .partition(|p| p.queueable);
        // Failures stay for the next wait.
        if !failures.is_empty() {
            lock_recovering(&self.team.book)
                .mailbox
                .entry(*lead)
                .or_default()
                .extend(failures);
        }
        self.queue_reports(lead, queueable).await;
    }

    /// The lead has just been told where these workers stand.
    fn states_told(&self, lead: &SessionId, team: &[&Session]) {
        let states = team
            .iter()
            .map(|member| (member.id, self.word_for(member)))
            .collect();
        lock_recovering(&self.team.book).told.insert(*lead, states);
    }

    /// What a wait answers: the reports it holds (cut short), the workers
    /// whose state the lead does not know or has to see to, and one line that
    /// counts the rest. `agents_list` has the whole team.
    fn wait_answer(&self, caller: &SessionId, got: Vec<Pending>, note: Option<String>) -> String {
        let tree = Tree::new(self.sessions());
        let depth = tree.depth(caller);
        let mut out = Vec::new();
        if !got.is_empty() {
            let per_report = (WAIT_EXCERPTS / got.len()).min(REPORT_EXCERPT);
            out.push(format!("{} report(s):", got.len()));
            out.extend(got.iter().map(|pending| {
                excerpt(&pending.text, per_report, || {
                    self.whole_report(&pending.from, pending.message)
                })
            }));
        }
        let team = tree.descendants(caller);
        let told = lock_recovering(&self.team.book)
            .told
            .get(caller)
            .cloned()
            .unwrap_or_default();
        let mut counts: Vec<(&str, usize)> = Vec::new();
        let mut news = Vec::new();
        for member in &team {
            let word = self.word_for(member);
            match counts.iter_mut().find(|(counted, _)| *counted == word) {
                Some((_, n)) => *n += 1,
                None => counts.push((word, 1)),
            }
            // A worker not spoken of since it was started is at work, as its
            // spawn answer said.
            let changed = told.get(&member.id).copied().unwrap_or("working") != word;
            let needs_someone = matches!(
                member.status,
                SessionStatus::Failed | SessionStatus::Waiting
            );
            let reported = got.iter().any(|p| p.from == member.id && !p.note);
            if needs_someone || (changed && !reported) {
                news.push(self.member_line(member, &tree, depth));
            }
        }
        self.states_told(caller, &team);
        let mut last = note.unwrap_or_default();
        if !counts.is_empty() {
            let counted: Vec<String> = counts
                .iter()
                .map(|(word, n)| format!("{n} {word}"))
                .collect();
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(&format!("Your workers: {}.", counted.join(", ")));
        }
        if !news.is_empty() {
            out.push(news.join("\n"));
        }
        if !last.is_empty() {
            // The reason a wait came back empty is read first.
            let at = if got.is_empty() { 0 } else { out.len() };
            out.insert(at, last);
        }
        out.join("\n\n")
    }

    // ---- who is who ----

    /// The caller's own chat, running or not: looking at what its workers
    /// left and cleaning up after them outlasts the chat itself.
    fn known_caller(&self, id: &SessionId) -> Result<Session, String> {
        let session = self
            .session(id)
            .map_err(|_| "This chat is gone.".to_string())?;
        self.ensure_here(id).map_err(|e| e.to_string())?;
        Ok(session)
    }

    /// The caller's own chat, which must be running here.
    fn live_caller(&self, id: &SessionId) -> Result<Session, String> {
        let session = self
            .session(id)
            .map_err(|_| "This chat is gone.".to_string())?;
        if !session.status.is_alive() {
            return Err("This chat is not running.".into());
        }
        self.ensure_here(id).map_err(|e| e.to_string())?;
        Ok(session)
    }

    /// An agent the caller may act on, named by its id or the start of it.
    /// Anything else is "no such agent in your team" - an agent cannot
    /// learn whether a chat outside its team exists.
    fn member<'t>(
        &self,
        tree: &'t Tree,
        caller: &SessionId,
        wanted: &str,
        settings: &TeamSettings,
        sibling_ok: bool,
    ) -> Result<&'t Session, String> {
        let wanted = wanted.trim().trim_start_matches("chat:");
        let mut reach: Vec<&Session> = tree.descendants(caller);
        if sibling_ok && settings.sideways {
            if let Some(parent) = tree.get(caller).and_then(|s| s.parent.as_ref()) {
                for id in tree.children.get(&parent.chat).into_iter().flatten() {
                    if id != caller {
                        reach.extend(tree.get(id).filter(|s| self.within_reach(s)));
                    }
                }
            }
        }
        let matches: Vec<&Session> = reach
            .into_iter()
            .filter(|s| {
                let id = s.id.to_string();
                !wanted.is_empty()
                    && (id == wanted || (wanted.len() >= 6 && id.starts_with(wanted)))
            })
            .collect();
        match matches.as_slice() {
            [one] => Ok(one),
            [] => Err("no such agent in your team".into()),
            _ => Err("More than one agent starts with that - use its full id.".into()),
        }
    }

    fn member_line(&self, member: &Session, tree: &Tree, from_depth: u32) -> String {
        let depth = tree.depth(&member.id);
        let indent = "  ".repeat(depth.saturating_sub(from_depth + 1) as usize);
        let reported = {
            let book = lock_recovering(&self.team.book);
            book.last_report.get(&member.id).copied()
        }
        .or_else(|| {
            matches!(
                member.status,
                SessionStatus::Idle | SessionStatus::Stopped | SessionStatus::Failed
            )
            .then_some(member.updated_at)
        });
        let ago = match reported {
            Some(at) => format!(", last reported {}", ago(now_ms() - at)),
            None => ", no report yet".to_string(),
        };
        let why = match (member.status, member.last_error.as_deref()) {
            (SessionStatus::Failed, Some(reason)) => format!(" ({})", one_line(reason, 120)),
            _ => String::new(),
        };
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let elsewhere = self.runs_elsewhere(member);
        let removed = !elsewhere && worker_tree(&data_dir, member).is_some_and(|top| !top.exists());
        let machine = member
            .executor
            .filter(|_| elsewhere)
            .map(|machine| format!(" on {}", self.machine_state(&machine)))
            .unwrap_or_default();
        let branch = member
            .parent
            .as_ref()
            .and_then(|p| p.worktree_branch.as_deref())
            .map(|b| {
                if removed {
                    format!(" [worktree removed, branch {b}]")
                } else {
                    format!(" [worktree: {b}]")
                }
            })
            .unwrap_or_default();
        let effort = member
            .effort
            .as_deref()
            .map(|e| format!(" ({e})"))
            .unwrap_or_default();
        let model = member
            .model
            .as_deref()
            .map(|m| format!(", model {m}{effort}"))
            .unwrap_or_default();
        format!(
            "{indent}- {} \"{}\" - {}{model}{machine}, {}{why}{branch}, depth {depth}{ago}",
            member.id,
            name_of(member),
            self.harness_name(&member.harness),
            self.word_for(member),
        )
    }

    // ---- harnesses for workers ----

    /// The harnesses a worker may run on: installed, on, signed in where
    /// that is known, and allowed by the user.
    fn worker_harnesses(&self, settings: &TeamSettings, lead: &Session) -> Vec<Harness> {
        self.harnesses()
            .into_iter()
            .filter(|h| takes_workers(h, lead))
            .filter(|h| settings.harnesses.is_empty() || settings.harnesses.contains(&h.id))
            .collect()
    }

    fn worker_harness(
        &self,
        wanted: &str,
        settings: &TeamSettings,
        lead: &Session,
    ) -> Result<Harness, String> {
        let wanted = wanted.trim();
        let allowed = self.worker_harnesses(settings, lead);
        allowed
            .iter()
            .find(|h| h.id.eq_ignore_ascii_case(wanted))
            .cloned()
            .ok_or_else(|| {
                let names: Vec<&str> = allowed.iter().map(|h| h.id.as_str()).collect();
                if names.is_empty() {
                    format!(
                        "No harness is available for workers right now (see {}).",
                        crate::team::how_to(settings.compact_tools, "harnesses")
                            .unwrap_or_default()
                    )
                } else {
                    format!(
                        "\"{wanted}\" is not a harness you can start a worker on. You can use: {}.",
                        names.join(", ")
                    )
                }
            })
    }

    /// The word workers on a harness run with, when the user set one the
    /// harness knows (accepting legacy native words by translating them to
    /// their canonical OpenRemote mode).
    fn worker_permission(&self, harness: &Harness, settings: &TeamSettings) -> Option<String> {
        known_word(harness, settings.permissions.get(&harness.id)?)
    }

    /// The word a worker on `harness` gets from its lead, when the user set
    /// none for that App. A chat on a ChatGPT plan has RMA's word, not the
    /// user's.
    fn leads_permission(&self, lead: &Session, harness: &Harness) -> Option<String> {
        if self.on_plan(lead) {
            return None;
        }
        let apps = self.harnesses();
        let lead_app = apps.iter().find(|app| app.id == lead.harness);
        super::permissions::carried(lead.permission_mode.as_deref(), lead_app, harness)
    }

    /// The user changed the permission of a chat: its workers go with it, so
    /// one choice holds for the whole team. An App the user set a worker
    /// permission for keeps that one.
    pub(super) async fn workers_follow(&self, lead: &Session) {
        let settings = self.team_settings();
        let apps = self.harnesses();
        let workers: Vec<Session> = Tree::new(self.sessions())
            .descendants(&lead.id)
            .into_iter()
            .cloned()
            .collect();
        let leads: Vec<SessionId> = std::iter::once(lead.id)
            .chain(workers.iter().map(|worker| worker.id))
            .collect();
        let seen = |id: &SessionId| leads.contains(id);
        let mut far = self.team.told.unseen_from(&leads, seen);
        for worker in workers {
            if self.machine_of(&worker).is_some() {
                far.push((worker.id, worker.harness));
                continue;
            }
            let word = apps
                .iter()
                .find(|app| app.id == worker.harness)
                .filter(|app| self.worker_permission(app, &settings).is_none())
                .and_then(|app| self.leads_permission(lead, app));
            if let Some(word) = word {
                self.follow_member(&worker.id, word).await;
            }
        }
        // Always told: the copy here may not show yet what the last word did.
        for (worker, app) in far {
            let word = match apps.iter().find(|known| known.id == app) {
                Some(app) if self.worker_permission(app, &settings).is_some() => None,
                Some(app) => self.far_word(lead, app),
                // Not an App of this machine. The other one has it.
                None => {
                    let own = apps.iter().find(|own| own.id == lead.harness);
                    let word = lead.permission_mode.as_deref();
                    let word = word.filter(|_| !self.on_plan(lead));
                    let word = word.and_then(|word| super::permissions::meant_by(word, own));
                    Some(word.unwrap_or(PERMISSION_MANUAL).to_string())
                }
            };
            if let Some(word) = word {
                self.follow_far(worker, word);
            }
        }
    }

    /// A worker of this machine takes the permission its lead was given.
    async fn follow_member(&self, id: &SessionId, word: String) {
        if self.ensure_here(id).is_err() {
            return;
        }
        let order = self.order_of(id).await;
        {
            let _guard = match &order {
                Some(order) => Some(order.lock().await),
                None => None,
            };
            let Ok(worker) = self.session(id) else {
                return;
            };
            if worker.permission_mode.as_deref() == Some(&word) || self.on_plan(&worker) {
                return;
            }
            let change = openremote_harness::SessionSettings {
                permission_mode: Some(word),
                ..Default::default()
            };
            if let Err(err) = self.store_settings(id, &change) {
                eprintln!("session {id}: could not follow its lead's permission: {err}");
                return;
            }
        }
        // Answering takes the order lock itself.
        self.allow_after_bypass(id).await;
    }

    /// A harness's models, from the last look (ten minutes) or a fresh
    /// one; `None` where it advertises none or could not be asked.
    pub(super) async fn team_models(&self, harness: &str) -> Option<Vec<ModelDescriptor>> {
        self.team_models_on(harness, None).await
    }

    /// `team_models` of an account, where the App can list an account's own.
    async fn team_models_on(
        &self,
        harness: &str,
        account: Option<&str>,
    ) -> Option<Vec<ModelDescriptor>> {
        let account = account.filter(|_| self.lists_account_models(harness));
        let key = account.map_or_else(|| harness.to_string(), |id| format!("{harness} {id}"));
        {
            let models = lock_recovering(&self.team.models);
            if let Some((at, list)) = models.get(&key) {
                if at.elapsed() < MODELS_FRESH {
                    return list.clone();
                }
            }
        }
        self.app_confirmed(harness).await;
        let asked = tokio::time::timeout(MODELS_PATIENCE, async {
            match account {
                Some(id) => self.account_models(harness, id).await.map(Some),
                None => self.models(harness).await,
            }
        })
        .await;
        let list = match asked {
            Ok(Ok(list)) => list,
            // Not asked in time, or asking failed: no word on it, and no
            // memory of the failure, so the next ask tries again.
            _ => return None,
        };
        lock_recovering(&self.team.models).insert(key, (Instant::now(), list.clone()));
        list
    }

    /// A model and effort an agent named, held against what the harness
    /// offers when it says. Without a list they pass as named: the harness
    /// has its own word if they are wrong.
    async fn check_model(
        &self,
        harness: &Harness,
        account: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<(Option<String>, Option<String>), String> {
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        let effort = effort.map(str::trim).filter(|e| !e.is_empty());
        if model.is_none() && effort.is_none() {
            return Ok((None, None));
        }
        let Some(list) = self
            .team_models_on(&harness.id, account)
            .await
            .filter(|l| !l.is_empty())
        else {
            return Ok((model.map(String::from), effort.map(String::from)));
        };
        let chosen = match model {
            Some(wanted) => Some(
                list.iter()
                    .find(|m| {
                        m.model.eq_ignore_ascii_case(wanted)
                            || m.display_name
                                .as_deref()
                                .is_some_and(|d| d.eq_ignore_ascii_case(wanted))
                            || m.resolved_model
                                .as_deref()
                                .is_some_and(|r| r.eq_ignore_ascii_case(wanted))
                    })
                    .ok_or_else(|| {
                        let names: Vec<&str> = list.iter().map(|m| m.model.as_str()).collect();
                        format!(
                            "{} has no model named \"{wanted}\". Its models: {}.",
                            harness.name,
                            names.join(", ")
                        )
                    })?,
            ),
            None => list.iter().find(|m| m.is_default),
        };
        if let (Some(wanted), Some(chosen)) = (effort, chosen) {
            if !chosen.reasoning_efforts.is_empty()
                && !chosen.reasoning_efforts.iter().any(|e| e == wanted)
            {
                return Err(format!(
                    "{} takes these effort levels: {}.",
                    chosen.model,
                    chosen.reasoning_efforts.join(", ")
                ));
            }
        }
        Ok((
            chosen.filter(|_| model.is_some()).map(|m| m.model.clone()),
            effort.map(String::from),
        ))
    }
}

/// Which team tools a chat is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// It may start workers: `agents_spawn` and `agents_harnesses`.
    pub spawn: bool,
    /// It has workers, or may have: `agents_list`, `agents_read`,
    /// `agents_wait`, `agents_message`, `agents_stop`.
    pub manage: bool,
    /// It has a lead to report to: `agents_report`.
    pub report: bool,
    /// It may discover and message siblings.
    pub sideways: bool,
    /// It may change nothing (`read_only`): of what it is offered, only
    /// the tools that read.
    pub read_only: bool,
}

/// A wait in flight: counted while it runs, and anything it was handed but
/// never answered with goes back to the lead's queue when it ends - also
/// when its caller goes away and the wait is dropped midway.
struct WaitGuard {
    supervisor: Arc<Supervisor>,
    lead: SessionId,
    notify: Arc<Notify>,
    /// Reports the wait has taken from the queue or the mailbox and not
    /// yet handed over in an answer.
    held: Vec<Pending>,
}

impl WaitGuard {
    fn new(supervisor: &Arc<Supervisor>, lead: SessionId) -> Self {
        let notify = {
            let mut book = lock_recovering(&supervisor.team.book);
            *book.waiting.entry(lead).or_insert(0) += 1;
            Arc::clone(
                book.notifiers
                    .entry(lead)
                    .or_insert_with(|| Arc::new(Notify::new())),
            )
        };
        Self {
            supervisor: Arc::clone(supervisor),
            lead,
            notify,
            held: Vec::new(),
        }
    }

    fn hold(&mut self, reports: Vec<Pending>) {
        for pending in reports {
            self.held.retain(|p| !pending.replaces_pending(p));
            self.held.push(pending);
        }
    }

    /// The reports for an answer: once handed over they are the answer's.
    fn hand_over(&mut self) -> Vec<Pending> {
        std::mem::take(&mut self.held)
    }
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        let held = self.hand_over();
        {
            let mut book = lock_recovering(&self.supervisor.team.book);
            if let Some(count) = book.waiting.get_mut(&self.lead) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    book.waiting.remove(&self.lead);
                }
            }
            if !held.is_empty() {
                // Back in the mailbox, older than what reached it since: a
                // newer report there still replaces one this wait held.
                let list = book.mailbox.entry(self.lead).or_default();
                let newer = std::mem::replace(list, held);
                for pending in newer {
                    list.retain(|p| !pending.replaces_pending(p));
                    list.push(pending);
                }
                if let Some(notify) = book.notifiers.get(&self.lead) {
                    notify.notify_waiters();
                }
            }
        }
        let supervisor = Arc::clone(&self.supervisor);
        let lead = self.lead;
        tokio::spawn(async move { supervisor.flush_mailbox(&lead).await });
    }
}

/// How long ago, in the words an agent reads.
fn ago(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    match seconds {
        0..=59 => format!("{seconds} s ago"),
        60..=3599 => format!("{} min ago", seconds / 60),
        _ => format!("{} h ago", seconds / 3600),
    }
}

/// How long one wait may take on an App. Claude Code moves an MCP call that
/// runs longer than two minutes to the background and goes on without it
/// (`CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS`), so a wait answers before that.
/// Codex is given 670 seconds for RMA's own server.
fn longest_wait(harness: &str) -> u64 {
    match harness {
        "codex" => WAIT_LONG,
        "claude" => WAIT_CLAUDE,
        _ => WAIT_SHORT,
    }
}

/// Apps that ask before a team tool that acts, even in a worker.
fn asks_before_team_tools(harness: &str) -> bool {
    matches!(harness, "pi" | "grok")
}

/// What a worker is told it can do with the team tools - only what is so.
struct BriefTools {
    /// It can send its lead a note while it works.
    report: bool,
    /// Whether the worker's harness carries the MCP team tools natively.
    rides_mcp: bool,
    /// It can start workers of its own.
    spawn: bool,
    /// It can message the other workers under its lead.
    sideways: bool,
    /// Its team tools are the compact pair, not the classic tools.
    compact: bool,
}

/// A worker's first message: the plain facts of its situation, then the
/// brief. Nothing here is a role to play - each line is true, and each tool
/// it names is one the worker is listed.
fn worker_brief(hired: &Hired<'_>, tools: BriefTools) -> String {
    let mut text = format!(
        "You are a worker in an OpenRemote team led by \"{}\" ({}). Put your result or blocker in your final reply to the lead.",
        hired.lead_title, hired.lead_app
    );
    let how = |action| crate::team::how_to(tools.compact, action).unwrap_or_default();
    if tools.report {
        if tools.rides_mcp {
            text.push_str(&format!(
                " Use {} if you need the lead during this turn.",
                how("report")
            ));
        } else {
            text.push_str(
                " Use `rma-cli team report \"...\"` if you need the lead during this turn.",
            );
        }
    }
    if tools.spawn {
        if tools.rides_mcp {
            text.push_str(&format!(" You can delegate with {}.", how("spawn")));
        } else {
            text.push_str(" You can delegate with `rma-cli team spawn`.");
        }
    }
    if tools.sideways {
        text.push_str(&format!(
            " Use {} to find siblings you may message.",
            how("list")
        ));
    }
    if let Some(folder) = hired.workspace {
        if let Some(branch) = hired.branch {
            text.push_str(&format!(
                " Isolated git worktree: {} (branch {branch}). Your edits will not collide with other workers.",
                folder.display()
            ));
        } else {
            text.push_str(&format!(
                " Shared folder: {}. Avoid unrelated edits.",
                folder.display()
            ));
        }
    }
    if let Some((machine, no_lfs)) = hired.apart {
        text.push_str(&format!(
            " Your lead is on another machine ({machine}) and cannot open files on this one."
        ));
        if hired.branch.is_some() {
            text.push_str(" When your turn ends, your commits and uncommitted changes are brought to it as a branch.");
        }
        if no_lfs {
            text.push_str(
                " Files kept with Git LFS are missing here: run `git lfs pull` if you need them.",
            );
        }
    }
    text.push_str(
        "

Task:
",
    );
    text.push_str(hired.brief);
    text
}

struct WorktreeCreated {
    /// The worktree's top folder.
    path: PathBuf,
    /// Where the worker starts: the same subfolder of the repository its
    /// lead works in, when the commit has it.
    start: PathBuf,
    branch: String,
    base_sha: String,
    repo: PathBuf,
    /// Whether this start made the branch (it was not there before), so a
    /// start that fails takes it back.
    made_branch: bool,
    /// What the lead should know about the worktree, for its spawn answer.
    notes: Vec<String>,
}

/// The top folder of a worker's worktree. The worker's own folder may be a
/// subfolder of it (the one its lead works in).
fn worktree_top(data_dir: &Path, ws: &Path) -> PathBuf {
    let root = data_dir.join("worktrees");
    ws.strip_prefix(&root)
        .ok()
        .and_then(|rest| rest.components().next())
        .map_or_else(|| ws.to_path_buf(), |top| root.join(top))
}

/// The folder a worker's changes are read in: its whole worktree when it
/// has one, else the folder it shares with its lead.
fn worker_tree(data_dir: &Path, worker: &Session) -> Option<PathBuf> {
    let ws = worker.workspace.as_deref()?;
    let isolated = worker
        .parent
        .as_ref()
        .is_some_and(|p| p.workspace_mode.as_deref() == Some("worktree"));
    Some(if isolated {
        worktree_top(data_dir, ws)
    } else {
        ws.to_path_buf()
    })
}

/// A chat that may change nothing: one in plan mode (an App's read-only
/// word counts as plan), or a scheduled Look Around or Memory Upkeep run.
fn read_only(session: &Session) -> bool {
    matches!(
        session.brief_mode.as_deref(),
        Some("look_around" | "memory_upkeep")
    ) || session
        .permission_mode
        .as_deref()
        .is_some_and(|word| latitude(word) == Some(0))
}

/// The account a worker on `harness` runs on: its lead's, for the same App.
fn worker_account<'a>(lead: &'a Session, harness: &str) -> Option<&'a str> {
    lead.app_account_id
        .as_deref()
        .filter(|_| lead.harness == harness)
}

/// An App nobody is signed in to takes only workers on their lead's account.
fn takes_workers(app: &Harness, lead: &Session) -> bool {
    let signed_in = app.signed_in != Some(false) || worker_account(lead, &app.id).is_some();
    app.available && app.enabled && signed_in
}

/// The refusal of a team action that would have workers do what a
/// read-only chat may not do itself.
fn refuse_read_only(caller: &Session, what: &str) -> Result<(), String> {
    if read_only(caller) {
        return Err(format!(
            "You run read-only (plan mode, or a scheduled Look Around or Memory Upkeep run), so you cannot {what}: a worker would do what you may not. Say in your reply what should be done instead."
        ));
    }
    Ok(())
}

/// How much a permission word lets an agent do without asking, for the
/// words every App shares: plan changes nothing, bypass runs everything.
pub(super) fn latitude(word: &str) -> Option<u8> {
    use openremote_core::model::{
        PERMISSION_ACCEPT_EDITS, PERMISSION_AUTO, PERMISSION_BYPASS, PERMISSION_MANUAL,
        PERMISSION_PLAN, normalize_canonical_permission,
    };
    let rank = match normalize_canonical_permission(word)? {
        PERMISSION_PLAN => 0,
        PERMISSION_MANUAL => 1,
        PERMISSION_ACCEPT_EDITS => 2,
        PERMISSION_AUTO => 3,
        PERMISSION_BYPASS => 4,
        _ => return None,
    };
    Some(rank)
}

/// A permission word as this App has it, if it has it.
fn known_word(app: &Harness, word: &str) -> Option<String> {
    if app.permission_modes.iter().any(|w| w.word == word)
        || super::permissions::supports_plan_choice(&app.permission_modes, word)
    {
        return Some(word.to_string());
    }
    let canonical = openremote_core::model::normalize_canonical_permission(word)?;
    let modes = app.permission_modes.iter();
    modes.map(|w| w.word.clone()).find(|word| word == canonical)
}

/// Whether a chat's permission word `had` surely allows less than `word`.
/// A word of an App's own, or none, is not known to.
fn allows_less(had: Option<&str>, word: &str) -> bool {
    match (had.and_then(latitude), latitude(word)) {
        (Some(had), Some(word)) => had < word,
        _ => false,
    }
}

/// The refusal of one more running worker under a lead that has as many
/// as the user allows, naming the tools that lead is listed.
fn children_limit(mine: u32, settings: &TeamSettings) -> String {
    let how = |action| crate::team::how_to(settings.compact_tools, action).unwrap_or_default();
    format!(
        "You already have {mine} worker(s) running, which is the limit ({}). Stop one you are done with ({}), or reuse an idle one ({}).",
        settings.max_children,
        how("stop"),
        how("message")
    )
}

/// Why a chat `depth` deep cannot start this worker, wherever it would run.
fn refuse_start(request: &SpawnRequest, depth: u32, settings: &TeamSettings) -> Result<(), String> {
    if depth >= settings.max_depth {
        return Err(format!(
            "You cannot start workers: you are {} here, and the user's limit is {} deep (Settings > Worker chats). Do the work yourself, or say in your report what you need.",
            if depth == 0 {
                "at the top of a team".to_string()
            } else {
                format!("{depth} step(s) below the user's own chat")
            },
            settings.max_depth
        ));
    }
    if request.brief.trim().is_empty() {
        return Err(
            "A worker needs a brief: write what it should do and what to put in its final message."
                .into(),
        );
    }
    if request.brief.chars().count() > BRIEF_LIMIT {
        return Err(format!(
            "The brief is longer than {BRIEF_LIMIT} characters. Write what the worker needs to start, and point it at files for the rest."
        ));
    }
    Ok(())
}

/// The worker an earlier start of `caller` made with the same start_id.
fn started_as<'t>(tree: &'t Tree, caller: &SessionId, key: Option<&str>) -> Option<&'t Session> {
    let key = key?;
    let started = tree.children.get(caller).into_iter().flatten();
    started
        .filter_map(|id| tree.get(id))
        .find(|s| s.parent.as_ref().and_then(|p| p.start_id.as_deref()) == Some(key))
}

/// A start its team's stop reached before the worker existed.
const STOPPED_BEFORE_START: &str =
    "Your team was stopped while this start waited its turn, so no worker was started.";

/// A start its team's stop reached while the worker's App started.
fn stopped_while_starting(title: &str) -> String {
    format!(
        "\"{title}\" was stopped while its App started, with its team, so it never got its brief. It is in the user's chat list as a stopped chat."
    )
}

fn normalize_start_id(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.len() > MAX_START_ID_LEN || trimmed.chars().any(char::is_control) {
        return Err(format!(
            "start_id must be 1..={MAX_START_ID_LEN} non-control characters."
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn validate_git_ref(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('-')
        || name.ends_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.to_ascii_lowercase().ends_with(".lock")
        || !name.bytes().all(
            |b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' | b'/'),
        )
    {
        return Err(format!("Invalid git ref or branch name \"{raw}\"."));
    }
    for segment in name.split('/') {
        if segment.is_empty()
            || segment.starts_with('.')
            || segment.ends_with('.')
            || segment.to_ascii_lowercase().ends_with(".lock")
        {
            return Err(format!("Invalid git ref or branch name \"{raw}\"."));
        }
    }
    Ok(name.to_string())
}

async fn run_git_args(dir: &Path, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    run_git_with(dir, args, &[]).await
}

/// How long one git command may take. Checking a worktree out writes every
/// file in it, so it gets most of the 60 seconds an App gives one tool call;
/// everything else has to answer well inside that, since a clean or a spawn
/// runs several in a row. A command that runs out is a failure, and a
/// worktree git could not read is never taken for an empty one.
const GIT_BUDGET: Duration = Duration::from_secs(20);
const GIT_CHECKOUT: Duration = Duration::from_secs(50);

fn git_budget(args: &[&std::ffi::OsStr]) -> Duration {
    let word = |at: usize| args.get(at).and_then(|arg| arg.to_str());
    let at = openremote_machine::git::subcommand(args);
    match (word(at), word(at + 1)) {
        (Some("worktree"), Some("add")) => GIT_CHECKOUT,
        _ => GIT_BUDGET,
    }
}

/// `git` in `dir`, with extra environment for this one run.
///
/// The daemon's git runs beside the user's own and the workers' in the same
/// repositories. It takes none of the optional locks (a `status` would
/// otherwise hold `index.lock` while it refreshes the index, and a worker's
/// `git add` at that moment fails), never stops to ask for a password,
/// never pages, and never waits on a file-system monitor hook. What a shell
/// or hook around the daemon set cannot point it at another repository or
/// index; a caller's own `envs` (a scratch index) still apply.
async fn run_git_with(
    dir: &Path,
    args: &[&std::ffi::OsStr],
    envs: &[(&str, &std::ffi::OsStr)],
) -> Result<String, String> {
    let mut all = vec![std::ffi::OsStr::new("--no-optional-locks")];
    // A worktree under the data folder adds its own path to every file's:
    // deep repositories pass the old 260-character limit without this.
    #[cfg(windows)]
    all.extend(["-c", "core.longpaths=true"].map(std::ffi::OsStr::new));
    all.extend(args);
    let cmd = openremote_machine::git::command("git", dir, &all);
    let mut cmd = tokio::process::Command::from(cmd);
    cmd.envs(envs.iter().copied())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let mut child = cmd.spawn().map_err(|e| format!("failed to run git: {e}"))?;
    // Read both pipes while git runs: one it fills and nobody reads stalls it.
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let read = async {
        use tokio::io::AsyncReadExt;
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let out = async {
            if let Some(pipe) = stdout_pipe.as_mut() {
                let _ = pipe.read_to_end(&mut stdout).await;
            }
        };
        let err = async {
            if let Some(pipe) = stderr_pipe.as_mut() {
                let _ = pipe.read_to_end(&mut stderr).await;
            }
        };
        tokio::join!(out, err);
        (stdout, stderr)
    };
    let budget = git_budget(args);
    let finished = tokio::time::timeout(budget, async {
        let (stdout, stderr) = read.await;
        child.wait().await.map(|status| (status, stdout, stderr))
    })
    .await;
    let (status, stdout, stderr) = match finished {
        Ok(done) => done.map_err(|e| format!("failed to run git: {e}"))?,
        Err(_) => {
            // A hook, filter or LFS helper git started goes with it.
            openremote_harness::kill_tree(&mut child).await;
            return Err(format!("git timed out after {} s", budget.as_secs()));
        }
    };
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        let stdout = String::from_utf8_lossy(&stdout);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        return Err(if detail.is_empty() {
            format!("git exited with {status}")
        } else {
            detail.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

async fn run_git_str(dir: &Path, args: &[&str]) -> Result<String, String> {
    let os_args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
    run_git_args(dir, &os_args).await
}

/// Git in a repository's main folder, which may be the repository itself.
async fn run_git_in_main(main: &Path, args: &[&str]) -> Result<String, String> {
    run_git_args(main, &openremote_machine::git::in_main(main, args)).await
}

async fn create_worker_worktree(
    data_dir: &Path,
    lead_ws: &Path,
    branch: Option<&str>,
    base_branch: Option<&str>,
) -> Result<WorktreeCreated, String> {
    let place = crate::git_place::place(lead_ws)
        .filter(|_| crate::git_place::root(lead_ws).is_some())
        .ok_or_else(|| {
            format!(
                "Cannot create an isolated worktree: {} is not inside a git repository.",
                lead_ws.display()
            )
        })?;
    let base_branch = base_branch.map(str::trim).filter(|s| !s.is_empty());
    let base_ref = match base_branch {
        Some(b) => validate_git_ref(b)?,
        None => "HEAD".to_string(),
    };
    // The commit itself, also for a tag: the branch is made at it, and a
    // failed start takes the branch back only while it is still there.
    let base_sha = run_git_str(
        &place.root,
        &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
    )
    .await
    .map_err(|e| format!("Could not resolve base ref \"{base_ref}\": {e}"))?
    .trim()
    .to_string();
    // The worker starts where its lead works: the same subfolder of the
    // repository, in its own worktree.
    let inside = lead_ws
        .strip_prefix(&place.root)
        .ok()
        .filter(|rel| !rel.as_os_str().is_empty());
    let mut made =
        make_worker_worktree(data_dir, &place.main, &base_sha, branch, inside, false).await?;
    let commit = &base_sha[..base_sha.len().min(7)];
    // A worktree holds commits only: what the lead has not committed stays
    // behind, which a lead branching from its own HEAD may not expect.
    if base_branch.is_none() {
        if let Ok(status) = run_git_str(&place.root, &["status", "--porcelain"]).await {
            let changed = status.lines().filter(|l| !l.trim().is_empty()).count();
            if changed > 0 {
                made.notes.push(format!(
                    "Your repository has {changed} uncommitted change(s); the worktree starts from commit {commit} without them. If the worker needs them, commit first or spawn with workspace \"inherit\"."
                ));
            }
        }
    }
    Ok(made)
}

/// Make a worktree for a worker at the commit `base_sha` of the repository
/// `main`. The worker starts in its folder `inside`, when that commit has it.
/// With `lfs_later`, files kept with Git LFS are left for whoever wants them.
async fn make_worker_worktree(
    data_dir: &Path,
    main: &Path,
    base_sha: &str,
    branch: Option<&str>,
    inside: Option<&Path>,
    lfs_later: bool,
) -> Result<WorktreeCreated, String> {
    let short = uuid::Uuid::new_v4().simple().to_string();
    let short_id = &short[..8];
    let branch_name = match branch.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => validate_git_ref(b)?,
        None => format!("rma/w-{short_id}"),
    };
    let wt_root = data_dir.join("worktrees");
    std::fs::create_dir_all(&wt_root)
        .map_err(|e| format!("Could not create worktrees directory: {e}"))?;
    let wt_path = wt_root.join(format!("w-{short_id}"));
    // A branch that is there already is someone's: only one this start
    // makes is ever taken back. Not knowing counts as there.
    let made_branch = branch_absent(main, &branch_name).await;
    let wt_os = wt_path.as_os_str();
    let args = [
        std::ffi::OsStr::new("worktree"),
        std::ffi::OsStr::new("add"),
        std::ffi::OsStr::new("-b"),
        std::ffi::OsStr::new(&branch_name),
        wt_os,
        std::ffi::OsStr::new(base_sha),
    ];
    let args = openremote_machine::git::in_main(main, &args);
    let skip = [("GIT_LFS_SKIP_SMUDGE", std::ffi::OsStr::new("1"))];
    let envs = if lfs_later { &skip[..] } else { &[] };
    if let Err(e) = run_git_with(main, &args, envs).await {
        // Git keeps what it made when it fails late (a post-checkout hook
        // that fails, as Git LFS's does without git-lfs), and a checkout
        // stopped midway leaves a locked record git never prunes: all of
        // it goes, so nothing is left that no chat knows of.
        let made = made_branch.then_some((branch_name.as_str(), base_sha));
        let left = match take_back_worktree(data_dir, main, &wt_path, made).await {
            Ok(()) => String::new(),
            Err(why) => format!(" What it made could not all be taken back: {why}"),
        };
        return Err(format!(
            "Could not create git worktree ({branch_name}): {e}{left}"
        ));
    }
    let mut notes = Vec::new();
    let start = match inside {
        Some(rel) if wt_path.join(rel).is_dir() => wt_path.join(rel),
        Some(rel) => {
            notes.push(format!(
                "{} is not in commit {}, so the worker starts at the top of its worktree.",
                rel.display(),
                &base_sha[..base_sha.len().min(7)]
            ));
            wt_path.clone()
        }
        None => wt_path.clone(),
    };
    Ok(WorktreeCreated {
        path: wt_path,
        start,
        branch: branch_name,
        base_sha: base_sha.to_string(),
        repo: main.to_path_buf(),
        made_branch,
        notes,
    })
}

/// Whether `repo` surely has no branch `name`.
async fn branch_absent(repo: &Path, name: &str) -> bool {
    run_git_in_main(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)",
            &format!("refs/heads/{name}"),
        ],
    )
    .await
    .is_ok_and(|found| found.trim().is_empty())
}

/// Take back a worktree made for a worker that never worked in it: its
/// folder and git's record of it, and with `made` (the branch and the
/// commit it was made at) the branch, while nothing was committed on it.
/// A folder that cannot be removed keeps its branch, which it has checked
/// out.
async fn take_back_worktree(
    data_dir: &Path,
    repo: &Path,
    wt_path: &Path,
    made: Option<(&str, &str)>,
) -> Result<(), String> {
    remove_worker_worktree(data_dir, repo, wt_path, 12).await?;
    if let Some((branch, base_sha)) = made {
        // Deleted only while it still points where it was made.
        let reference = format!("refs/heads/{branch}");
        run_git_in_main(repo, &["update-ref", "-d", &reference, base_sha])
            .await
            .map_err(|e| format!("branch {branch} was kept ({})", one_line(&e, 200)))?;
    }
    Ok(())
}

/// What removing a worktree found.
#[derive(Debug, PartialEq, Eq)]
enum Removal {
    Removed,
    /// The folder was gone already: only git's record of it could be left.
    AlreadyGone,
}

const OUTSIDE_WORKTREES: &str = "Refusing to remove a workspace outside RMA's worktrees directory.";

/// Remove a worker's worktree folder and git's record of it.
///
/// The folder is taken away whole before anything in it is deleted. A
/// program that still runs in it (the worker's App, a shell it left) makes
/// that first step fail, and then nothing is removed: deleting in place
/// would empty the folder and only then fail on the folder itself, which
/// loses the work and leaves a folder git no longer knows. `attempts` is
/// how often to try while a program that just stopped lets go of it.
async fn remove_worker_worktree(
    data_dir: &Path,
    repo: &Path,
    wt_path: &Path,
    attempts: u32,
) -> Result<Removal, String> {
    let wt_root = data_dir.join("worktrees");
    if !is_worktree_folder(&wt_root, wt_path) {
        return Err(OUTSIDE_WORKTREES.into());
    }
    if !wt_path.exists() {
        // Git may still keep a record of it; only that record goes.
        worktrees::forget(repo, wt_path).await;
        sweep_set_aside(&wt_root).await;
        return Ok(Removal::AlreadyGone);
    }
    // The same check on the real paths: a link inside the worktrees folder
    // must not lead the removal somewhere else.
    let canon_root = std::fs::canonicalize(&wt_root).unwrap_or_else(|_| wt_root.clone());
    let canon_wt = std::fs::canonicalize(wt_path).unwrap_or_else(|_| wt_path.to_path_buf());
    if canon_wt.parent() != Some(canon_root.as_path()) {
        return Err(OUTSIDE_WORKTREES.into());
    }
    let name = wt_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Read where git keeps its record while the folder still says.
    let record = worktrees::record_of(repo, wt_path).await;
    let short = uuid::Uuid::new_v4().simple().to_string();
    let aside = wt_root.join(format!("{SET_ASIDE}{name}-{}", &short[..8]));
    let mut moved = std::fs::rename(wt_path, &aside);
    for _ in 1..attempts.max(1) {
        if moved.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        moved = std::fs::rename(wt_path, &aside);
    }
    if let Err(e) = moved {
        return Err(format!(
            "{} is in use by another program ({e}). Nothing was removed: close what still runs in that folder, then clean again.",
            wt_path.display()
        ));
    }
    // Git forgets a worktree whose record is gone.
    if let Some(record) = record {
        worktrees::forget_record(&record);
    }
    if let Err(e) = delete_folder(&aside).await {
        return Err(format!(
            "The worktree was removed from git, but not all of its files could be deleted ({e}). What is left is in {}.",
            aside.display()
        ));
    }
    // Only now, so the folder goes the moment its caller found it unused.
    sweep_set_aside(&wt_root).await;
    Ok(Removal::Removed)
}

/// Whether `wt_path` is one of the worktree folders RMA makes: directly in
/// its worktrees folder, and named as RMA names them. A folder inside one
/// (where a worker that started in a subfolder works) is not.
fn is_worktree_folder(wt_root: &Path, wt_path: &Path) -> bool {
    wt_path.parent() == Some(wt_root)
        && wt_path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("w-"))
}

/// The start of the name a worktree folder has while it is being deleted.
const SET_ASIDE: &str = ".removing-";

async fn delete_folder(dir: &Path) -> std::io::Result<()> {
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir))
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)))
}

/// Finish deleting what an earlier removal set aside and could not delete.
async fn sweep_set_aside(wt_root: &Path) {
    let Ok(entries) = std::fs::read_dir(wt_root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(SET_ASIDE) {
            let _ = delete_folder(&entry.path()).await;
        }
    }
}

/// A clean that did not happen.
#[derive(Debug)]
pub enum CleanError {
    /// Removing the worktree would discard work no branch holds, or git
    /// could not read it, so nobody knows. A forced clean discards it.
    Unsaved {
        message: String,
        /// Uncommitted changes; none when git could not read the worktree.
        uncommitted: Option<usize>,
        /// Commits on a detached HEAD that no branch, tag or remote holds.
        unreachable: usize,
        /// Repositories inside the worktree, which may hold unsaved work.
        inside: Vec<String>,
    },
    Refused(String),
}

impl CleanError {
    pub fn message(&self) -> &str {
        match self {
            CleanError::Unsaved { message, .. } | CleanError::Refused(message) => message,
        }
    }

    /// The name a client knows the refusal by, when it can act on it:
    /// `uncommitted_changes` is answered by asking again with force.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            CleanError::Unsaved { .. } => Some("uncommitted_changes"),
            CleanError::Refused(_) => None,
        }
    }

    /// How many uncommitted changes stood in the way, when git could count them.
    pub fn uncommitted(&self) -> Option<usize> {
        match self {
            CleanError::Unsaved { uncommitted, .. } => *uncommitted,
            CleanError::Refused(_) => None,
        }
    }

    /// How many commits on no branch stood in the way.
    pub fn unreachable(&self) -> Option<usize> {
        match self {
            CleanError::Unsaved { unreachable, .. } if *unreachable > 0 => Some(*unreachable),
            _ => None,
        }
    }

    /// The repositories inside the worktree that stood in the way.
    pub fn inside(&self) -> &[String] {
        match self {
            CleanError::Unsaved { inside, .. } => inside,
            CleanError::Refused(_) => &[],
        }
    }
}

/// Where a worker's worktree is, and the repository and branch it belongs to.
struct WorkerWorktree {
    top: PathBuf,
    repo: PathBuf,
    branch: Option<String>,
}

fn worker_worktree(data_dir: &Path, target: &Session) -> Result<WorkerWorktree, String> {
    let Some(parent) = target.parent.as_ref() else {
        return Err("Only worker sessions have isolated worktrees.".into());
    };
    if parent.workspace_mode.as_deref() != Some("worktree") {
        return Err(format!(
            "\"{}\" runs in a shared folder, not an isolated worktree.",
            name_of(target)
        ));
    }
    let (Some(top), Some(repo)) = (
        worker_tree(data_dir, target),
        parent.worktree_repo.as_deref(),
    ) else {
        return Err("This worker has no recorded worktree path to remove.".into());
    };
    Ok(WorkerWorktree {
        top,
        repo: repo.to_path_buf(),
        branch: parent.worktree_branch.clone(),
    })
}

/// What removing a worktree would lose, as git read it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Unsaved {
    /// Changes in the folder that no commit holds (`git status` lines).
    uncommitted: usize,
    /// Commits HEAD holds that no branch, tag or remote does: work done on a
    /// detached HEAD, which the worktree's own records are all that keep.
    unreachable: usize,
    /// The commit HEAD is at, abbreviated.
    head: String,
    /// The branch HEAD is on; none when it is detached.
    branch: Option<String>,
    /// Repositories inside this one. RMA does not look into them, and a
    /// submodule's own commits can go with the worktree.
    inside: Vec<String>,
}

impl Unsaved {
    fn nothing(&self) -> bool {
        self.uncommitted == 0 && self.unreachable == 0 && self.inside.is_empty()
    }
}

/// Git in a worker's worktree, and only there: a worktree whose own record
/// is gone must fail to read, not be read as part of a repository the data
/// folder happens to sit in (a home folder kept in git that ignores
/// everything would make any worktree look empty).
async fn run_git_in_worktree(top: &Path, args: &[&str]) -> Result<String, String> {
    let os_args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
    let ceiling = top.parent().unwrap_or(top).as_os_str();
    run_git_with(top, &os_args, &[("GIT_CEILING_DIRECTORIES", ceiling)]).await
}

/// What removing a worktree would discard. Every git call has to answer:
/// one that fails or times out makes the whole answer unknown (`Err`),
/// never "nothing", because a folder git cannot read may hold anything. A
/// folder that is not there holds nothing.
async fn unsaved_work(top: &Path) -> Result<Unsaved, String> {
    if !top.exists() {
        return Ok(Unsaved::default());
    }
    // New files count whatever the repository's own status settings say.
    let status =
        run_git_in_worktree(top, &["status", "--porcelain", "--untracked-files=normal"]).await?;
    let head = run_git_in_worktree(top, &["rev-parse", "--short", "HEAD"]).await?;
    let unreachable = run_git_in_worktree(
        top,
        &[
            "rev-list",
            "--count",
            "HEAD",
            "--not",
            "--branches",
            "--tags",
            "--remotes",
        ],
    )
    .await?;
    let branch = run_git_in_worktree(top, &["branch", "--show-current"]).await?;
    let links = Links::read(top, &run_git_in_worktree(top, Links::LIST).await?)?;
    let inside = links.filled(top).into_iter().map(String::from).collect();
    Ok(Unsaved {
        inside,
        uncommitted: status.lines().filter(|l| !l.trim().is_empty()).count(),
        unreachable: unreachable
            .trim()
            .parse()
            .map_err(|_| format!("unexpected commit count {:?}", unreachable.trim()))?,
        head: head.trim().to_string(),
        branch: Some(branch.trim().to_string()).filter(|b| !b.is_empty()),
    })
}

/// Why a clean that would lose `unsaved` is held back, when it would.
/// `stopped` says the worker was stopped before this look.
fn unsaved_refusal(
    name: &str,
    recorded: &str,
    unsaved: &Result<Unsaved, String>,
    stopped: bool,
) -> Result<(), CleanError> {
    let then = if stopped {
        format!(" \"{name}\" was stopped first, so nothing more changes there; resume it to go on.")
    } else {
        String::new()
    };
    let unsaved = match unsaved {
        Ok(unsaved) if unsaved.nothing() => return Ok(()),
        Ok(unsaved) => unsaved,
        Err(why) => {
            return Err(CleanError::Unsaved {
                message: format!(
                    "Git could not read \"{name}\"'s worktree ({}), so nobody knows what removing it would discard. Clean again once git can read it, or with force to discard whatever it holds.{then}",
                    one_line(why, 200).trim_end_matches('.')
                ),
                uncommitted: None,
                unreachable: 0,
                inside: Vec::new(),
            });
        }
    };
    let (n, m, head) = (unsaved.uncommitted, unsaved.unreachable, &unsaved.head);
    let inside = one_line(&unsaved.inside.join(", "), 200);
    let message = if n == 0 && m == 0 {
        format!(
            "\"{name}\" has other Git repositories inside its worktree ({inside}). They may hold unsaved work, and removing the worktree would remove them too. Commit and push what you need there first, then clean again with force.{then}"
        )
    } else if m == 0 {
        format!(
            "\"{name}\" has {n} uncommitted change(s) in its worktree, and removing it would discard them: {recorded} holds only what was committed. Commit them first, or clean again with force to discard them.{then}"
        )
    } else if n == 0 {
        format!(
            "\"{name}\" has {m} commit(s) in its worktree that no branch holds (HEAD is detached at {head}), and removing it would lose them. Put them on a branch first (git branch <name> {head}), or clean again with force to discard them.{then}"
        )
    } else {
        format!(
            "\"{name}\" has {n} uncommitted change(s) and {m} commit(s) that no branch holds (HEAD is detached at {head}) in its worktree, and removing it would discard them. Commit them and put them on a branch first, or clean again with force to discard them.{then}"
        )
    };
    let message = if inside.is_empty() || (n == 0 && m == 0) {
        message
    } else {
        format!("{message} Other Git repositories inside it ({inside}) may hold unsaved work too.")
    };
    Err(CleanError::Unsaved {
        message,
        uncommitted: Some(n),
        unreachable: m,
        inside: unsaved.inside.clone(),
    })
}

/// The first live chat that works in this folder or below it.
fn live_in<'s>(sessions: &'s [Session], top: &Path) -> Option<&'s Session> {
    sessions.iter().find(|session| {
        session.status.is_alive()
            && session
                .workspace
                .as_deref()
                .is_some_and(|ws| ws.starts_with(top))
    })
}

fn cap_chars(text: &str, limit: usize, notice: &str) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let keep = limit.saturating_sub(notice.chars().count());
    let head: String = text.chars().take(keep).collect();
    format!("{head}{notice}")
}

/// A copy of a worktree's index in which every file git does not track yet
/// is marked as about to be added, so that a diff against a commit shows new
/// files and their contents too. The worktree's own index is not touched.
struct ScratchIndex(PathBuf);

impl Drop for ScratchIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        // What git leaves next to an index it was stopped while writing.
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

async fn scratch_index(ws: &Path) -> Option<ScratchIndex> {
    let index = run_git_str(ws, &["rev-parse", "--git-path", "index"])
        .await
        .ok()?;
    let index = PathBuf::from(index.trim());
    let index = if index.is_absolute() {
        index
    } else {
        ws.join(index)
    };
    let scratch = ScratchIndex(
        std::env::temp_dir().join(format!("rma-diff-{}.index", uuid::Uuid::new_v4().simple())),
    );
    std::fs::copy(&index, &scratch.0).ok()?;
    let index = [("GIT_INDEX_FILE", scratch.0.as_os_str())];
    let list = Links::LIST.iter().map(std::ffi::OsStr::new);
    let listed = run_git_with(ws, &list.collect::<Vec<_>>(), &index).await;
    // A repository inside this one is only recorded, never looked into.
    let links = Links::read(ws, &listed.ok()?).ok()?;
    for call in links.add(&["--intent-to-add"]) {
        let call: Vec<_> = call.iter().map(std::ffi::OsStr::new).collect();
        run_git_with(ws, &call, &index).await.ok()?;
    }
    Some(scratch)
}

/// `git diff` of a folder against `base`, new files included, with the
/// options given and only for `paths` when there are any.
async fn diff_against(
    ws: &Path,
    base: &str,
    options: &[&str],
    paths: &[String],
) -> Result<String, String> {
    // Names as they are, not in git's quoted octal.
    let mut args = vec!["-c", "core.quotePath=false", "diff"];
    args.extend(options);
    args.push(base);
    args.push("--");
    args.extend(paths.iter().map(String::as_str));
    if let Some(scratch) = scratch_index(ws).await {
        let os_args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        let shown = run_git_with(ws, &os_args, &[("GIT_INDEX_FILE", scratch.0.as_os_str())]).await;
        if shown.is_ok() {
            return shown;
        }
    }
    run_git_str(ws, &args).await
}

/// What a worker changed in its worktree, for its report: `None` when
/// nothing did, and an error when git could not say.
/// `more` ends one that was cut.
async fn git_worktree_summary(
    wt_path: &Path,
    base_sha: &str,
    more: &str,
) -> Result<Option<String>, String> {
    if !wt_path.is_dir() {
        return Ok(None);
    }
    let status =
        run_git_in_worktree(wt_path, &["status", "--short", "--untracked-files=normal"]).await?;
    let diff_stat = diff_against(wt_path, base_sha, &["--stat"], &[]).await?;
    let commits =
        run_git_in_worktree(wt_path, &["log", "--oneline", &format!("{base_sha}..HEAD")]).await?;
    let mut parts = Vec::new();
    for (title, text) in [
        ("Commits", commits),
        ("Diff stat", diff_stat),
        ("Status", status),
    ] {
        let text = text.trim();
        if !text.is_empty() {
            parts.push(format!("{title}:\n{text}"));
        }
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Ok(Some(cap_chars(&parts.join("\n"), REPORT_DIFF_LIMIT, more)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hired_here() -> Hired<'static> {
        Hired {
            lead: SessionId::new(),
            lead_title: "Lead",
            lead_app: "claude",
            app: "claude",
            workspace: None,
            branch: None,
            depth: 1,
            apart: None,
            brief: "Do the thing.",
        }
    }

    #[test]
    fn a_worker_away_from_its_lead_is_told_so() {
        let tools = || BriefTools {
            report: true,
            rides_mcp: true,
            spawn: false,
            sideways: false,
            compact: true,
        };
        assert!(!worker_brief(&hired_here(), tools()).contains("another machine"));
        let mut hired = hired_here();
        hired.apart = Some(("desk", false));
        let text = worker_brief(&hired, tools());
        assert!(text.contains("another machine (desk)"), "{text}");
        assert!(!text.contains("as a branch"), "it works in no repository");
        hired.workspace = Some(Path::new("/work/w"));
        hired.branch = Some("rma/w");
        hired.apart = Some(("desk", true));
        let text = worker_brief(&hired, tools());
        assert!(text.contains("brought to it as a branch"), "{text}");
        assert!(text.contains("git lfs pull"), "{text}");
        assert!(!text.contains("  "), "{text:?}");
    }

    #[test]
    fn a_workers_brief_has_no_runs_of_spaces() {
        let text = worker_brief(
            &hired_here(),
            BriefTools {
                report: true,
                rides_mcp: true,
                spawn: true,
                sideways: true,
                compact: true,
            },
        );
        assert!(!text.contains("  "), "{text:?}");
        assert!(
            text.ends_with(
                "Task:
Do the thing."
            ),
            "{text:?}"
        );
    }

    #[test]
    fn a_worker_whose_app_asks_first_is_briefed_with_the_command_line() {
        assert!(asks_before_team_tools("grok") && asks_before_team_tools("pi"));
        assert!(!asks_before_team_tools("claude"));
    }

    /// A tool an App was not listed is a call it refuses: what a worker is
    /// told, and what a refusal says to do instead, name only the tools
    /// that chat has, in compact mode and in classic.
    #[test]
    fn briefs_and_refusals_name_only_the_tools_the_chat_is_listed() {
        use crate::team::tests::{listed, tools_named};
        let worker = Offer {
            spawn: true,
            manage: true,
            report: true,
            sideways: true,
            ..Offer::default()
        };
        let lead = Offer {
            spawn: true,
            manage: true,
            ..Offer::default()
        };
        for compact in [true, false] {
            let brief = worker_brief(
                &hired_here(),
                BriefTools {
                    report: true,
                    rides_mcp: true,
                    spawn: true,
                    sideways: true,
                    compact,
                },
            );
            let settings = TeamSettings {
                compact_tools: compact,
                ..TeamSettings::default()
            };
            let supervisor = a_supervisor();
            let alone = a_chat(&supervisor, "Alone", "working", None);
            let leads = a_chat(&supervisor, "Leads", "working", None);
            a_chat(&supervisor, "Done", "idle", Some(leads));
            let tree = Tree::new(supervisor.sessions());
            let refusals = [
                children_limit(4, &settings),
                supervisor.team_limit(&tree, &alone, 8, &settings),
                supervisor.team_limit(&tree, &leads, 8, &settings),
                read_hint(compact, &SessionId::new(), Some(3)),
            ];
            for (text, offer) in
                std::iter::once((&brief, worker)).chain(refusals.iter().map(|r| (r, lead)))
            {
                let tools = tools_named(text);
                assert!(!tools.is_empty(), "{text}");
                let listed = listed(offer, compact);
                for tool in tools {
                    assert!(listed.contains(&tool), "{tool} in {text:?}: {listed:?}");
                }
            }
        }
    }

    #[test]
    fn settings_change_by_name_and_keep_to_their_range() {
        let mut settings = TeamSettings::default();
        let patch = json!({"max_depth": 9, "max_children": 3, "sideways": true, "harnesses": ["codex"], "permissions": {"codex": "never"}});
        settings.change(patch.as_object().unwrap()).unwrap();
        assert_eq!(settings.max_depth, 4, "past the range, held at its end");
        assert_eq!(settings.max_children, 3);
        assert!(settings.sideways);
        assert_eq!(settings.harnesses, ["codex"]);
        assert_eq!(settings.permissions["codex"], "never");
        // null puts one back; a wrong kind refuses the whole change.
        settings
            .change(json!({"max_depth": null}).as_object().unwrap())
            .unwrap();
        assert_eq!(settings.max_depth, 2);
        let before = settings.clone();
        assert!(
            settings
                .change(
                    json!({"sideways": false, "tools": "yes"})
                        .as_object()
                        .unwrap()
                )
                .is_err()
        );
        assert_eq!(settings, before);
    }

    /// A worktree folder under a data folder, with one file of unsaved work.
    fn a_worktree(data: &Path, name: &str) -> PathBuf {
        let top = data.join("worktrees").join(name);
        std::fs::create_dir_all(top.join("src")).unwrap();
        std::fs::write(top.join("src").join("work.txt"), "unsaved").unwrap();
        top
    }

    #[tokio::test]
    async fn removing_a_worktree_takes_the_folder_and_a_second_removal_finds_it_gone() {
        let data = tempfile::tempdir().unwrap();
        let top = a_worktree(data.path(), "w-remove01");
        let removed = remove_worker_worktree(data.path(), data.path(), &top, 1).await;
        assert_eq!(removed, Ok(Removal::Removed));
        assert!(!top.exists());
        // Nothing is left set aside next to it.
        let left: Vec<_> = std::fs::read_dir(data.path().join("worktrees"))
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let again = remove_worker_worktree(data.path(), data.path(), &top, 1).await;
        assert_eq!(again, Ok(Removal::AlreadyGone));
        // A folder that is not one of the worktrees is never touched.
        let elsewhere = data.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let refused = remove_worker_worktree(data.path(), data.path(), &elsewhere, 1).await;
        assert_eq!(refused, Err(OUTSIDE_WORKTREES.to_string()));
        assert!(elsewhere.is_dir());
    }

    /// Windows refuses to remove a folder a program still has open, and git
    /// only finds that out after emptying it. The removal must find out first.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_worktree_another_program_holds_is_left_whole() {
        use std::os::windows::fs::OpenOptionsExt;
        let data = tempfile::tempdir().unwrap();
        let top = a_worktree(data.path(), "w-inuse001");
        let file = top.join("src").join("work.txt");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        let refused = remove_worker_worktree(data.path(), data.path(), &top, 2).await;
        let message = refused.expect_err("a folder in use is not removed");
        assert!(message.contains("Nothing was removed"), "{message}");
        drop(held);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "unsaved");
        let removed = remove_worker_worktree(data.path(), data.path(), &top, 1).await;
        assert_eq!(removed, Ok(Removal::Removed));
        assert!(!top.exists());
    }

    /// Git the daemon runs takes no optional locks a user's own git would
    /// trip over, and never stops to ask for a password.
    #[tokio::test]
    async fn git_runs_without_optional_locks_or_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let said = run_git_str(
            dir.path(),
            &[
                "-c",
                "alias.said=!echo locks=$GIT_OPTIONAL_LOCKS prompt=$GIT_TERMINAL_PROMPT",
                "said",
            ],
        )
        .await
        .unwrap();
        assert_eq!(said.trim(), "locks=0 prompt=0");
    }

    fn git_sync(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A repository with one commit and a worktree of it on `rma/w-1`.
    fn a_repository_with_a_worktree(root: &Path) -> (PathBuf, PathBuf) {
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git_sync(&repo, &["init", "-b", "main"]);
        git_sync(&repo, &["config", "user.email", "test@example.com"]);
        git_sync(&repo, &["config", "user.name", "Test"]);
        std::fs::write(repo.join("README.md"), "base\n").unwrap();
        git_sync(&repo, &["add", "-A"]);
        git_sync(&repo, &["commit", "-m", "initial"]);
        let top = root.join("worktrees").join("w-1");
        let path = top.to_string_lossy().into_owned();
        git_sync(&repo, &["worktree", "add", "-b", "rma/w-1", &path]);
        (repo, top)
    }

    #[tokio::test]
    async fn commits_no_branch_holds_count_as_work() {
        let root = tempfile::tempdir().unwrap();
        let (_repo, top) = a_repository_with_a_worktree(root.path());
        let clean = unsaved_work(&top).await.unwrap();
        assert!(clean.nothing(), "{clean:?}");
        assert_eq!(clean.branch.as_deref(), Some("rma/w-1"));
        git_sync(&top, &["checkout", "--detach"]);
        std::fs::write(top.join("fix.txt"), "a fix\n").unwrap();
        git_sync(&top, &["add", "fix.txt"]);
        git_sync(&top, &["commit", "-m", "a fix on no branch"]);
        let detached = unsaved_work(&top).await.unwrap();
        assert_eq!(detached.unreachable, 1, "{detached:?}");
        assert_eq!(detached.uncommitted, 0);
        assert_eq!(detached.branch, None);
        assert_eq!(
            detached.head,
            git_sync(&top, &["rev-parse", "--short", "HEAD"])
        );
    }

    /// A repository set to leave new files out of its status still has them
    /// counted: they are lost with the folder like any other change.
    #[tokio::test]
    async fn new_files_count_whatever_the_repository_shows_in_its_status() {
        let root = tempfile::tempdir().unwrap();
        let (repo, top) = a_repository_with_a_worktree(root.path());
        git_sync(&repo, &["config", "status.showUntrackedFiles", "no"]);
        std::fs::write(top.join("new.txt"), "work\n").unwrap();
        assert_eq!(unsaved_work(&top).await.unwrap().uncommitted, 1);
        let summary = git_worktree_summary(&top, "HEAD", "").await.unwrap();
        assert!(summary.is_some_and(|s| s.contains("new.txt")));
    }

    /// Work in a submodule shows in no status RMA reads, and the submodule's
    /// commits are kept with the worktree: it stays unless someone insists.
    #[tokio::test]
    async fn a_worktree_with_a_repository_inside_is_not_empty() {
        let root = tempfile::tempdir().unwrap();
        let (_repo, top) = a_repository_with_a_worktree(root.path());
        let sub = top.join("lib");
        std::fs::create_dir(&sub).unwrap();
        git_sync(&sub, &["init", "-b", "main"]);
        git_sync(&sub, &["config", "user.email", "test@example.com"]);
        git_sync(&sub, &["config", "user.name", "Test"]);
        std::fs::write(sub.join("a.txt"), "one\n").unwrap();
        git_sync(&sub, &["add", "-A"]);
        git_sync(&sub, &["commit", "-m", "lib"]);
        git_sync(&top, &["add", "lib"]);
        git_sync(&top, &["commit", "-m", "with lib"]);
        std::fs::write(sub.join("a.txt"), "unsaved\n").unwrap();
        let unsaved = unsaved_work(&top).await.unwrap();
        assert_eq!((unsaved.uncommitted, unsaved.unreachable), (0, 0));
        assert_eq!(unsaved.inside, ["lib"]);
        assert!(!unsaved.nothing());
        let refused = unsaved_refusal("Ada", "branch rma/w-1", &Ok(unsaved), false);
        let refused = refused.err().unwrap();
        assert!(refused.message().contains("may hold unsaved work"));
        assert_eq!(refused.inside(), ["lib"]);
        // A submodule nobody checked out is an empty folder.
        std::fs::remove_dir_all(&sub).unwrap();
        std::fs::create_dir(&sub).unwrap();
        assert!(unsaved_work(&top).await.unwrap().nothing());
    }

    /// A worktree whose own record is gone is not read as part of a
    /// repository above it, even one that ignores everything.
    #[tokio::test]
    async fn a_worktree_is_never_read_through_a_repository_above_it() {
        let home = tempfile::tempdir().unwrap();
        git_sync(home.path(), &["init", "-b", "main"]);
        git_sync(home.path(), &["config", "user.email", "test@example.com"]);
        git_sync(home.path(), &["config", "user.name", "Test"]);
        std::fs::write(home.path().join(".gitignore"), "*\n").unwrap();
        git_sync(home.path(), &["add", "-f", ".gitignore"]);
        git_sync(home.path(), &["commit", "-m", "dotfiles"]);
        let top = a_worktree(&home.path().join(".openremote"), "w-above01");
        assert!(unsaved_work(&top).await.is_err());
    }

    #[test]
    fn a_folder_is_in_use_while_any_live_chat_works_in_it() {
        let top = Path::new("data").join("worktrees").join("w-1234abcd");
        let chat = |status: &str, ws: &Path| -> Session {
            serde_json::from_value(json!({
                "id": SessionId::new(), "harness": "claude", "status": status,
                "workspace": ws, "created_at": 0, "updated_at": 0
            }))
            .unwrap()
        };
        let elsewhere = Path::new("data").join("worktrees").join("w-other000");
        let sub = top.join("packages").join("web");
        // Stopped and failed chats, and live ones in other folders, use nothing here.
        let quiet = vec![
            chat("stopped", &top),
            chat("failed", &sub),
            chat("idle", &elsewhere),
        ];
        assert!(live_in(&quiet, &top).is_none());
        // An idle chat is live, and so is one in a subfolder (a worker that
        // inherited its lead's folder).
        for status in ["idle", "working", "starting", "waiting"] {
            let mut sessions = quiet.clone();
            sessions.push(chat(status, &sub));
            assert!(live_in(&sessions, &top).is_some(), "{status}");
        }
    }

    #[tokio::test]
    async fn what_a_removal_would_discard_is_counted() {
        let data = tempfile::tempdir().unwrap();
        // No folder, nothing to lose.
        assert_eq!(
            unsaved_work(&data.path().join("missing")).await,
            Ok(Unsaved::default())
        );
        // A folder git cannot read may hold anything: not known, never empty.
        let top = a_worktree(data.path(), "w-count001");
        assert!(unsaved_work(&top).await.is_err());
        assert!(
            git_worktree_summary(&top, &"0".repeat(40), "")
                .await
                .is_err()
        );
    }

    /// The names of the worktrees git keeps a record of in `repo`.
    fn records(repo: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(repo.join(".git").join("worktrees"))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Removing one of RMA's worktrees forgets that worktree only: a
    /// worktree of the user's own on a drive that is not there right now
    /// keeps its record, with its HEAD and history.
    #[tokio::test]
    async fn removing_a_worktree_forgets_only_its_own_git_record() {
        let root = tempfile::tempdir().unwrap();
        let (repo, top) = a_repository_with_a_worktree(root.path());
        let drive = tempfile::tempdir().unwrap();
        let users = drive.path().join("users-own");
        git_sync(
            &repo,
            &["worktree", "add", "--detach", &users.to_string_lossy()],
        );
        std::fs::rename(&users, drive.path().join("unplugged")).unwrap();
        let gone = root.path().join("worktrees").join("w-2");
        git_sync(
            &repo,
            &["worktree", "add", "-b", "rma/w-2", &gone.to_string_lossy()],
        );
        assert_eq!(records(&repo), ["users-own", "w-1", "w-2"]);

        let removed = remove_worker_worktree(root.path(), &repo, &top, 1).await;
        assert_eq!(removed, Ok(Removal::Removed));
        assert_eq!(records(&repo), ["users-own", "w-2"]);
        // A folder someone deleted by hand: only its own record goes.
        std::fs::remove_dir_all(&gone).unwrap();
        let removed = remove_worker_worktree(root.path(), &repo, &gone, 1).await;
        assert_eq!(removed, Ok(Removal::AlreadyGone));
        assert_eq!(records(&repo), ["users-own"]);
        // Both branches stay.
        assert_eq!(
            git_sync(&repo, &["branch", "--list", "rma/*"]),
            "rma/w-1\n  rma/w-2"
        );
    }

    /// What a start stopped while git checked its worktree out leaves - the
    /// folder, a record git locked for the checkout (which `git worktree
    /// prune` never takes) and the new branch - is all taken back. A branch
    /// someone committed on is kept.
    #[tokio::test]
    async fn taking_back_a_worktree_takes_its_locked_record_and_new_branch() {
        let root = tempfile::tempdir().unwrap();
        let (repo, top) = a_repository_with_a_worktree(root.path());
        let base = git_sync(&repo, &["rev-parse", "HEAD"]);
        git_sync(
            &repo,
            &[
                "worktree",
                "lock",
                "--reason",
                "initializing",
                &top.to_string_lossy(),
            ],
        );
        take_back_worktree(root.path(), &repo, &top, Some(("rma/w-1", &base)))
            .await
            .unwrap();
        assert!(!top.exists());
        assert!(records(&repo).is_empty(), "{:?}", records(&repo));
        assert_eq!(git_sync(&repo, &["branch", "--list", "rma/*"]), "");

        let used = root.path().join("worktrees").join("w-2");
        git_sync(
            &repo,
            &["worktree", "add", "-b", "rma/w-2", &used.to_string_lossy()],
        );
        std::fs::write(used.join("fix.txt"), "a fix\n").unwrap();
        git_sync(&used, &["add", "fix.txt"]);
        git_sync(&used, &["commit", "-m", "a fix"]);
        let kept = take_back_worktree(root.path(), &repo, &used, Some(("rma/w-2", &base))).await;
        assert!(kept.is_err_and(|why| why.contains("rma/w-2 was kept")));
        assert_eq!(git_sync(&repo, &["branch", "--list", "rma/*"]), "rma/w-2");
    }

    /// Only a worktree folder itself is ever removed, never a folder inside
    /// one (where a worker that started in a subfolder works) or beside them.
    #[tokio::test]
    async fn a_removal_takes_only_a_whole_worktree_folder() {
        let data = tempfile::tempdir().unwrap();
        let top = a_worktree(data.path(), "w-inside01");
        let inside = top.join("src");
        let refused = remove_worker_worktree(data.path(), data.path(), &inside, 1).await;
        assert_eq!(refused, Err(OUTSIDE_WORKTREES.to_string()));
        assert!(inside.join("work.txt").is_file());
        let other = a_worktree(data.path(), "kept");
        let refused = remove_worker_worktree(data.path(), data.path(), &other, 1).await;
        assert_eq!(refused, Err(OUTSIDE_WORKTREES.to_string()));
        assert!(other.is_dir());
    }

    #[tokio::test]
    async fn an_app_nobody_is_signed_in_to_takes_workers_of_an_account() {
        let app = |id: &str| {
            let registry = crate::registry::HarnessRegistry::found(id, None).offered_for_test();
            let mut app = registry.harnesses().remove(0);
            app.signed_in = Some(false);
            app
        };
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let mut lead = supervisor.session(&lead).unwrap();
        assert!(!takes_workers(&app("claude"), &lead));
        lead.app_account_id = Some("work".into());
        assert_eq!(worker_account(&lead, "claude"), Some("work"));
        assert!(takes_workers(&app("claude"), &lead));
        assert_eq!(worker_account(&lead, "codex"), None);
        assert!(!takes_workers(&app("codex"), &lead));
    }

    #[tokio::test]
    async fn a_deleted_chat_leaves_nothing_in_the_teams_books() {
        let dir = std::env::temp_dir().join(format!("or-team-forget-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(StdMutex::new(
            openremote_core::store::Store::open(dir).expect("store opens"),
        ));
        let supervisor = Supervisor::new(store, crate::registry::HarnessRegistry::none());
        let gone = SessionId::new();
        {
            let mut book = lock_recovering(&supervisor.team.book);
            book.last_report.insert(gone, 1);
            book.last_note.insert(gone, Instant::now());
            book.mailbox.insert(
                gone,
                vec![Pending {
                    from: SessionId::new(),
                    title: "w".into(),
                    text: "r".into(),
                    queueable: false,
                    note: false,
                    message: None,
                }],
            );
            book.notifiers.insert(gone, Arc::new(Notify::new()));
            book.reports_due.insert(gone, 1);
            book.closed.insert(gone, 3);
        }
        supervisor.note_branch_stop(&gone);
        supervisor.team_forget(&gone);
        assert!(lock_recovering(&supervisor.team.tree_stops).is_empty());
        let book = lock_recovering(&supervisor.team.book);
        assert!(book.last_report.is_empty());
        assert!(book.last_note.is_empty());
        assert!(book.mailbox.is_empty());
        assert!(book.notifiers.is_empty());
        assert!(book.reports_due.is_empty());
        assert!(book.closed.is_empty());
    }

    #[tokio::test]
    async fn starts_in_one_team_take_turns_and_leave_no_gate_behind() {
        let gates = StdMutex::new(HashMap::new());
        let team = SessionId::new();
        let other = SessionId::new();
        let first = SpawnTurn::take(&gates, team).await;
        // The same team's next start waits for this one; another team's does not.
        let next = SpawnTurn::take(&gates, team);
        tokio::pin!(next);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), next.as_mut())
                .await
                .is_err()
        );
        drop(SpawnTurn::take(&gates, other).await);
        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(1), next)
            .await
            .expect("the team's next start goes once the first ends");
        // A gate another start still waits on stays; none stays after.
        assert_eq!(lock_recovering(&gates).len(), 1);
        drop(second);
        assert!(lock_recovering(&gates).is_empty());

        // A start given up when its turn has just come (its caller went
        // away) leaves its gate to the next start, which clears it.
        let holding = SpawnTurn::take(&gates, team).await;
        let mut given_up = Box::pin(SpawnTurn::take(&gates, team));
        assert!(
            tokio::time::timeout(Duration::from_millis(50), given_up.as_mut())
                .await
                .is_err()
        );
        drop(holding);
        drop(given_up);
        let later = SpawnTurn::take(&gates, other).await;
        assert_eq!(lock_recovering(&gates).len(), 1);
        drop(later);
        assert!(lock_recovering(&gates).is_empty());
    }

    #[tokio::test]
    async fn a_start_answers_with_what_it_has_come_to_and_knows_who_heard_its_end() {
        let start = Start::new();
        // Nothing yet: still under way.
        assert!(matches!(
            start.answer_within(Duration::from_millis(20)).await,
            Progress::Pending(_)
        ));
        // Its worker recorded: the answer so far.
        start.created(json!({"agent": "w", "status": "starting"}));
        match start.answer_within(Duration::from_millis(20)).await {
            Progress::Created(answer) => assert_eq!(answer["status"], "starting"),
            other => panic!("{other:?}"),
        }
        // Nobody waits for its end, so nobody heard it.
        assert!(!start.end(None, Ok("done".into())).await);

        // A caller already waiting takes the end when it comes.
        let start = Arc::new(Start::new());
        let waiting = {
            let start = Arc::clone(&start);
            tokio::spawn(async move { start.answer_within(Duration::from_secs(5)).await })
        };
        while start.progress.receiver_count() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(start.end(None, Err("refused".into())).await);
        assert!(matches!(
            waiting.await.unwrap(),
            Progress::Done(None, Err(_))
        ));
        // An ended start is found for a while, then no more.
        assert!(start.lasts());
        *lock_recovering(&start.ended) =
            Instant::now().checked_sub(RETRY_WINDOW + Duration::from_secs(1));
        assert!(!start.lasts());
    }

    #[tokio::test]
    async fn a_start_asked_again_in_the_same_turn_has_the_same_key() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let asked = |brief: &str| SpawnRequest {
            harness: "codex".into(),
            brief: brief.into(),
            title: Some("Worker".into()),
            ..SpawnRequest::default()
        };
        let key = supervisor.implicit_start_key(&lead, &asked("do it"));
        assert_eq!(key, supervisor.implicit_start_key(&lead, &asked(" do it ")));
        assert_ne!(
            key,
            supervisor.implicit_start_key(&lead, &asked("do another"))
        );
        // The same words in a later turn of the lead are a new start.
        supervisor
            .with_store(|s| s.bump_turn(&lead))
            .expect("a turn");
        assert_ne!(key, supervisor.implicit_start_key(&lead, &asked("do it")));
    }

    #[test]
    fn a_workers_worktree_top_is_its_folder_under_worktrees() {
        let data = Path::new("data");
        let top = data.join("worktrees").join("w-1234abcd");
        assert_eq!(worktree_top(data, &top.join("packages").join("web")), top);
        assert_eq!(worktree_top(data, &top), top);
        // A folder outside the worktrees is its own top.
        let shared = Path::new("elsewhere").join("repo");
        assert_eq!(worktree_top(data, &shared), shared);
    }

    fn a_supervisor() -> Arc<Supervisor> {
        let dir = std::env::temp_dir().join(format!("or-team-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(StdMutex::new(
            openremote_core::store::Store::open(dir).expect("store opens"),
        ));
        Supervisor::new(store, crate::registry::HarnessRegistry::none())
    }

    /// A chat with no App process behind it: its queue keeps, held, what
    /// it is given.
    fn a_chat(
        supervisor: &Supervisor,
        title: &str,
        status: &str,
        lead: Option<SessionId>,
    ) -> SessionId {
        let id = SessionId::new();
        let mut session = json!({
            "id": id,
            "harness": "claude",
            "status": status,
            "title": title,
            "created_at": 1,
            "updated_at": 1,
        });
        if let Some(lead) = lead {
            session["parent"] = json!({"chat": lead, "depth": 1, "brief": "work", "spawned_at": 1});
        }
        supervisor
            .import_session(
                serde_json::from_value(session).expect("a session"),
                Vec::new(),
            )
            .expect("imported");
        id
    }

    fn report(from: SessionId, title: &str, body: &str) -> Pending {
        Pending {
            from,
            title: title.into(),
            text: format!("Report from your worker \"{title}\": finished its turn.\n\n{body}"),
            queueable: true,
            note: false,
            message: None,
        }
    }

    fn queued(supervisor: &Supervisor, lead: &SessionId) -> Vec<String> {
        supervisor
            .session(lead)
            .expect("the lead")
            .queue
            .into_iter()
            .map(|m| m.text)
            .collect()
    }

    fn set_status(supervisor: &Supervisor, id: &SessionId, status: SessionStatus) {
        supervisor
            .emit_all(
                id,
                vec![EventPayload::SessionStatusChanged {
                    status,
                    reason: None,
                }],
            )
            .expect("a status");
    }

    async fn until_queued(supervisor: &Supervisor, lead: &SessionId, wanted: &str) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let now = queued(supervisor, lead);
            if now.iter().any(|t| t.contains(wanted)) {
                return now;
            }
            assert!(
                Instant::now() < deadline,
                "{wanted:?} never reached the queue: {now:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A wait on its own task, returned once it is under way.
    async fn a_wait(
        supervisor: &Arc<Supervisor>,
        lead: SessionId,
        timeout_s: u64,
        outside_turn: bool,
    ) -> tokio::task::JoinHandle<Result<String, String>> {
        let running = Arc::clone(supervisor);
        let wait = tokio::spawn(async move {
            running
                .team_wait(&lead, Some(timeout_s), None, None, outside_turn)
                .await
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !lock_recovering(&supervisor.team.book)
            .waiting
            .contains_key(&lead)
        {
            assert!(Instant::now() < deadline, "the wait never began");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        wait
    }

    #[tokio::test]
    async fn a_wait_given_up_midway_gives_back_the_reports_it_took() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let alpha = a_chat(&supervisor, "Alpha", "idle", Some(lead));
        a_chat(&supervisor, "Beta", "working", Some(lead));
        supervisor
            .queue_reports(&lead, vec![report(alpha, "Alpha", "alpha's findings")])
            .await;
        // Waiting for both, the wait holds Alpha's report while Beta works
        // on, and then the App gives up on the call.
        let gave_up = tokio::time::timeout(
            Duration::from_millis(300),
            supervisor.team_wait(&lead, Some(25), None, Some("all"), false),
        )
        .await;
        assert!(gave_up.is_err(), "{gave_up:?}");
        until_queued(&supervisor, &lead, "alpha's findings").await;
    }

    #[tokio::test]
    async fn a_wait_whose_turn_has_ended_leaves_a_late_report_for_the_queue() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let beta = a_chat(&supervisor, "Beta", "working", Some(lead));
        let wait = a_wait(&supervisor, lead, 25, false).await;
        // The user interrupts the lead, and in that moment its worker
        // finishes: the call the report would go to is already abandoned.
        set_status(&supervisor, &lead, SessionStatus::Idle);
        supervisor
            .deliver(&lead, report(beta, "Beta", "beta's findings"))
            .await;
        let answer = wait.await.expect("the wait ran").expect("an answer");
        assert!(answer.starts_with("Your turn ended"), "{answer}");
        until_queued(&supervisor, &lead, "beta's findings").await;
    }

    #[tokio::test]
    async fn a_wait_holds_on_for_a_report_still_being_put_together() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "idle", Some(lead));
        // The worker's turn has ended, and its report reads its worktree
        // before it goes.
        supervisor.report_due(&worker);
        let answer = supervisor
            .team_wait(&lead, Some(2), None, None, true)
            .await
            .expect("an answer");
        assert!(!answer.contains("nothing to wait for"), "{answer}");
        assert!(answer.contains("still being put together"), "{answer}");
    }

    #[tokio::test]
    async fn a_wait_holds_on_past_a_slow_report_until_it_lands() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "working", Some(lead));
        let wait = a_wait(&supervisor, lead, 20, true).await;
        supervisor.report_due(&worker);
        set_status(&supervisor, &worker, SessionStatus::Idle);
        // Reading a big worktree on a busy machine takes longer than the
        // ten seconds a wait used to give a report.
        tokio::time::sleep(Duration::from_secs(12)).await;
        supervisor
            .deliver(&lead, report(worker, "Worker", "the slow conclusion"))
            .await;
        supervisor.report_made(&worker);
        let answer = wait.await.expect("the wait ran").expect("an answer");
        assert!(answer.contains("the slow conclusion"), "{answer}");
    }

    #[tokio::test]
    async fn a_wait_finds_a_report_queued_after_it_began() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "working", Some(lead));
        let wait = a_wait(&supervisor, lead, 5, true).await;
        // A report that went to the queue, not to this wait: what an
        // earlier wait put back as this one began.
        supervisor
            .queue_reports(&lead, vec![report(worker, "Worker", "queued meanwhile")])
            .await;
        set_status(&supervisor, &worker, SessionStatus::Idle);
        let answer = wait.await.expect("the wait ran").expect("an answer");
        assert!(answer.contains("queued meanwhile"), "{answer}");
    }

    #[tokio::test]
    async fn a_stopped_worker_is_resumed_rather_than_replaced() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "stopped", Some(lead));
        let refused = supervisor
            .team_message(&lead, &worker.to_string(), "go on", None)
            .await
            .expect_err("a stopped worker takes no messages");
        assert!(refused.contains("\"resume\""), "{refused}");
    }

    #[tokio::test]
    async fn a_wait_on_a_workers_worker_points_to_the_worker_it_reports_to() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let middle = a_chat(&supervisor, "Middle", "working", Some(lead));
        let leaf = a_chat(&supervisor, "Leaf", "working", Some(middle));
        let refused = supervisor
            .team_wait(&lead, Some(1), Some(&leaf.to_string()), None, true)
            .await
            .expect_err("its report never comes to this wait");
        assert!(refused.contains(&middle.to_string()), "{refused}");
    }

    #[tokio::test]
    async fn a_turn_its_app_closed_is_not_reported_again_as_stopped() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "working", Some(lead));
        // The App's own end of the turn is already on its way when the
        // user's Stop lands: the stop's drain applies it, and the stop then
        // reports the same turn.
        let closed = DriverEvent::TurnCompleted {
            subtype: "success".into(),
            coarse: TurnOutcome::Completed,
            is_error: false,
            error_message: None,
        };
        let end = supervisor
            .team_ending(&worker, &closed, true)
            .expect("a worker's finished turn is reported");
        supervisor.team_turn_ended(&worker, end).await;
        supervisor.report_due(&worker);
        supervisor
            .team_turn_ended(&worker, End::Stopped { turn: 0 })
            .await;
        let now = queued(&supervisor, &lead);
        assert_eq!(now.len(), 1, "{now:?}");
        assert!(now[0].contains("finished its turn"), "{now:?}");
        assert!(
            lock_recovering(&supervisor.team.book)
                .reports_due
                .is_empty()
        );
    }

    /// A worker whose turn is over can still wait for the user, for one of
    /// its App's own subagents. Its turn was reported, so there is nothing for
    /// the lead to wait for, and its process ending is no second report.
    #[tokio::test]
    async fn a_worker_left_waiting_after_its_turn_is_done_for_its_lead() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "idle", Some(lead));
        let turn = supervisor
            .with_store(|s| s.bump_turn(&worker))
            .expect("a turn");
        let ended = EventPayload::TurnCompleted {
            turn,
            outcome: "success".into(),
            coarse: TurnOutcome::Completed,
        };
        supervisor
            .emit_all(&worker, vec![EventPayload::TurnStarted { turn }, ended])
            .expect("a turn that ended");
        set_status(&supervisor, &worker, SessionStatus::Waiting);
        let said = supervisor
            .team_wait(&lead, Some(1), Some(&worker.to_string()), None, true)
            .await
            .expect("an answer");
        assert!(said.contains("has a turn running"), "{said}");
        assert!(
            supervisor
                .team_ending(&worker, &DriverEvent::StdoutClosed, false)
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_lead_hears_of_a_message_its_worker_never_got() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "stopped", None);
        let worker = a_chat(&supervisor, "Worker", "failed", Some(lead));
        supervisor.team_unsent(&worker, 0, "the key is gone").await;
        let told = queued(&supervisor, &lead);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("did not get the next message"), "{told:?}");
        assert!(told[0].contains("the key is gone"), "{told:?}");
        // A chat the user started has nobody to tell.
        supervisor.team_unsent(&lead, 0, "the key is gone").await;
        assert_eq!(queued(&supervisor, &lead).len(), 1);
    }

    #[tokio::test]
    async fn a_refusal_nobody_heard_reaches_the_lead() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "stopped", None);
        let request = SpawnRequest {
            brief: "look into it".into(),
            title: Some("Scout".into()),
            ..SpawnRequest::default()
        };
        let (start, _) = supervisor.find_or_begin_start(&lead, "id:scout");
        start.report_failure(supervisor.refusal_report(&lead, &request, "No room."));
        supervisor
            .end_start(&lead, "id:scout", &start, None, Err("No room.".into()))
            .await;
        assert_eq!(
            queued(&supervisor, &lead),
            ["The worker \"Scout\" was not started. No room."]
        );
    }

    #[tokio::test]
    async fn a_worker_whose_app_waits_for_its_first_words_reads_as_idle() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let worker = a_chat(&supervisor, "Worker", "starting", Some(lead));
        let word = || supervisor.word_for(&supervisor.session(&worker).expect("the worker"));
        assert_eq!(word(), "working", "its brief is still on its way");
        supervisor
            .with_store(|s| s.bump_turn(&worker))
            .expect("a turn it had");
        assert_eq!(word(), "idle");
        let said = supervisor
            .team_wait(&lead, Some(25), None, None, false)
            .await
            .expect("an answer");
        assert!(said.contains("nothing to wait for"), "{said}");
    }

    #[tokio::test]
    async fn a_wait_ends_once_for_a_worker_that_needs_the_user() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let worker = a_chat(&supervisor, "Worker", "idle", Some(lead));
        let turn = supervisor
            .with_store(|s| s.bump_turn(&worker))
            .expect("a turn");
        supervisor
            .emit_all(&worker, vec![EventPayload::TurnStarted { turn }])
            .expect("a turn at work");
        set_status(&supervisor, &worker, SessionStatus::Waiting);
        let began = Instant::now();
        let said = supervisor
            .team_wait(&lead, Some(20), None, None, false)
            .await
            .expect("an answer");
        assert!(said.contains("needs the user's approval"), "{said}");
        assert!(said.contains("1 waiting for the user"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(10));
        // It has been told: the next wait waits.
        let said = supervisor
            .team_wait(&lead, Some(4), None, None, false)
            .await
            .expect("an answer");
        assert!(said.contains("Nothing new in 4 seconds"), "{said}");
    }

    #[tokio::test]
    async fn a_report_says_when_its_own_workers_go_on() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "stopped", None);
        let middle = a_chat(&supervisor, "Middle", "idle", Some(lead));
        let leaf = a_chat(&supervisor, "Leaf", "working", Some(middle));
        let end = || End::Turn {
            turn: 0,
            coarse: TurnOutcome::Completed,
            reason: None,
        };
        supervisor.report_turn_end(&middle, end()).await;
        let told = queued(&supervisor, &lead);
        assert!(
            told[0].contains("1 of the workers it started is still"),
            "{told:?}"
        );
        set_status(&supervisor, &leaf, SessionStatus::Idle);
        supervisor.report_turn_end(&middle, end()).await;
        let told = queued(&supervisor, &lead);
        assert!(!told[1].contains("still at work"), "{told:?}");
    }

    #[tokio::test]
    async fn closing_puts_what_waits_for_a_lead_in_its_saved_queue() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "stopped", None);
        let worker = a_chat(&supervisor, "Worker", "stopped", Some(lead));
        lock_recovering(&supervisor.team.book)
            .mailbox
            .insert(lead, vec![report(worker, "Worker", "the findings")]);
        supervisor.put_reports_away().await;
        let told = queued(&supervisor, &lead);
        assert!(told[0].contains("the findings"), "{told:?}");
        assert!(supervisor.session(&lead).expect("the lead").queue_paused);
    }

    #[test]
    fn a_final_report_replaces_what_its_worker_sent_before_and_a_note_only_a_note() {
        let worker = SessionId::new();
        let done = report(worker, "W", "done");
        let note = Pending {
            note: true,
            ..report(worker, "W", "half way")
        };
        assert!(done.replaces_pending(&note));
        let told = Pending {
            message: Some(4),
            ..report(worker, "W", "done")
        };
        assert!(told.replaces_pending(&told.clone()), "one message, once");
        let next = Pending {
            message: Some(6),
            ..report(worker, "W", "the next task")
        };
        assert!(!next.replaces_pending(&told), "each task has its result");
        assert!(!done.replaces_pending(&report(worker, "W", "an earlier turn")));
        assert!(note.replaces_pending(&note.clone()));
        assert!(!note.replaces_pending(&done));
        assert!(!done.replaces_pending(&report(SessionId::new(), "O", "done")));
    }

    #[test]
    fn reports_queued_together_open_one_turn_that_names_each() {
        let item = |from: SessionId, title: &str, body: &str| QueuedMessage {
            id: uuid::Uuid::new_v4().to_string(),
            text: report(from, title, body).text,
            at: 1,
            origin: Some(Origin {
                kind: "agent".into(),
                chat: from,
                title: title.into(),
                report: true,
                note: false,
                message: None,
            }),
            by: None,
            images: Vec::new(),
        };
        let (alpha, beta) = (SessionId::new(), SessionId::new());
        let both = one_turn_of(
            vec![
                item(alpha, "Alpha", "the first finding"),
                item(beta, "Beta", "the second finding"),
            ],
            &|_| String::new(),
        );
        assert!(
            both.text.starts_with("Reports from 2 workers:"),
            "{}",
            both.text
        );
        assert!(both.text.contains("the first finding"), "{}", both.text);
        assert!(both.text.contains("the second finding"), "{}", both.text);
        let origin = both.origin.expect("an origin");
        assert_eq!(origin.title, "2 workers");
        assert!(origin.report && !origin.note);
        let twice = one_turn_of(
            vec![
                item(alpha, "Alpha", "first"),
                item(alpha, "Alpha", "second"),
            ],
            &|_| String::new(),
        );
        assert!(
            twice
                .text
                .starts_with("2 reports from your worker \"Alpha\":"),
            "{}",
            twice.text
        );
        assert_eq!(twice.origin.expect("an origin").chat, alpha);
    }

    #[tokio::test]
    async fn reports_that_arrive_together_stay_apart_per_worker() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let alpha = a_chat(&supervisor, "Alpha", "idle", Some(lead));
        let beta = a_chat(&supervisor, "Beta", "idle", Some(lead));
        // A worker still at it keeps the burst window open, so Beta's
        // report lands while Alpha's waits in it.
        a_chat(&supervisor, "Gamma", "working", Some(lead));
        tokio::join!(
            supervisor.deliver(&lead, report(alpha, "Alpha", "alpha's findings")),
            supervisor.deliver(&lead, report(beta, "Beta", "beta's findings")),
        );
        // Beta reports again before the lead has read anything.
        supervisor
            .deliver(&lead, report(beta, "Beta", "beta's second findings"))
            .await;
        let now = queued(&supervisor, &lead);
        assert!(
            now.iter().any(|t| t.contains("alpha's findings")),
            "{now:?}"
        );
        // A wait on Alpha alone finds Alpha's report.
        let answer = supervisor
            .team_wait(&lead, Some(1), Some(&alpha.to_string()), None, true)
            .await
            .expect("a wait");
        assert!(!answer.contains("nothing to wait for"), "{answer}");
        assert!(answer.contains("alpha's findings"), "{answer}");
    }

    #[test]
    fn a_report_keeps_its_first_line_and_the_end_of_its_body() {
        let body = format!("{}\nthe conclusion", "x".repeat(200));
        let text = format!("Report from your worker \"w\":\n\n{body}");
        let worker = SessionId::new();
        let hint = |compact, message| move || read_hint(compact, &worker, message);
        let cut = excerpt(&text, 230, hint(false, Some(4)));
        assert!(cut.chars().count() <= 230);
        assert!(cut.starts_with("Report from your worker"));
        assert!(cut.contains("the conclusion"));
        // The hint is the call that gives the very message, by the tool the
        // lead is listed.
        let read = format!("agents_read(agent:\"{worker}\", before:5, tail:1)");
        assert!(cut.contains(&read), "{cut}");
        assert_eq!(excerpt("short", 40, hint(false, None)), "short");
        let compact = excerpt(&text, 240, hint(true, None));
        assert!(
            compact.ends_with(&format!(
                "agents_query(action:\"read\", agent:\"{worker}\") has it whole.]"
            )),
            "{compact}"
        );
        // A later cut keeps the line of the first: it knew the message.
        let again = excerpt(&cut, 200, hint(true, None));
        assert_eq!(again.matches("[Shortened").count(), 1);
        assert!(again.contains(&read), "{again}");
    }

    #[test]
    fn a_permission_word_allows_less_only_where_both_are_known() {
        assert!(allows_less(Some("plan"), "bypass_permissions"));
        assert!(allows_less(Some("read-only"), "manual"));
        assert!(!allows_less(Some("bypass_permissions"), "plan"));
        assert!(!allows_less(Some("manual"), "default"));
        // An App's own word, or none, is not known to allow less.
        assert!(!allows_less(Some("ask"), "plan"));
        assert!(!allows_less(None, "plan"));
    }

    /// Reports that reach a lead whose own queue is held wait there: a wait
    /// that runs out says so rather than that they arrive when its turn
    /// ends.
    #[tokio::test]
    async fn a_wait_says_when_the_leads_own_queue_holds_its_reports() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        a_chat(&supervisor, "Busy", "working", Some(lead));
        supervisor
            .emit_all(
                &lead,
                vec![EventPayload::QueueChanged {
                    queue: vec![QueuedMessage {
                        id: "held".into(),
                        text: "from the user".into(),
                        at: 1,
                        origin: None,
                        by: None,
                        images: Vec::new(),
                    }],
                    paused: true,
                }],
            )
            .expect("a held queue");
        let answer = supervisor
            .team_wait(&lead, Some(1), None, None, false)
            .await
            .expect("a wait");
        assert!(
            !answer.contains("reports arrive when your turn ends"),
            "{answer}"
        );
        assert!(answer.contains("held"), "{answer}");
    }

    #[tokio::test]
    async fn an_empty_wait_is_one_short_line_that_names_only_what_changed() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let alpha = a_chat(&supervisor, "Alpha", "working", Some(lead));
        a_chat(&supervisor, "Beta", "working", Some(lead));
        let wait = || async {
            supervisor
                .team_wait(&lead, Some(1), None, None, false)
                .await
                .expect("a wait")
        };
        let said = wait().await;
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(said.starts_with("Nothing new in 1 seconds"), "{said}");
        assert!(said.ends_with("Your workers: 2 working."), "{said}");
        assert!(!said.contains("Alpha"), "{said}");
        // One the user stopped sends no report here: it is named once.
        set_status(&supervisor, &alpha, SessionStatus::Stopped);
        let said = wait().await;
        assert!(said.contains("Alpha") && !said.contains("Beta"), "{said}");
        assert!(said.contains("1 working"), "{said}");
        assert!(!wait().await.contains("Alpha"));
        // One that needs someone is named every time.
        set_status(&supervisor, &alpha, SessionStatus::Failed);
        assert!(wait().await.contains("Alpha"));
        assert!(wait().await.contains("Alpha"));
        // The list still has everyone.
        let list = supervisor.team_list(&lead).expect("a list");
        assert!(list.contains("Alpha") && list.contains("Beta"), "{list}");
    }

    fn queue(supervisor: &Supervisor, chat: &SessionId, ids: &[&str], paused: bool) {
        let queue = ids
            .iter()
            .map(|id| QueuedMessage {
                id: id.to_string(),
                text: "from the user".into(),
                at: 1,
                origin: None,
                by: None,
                images: Vec::new(),
            })
            .collect();
        supervisor.emit_queue(chat, queue, paused).expect("a queue");
    }

    #[tokio::test]
    async fn a_message_for_the_lead_ends_its_wait_once() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        a_chat(&supervisor, "Busy", "working", Some(lead));
        let wait = a_wait(&supervisor, lead, 200, false).await;
        queue(&supervisor, &lead, &["one"], false);
        supervisor.wake_waits_of(&lead);
        let said = tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("the wait ended early")
            .expect("the wait ran")
            .expect("an answer");
        assert!(said.contains("a message is queued for you"), "{said}");
        // The same message does not end the next one.
        let said = supervisor
            .team_wait(&lead, Some(1), None, None, false)
            .await
            .expect("a wait");
        assert!(said.starts_with("Nothing new"), "{said}");
        // One put into the running turn does.
        let wait = a_wait(&supervisor, lead, 200, false).await;
        supervisor.end_waits_of(&lead);
        let said = tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("the wait ended early")
            .expect("the wait ran")
            .expect("an answer");
        assert!(said.contains("follows this answer"), "{said}");
        // The lead has read it once it speaks after that answer.
        supervisor.own_call_ended(&lead);
        supervisor.own_words(&lead);
        let said = supervisor
            .team_wait(&lead, Some(1), None, None, false)
            .await
            .expect("a wait");
        assert!(said.starts_with("Nothing new"), "{said}");
    }

    #[tokio::test]
    async fn a_message_steered_in_before_a_wait_ends_it_unless_it_was_read() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        a_chat(&supervisor, "Busy", "working", Some(lead));
        let wait = |seconds| {
            let supervisor = Arc::clone(&supervisor);
            async move {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    supervisor.team_wait(&lead, Some(seconds), None, None, false),
                )
                .await
                .expect("the wait ended early")
                .expect("an answer")
            }
        };
        let result_of = |parent_call_id: Option<&str>| DriverEvent::ToolResult {
            tool_use_id: "call".into(),
            name: "Bash".into(),
            text: "done".into(),
            is_error: false,
            images: Vec::new(),
            parent_call_id: parent_call_id.map(str::to_string),
        };
        // The agent is on its way to the wait when the user's words come in.
        supervisor.end_waits_of(&lead);
        let said = wait(200).await;
        assert!(said.contains("follows this answer"), "{said}");
        // A subagent's tool call hands the chat's own agent nothing.
        supervisor.end_waits_of(&lead);
        supervisor
            .pump_one(&lead, result_of(Some("task")))
            .await
            .expect("a subagent's result");
        let said = wait(200).await;
        assert!(said.contains("follows this answer"), "{said}");
        // Read once the agent speaks after the result of an earlier call:
        // nothing is left to end for.
        supervisor.end_waits_of(&lead);
        for event in [
            result_of(None),
            DriverEvent::TextDelta {
                text: "I see.".into(),
            },
        ] {
            supervisor.pump_one(&lead, event).await.expect("an event");
        }
        let said = wait(1).await;
        assert!(said.starts_with("Nothing new"), "{said}");
        // A turn that ends takes its messages with it.
        supervisor.end_waits_of(&lead);
        supervisor.steers_over(&lead);
        let said = wait(1).await;
        assert!(said.starts_with("Nothing new"), "{said}");
    }

    /// A lead with a worker that never ends, for what a steered message does
    /// to its waits.
    struct Steered {
        supervisor: Arc<Supervisor>,
        lead: SessionId,
    }

    impl Steered {
        fn new() -> Self {
            let supervisor = a_supervisor();
            let lead = a_chat(&supervisor, "Lead", "working", None);
            a_chat(&supervisor, "Busy", "working", Some(lead));
            Self { supervisor, lead }
        }

        fn steer(&self) {
            self.supervisor.end_waits_of(&self.lead);
        }

        async fn pump(&self, event: DriverEvent) {
            self.supervisor
                .pump_one(&self.lead, event)
                .await
                .expect("an event");
        }

        async fn started(&self, call: &str, parent: Option<&str>) {
            self.pump(DriverEvent::ToolStarted {
                tool_use_id: call.into(),
                name: "tool".into(),
                input: json!({}),
                parent_call_id: parent.map(str::to_string),
            })
            .await;
        }

        async fn ended(&self, call: &str, parent: Option<&str>) {
            self.pump(DriverEvent::ToolResult {
                tool_use_id: call.into(),
                name: "tool".into(),
                text: "done".into(),
                is_error: false,
                images: Vec::new(),
                parent_call_id: parent.map(str::to_string),
            })
            .await;
        }

        async fn wait(&self, seconds: u64) -> String {
            tokio::time::timeout(
                Duration::from_secs(5),
                self.supervisor
                    .team_wait(&self.lead, Some(seconds), None, None, false),
            )
            .await
            .expect("the wait ended early")
            .expect("an answer")
        }

        async fn wait_is_cut_short(&self) {
            let said = self.wait(200).await;
            assert!(said.contains("follows this answer"), "{said}");
        }

        async fn wait_runs_its_time(&self) {
            let said = self.wait(1).await;
            assert!(said.starts_with("Nothing new"), "{said}");
        }
    }

    fn words() -> [DriverEvent; 4] {
        let text = || "On it.".to_string();
        [
            DriverEvent::AssistantText { text: text() },
            DriverEvent::TextDelta { text: text() },
            DriverEvent::ReasoningText { text: text() },
            DriverEvent::ReasoningDelta { text: text() },
        ]
    }

    /// Codex runs the calls of one step one by one and reports each as it
    /// begins, so a result and a new call do not show a new step.
    #[tokio::test]
    async fn a_steered_message_ends_both_waits_of_a_step_and_no_third() {
        let chat = Steered::new();
        chat.started("spawn", None).await;
        chat.steer();
        chat.ended("spawn", None).await;
        for call in ["wait-1", "wait-2"] {
            chat.started(call, None).await;
            chat.wait_is_cut_short().await;
            chat.ended(call, None).await;
        }
        chat.started("wait-3", None).await;
        chat.wait_runs_its_time().await;
        // The next message starts the count again.
        chat.steer();
        chat.wait_is_cut_short().await;
        chat.steer();
        chat.wait_is_cut_short().await;
        chat.wait_is_cut_short().await;
        chat.wait_runs_its_time().await;
    }

    /// The message goes to the lead, whose call to the subagent stays open.
    #[tokio::test]
    async fn a_subagents_waits_do_not_end_again_and_again() {
        let chat = Steered::new();
        chat.started("task", None).await;
        chat.steer();
        for call in ["wait-1", "wait-2"] {
            chat.started(call, Some("task")).await;
            chat.wait_is_cut_short().await;
            chat.ended(call, Some("task")).await;
        }
        chat.started("wait-3", Some("task")).await;
        chat.wait_runs_its_time().await;
    }

    #[tokio::test]
    async fn a_steered_message_is_read_once_the_agent_speaks_after_a_result() {
        for said in words() {
            let chat = Steered::new();
            chat.started("spawn", None).await;
            chat.steer();
            chat.ended("spawn", None).await;
            chat.pump(said).await;
            chat.wait_runs_its_time().await;
        }
    }

    #[tokio::test]
    async fn words_before_a_result_or_of_a_subagent_do_not_count() {
        for said in words() {
            let chat = Steered::new();
            // Still the step the message came into.
            chat.started("spawn", None).await;
            chat.ended("spawn", None).await;
            chat.steer();
            chat.pump(said.clone()).await;
            chat.wait_is_cut_short().await;

            let chat = Steered::new();
            chat.steer();
            chat.ended("spawn", None).await;
            chat.pump(said.of_subagent(true)).await;
            chat.wait_is_cut_short().await;
        }
    }

    /// Three at once is one more than a message ends one after the other.
    #[tokio::test]
    async fn a_steered_message_ends_every_wait_that_is_running() {
        let chat = Steered::new();
        let mut waits = Vec::new();
        for _ in 0..3 {
            waits.push(a_wait(&chat.supervisor, chat.lead, 200, false).await);
        }
        chat.steer();
        for wait in waits {
            let said = tokio::time::timeout(Duration::from_secs(5), wait)
                .await
                .expect("the wait ended early")
                .expect("the wait ran")
                .expect("an answer");
            assert!(said.contains("follows this answer"), "{said}");
        }
        chat.wait_runs_its_time().await;
    }

    /// An App can go on without the answer of a wait and finish its turn: the
    /// queue is then not held, as an interrupt holds it.
    #[tokio::test]
    async fn a_finished_turn_is_told_from_one_cut_short() {
        for (coarse, finished) in [
            (TurnOutcome::Completed, true),
            (TurnOutcome::Interrupted, false),
            (TurnOutcome::Failed, false),
        ] {
            let supervisor = a_supervisor();
            let lead = a_chat(&supervisor, "Lead", "working", None);
            let turn = supervisor
                .with_store(|s| s.bump_turn(&lead))
                .expect("a turn");
            assert!(!supervisor.turn_finished(&lead, turn));
            supervisor
                .emit_all(
                    &lead,
                    vec![EventPayload::TurnCompleted {
                        turn,
                        outcome: "over".into(),
                        coarse,
                    }],
                )
                .expect("a turn that ended");
            assert_eq!(
                supervisor.turn_finished(&lead, turn),
                finished,
                "{coarse:?}"
            );
            assert!(!supervisor.turn_finished(&lead, turn + 1));
        }
    }

    /// The reports a wait had taken go back to the queue when the lead's turn
    /// ends: free to run after a turn that finished, held after one that was
    /// cut short.
    #[tokio::test]
    async fn reports_a_wait_gives_back_are_held_only_after_a_turn_cut_short() {
        for (coarse, held) in [
            (TurnOutcome::Completed, false),
            (TurnOutcome::Interrupted, true),
        ] {
            let supervisor = a_supervisor();
            let lead = a_chat(&supervisor, "Lead", "working", None);
            let alpha = a_chat(&supervisor, "Alpha", "idle", Some(lead));
            a_chat(&supervisor, "Beta", "working", Some(lead));
            let turn = supervisor
                .with_store(|s| s.bump_turn(&lead))
                .expect("a turn");
            supervisor
                .queue_reports(&lead, vec![report(alpha, "Alpha", "alpha's findings")])
                .await;
            let running = Arc::clone(&supervisor);
            let wait = tokio::spawn(async move {
                running
                    .team_wait(&lead, Some(25), None, Some("all"), false)
                    .await
            });
            // The wait takes Alpha's report and goes on for Beta's.
            let deadline = Instant::now() + Duration::from_secs(5);
            while !queued(&supervisor, &lead).is_empty() {
                assert!(Instant::now() < deadline, "the wait never took the report");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let before = supervisor
                .with_store(|s| s.events_after(&lead, None))
                .expect("events")
                .len();
            supervisor
                .emit_all(
                    &lead,
                    vec![
                        EventPayload::TurnCompleted {
                            turn,
                            outcome: "over".into(),
                            coarse,
                        },
                        EventPayload::SessionStatusChanged {
                            status: SessionStatus::Idle,
                            reason: None,
                        },
                    ],
                )
                .expect("a turn that ended");
            let answer = wait.await.expect("the wait ran").expect("an answer");
            assert!(answer.starts_with("Your turn ended"), "{answer}");
            // The first change is the wait's own. The lead here has no
            // running App, so its queue is held after that in any case.
            let events = supervisor
                .with_store(|s| s.events_after(&lead, None))
                .expect("events");
            let paused = events[before..]
                .iter()
                .find_map(|event| match &event.payload {
                    EventPayload::QueueChanged { queue, paused } if !queue.is_empty() => {
                        Some(*paused)
                    }
                    _ => None,
                });
            assert_eq!(paused, Some(held), "{coarse:?}");
        }
    }

    #[tokio::test]
    async fn a_held_queue_and_a_terminals_wait_are_not_cut_short() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        a_chat(&supervisor, "Busy", "working", Some(lead));
        queue(&supervisor, &lead, &["one"], true);
        for outside in [false, true] {
            let said = supervisor
                .team_wait(&lead, Some(1), None, None, outside)
                .await
                .expect("a wait");
            assert!(said.starts_with("Nothing new"), "{said}");
        }
    }

    #[test]
    fn a_wait_is_as_long_as_the_app_and_the_caller_hold_it() {
        let supervisor = a_supervisor();
        let claude = a_chat(&supervisor, "Lead", "idle", None);
        let long = |asked, holds| supervisor.wait_seconds(&claude, asked, holds);
        // Claude Code moves a call to the background after 120 seconds.
        assert_eq!(long(None, Some(275)), 110);
        assert_eq!(long(Some(900), Some(275)), 110);
        assert_eq!(long(Some(5), Some(275)), 5);
        assert_eq!(long(Some(0), Some(275)), 1);
        // What `rma-mcp` holds a request for.
        assert_eq!(long(Some(240), Some(60)), 45);
        // An older client does not say, and gives up sooner.
        assert_eq!(long(None, None), 40);
        assert_eq!(long(Some(240), None), 40);
        assert_eq!(longest_wait("codex"), 240);
        for other in ["pi", "opencode", "grok", "agy", "someone-elses"] {
            assert_eq!(longest_wait(other), 40, "{other}");
        }
    }

    #[test]
    fn a_spawn_answer_says_how_the_report_arrives() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "working", None);
        let ahead = supervisor.report_ahead(&lead);
        assert!(ahead.contains("reaches you as a message"), "{ahead}");
        assert!(ahead.contains("End your turn"), "{ahead}");
        queue(&supervisor, &lead, &["one"], true);
        let held = supervisor.report_ahead(&lead);
        assert!(
            held.contains("held") && !held.contains("End your turn"),
            "{held}"
        );
    }

    #[test]
    fn a_shortened_report_names_the_read_that_gives_it_whole() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "idle", Some(lead));
        let message = |role: &str, text: &str| {
            serde_json::from_value::<EventPayload>(json!({
                "type": "message.added",
                "message": {
                    "id": uuid::Uuid::new_v4().to_string(),
                    "role": role,
                    "text": text,
                    "turn": 1,
                },
            }))
            .expect("a message")
        };
        let report = format!("OPENING {} CONCLUSION", "x".repeat(9_000));
        supervisor
            .emit_all(
                &worker,
                vec![
                    message("user", "the brief"),
                    message("assistant", &report),
                    message("user", "and one more thing"),
                ],
            )
            .expect("messages");
        let (number, _) = supervisor.last_reply(&worker, Some(1)).expect("a reply");
        let hint = supervisor.whole_report(&worker, Some(number));
        assert!(hint.contains("before:3, tail:1"), "{hint}");
        let page = ReadPage {
            tail: Some(1),
            before: Some(3),
        };
        let whole = supervisor
            .team_read(&lead, &worker.to_string(), page)
            .expect("a read");
        assert!(whole.contains(&report));
        assert!(!whole.contains("the brief") && !whole.contains("one more thing"));
        assert!(whole.contains("For earlier ones, read again with before:2."));
    }

    /// A report short enough to be queued whole can be cut when it shares a
    /// turn or an answer with others. By then its worker may have said more.
    #[tokio::test]
    async fn a_report_cut_later_still_names_the_message_it_was_made_from() {
        let supervisor = a_supervisor();
        let lead = a_chat(&supervisor, "Lead", "idle", None);
        let worker = a_chat(&supervisor, "Worker", "idle", Some(lead));
        let said = |turn: u64, text: &str| {
            serde_json::from_value::<EventPayload>(json!({
                "type": "message.added",
                "message": {
                    "id": uuid::Uuid::new_v4().to_string(),
                    "role": "assistant",
                    "text": text,
                    "turn": turn,
                },
            }))
            .expect("a message")
        };
        let findings = format!("OPENING {} CONCLUSION", "x".repeat(3_500));
        supervisor
            .emit_all(&worker, vec![said(1, "On it."), said(1, &findings)])
            .expect("messages");
        supervisor.report_due(&worker);
        supervisor
            .team_turn_ended(
                &worker,
                End::Turn {
                    turn: 1,
                    coarse: TurnOutcome::Completed,
                    reason: None,
                },
            )
            .await;
        let now = queued(&supervisor, &lead);
        assert!(now[0].contains("OPENING"), "queued whole: {now:?}");
        supervisor
            .emit_all(&worker, vec![said(2, "Let me check that.")])
            .expect("a later message");
        for name in ["Beta", "Gamma", "Delta"] {
            let other = a_chat(&supervisor, name, "idle", Some(lead));
            supervisor
                .queue_reports(&lead, vec![report(other, name, &"y".repeat(3_500))])
                .await;
        }
        let named = format!("agent:\"{worker}\", before:3, tail:1");
        let batch = one_turn_of(
            supervisor.session(&lead).expect("the lead").queue,
            &|origin| supervisor.whole_report(&origin.chat, origin.message),
        );
        assert!(!batch.text.contains("OPENING"), "cut for its share");
        assert!(batch.text.contains(&named), "{}", batch.text);
        let answer = supervisor
            .team_wait(&lead, Some(1), None, None, true)
            .await
            .expect("an answer");
        assert!(answer.contains(&named), "{answer}");
        let page = ReadPage {
            tail: Some(1),
            before: Some(3),
        };
        let whole = supervisor
            .team_read(&lead, &worker.to_string(), page)
            .expect("a read");
        assert!(whole.contains(&findings), "{whole}");
    }

    /// A chat that may change nothing - plan mode, or a scheduled Look
    /// Around or Memory Upkeep run - is offered no way to start or message
    /// workers: a worker would run with more permission than its lead.
    #[test]
    fn a_read_only_chat_is_offered_no_way_to_start_or_message_workers() {
        let supervisor = a_supervisor();
        let chat = |extra: Value| {
            let id = SessionId::new();
            let mut session = json!({
                "id": id,
                "harness": "claude",
                "status": "idle",
                "title": "Chat",
                "created_at": 1,
                "updated_at": 1,
            });
            for (key, value) in extra.as_object().expect("fields") {
                session[key] = value.clone();
            }
            supervisor
                .import_session(
                    serde_json::from_value(session).expect("a session"),
                    Vec::new(),
                )
                .expect("imported");
            id
        };
        let plain = chat(json!({}));
        assert!(supervisor.team_offer(&plain).spawn);
        for read_only in [
            json!({"brief_mode": "look_around"}),
            json!({"brief_mode": "memory_upkeep"}),
            json!({"permission_mode": "plan"}),
            json!({"permission_mode": "read-only"}),
        ] {
            let id = chat(read_only.clone());
            let offer = supervisor.team_offer(&id);
            assert!(!offer.spawn && !offer.sideways, "{read_only}: {offer:?}");
            for compact in [true, false] {
                assert!(
                    crate::team::listing_for(offer, compact).is_empty(),
                    "{read_only}"
                );
            }
        }
    }
}
