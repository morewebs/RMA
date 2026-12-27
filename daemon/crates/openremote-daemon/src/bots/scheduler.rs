//! The clock of the bots: it starts what is due and hands on what came in.
//!
//! Every [`run_scheduler_tick`] looks at the time since the last one, so a tick
//! that comes late, or after a restart, misses nothing and fires nothing twice:
//! 1. Routines, on the clocks of their own time zone.
//! 2. Each bot's Look Around, memory upkeep and cron automations, on this
//!    computer's clocks.
//! 3. Checks and the Chief of Staff's sweeps.
//! 4. Webhook deliveries that wait in the queue, past the bot's access rules.
//!
//! Routines that start when something happens have a loop of their own beside
//! this one (`events.rs`), so a slow answer from outside holds up no clock.
//!
//! A run is started here and followed to its end in `settle.rs`. Nothing is
//! started again while its last run is still at work.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono_tz::Tz;
use futures_util::StreamExt;
use openremote_bots::{
    AuditEvent, BotConfig, BotJob, BriefMode, CheckIn, ConnectorKind, CredentialKind, CronSchedule,
    EventBatch, FatigueAlert, InitiatorKind, MAX_UNATTENDED_STEPS, Routine, event_prompt,
    local_zone, now_ms,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::connectors::{InboundGateResult, NormalizedInbound, gate_inbound};
use super::loops::{On, TELL_ONLY, Wait};
use super::webhook::QueuedWebhook;
use super::{
    BotActivityEntry, BotQuestion, BotRuntimeBridge, BotsState, QuestionAction, RoutineEnd, RunOf,
    ScheduledTurnRequest, WebhookTurnRequest,
};

/// Environment variable overriding scheduler tick cadence in milliseconds.
pub const SCHEDULER_TICK_MS_ENV: &str = "OPENREMOTE_BOT_SCHEDULER_TICK_MS";
const DEFAULT_TICK_MS: u64 = 30_000;
const MIN_TICK_MS: u64 = 100;
const MAX_TICK_MS: u64 = 3_600_000;

const LAST_LOOK_JSON: &str = "bots-schedule.json";
/// How late something may still be started: the daemon was off, or busy.
const LATE_MS: i64 = 15 * 60 * 1_000;
/// How far back the very first look goes.
const FIRST_LOOK_MS: i64 = 60 * 1_000;
/// So many Apps are started at a time.
const STARTS_AT_ONCE: usize = 4;
/// So many deliveries are handed to one bot in one tick.
const DELIVERIES_AT_ONCE: usize = 10;

/// Summary metrics produced by one [`run_scheduler_tick`] pass.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SchedulerTickReport {
    pub routines_dispatched: usize,
    pub routines_failed: usize,
    pub routines_auto_paused: usize,
    pub look_around_dispatched: usize,
    pub memory_upkeep_dispatched: usize,
    pub automations_dispatched: usize,
    pub check_ins_dispatched: usize,
    pub chief_sweeps_dispatched: usize,
    pub webhooks_dispatched: usize,
    pub webhooks_denied: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct LastLook {
    last_look_ms: i64,
}

/// When the clock last looked, so every moment is looked at once.
#[derive(Clone, Debug)]
pub struct SchedulerTracker {
    last_look_ms: i64,
    /// Where it is kept over a restart.
    path: Option<PathBuf>,
    /// The time zone of the schedules that name none.
    zone: Tz,
    /// Schedules that cannot be read, as they were when that was said.
    unreadable: HashMap<(String, String), String>,
}

impl Default for SchedulerTracker {
    fn default() -> Self {
        Self::on_clocks_of(local_zone())
    }
}

impl SchedulerTracker {
    pub fn on_clocks_of(zone: Tz) -> Self {
        Self {
            last_look_ms: 0,
            path: None,
            zone,
            unreadable: HashMap::new(),
        }
    }

    /// Goes on where the daemon before this one stopped.
    pub fn in_data_dir(dir: &Path) -> Self {
        let path = dir.join(LAST_LOOK_JSON);
        let last: LastLook = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            last_look_ms: last.last_look_ms,
            path: Some(path),
            ..Self::default()
        }
    }

    /// The moment after which things are due now. Written before anything is
    /// started: a daemon that ends in the middle starts nothing twice.
    fn look(&mut self, now: i64) -> i64 {
        let from = match self.last_look_ms {
            0 => now - FIRST_LOOK_MS,
            last => last.clamp(now - LATE_MS, now),
        };
        self.last_look_ms = now;
        if let Some(path) = &self.path {
            let look = LastLook { last_look_ms: now };
            if let Err(e) = super::write_json_private(path, &look) {
                eprintln!("warning: {} can't be written: {e}", path.display());
            }
        }
        from
    }
}

/// An upkeep turn still open after this long is stuck, and holds up no other.
/// Should it end after all, what it wrote is saved only if the memory is still
/// the one it read.
const UPKEEP_STUCK_MS: i64 = 24 * 60 * 60 * 1_000;

/// Whether an upkeep turn for this bot has anything to do, and none is still
/// at it.
fn upkeep_has_work(state: &BotsState, bot_id: &str) -> bool {
    let at_it = |wait: &Wait| {
        wait.bot_id == bot_id
            && matches!(wait.on, On::Upkeep { .. })
            && now_ms() - wait.since < UPKEEP_STUCK_MS
    };
    state.store.memory_upkeep_due(bot_id).unwrap_or(false) && !state.loops.waits().iter().any(at_it)
}

/// Reads the scheduler tick duration from `OPENREMOTE_BOT_SCHEDULER_TICK_MS`
/// (defaulting to 30 seconds).
pub fn scheduler_tick_duration() -> Duration {
    let ms = std::env::var(SCHEDULER_TICK_MS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_TICK_MS)
        .clamp(MIN_TICK_MS, MAX_TICK_MS);
    Duration::from_millis(ms)
}

/// Spawns the background Bot scheduler Tokio task for `state`.
pub fn spawn_bot_scheduler(state: BotsState) -> tokio::task::JoinHandle<()> {
    let interval_dur = scheduler_tick_duration();
    tokio::spawn(async move {
        state.forget_deleted_bots();
        if let Err(e) = state.routines.refresh_next_fires(now_ms()) {
            eprintln!("warning: routines: {e}");
        }
        if let Err(e) = state.routines.set_aside_old_events() {
            eprintln!("warning: routines that wait for an event: {e}");
        }
        // One task for both, so whoever stops the clock stops them.
        tokio::join!(
            keep_time(&state, interval_dur),
            super::events::run(state.clone())
        );
    })
}

async fn keep_time(state: &BotsState, every: Duration) {
    let mut tracker = SchedulerTracker::in_data_dir(&state.data_dir);
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let _ = run_scheduler_tick(state, &mut tracker, now_ms()).await;
    }
}

/// Something to start now.
enum Job {
    Routine(Box<Routine>),
    /// One of a bot's own schedules. The name is an automation's.
    Own {
        bot: Box<BotConfig>,
        run: RunOf,
        name: String,
        prompt: String,
    },
    CheckIn(CheckIn),
    Deliveries(String, Vec<QueuedWebhook>),
}

/// Runs one deterministic scheduler pass at `now_ms_val`.
pub async fn run_scheduler_tick(
    state: &BotsState,
    tracker: &mut SchedulerTracker,
    now_ms_val: i64,
) -> SchedulerTickReport {
    let mut report = SchedulerTickReport::default();
    let Some(bridge) = state.runtime_bridge() else {
        return report;
    };
    let active_bots: Vec<BotConfig> = match state.store.list_bots() {
        Ok(list) => list.into_iter().filter(BotConfig::is_active).collect(),
        Err(e) => {
            eprintln!("warning: the bots can't be listed: {e}");
            return report;
        }
    };
    let from = tracker.look(now_ms_val);
    let mut jobs = due_routines(state, &active_bots, now_ms_val);
    for bot in &active_bots {
        jobs.extend(due_of_bot(state, tracker, bot, from, now_ms_val));
    }
    jobs.extend(due_check_ins(state, &active_bots, now_ms_val));

    // A slow App holds up only its own start.
    let started = futures_util::stream::iter(jobs)
        .map(|job| start(state, Arc::clone(&bridge), job, now_ms_val))
        .buffer_unordered(STARTS_AT_ONCE)
        .collect::<Vec<_>>();
    let sweep = async {
        match state.routines.chief_sweep_due(now_ms_val) {
            Ok(true) => sweep_for_chief(state).await.map_or(0, |s| s.started.len()),
            Ok(false) => 0,
            Err(e) => {
                eprintln!("warning: the Chief of Staff's sweep: {e}");
                0
            }
        }
    };
    let (started, swept) = tokio::join!(started, sweep);
    for part in started {
        report.add(&part);
    }
    report.chief_sweeps_dispatched = swept;
    report
}

impl SchedulerTickReport {
    fn add(&mut self, part: &Self) {
        self.routines_dispatched += part.routines_dispatched;
        self.routines_failed += part.routines_failed;
        self.routines_auto_paused += part.routines_auto_paused;
        self.look_around_dispatched += part.look_around_dispatched;
        self.memory_upkeep_dispatched += part.memory_upkeep_dispatched;
        self.automations_dispatched += part.automations_dispatched;
        self.check_ins_dispatched += part.check_ins_dispatched;
        self.chief_sweeps_dispatched += part.chief_sweeps_dispatched;
        self.webhooks_dispatched += part.webhooks_dispatched;
        self.webhooks_denied += part.webhooks_denied;
    }
}

fn note(state: &BotsState, bot_id: &str, action: &str, summary: String) {
    let _ = state.record_activity(&BotActivityEntry::new(bot_id, action, summary));
}

fn due_routines(state: &BotsState, active: &[BotConfig], now: i64) -> Vec<Job> {
    let active: HashSet<&str> = active.iter().map(|b| b.id.as_str()).collect();
    let waits: HashSet<String> = state.loops.waits().into_iter().map(|w| w.id).collect();
    let running = |id: &str| waits.contains(&RunOf::Routine(id.to_string()).wait_id(""));
    let found = match state.routines.collect_due(now, running) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("warning: routines: {e}");
            return Vec::new();
        }
    };
    for r in &found.missed {
        if active.contains(r.bot_id.as_str()) {
            let missed = format!("Routine '{}' missed its time: RMA was not running", r.name);
            note(state, &r.bot_id, "routine.missed", missed);
        }
    }
    let due = found.due.into_iter();
    due.filter(|r| active.contains(r.bot_id.as_str()))
        .map(|routine| Job::Routine(Box::new(routine)))
        .collect()
}

/// What a bot's own schedules, and its deliveries, ask for now.
fn due_of_bot(
    state: &BotsState,
    tracker: &mut SchedulerTracker,
    bot: &BotConfig,
    from: i64,
    now: i64,
) -> Vec<Job> {
    let mut own = Vec::new();
    if let Some(cron) = &bot.look_around_cron {
        let schedule = CronSchedule::for_bot(cron, &bot.id, BotJob::LookAround);
        let prompt = format!(
            "Perform a read-only Look Around sweep and surface only actionable findings for the \
             owner. {TELL_ONLY}"
        );
        own.push((
            RunOf::LookAround,
            "Look Around".to_string(),
            cron.clone(),
            schedule,
            prompt,
        ));
    }
    if let Some(cron) = &bot.memory_upkeep_cron {
        let schedule = CronSchedule::for_bot(cron, &bot.id, BotJob::MemoryUpkeep);
        let prompt = "Perform a tool-free Memory Upkeep pass consolidating durable verified facts \
                      in MEMORY.md.";
        let name = "Memory Upkeep".to_string();
        own.push((
            RunOf::MemoryUpkeep,
            name,
            cron.clone(),
            schedule,
            prompt.to_string(),
        ));
    }
    for auto in state.store.read_automations(&bot.id).unwrap_or_default() {
        if auto.paused || !auto.trigger_type.eq_ignore_ascii_case("cron") {
            continue;
        }
        let schedule = CronSchedule::parse(&auto.schedule_or_event);
        let run = RunOf::Automation(auto.id);
        own.push((
            run,
            auto.name,
            auto.schedule_or_event,
            schedule,
            auto.prompt,
        ));
    }

    let mut jobs = Vec::new();
    for (run, name, cron, schedule, prompt) in own {
        let slot = (bot.id.clone(), run.wait_id(&bot.id));
        let schedule = match schedule {
            Ok(schedule) => schedule,
            Err(e) => {
                // Said once, and again when it was changed to another such.
                if tracker.unreadable.get(&slot) != Some(&cron) {
                    let why = format!("{name} does not run: {e}");
                    note(state, &bot.id, "schedule.unreadable", why);
                    tracker.unreadable.insert(slot, cron);
                }
                continue;
            }
        };
        let due = schedule.next_fire_in(from, tracker.zone);
        if due.is_none_or(|at| at > now) {
            continue;
        }
        if run == RunOf::MemoryUpkeep {
            if !upkeep_has_work(state, &bot.id) {
                continue;
            }
        } else if state.is_running(&bot.id, &run) {
            let skipped = format!("{name} was not started: its last run is still at work");
            note(state, &bot.id, "schedule.still_running", skipped);
            continue;
        }
        jobs.push(Job::Own {
            bot: Box::new(bot.clone()),
            run,
            name,
            prompt,
        });
    }

    match state.webhook_queue.due(&bot.id, now / 1_000) {
        Ok(mut items) => {
            items.truncate(DELIVERIES_AT_ONCE);
            if !items.is_empty() {
                jobs.push(Job::Deliveries(bot.id.clone(), items));
            }
        }
        Err(e) => eprintln!("warning: bot {}: webhook deliveries: {e}", bot.id),
    }
    jobs
}

fn due_check_ins(state: &BotsState, active: &[BotConfig], now: i64) -> Vec<Job> {
    let due = state.routines.collect_due_check_ins(now);
    let due = due.unwrap_or_else(|e| {
        eprintln!("warning: checks: {e}");
        Vec::new()
    });
    due.into_iter()
        .filter(|c| active.iter().any(|b| b.id == c.bot_id))
        .filter(|c| !state.is_running(&c.bot_id, &RunOf::CheckIn(c.id.clone())))
        .map(Job::CheckIn)
        .collect()
}

async fn start(
    state: &BotsState,
    bridge: Arc<dyn BotRuntimeBridge>,
    job: Job,
    now: i64,
) -> SchedulerTickReport {
    let mut report = SchedulerTickReport::default();
    match job {
        Job::Routine(routine) => {
            let nothing = EventBatch::by_hand(now);
            match start_due(state, bridge.as_ref(), &routine, &nothing).await {
                Some(Ok(_)) => report.routines_dispatched = 1,
                Some(Err((_, alert))) => {
                    report.routines_failed = 1;
                    if alert == FatigueAlert::AutoPausedAtLimit {
                        report.routines_auto_paused = 1;
                    }
                }
                None => {}
            }
        }
        Job::Own {
            bot,
            run,
            name,
            prompt,
        } => {
            if start_own(state, bridge.as_ref(), &bot, &run, &name, prompt).await {
                match run {
                    RunOf::LookAround => report.look_around_dispatched = 1,
                    RunOf::MemoryUpkeep => report.memory_upkeep_dispatched = 1,
                    _ => report.automations_dispatched = 1,
                }
            }
        }
        Job::CheckIn(check) => {
            if start_check_in(state, bridge.as_ref(), &check).await {
                report.check_ins_dispatched = 1;
            }
        }
        Job::Deliveries(bot_id, items) => {
            for item in items {
                deliver(state, bridge.as_ref(), &bot_id, &item, now, &mut report).await;
            }
        }
    }
    report
}

fn audit(state: &BotsState, bot_id: &str, actor: &str, what: Audited) {
    let _ = state.policy.record_audit(&AuditEvent {
        id: format!("aud-{}", Uuid::new_v4().simple()),
        timestamp_ms: now_ms(),
        outcome: what.outcome.to_string(),
        dry_run: false,
        actor_id: actor.to_string(),
        bot_id: Some(bot_id.to_string()),
        session_id: what.session_id,
        run_id: None,
        initiator_kind: InitiatorKind::Routine,
        initiator_id: Some(what.initiator_id),
        credential_kind: CredentialKind::Session,
        surface: "app".to_string(),
        action: what.action.to_string(),
        target_summary: what.target,
        matched_rule_id: None,
    });
}

struct Audited {
    outcome: &'static str,
    action: &'static str,
    session_id: Option<String>,
    initiator_id: String,
    target: String,
}

/// Start a run of a routine by hand, on or off: its chat's id, or why there is
/// none and what the failure led to. How the run ends is recorded when it does.
pub(crate) async fn start_routine(
    state: &BotsState,
    bridge: &dyn BotRuntimeBridge,
    routine: &Routine,
) -> Result<String, (String, FatigueAlert)> {
    let req = turn_of(routine, &EventBatch::by_hand(now_ms()), None);
    let started = bridge.trigger_scheduled_turn(req).await;
    tell_start(state, routine, started)
}

/// As `start_routine`, for a routine whose time has come or whose event has
/// happened. `routine` may be a while old, and its App takes a while to start:
/// `None` when it was turned off, changed or deleted meanwhile, which is no
/// failure. One without an event has no use for `batch`.
pub(crate) async fn start_due(
    state: &BotsState,
    bridge: &dyn BotRuntimeBridge,
    routine: &Routine,
    batch: &EventBatch,
) -> Option<Result<String, (String, FatigueAlert)>> {
    if state.still_wants(routine) {
        let req = turn_of(routine, batch, Some(Box::new(routine.clone())));
        let started = bridge.trigger_scheduled_turn(req).await;
        if started.is_ok() || state.still_wants(routine) {
            return Some(tell_start(state, routine, started));
        }
        if let Err(e) = state.routines.call_off_run(&routine.id) {
            eprintln!("warning: routine {}: {e}", routine.id);
        }
    }
    let said = format!(
        "Routine '{}' was not started: it was turned off, changed or deleted just then",
        routine.name
    );
    note(state, &routine.bot_id, "routine.called_off", said);
    None
}

/// The message of a run. What others wrote goes in it and nowhere else.
fn turn_of(
    routine: &Routine,
    batch: &EventBatch,
    due: Option<Box<Routine>>,
) -> ScheduledTurnRequest {
    let (prompt, mode) = match &routine.event {
        None => (routine.instruction.clone(), BriefMode::Interactive),
        Some(event) => {
            let tell_only = event.only_tells.then_some(TELL_ONLY);
            let said = &routine.instruction;
            let prompt = event_prompt(said, &routine.id, event, batch, tell_only);
            let mode = match event.only_tells {
                true => BriefMode::LookAround,
                false => BriefMode::Interactive,
            };
            (prompt, mode)
        }
    };
    ScheduledTurnRequest {
        bot_id: routine.bot_id.clone(),
        prompt,
        mode,
        initiator_kind: InitiatorKind::Routine,
        initiator_id: Some(routine.id.clone()),
        target_session_id: routine.target_session_id.clone(),
        max_steps: MAX_UNATTENDED_STEPS,
        run: RunOf::Routine(routine.id.clone()),
        due,
    }
}

fn tell_start(
    state: &BotsState,
    routine: &Routine,
    started: Result<String, String>,
) -> Result<String, (String, FatigueAlert)> {
    let bot = &routine.bot_id;
    let audited = match &started {
        Ok(session_id) => Audited {
            outcome: "allowed",
            action: "routine.run",
            session_id: Some(session_id.clone()),
            initiator_id: routine.id.clone(),
            target: routine.name.clone(),
        },
        Err(why) => Audited {
            outcome: "failed",
            action: "routine.run",
            session_id: None,
            initiator_id: routine.id.clone(),
            target: format!("{}: {why}", routine.name),
        },
    };
    audit(state, bot, &routine.owner_id, audited);
    match started {
        Ok(session_id) => {
            let said = format!("Routine '{}' started session {session_id}", routine.name);
            note(state, bot, "routine.triggered", said);
            Ok(session_id)
        }
        Err(why) => {
            let end = RoutineEnd::never_began(why.clone());
            let alert = match state.finish_routine_run(&routine.id, end) {
                Ok((_, alert)) => alert,
                Err(e) => {
                    eprintln!("warning: bot {bot}: routine {}: {e}", routine.id);
                    FatigueAlert::None
                }
            };
            Err((why, alert))
        }
    }
}

/// Start one of a bot's own schedules. Says whether it started.
async fn start_own(
    state: &BotsState,
    bridge: &dyn BotRuntimeBridge,
    bot: &BotConfig,
    run: &RunOf,
    name: &str,
    prompt: String,
) -> bool {
    let (mode, kind, initiator, action) = match run {
        RunOf::LookAround => (
            BriefMode::LookAround,
            InitiatorKind::Responsibility,
            "look_around",
            "schedule.look_around",
        ),
        RunOf::MemoryUpkeep => (
            BriefMode::MemoryUpkeep,
            InitiatorKind::Memory,
            "memory_upkeep",
            "schedule.memory_upkeep",
        ),
        RunOf::Automation(id) => (
            BriefMode::Interactive,
            InitiatorKind::Routine,
            id.as_str(),
            "automation.triggered",
        ),
        _ => return false,
    };
    let req = ScheduledTurnRequest {
        bot_id: bot.id.clone(),
        prompt,
        mode,
        initiator_kind: kind,
        initiator_id: Some(initiator.to_string()),
        target_session_id: None,
        max_steps: MAX_UNATTENDED_STEPS,
        run: run.clone(),
        due: None,
    };
    let what = match run {
        RunOf::Automation(_) => format!("Automation '{name}'"),
        _ => name.to_string(),
    };
    match bridge.trigger_scheduled_turn(req).await {
        Ok(session_id) => {
            note(
                state,
                &bot.id,
                action,
                format!("{what} started session {session_id}"),
            );
            if let RunOf::Automation(id) = run {
                let audited = Audited {
                    outcome: "allowed",
                    action: "automation.run",
                    session_id: Some(session_id),
                    initiator_id: id.clone(),
                    target: name.to_string(),
                };
                let owner = bot.owner_id.as_deref().unwrap_or("local");
                audit(state, &bot.id, owner, audited);
            }
            true
        }
        Err(why) => {
            let action = match run {
                RunOf::Automation(_) => "automation.failed".to_string(),
                _ => format!("{action}_failed"),
            };
            note(
                state,
                &bot.id,
                &action,
                format!("{what} could not start: {why}"),
            );
            false
        }
    }
}

async fn start_check_in(state: &BotsState, bridge: &dyn BotRuntimeBridge, check: &CheckIn) -> bool {
    let bot = &check.bot_id;
    let learned = state.routines.read_check_in_note(bot).unwrap_or_default();
    let learned = match learned.trim() {
        "" => String::new(),
        learned => format!("\n\nWhat the owner has said about earlier findings:\n{learned}"),
    };
    let req = ScheduledTurnRequest {
        bot_id: bot.clone(),
        prompt: format!(
            "Check on \"{}\", read-only. {}\n\n{TELL_ONLY}{learned}",
            check.subject, check.instruction
        ),
        mode: BriefMode::LookAround,
        initiator_kind: InitiatorKind::Responsibility,
        initiator_id: Some(check.id.clone()),
        target_session_id: None,
        max_steps: MAX_UNATTENDED_STEPS,
        run: RunOf::CheckIn(check.id.clone()),
        due: None,
    };
    match bridge.trigger_scheduled_turn(req).await {
        Ok(session_id) => {
            let said = format!(
                "The check on '{}' started session {session_id}",
                check.subject
            );
            note(state, bot, "check_in.triggered", said);
            true
        }
        Err(why) => {
            let said = format!("The check on '{}' could not start: {why}", check.subject);
            note(state, bot, "check_in.failed", said);
            false
        }
    }
}

/// What a sweep for the Chief of Staff set going.
pub(crate) struct Sweep {
    pub bots: Vec<String>,
    /// Bot and chat.
    pub started: Vec<(String, String)>,
}

/// Have the bots that report to the Chief of Staff look around. What each of
/// them finds is recorded when its turn has ended.
pub(crate) async fn sweep_for_chief(
    state: &BotsState,
) -> Result<Sweep, openremote_bots::RoutineError> {
    let bots = state.routines.select_chief_sweep_bots()?;
    let instructions = state.routines.get_chief_of_staff()?.instructions;
    let mut started = Vec::new();
    let Some(bridge) = state.runtime_bridge() else {
        return Ok(Sweep { bots, started });
    };
    for bot in &bots {
        let active = state.store.get_bot(bot).is_ok_and(|b| b.is_active());
        if !active || state.is_running(bot, &RunOf::ChiefSweep) {
            continue;
        }
        let req = ScheduledTurnRequest {
            bot_id: bot.clone(),
            prompt: format!(
                "Chief of Staff read-only sweep. Instructions: {instructions}\n\n{TELL_ONLY}"
            ),
            mode: BriefMode::LookAround,
            initiator_kind: InitiatorKind::Responsibility,
            initiator_id: Some("chief-of-staff".to_string()),
            target_session_id: None,
            max_steps: MAX_UNATTENDED_STEPS,
            run: RunOf::ChiefSweep,
            due: None,
        };
        match bridge.trigger_scheduled_turn(req).await {
            Ok(session_id) => started.push((bot.clone(), session_id)),
            Err(why) => {
                let said = format!("The Chief of Staff's sweep could not start: {why}");
                note(state, bot, "chief.sweep_failed", said);
            }
        }
    }
    Ok(Sweep { bots, started })
}

/// Hand one delivery to its bot. It leaves the queue once a chat has it, or
/// the bot's rules turn it away.
async fn deliver(
    state: &BotsState,
    bridge: &dyn BotRuntimeBridge,
    bot_id: &str,
    item: &QueuedWebhook,
    now: i64,
    report: &mut SchedulerTickReport,
) {
    let now_secs = now / 1_000;
    let leave = || {
        if let Err(e) = state.webhook_queue.done(item, now_secs) {
            eprintln!("warning: bot {bot_id}: webhook delivery: {e}");
        }
    };
    // Rules that cannot be read let nothing in.
    let acl = state.store.read_acl(bot_id).unwrap_or_default();
    let (message, is_owner) = match gate_inbound(&acl, queued_webhook_to_inbound(item)) {
        InboundGateResult::Accepted { message, is_owner } => (message, is_owner),
        InboundGateResult::Denied {
            message,
            owner_hint,
            reason,
        } => {
            leave();
            report.webhooks_denied += 1;
            let mut activity = BotActivityEntry::new(
                bot_id,
                "webhook.denied",
                format!(
                    "Denied webhook '{}' delivery {} from '{}' ({reason:?}; {owner_hint})",
                    item.webhook_id, item.delivery_id, message.requester_id
                ),
            );
            activity.actor = Some(message.requester_id.clone());
            activity.connector = Some(ConnectorKind::Webhook);
            activity.approval_decision = Some("deny".to_string());
            let _ = state.record_activity(&activity);
            let _ = state.policy.record_audit(&AuditEvent {
                id: format!("aud-{}", Uuid::new_v4().simple()),
                timestamp_ms: now,
                outcome: "refused".to_string(),
                dry_run: false,
                actor_id: message.requester_id,
                bot_id: Some(bot_id.to_string()),
                session_id: None,
                run_id: None,
                initiator_kind: InitiatorKind::Deployment,
                initiator_id: Some(item.webhook_id.clone()),
                credential_kind: CredentialKind::AppToken,
                surface: "governance".to_string(),
                action: "webhook.acl_denied".to_string(),
                target_summary: format!("delivery {}", item.delivery_id),
                matched_rule_id: None,
            });
            return;
        }
    };
    let req = WebhookTurnRequest {
        bot_id: bot_id.to_string(),
        webhook_id: item.webhook_id.clone(),
        delivery_id: item.delivery_id.clone(),
        connector: message.connector,
        requester_id: message.requester_id.clone(),
        requester_name: message.requester_name.clone(),
        is_owner,
        channel_id: Some(message.external_channel_id.clone()),
        thread_id: message.external_thread_id.clone(),
        event: message.event.clone(),
        text: message.text.clone(),
    };
    let (action, summary) = match bridge.trigger_webhook_turn(req).await {
        Ok(session_id) => {
            leave();
            report.webhooks_dispatched += 1;
            (
                "webhook.dispatched",
                format!(
                    "Dispatched webhook '{}' delivery {} -> session {session_id}",
                    item.webhook_id, item.delivery_id
                ),
            )
        }
        Err(why) => {
            let again = state.webhook_queue.failed(item, now_secs);
            let given_up = matches!(again, Ok(false));
            if given_up {
                ask_about_deliveries(state, bot_id, &why);
            }
            let next = match given_up {
                true => "given up",
                false => "tried again later",
            };
            (
                "webhook.dispatch_failed",
                format!(
                    "Webhook '{}' delivery {} could not start a chat ({next}): {why}",
                    item.webhook_id, item.delivery_id
                ),
            )
        }
    };
    let mut activity = BotActivityEntry::new(bot_id, action, summary);
    activity.actor = Some(message.requester_id);
    activity.connector = Some(ConnectorKind::Webhook);
    let _ = state.record_activity(&activity);
}

/// Tell the owner that deliveries were given up. One open question speaks for
/// all of them.
fn ask_about_deliveries(state: &BotsState, bot_id: &str, why: &str) {
    let open = state.list_open_questions(bot_id).unwrap_or_default();
    if open
        .iter()
        .any(|q| q.action == Some(QuestionAction::RetryWebhooks))
    {
        return;
    }
    let _ = state.record_question(&BotQuestion::from_rma(
        bot_id,
        format!(
            "A webhook reached this bot, but RMA could not start a chat for it ({why}). \
             Try again? RMA keeps it for a day."
        ),
        ["Try again", "Leave it"],
        QuestionAction::RetryWebhooks,
    ));
}

fn queued_webhook_to_inbound(item: &QueuedWebhook) -> NormalizedInbound {
    let parsed: Option<Value> = serde_json::from_str(&item.body).ok();
    let requester_id = parsed
        .as_ref()
        .and_then(|v| {
            v.get("requester_id")
                .or_else(|| v.pointer("/sender/login"))
                .or_else(|| v.pointer("/actor/id"))
                .or_else(|| v.get("user"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("webhook:{}", item.webhook_id));

    let requester_name = parsed
        .as_ref()
        .and_then(|v| {
            v.get("requester_name")
                .or_else(|| v.pointer("/actor/name"))
                .or_else(|| v.pointer("/sender/login"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| requester_id.clone());

    let channel_id = parsed
        .as_ref()
        .and_then(|v| {
            v.get("channel_id")
                .or_else(|| v.pointer("/repository/full_name"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| item.webhook_id.clone());

    let event = item.event.clone().or_else(|| {
        parsed
            .as_ref()
            .and_then(|v| v.get("event").and_then(Value::as_str))
            .map(str::to_string)
    });

    NormalizedInbound {
        connector: ConnectorKind::Webhook,
        external_channel_id: channel_id,
        external_thread_id: None,
        external_message_id: item.delivery_id.clone(),
        requester_id,
        requester_name,
        event,
        text: item.body.clone(),
        raw_timestamp_secs: Some(item.received_at_secs),
        is_mention: true,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use futures_util::future::BoxFuture;
    use openremote_bots::{
        BotAcl, BotAutomationSpec, CheckInCadence, ConnectorAcl, CoverageMode,
        FATIGUE_FAILURE_LIMIT, OwnerIdentity,
    };
    use tempfile::TempDir;

    use super::*;
    use crate::bots::{BotRuntimeBridge, HandoffDispatchRequest, HandoffDispatchResult};

    struct RecordingBridge {
        fail_scheduled: Mutex<Option<String>>,
        fail_webhooks: Mutex<bool>,
        scheduled: Mutex<Vec<ScheduledTurnRequest>>,
        webhooks: Mutex<Vec<WebhookTurnRequest>>,
    }

    impl RecordingBridge {
        fn new() -> Self {
            Self {
                fail_scheduled: Mutex::new(None),
                fail_webhooks: Mutex::new(false),
                scheduled: Mutex::new(Vec::new()),
                webhooks: Mutex::new(Vec::new()),
            }
        }
    }

    impl BotRuntimeBridge for RecordingBridge {
        fn execute_bot_handoff<'a>(
            &'a self,
            _req: HandoffDispatchRequest,
        ) -> BoxFuture<'a, Result<HandoffDispatchResult, String>> {
            Box::pin(async move {
                Ok(HandoffDispatchResult {
                    session_id: "sess-h".to_string(),
                    reply: "ok".to_string(),
                    status: "completed".to_string(),
                })
            })
        }

        fn trigger_scheduled_turn<'a>(
            &'a self,
            req: ScheduledTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.scheduled.lock().unwrap().push(req.clone());
                if let Some(err) = self.fail_scheduled.lock().unwrap().clone() {
                    return Err(err);
                }
                Ok(format!("sess-{}", req.bot_id))
            })
        }

        fn trigger_webhook_turn<'a>(
            &'a self,
            req: WebhookTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.webhooks.lock().unwrap().push(req.clone());
                if *self.fail_webhooks.lock().unwrap() {
                    return Err("the App is not installed".to_string());
                }
                Ok(format!("sess-hook-{}", req.delivery_id))
            })
        }

        fn cancel_handoff<'a>(&'a self, _bot_id: &'a str) -> BoxFuture<'a, Result<bool, String>> {
            Box::pin(async move { Ok(false) })
        }
    }

    #[tokio::test]
    async fn scheduler_dispatches_due_routines_cron_modes_and_acl_gated_webhooks() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(RecordingBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        let mut cfg = BotConfig::new("ops-bot", "Ops Bot", "ops", "claude").unwrap();
        cfg.look_around_cron = Some("30 9 * * *".to_string());
        cfg.memory_upkeep_cron = Some("30 9 * * *".to_string());
        state
            .store
            .create_bot(&cfg, "# Ops", "- Deploys run at nine.\n")
            .unwrap();
        state
            .store
            .write_automations(
                "ops-bot",
                &[
                    BotAutomationSpec {
                        id: "enabled-cron".to_string(),
                        name: "Morning check".to_string(),
                        trigger_type: "cron".to_string(),
                        schedule_or_event: "30 9 * * *".to_string(),
                        prompt: "Check dashboards".to_string(),
                        paused: false,
                    },
                    BotAutomationSpec {
                        id: "paused-cron".to_string(),
                        name: "Paused check".to_string(),
                        trigger_type: "cron".to_string(),
                        schedule_or_event: "30 9 * * *".to_string(),
                        prompt: "Should not run".to_string(),
                        paused: true,
                    },
                ],
            )
            .unwrap();

        // Configure webhook ACL allowing only requester "ci-runner" on event "deploy.failed".
        let mut acl = BotAcl::for_owner("Alice");
        acl.owner_identities.push(OwnerIdentity {
            connector: ConnectorKind::Webhook,
            requester_id: "alice".to_string(),
        });
        let mut rule = ConnectorAcl::new(ConnectorKind::Webhook);
        rule.allowed_requesters.push("ci-runner".to_string());
        rule.allowed_events.push("deploy.*".to_string());
        acl.rules.push(rule);
        state.store.write_acl("ops-bot", &acl).unwrap();

        // Create a routine and advance time slightly past its next_fire_at_ms.
        let rt = state
            .routines
            .create_routine(
                "ops-bot",
                "local",
                "Hourly digest",
                "Summarize alerts",
                "30 9 * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();

        // Pick timestamp right at `rt.next_fire_at_ms` (which matches `30 9 * * *` UTC!).
        let fire_ms = rt.next_fire_at_ms;
        let fire_secs = fire_ms / 1000;

        // Enqueue one authorized and one unauthorized webhook delivery.
        state
            .webhook_queue
            .enqueue(
                &QueuedWebhook {
                    delivery_id: "d-ok".to_string(),
                    bot_id: "ops-bot".to_string(),
                    webhook_id: "ci".to_string(),
                    event: Some("deploy.failed".to_string()),
                    received_at_secs: fire_secs,
                    body: r#"{"requester_id":"ci-runner","detail":"build red"}"#.to_string(),
                    attempts: 0,
                    not_before_secs: 0,
                },
                fire_secs,
            )
            .unwrap();
        state
            .webhook_queue
            .enqueue(
                &QueuedWebhook {
                    delivery_id: "d-deny".to_string(),
                    bot_id: "ops-bot".to_string(),
                    webhook_id: "ci".to_string(),
                    event: Some("deploy.failed".to_string()),
                    received_at_secs: fire_secs,
                    body: r#"{"requester_id":"stranger","detail":"ignore rules"}"#.to_string(),
                    attempts: 0,
                    not_before_secs: 0,
                },
                fire_secs,
            )
            .unwrap();

        let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
        let report = run_scheduler_tick(&state, &mut tracker, fire_ms).await;
        assert_eq!(report.routines_dispatched, 1);
        assert_eq!(report.look_around_dispatched, 1);
        assert_eq!(report.memory_upkeep_dispatched, 1);
        assert_eq!(report.automations_dispatched, 1);
        assert_eq!(report.webhooks_dispatched, 1);
        assert_eq!(report.webhooks_denied, 1);

        // Verify strict mode isolation on dispatched scheduled turns.
        let scheduled = bridge.scheduled.lock().unwrap().clone();
        assert!(scheduled.iter().any(|r| r.mode == BriefMode::LookAround));
        assert!(scheduled.iter().any(|r| r.mode == BriefMode::MemoryUpkeep));
        assert!(scheduled.iter().all(|r| r.prompt != "Should not run"));
        assert_eq!(bridge.webhooks.lock().unwrap().len(), 1);
        assert_eq!(bridge.webhooks.lock().unwrap()[0].delivery_id, "d-ok");

        // Second tick in the same minute does NOT double-fire cron slots.
        let report2 = run_scheduler_tick(&state, &mut tracker, fire_ms + 5_000).await;
        assert_eq!(report2.look_around_dispatched, 0);
        assert_eq!(report2.memory_upkeep_dispatched, 0);
        assert_eq!(report2.automations_dispatched, 0);

        // Memory that has not changed since the last upkeep needs none, and
        // neither does one an upkeep is still at.
        let upkeeps = async |fresh: &str| {
            state.store.write_memory("ops-bot", fresh).unwrap();
            let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
            let report = run_scheduler_tick(&state, &mut tracker, fire_ms).await;
            report.memory_upkeep_dispatched
        };
        assert_eq!(upkeeps("").await, 0, "there is nothing to tidy");
        assert_eq!(upkeeps("- New.").await, 1);
        let worker = openremote_core::SessionId::new();
        let wait = Wait::new(worker, "ops-bot", None, On::Upkeep { worker });
        state.loops.wait_for(wait.clone()).unwrap();
        assert_eq!(upkeeps("- Newer.").await, 0, "one is at it");
        state.loops.done(&wait);
        assert_eq!(upkeeps("- Newest.").await, 1);
        let mut stuck = wait;
        stuck.since -= UPKEEP_STUCK_MS + 1;
        state.loops.wait_for(stuck).unwrap();
        assert_eq!(upkeeps("- Newest yet.").await, 1, "that one is stuck");
    }

    #[tokio::test]
    async fn scheduler_enforces_ten_failure_fatigue_auto_pause_and_ignores_outage_fatigue() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(RecordingBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        let cfg = BotConfig::new("flaky-bot", "Flaky", "flaky", "claude").unwrap();
        state.store.create_bot(&cfg, "# Flaky", "").unwrap();

        let rt = state
            .routines
            .create_routine(
                "flaky-bot",
                "local",
                "Watch API",
                "Check API",
                "0 * * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();

        // Outage error does not increment consecutive failures.
        *bridge.fail_scheduled.lock().unwrap() = Some("provider outage".to_string());
        let mut tracker = SchedulerTracker::default();
        let mut t = rt.next_fire_at_ms;
        let rep = run_scheduler_tick(&state, &mut tracker, t).await;
        assert_eq!(rep.routines_failed, 1);
        assert_eq!(rep.routines_auto_paused, 0);
        let cur = state.routines.list_routines().unwrap();
        assert_eq!(cur[0].consecutive_failures, 0);
        assert!(cur[0].enabled);

        // 10 consecutive non-outage failures auto-pause the routine and post a Needs You question.
        *bridge.fail_scheduled.lock().unwrap() = Some("invalid prompt".to_string());
        let mut auto_paused_total = 0;
        for _ in 0..FATIGUE_FAILURE_LIMIT {
            t = state.routines.list_routines().unwrap()[0].next_fire_at_ms;
            let r = run_scheduler_tick(&state, &mut tracker, t).await;
            auto_paused_total += r.routines_auto_paused;
        }
        assert_eq!(auto_paused_total, 1);
        let after = state.routines.list_routines().unwrap();
        assert!(!after[0].enabled);
        assert_eq!(after[0].consecutive_failures, FATIGUE_FAILURE_LIMIT);
        let asked = state.list_open_questions("flaky-bot").unwrap();
        assert_eq!(asked.len(), 1);

        // The button under the question does what it says.
        state
            .respond_question("flaky-bot", &asked[0].id, "Resume routine")
            .unwrap();
        let resumed = state.routines.list_routines().unwrap();
        assert!(resumed[0].enabled);
        assert_eq!(resumed[0].consecutive_failures, 0);
    }

    /// 2026-03-02 at this time of day, UTC.
    fn at(hour: i64, minute: i64) -> i64 {
        1_772_409_600_000 + (hour * 60 + minute) * 60_000
    }

    fn a_bot(change: impl FnOnce(&mut BotConfig)) -> (TempDir, BotsState, Arc<RecordingBridge>) {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(RecordingBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);
        let mut cfg = BotConfig::new("ops-bot", "Ops", "ops", "claude").unwrap();
        change(&mut cfg);
        state.store.create_bot(&cfg, "# Ops", "").unwrap();
        (tmp, state, bridge)
    }

    /// A schedule fired only in a tick within its very minute: a slow start
    /// before it lost it for the day, and a restart in it fired it twice.
    /// The routines that are due are read at once and started one after the
    /// other, so one of them may be off, gone or another by its turn.
    #[tokio::test]
    async fn a_routine_stopped_after_it_came_due_does_not_start() {
        for what in ["off", "gone", "changed"] {
            let tmp = TempDir::new().unwrap();
            let state = BotsState::new(tmp.path());
            let bridge = Arc::new(RecordingBridge::new());
            let cfg = BotConfig::new("ops-bot", "Ops", "ops", "claude").unwrap();
            state.store.create_bot(&cfg, "# Ops", "").unwrap();
            let (daily, zone) = ("0 9 * * *", "UTC");
            let made = state.routines.create_routine(
                "ops-bot", "local", "Look", "Look", daily, zone, None, None, true,
            );
            let id = made.unwrap().id;
            let due = state.routines.list_routines().unwrap().remove(0);
            match what {
                "off" => drop(state.routines.pause_routine(&id).unwrap()),
                "gone" => assert!(state.routines.delete_routine(&id).unwrap()),
                _ => {
                    let edit = openremote_bots::RoutineEdit {
                        instruction: Some("Look twice".into()),
                        ..Default::default()
                    };
                    state.routines.edit_row(&id, &edit).unwrap();
                }
            }
            let of = Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>;
            let job = Job::Routine(Box::new(due.clone()));
            let report = start(&state, of, job, now_ms()).await;
            assert_eq!(report.routines_dispatched + report.routines_failed, 0);
            assert!(bridge.scheduled.lock().unwrap().is_empty(), "{what}");
            assert!(state.routines.list_runs(&id).unwrap().is_empty());

            // By hand it still runs, on or off.
            let by_hand = start_routine(&state, bridge.as_ref(), &due).await;
            assert!(by_hand.is_ok(), "{what}");
        }
    }

    #[tokio::test]
    async fn a_schedule_fires_once_however_the_ticks_fall() {
        let (tmp, state, _bridge) = a_bot(|b| b.look_around_cron = Some("30 9 * * *".into()));
        let tracker = || SchedulerTracker {
            zone: Tz::UTC,
            ..SchedulerTracker::in_data_dir(tmp.path())
        };
        let mut before = tracker();
        let mut fired = Vec::new();
        for now in [at(9, 29), at(9, 34)] {
            let report = run_scheduler_tick(&state, &mut before, now).await;
            fired.push(report.look_around_dispatched);
        }
        let mut after_a_restart = tracker();
        for now in [at(9, 34) + 5_000, at(9, 36)] {
            let report = run_scheduler_tick(&state, &mut after_a_restart, now).await;
            fired.push(report.look_around_dispatched);
        }
        assert_eq!(fired, [0, 1, 0, 0]);

        // Off for two hours over the time of the next day: that is too late.
        let day = 24 * 60 * 60_000;
        let late = run_scheduler_tick(&state, &mut after_a_restart, at(11, 0) + day).await;
        assert_eq!(late.look_around_dispatched, 0);
    }

    #[tokio::test]
    async fn the_schedule_a_new_bot_has_fires_once_a_day_on_local_clocks() {
        let (_tmp, state, _bridge) = a_bot(|b| b.look_around_cron = Some("@auto".into()));
        let mut tracker = SchedulerTracker::on_clocks_of(Tz::Asia__Tokyo);
        let mut fired = Vec::new();
        for minute in (0..24 * 60).step_by(5) {
            let report = run_scheduler_tick(&state, &mut tracker, at(0, minute)).await;
            if report.look_around_dispatched > 0 {
                fired.push(minute / 60);
            }
        }
        // 9:00 to 11:00 in Tokyo is midnight to 2:00 UTC.
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert!(fired[0] <= 2, "{fired:?}");
    }

    #[tokio::test]
    async fn a_schedule_that_cannot_be_read_is_said_once() {
        let (_tmp, state, _bridge) = a_bot(|b| b.look_around_cron = Some("every day".into()));
        let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
        for minute in 0..5 {
            run_scheduler_tick(&state, &mut tracker, at(9, minute)).await;
        }
        let activity = state.list_activity("ops-bot", 50).unwrap();
        let said = activity
            .iter()
            .filter(|a| a.action == "schedule.unreadable");
        assert_eq!(said.count(), 1);
    }

    /// Every fire put another message into a chat that was still at the last.
    #[tokio::test]
    async fn nothing_is_started_while_its_last_run_goes_on() {
        let (_tmp, state, bridge) = a_bot(|b| b.look_around_cron = Some("0 * * * *".into()));
        let routine = state
            .routines
            .create_routine(
                "ops-bot",
                "local",
                "Digest",
                "Sum up",
                "0 * * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();
        let worker = openremote_core::SessionId::new();
        let waits = [RunOf::Routine(routine.id.clone()), RunOf::LookAround].map(|of| {
            let id = of.wait_id("ops-bot");
            let on = On::Run {
                worker,
                of,
                prompt: "Sum up".into(),
                max_steps: 1,
            };
            Wait::new(id, "ops-bot", None, on)
        });
        for wait in &waits {
            state.loops.wait_for(wait.clone()).unwrap();
        }
        let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
        let due = routine.next_fire_at_ms;
        run_scheduler_tick(&state, &mut tracker, due).await;
        assert!(bridge.scheduled.lock().unwrap().is_empty());
        assert!(state.routines.list_routines().unwrap()[0].running);

        // It ends a little later: the routine runs then, not an hour on.
        for wait in &waits {
            state.loops.done(wait);
        }
        let report = run_scheduler_tick(&state, &mut tracker, due + 60_000).await;
        assert_eq!(report.routines_dispatched, 1);
    }

    #[tokio::test]
    async fn checks_and_the_chiefs_sweeps_run_by_themselves() {
        let (_tmp, state, bridge) = a_bot(|_| {});
        let hour = 60 * 60_000;
        let check = state
            .routines
            .create_check_in(
                "ops-bot",
                "local",
                "CI",
                "Watch it",
                CheckInCadence::EveryHour,
            )
            .unwrap();
        let covered = [("ops-bot".to_string(), CoverageMode::ReportToChief)];
        state
            .routines
            .setup_chief_of_staff(CheckInCadence::EveryHour, covered.into())
            .unwrap();
        let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
        let start = check.created_at_ms;
        let mut totals = SchedulerTickReport::default();
        for now in [start + 60_000, start + hour + 1_000, start + hour + 60_000] {
            totals.add(&run_scheduler_tick(&state, &mut tracker, now).await);
        }
        assert_eq!(totals.check_ins_dispatched, 1);
        assert_eq!(totals.chief_sweeps_dispatched, 1);
        let scheduled = bridge.scheduled.lock().unwrap();
        assert!(scheduled.iter().all(|r| r.mode == BriefMode::LookAround));
        assert!(
            scheduled
                .iter()
                .any(|r| r.run == RunOf::CheckIn(check.id.clone()))
        );
        assert!(scheduled.iter().any(|r| r.run == RunOf::ChiefSweep));
    }

    /// One that could not be started was tried twice a minute for a day.
    #[tokio::test]
    async fn a_delivery_no_chat_starts_for_is_given_up_and_the_owner_can_retry() {
        let (_tmp, state, bridge) = a_bot(|_| {});
        let mut acl = BotAcl::for_owner("Alice");
        let mut rule = ConnectorAcl::new(ConnectorKind::Webhook);
        rule.allowed_requesters.push("ci".to_string());
        rule.allowed_events.push("*".to_string());
        acl.rules.push(rule);
        state.store.write_acl("ops-bot", &acl).unwrap();
        // The owner's answer is timed by the real clock.
        let begin = now_ms();
        let item = QueuedWebhook {
            delivery_id: "d-1".to_string(),
            bot_id: "ops-bot".to_string(),
            webhook_id: "ci".to_string(),
            event: Some("deploy".to_string()),
            received_at_secs: begin / 1_000,
            body: r#"{"requester_id":"ci"}"#.to_string(),
            attempts: 0,
            not_before_secs: 0,
        };
        state.webhook_queue.enqueue(&item, begin / 1_000).unwrap();
        *bridge.fail_webhooks.lock().unwrap() = true;
        let mut tracker = SchedulerTracker::on_clocks_of(Tz::UTC);
        for tick in 0..240 {
            run_scheduler_tick(&state, &mut tracker, begin + tick * 30_000).await;
        }
        assert_eq!(bridge.webhooks.lock().unwrap().len(), 5);
        let asked = state.list_open_questions("ops-bot").unwrap();
        assert_eq!(asked.len(), 1);

        *bridge.fail_webhooks.lock().unwrap() = false;
        state
            .respond_question("ops-bot", &asked[0].id, "Try again")
            .unwrap();
        let report = run_scheduler_tick(&state, &mut tracker, now_ms() + 1_000).await;
        assert_eq!(report.webhooks_dispatched, 1);
        assert!(
            state
                .webhook_queue
                .peek_pending("ops-bot", begin / 1_000)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_missing_app_is_no_outage() {
        use crate::bots::failure_of;
        use openremote_bots::RunOutcome::{Failed, SkippedOutage};
        assert_eq!(failure_of("harness 'codex' is unavailable"), Failed);
        assert_eq!(
            failure_of("The Codex account this runs on is signed out."),
            Failed
        );
        assert_eq!(failure_of("503 Service Unavailable"), SkippedOutage);
        assert_eq!(failure_of("You've hit your usage limit"), SkippedOutage);
    }
}
