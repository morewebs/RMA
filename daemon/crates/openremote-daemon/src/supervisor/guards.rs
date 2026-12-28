use super::*;

/// What a live harness's chat said before its latest settings change, kept
/// until the driver answers. The live wire has no acknowledgement, so the
/// change is stored when it is written; a `settings_refused` puts these
/// values back. Only the latest change is held: a driver answers its
/// commands in order, and the values before the latest change are the ones a
/// refusal of it restores.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PriorSettings {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) fast: bool,
}

pub(super) fn prior_live_settings()
-> &'static StdMutex<std::collections::HashMap<SessionId, PriorSettings>> {
    static PRIOR: std::sync::OnceLock<
        StdMutex<std::collections::HashMap<SessionId, PriorSettings>>,
    > = std::sync::OnceLock::new();
    PRIOR.get_or_init(Default::default)
}

/// Drop a chat's held settings: its driver is gone (stopped, exited) or the
/// chat itself is deleted, so no refusal can come for them any more.
pub fn forget_live_settings(id: &SessionId) {
    lock_recovering(prior_live_settings()).remove(id);
}

/// Chats changing runtime binding or starting a new driver. The operations
/// cannot overlap on the same chat.
pub(super) fn moving_chats() -> &'static StdMutex<std::collections::HashSet<SessionId>> {
    static MOVING: std::sync::OnceLock<StdMutex<std::collections::HashSet<SessionId>>> =
        std::sync::OnceLock::new();
    MOVING.get_or_init(Default::default)
}

/// Why a chat's App is stopped. Only a wish is remembered as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StopFor {
    /// Someone wants the chat to stop.
    Wish,
    /// It starts again at once, with other settings or in another folder.
    Restart,
    /// The chat goes on in another App.
    AppSwitch,
    /// Nobody has used the chat for a while.
    Idle,
}

/// A chat that is being moved stays put until the move ends: a resume or a
/// steer would start its harness in the folder it is leaving, and the move's
/// own restart would then fail on top of it.
pub(super) fn refuse_moving(id: &SessionId) -> Result<(), SupervisorError> {
    if lock_recovering(moving_chats()).contains(id) {
        return Err(SupervisorError::Conflict(
            "this chat is being moved, switched to another App, or restarted - try again in a moment".into(),
        ));
    }
    Ok(())
}

/// A chat's place in [`moving_chats`], given back however its move ends.
pub(super) struct Moving(pub(super) SessionId);

impl Moving {
    pub(super) fn reserve(id: &SessionId) -> Result<Self, SupervisorError> {
        if !lock_recovering(moving_chats()).insert(*id) {
            return Err(SupervisorError::Conflict(
                "this chat is being moved, switched to another App, or restarted - try again in a moment".into(),
            ));
        }
        Ok(Self(*id))
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        lock_recovering(moving_chats()).remove(&self.0);
    }
}

/// Chats currently restoring a working-tree snapshot. Prevents two concurrent
/// reverts on the same chat from racing over files or transcript truncation.
pub(super) fn reverting_chats() -> &'static StdMutex<std::collections::HashSet<SessionId>> {
    static REVERTING: std::sync::OnceLock<StdMutex<std::collections::HashSet<SessionId>>> =
        std::sync::OnceLock::new();
    REVERTING.get_or_init(Default::default)
}

pub(super) struct Reverting(pub(super) SessionId);

impl Drop for Reverting {
    fn drop(&mut self) {
        lock_recovering(reverting_chats()).remove(&self.0);
    }
}

/// Repositories currently undergoing a working-tree revert. Prevents two
/// different chats pointing at the same git repository from restoring
/// snapshots over each other concurrently.
pub(super) fn reverting_repos() -> &'static StdMutex<std::collections::HashSet<std::path::PathBuf>>
{
    static REVERTING_REPOS: std::sync::OnceLock<
        StdMutex<std::collections::HashSet<std::path::PathBuf>>,
    > = std::sync::OnceLock::new();
    REVERTING_REPOS.get_or_init(Default::default)
}

pub(super) struct RevertingRepo(pub(super) std::path::PathBuf);

impl Drop for RevertingRepo {
    fn drop(&mut self) {
        lock_recovering(reverting_repos()).remove(&self.0);
    }
}

/// Moving needs a quiet chat: a turn in flight would be cut off mid-work.
/// `live` is whether the harness is up. A chat "starting" with its harness up
/// is only waiting for its first message (claude, grok and agy name their
/// conversation then) and moves like an idle one; starting with no harness yet
/// is a spawn still under way in the folder it had, and that is refused.
pub(super) fn refuse_busy(session: &Session, live: bool) -> Result<(), SupervisorError> {
    match session.status {
        SessionStatus::Working | SessionStatus::Waiting => Err(SupervisorError::Conflict(
            "a turn is running in this chat - wait for it to finish, or stop it, then move the chat"
                .into(),
        )),
        SessionStatus::Starting if !live => Err(SupervisorError::Conflict(
            "this chat is starting - try again in a moment".into(),
        )),
        _ => Ok(()),
    }
}

/// A folder as the UI names a project: its last part.
/// The call id a tool event carries: the driver's own, or none when it has
/// none (a driver that cannot name its calls sends an empty string).
pub(super) fn call_id_of(tool_use_id: String) -> Option<String> {
    if tool_use_id.is_empty() {
        None
    } else {
        Some(tool_use_id)
    }
}

pub(super) fn folder_name(folder: &std::path::Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.display().to_string())
}

/// The line the transcript keeps where the chat moved.
pub(super) fn move_note(before: &Session, target: Option<&std::path::Path>) -> String {
    match (target, &before.workspace) {
        (Some(folder), _) => format!(
            "Moved to {}. From the next message the agent works in {}.",
            folder_name(folder),
            folder.display()
        ),
        (None, Some(old)) => format!(
            "Moved out of {}. From the next message the agent works in the home folder.",
            folder_name(old)
        ),
        (None, None) => {
            "Moved out of its project. From the next message the agent works in the home folder."
                .to_string()
        }
    }
}

/// `HH:MM` in the machine's own wall clock, plus the day-minute key the
/// engine arms per rule (one fire per day at its time).
pub(super) fn current_local_minute() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

/// How late a daily rule may still run: the computer was busy, or asleep.
const LATE_MS: i64 = 15 * 60 * 1_000;

/// The moments the clock looks at now: those after the first, up to and
/// including the second.
#[derive(Clone, Copy)]
pub(super) struct Since {
    pub last_look: i64,
    pub now: i64,
}

/// Whether a schedule is due. A rule with a time of day is once the clocks of
/// `zone` have shown it since the last look, on one of its days, unless it has
/// run since; an interval rule is once its cadence has passed since the run it
/// last recorded, or since it was created. The clock's arming map still stops
/// a second fire inside one tick.
pub(super) fn schedule_due(rule: &AutomationRule, since: Since, zone: chrono_tz::Tz) -> bool {
    let now_ms = since.now;
    if !rule.enabled || rule.trigger.kind != TriggerKind::Schedule || rule_has_running(rule) {
        return false;
    }
    if let Some(at) = rule.trigger.once_at {
        return now_ms >= at;
    }
    let seen = rule.last_run.unwrap_or(rule.created_at);
    let on_the_clock = match (rule.trigger.cron.as_deref(), rule.trigger.time.as_deref()) {
        (Some(cron), _) => Some(cron.to_string()),
        (None, Some(time)) => chrono::NaiveTime::parse_from_str(time, "%H:%M")
            .ok()
            .map(|at| at.format("%M %H * * *").to_string()),
        (None, None) => None,
    };
    if let Some(cron) = on_the_clock {
        let from = since.last_look.max(now_ms - LATE_MS).max(seen);
        return openremote_bots::CronSchedule::parse(&cron)
            .ok()
            .and_then(|schedule| schedule.next_fire_in(from, zone))
            .is_some_and(|at| at <= now_ms);
    }
    rule.trigger
        .every_minutes
        .is_some_and(|minutes| now_ms.saturating_sub(seen) >= i64::from(minutes) * 60_000)
}

/// The name of the chat a rule's run opens: the rule's, and when it ran, so
/// the runs of one rule can be told apart in a list.
pub(super) fn run_title(name: &str, at_ms: i64, zone: chrono_tz::Tz) -> String {
    let name = openremote_core::title_from(name);
    match chrono::DateTime::from_timestamp_millis(at_ms) {
        Some(at) => {
            let at = at.with_timezone(&zone).format("%b %-d, %H:%M");
            format!("{name} - {at}")
        }
        None => name,
    }
}

pub(super) fn rule_has_running(rule: &AutomationRule) -> bool {
    rule.runs
        .first()
        .is_some_and(|run| run.status == openremote_core::AutomationRunStatus::Running)
}

/// A look at the clock that comes this much too late: the computer slept.
const SLEPT_MS: i64 = 60_000;
/// Longer than a run's day can take with the nights in between.
const SLEEP_KEPT_MS: i64 = 14 * 24 * 60 * 60_000;

/// Notes when the computer slept, from and to. Nothing could happen then.
pub(super) fn note_sleep(asleep: &mut Vec<(i64, i64)>, last_look: i64, now: i64, tick: i64) {
    let from = last_look + tick;
    if last_look != 0 && now - from >= SLEPT_MS {
        asleep.push((from, now));
        asleep.retain(|(_, to)| now - to < SLEEP_KEPT_MS);
    }
}

/// Drops arming entries from days other than `today` (the `YYYY-MM-DD`
/// prefix of the day-minute key). An entry from an earlier day can never
/// match again - the engine arms per day - so it is garbage the moment
/// the day changes. Nothing to do while the day holds.
pub(super) fn prune_fired(fired: &mut HashMap<RuleId, String>, today: &str) {
    fired.retain(|_, minute| minute.split(' ').next().unwrap_or_default() == today);
}

/// `HH:MM` or a clear error - the schedule's own format.
pub(super) fn validate_time(time: Option<&str>) -> Result<String, SupervisorError> {
    let Some(time) = time else {
        return Err(SupervisorError::Conflict(
            "a schedule needs a time - HH:MM".into(),
        ));
    };
    if chrono::NaiveTime::parse_from_str(time, "%H:%M").is_ok() {
        Ok(time.to_string())
    } else {
        Err(SupervisorError::Conflict(
            "a schedule's time is HH:MM, local".into(),
        ))
    }
}

/// A time on chosen days of the week, as five cron fields, or a clear error.
/// Only what a rule's editor can show is taken: one time of day, and every
/// day, `1-5`, or a list of days with Sunday as 0.
pub(super) fn weekly_cron(cron: &str) -> Result<String, SupervisorError> {
    fn number(field: &str, max: u32) -> bool {
        field.len() <= 2
            && field.bytes().all(|b| b.is_ascii_digit())
            && field.parse::<u32>().is_ok_and(|n| n <= max)
    }
    fn on_days(field: &str) -> bool {
        field == "*"
            || field == "1-5"
            || field
                .split(',')
                .all(|day| matches!(day, "0" | "1" | "2" | "3" | "4" | "5" | "6"))
    }
    let fields: Vec<&str> = cron.split_whitespace().collect();
    match fields[..] {
        [minute, hour, "*", "*", days]
            if number(minute, 59) && number(hour, 23) && on_days(days) =>
        {
            Ok(fields.join(" "))
        }
        _ => Err(SupervisorError::Conflict(
            "a schedule on chosen days is a time and its days, such as 0 18 * * 1-5 for every \
             weekday at 18:00"
                .into(),
        )),
    }
}

/// One machine's console view: this machine carries its real inventory,
/// sessions, presence, and install rows; a waiting one carries the install
/// command for its OS (the enrollment token rides beside it).
pub(super) fn machine_view(
    s: &Store,
    harnesses: &[Harness],
    node_ready: bool,
    machine: &Machine,
    installing: &HashSet<String>,
) -> MachineView {
    let mut view = MachineView {
        machine: machine.clone(),
        harnesses: Vec::new(),
        sessions: Vec::new(),
        presence: Vec::new(),
        installable: Vec::new(),
        install_command: None,
    };
    if machine.this_machine {
        view.harnesses = harnesses.to_vec();
        view.sessions = s.sessions().into_iter().cloned().collect();
        view.presence = s.presence(&machine.id);
        let installed: Vec<String> = harnesses
            .iter()
            .filter(|h| h.available)
            .map(|h| h.id.clone())
            .collect();
        view.installable = crate::install::installable(&installed, node_ready);
        for spec in &mut view.installable {
            spec.installing = installing.contains(&spec.harness_id);
        }
    } else {
        view.install_command = Some(match machine.platform.as_str() {
            "windows" => "irm openremote.space/install.ps1 | iex".to_string(),
            _ => "curl -fsSL openremote.space/install | sh".to_string(),
        });
    }
    view
}

#[derive(Debug, Error)]
pub enum SupervisorError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("harness unavailable: {0}")]
    Harness(String),
    #[error("store: {0}")]
    Store(#[from] openremote_core::store::StoreError),
    #[error("{}", driver_words(.0))]
    Driver(#[from] openremote_harness::DriverError),
}

/// An App that could not start says so in whole sentences already.
fn driver_words(error: &openremote_harness::DriverError) -> String {
    match error {
        openremote_harness::DriverError::Start(why) => why.clone(),
        other => format!("driver: {other}"),
    }
}

pub enum DecisionReply {
    Choice(String),
    Question(openremote_core::model::QuestionReply),
}

/// How to turn a request down in its App's own words, when it has a way to.
/// `cancel` also ends the turn of the agent that asked, so it comes first.
pub(super) fn refusal(decision: &Decision) -> Option<DecisionReply> {
    if decision.harness_request["openremote_question_v2"] == true {
        return Some(DecisionReply::Question(
            openremote_core::model::QuestionReply::Skip,
        ));
    }
    ["cancel", "decline", "deny", "reject"]
        .into_iter()
        .find(|no| decision.options.iter().any(|option| option.id == *no))
        .map(|no| DecisionReply::Choice(no.into()))
}

/// The answer that allows a request this once, in its App's own words. None
/// for what is no permission: a question, a plan to agree to, or a page or a
/// form a tool server wants confirmed.
pub(super) fn one_time_yes(decision: &Decision) -> Option<String> {
    if decision.kind != openremote_core::DecisionKind::Approval
        || decision.tool_name.as_deref() == Some("ExitPlanMode")
    {
        return None;
    }
    // ACP Apps name their own ids and say what each one means.
    let by_kind = decision
        .harness_request
        .pointer("/params/options")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .find(|option| option["kind"] == "allow_once")
        .and_then(|option| option["optionId"].as_str())
        // Muse numbers its choices and says beside them what each allows.
        .or_else(|| openremote_muse::one_time_yes(&decision.harness_request));
    decision
        .options
        .iter()
        .find(|option| {
            by_kind == Some(option.id.as_str())
                || (matches!(option.id.as_str(), "allow" | "accept" | "once")
                    && option.label != "Continue")
        })
        .map(|option| option.id.clone())
}

impl DecisionReply {
    pub(super) fn for_decision(
        self,
        decision: &Decision,
    ) -> Result<(String, Option<openremote_core::model::QuestionReply>), SupervisorError> {
        let reply = match self {
            Self::Question(reply) => reply,
            Self::Choice(choice) => return Ok((choice, None)),
        };
        if decision.kind != openremote_core::DecisionKind::Question
            || decision.harness_request["openremote_question_v2"] != true
            || (matches!(reply, openremote_core::model::QuestionReply::Text { .. })
                && decision.harness_request["openremote_question_free_reply"] != true)
        {
            return Err(SupervisorError::Conflict(
                "This App does not accept that type of reply.".into(),
            ));
        }
        let choice = openremote_harness::question::encode(&reply).map_err(|_| {
            SupervisorError::Conflict("Write or select an answer before sending.".into())
        })?;
        Ok((choice, Some(reply)))
    }
}

/// What a webhook delivery did. Webhook senders are outside the
/// console's request_id contract, so a refused delivery answers 200
/// with `fired: false`, not an error status - an error status is what
/// sends a retrying sender around again, and the retry is exactly what
/// the refusal exists to stop.
pub enum WebhookFire {
    /// The delivery fired: the chat it opened.
    Fired(Box<Session>),
    /// The delivery was refused - a replay inside the dedup window, or
    /// the rule inside its cooldown. The string is the reason the
    /// answer carries back to the sender.
    Refused(&'static str),
}

/// A webhook delivery replays as a duplicate inside this window. Sender
/// retries come back in seconds (the daemon still busy on the first
/// delivery, the sender's patience already spent) and the body is the
/// only idempotency key an open route's caller brings. Past the window a
/// replay fires again, exactly as a machine that never saw the first
/// delivery would answer it - same reasoning as the receipt cap, whose
/// retries also come back within minutes, not years.
pub(super) const WEBHOOK_DEDUP_WINDOW: Duration = Duration::from_secs(5 * 60);

/// A rule fires at most this often, whatever the bodies. A storm of
/// deliveries - a sender's retry loop, a captured URL - cannot multiply
/// chats faster than one per interval, and a single legitimate delivery
/// never sees it: nothing fired the rule in the second before it. The
/// interval runs from a fire's end, so a fire that itself takes a while
/// has not burned its own cooldown while it ran.
pub(super) const WEBHOOK_COOLDOWN: Duration = Duration::from_secs(1);

/// A webhook rule's delivery memory: what fired recently. Refused
/// deliveries record nothing, so the maps grow only as fast as real
/// fires - at most one delivery per rule per cooldown - and prune with
/// the window on the next delivery anywhere.
#[derive(Default)]
pub(super) struct WebhookMemory {
    /// (rule, digest of the raw body) -> when it fired. The digest, not
    /// the body: a hook's payload is the sender's to define and can be
    /// arbitrarily large, and the map holds only 32 bytes of it.
    pub(super) deliveries: HashMap<(RuleId, [u8; 32]), Instant>,
    /// rule -> when it last fired (or started firing - the reservation
    /// that closes the in-flight window a concurrent replay would race
    /// through).
    pub(super) cooled: HashMap<RuleId, Instant>,
}

impl WebhookMemory {
    /// Entries older than their window are garbage: the window is the
    /// retention, and a replay past it is a new delivery.
    pub(super) fn prune(&mut self) {
        self.deliveries
            .retain(|_, fired| fired.elapsed() < WEBHOOK_DEDUP_WINDOW);
        self.cooled
            .retain(|_, fired| fired.elapsed() < WEBHOOK_COOLDOWN);
    }

    /// A deleted rule's memory goes with it - the deliveries it deduped
    /// and its cooldown slot belong to nothing.
    pub(super) fn forget_rule(&mut self, id: &RuleId) {
        self.cooled.remove(id);
        self.deliveries.retain(|(rule, _), _| rule != id);
    }
}

pub(super) struct SessionEntry {
    pub(super) driver: Arc<AsyncMutex<SessionDriver>>,
    pub(super) process: Arc<StdMutex<ProcessBinding>>,
    /// Serializes event sequences for this session across tasks.
    pub(super) order: Arc<AsyncMutex<()>>,
    pub(super) stopping: Arc<AtomicBool>,
    /// Told when a stop ends the App: whoever waits for its answer gives up.
    pub(super) leave: Arc<tokio::sync::Notify>,
    /// Held while a message is on its way to the App, so they keep order.
    pub(super) sending: Arc<AsyncMutex<()>>,
    /// Counts the sends called off, for the ones waiting their turn.
    pub(super) cancels: Arc<std::sync::atomic::AtomicU64>,
    /// Set while plugins' hooks hold a message; taking it cancels the send.
    pub(super) hooking: Arc<StdMutex<Option<oneshot::Sender<()>>>>,
    /// Fired by the pump when the stop it was told about completes.
    pub(super) done: Option<oneshot::Sender<Session>>,
}

pub(super) struct ProcessBinding {
    pub(super) generation: Uuid,
    pub(super) plan_generation: Option<Uuid>,
    /// Whether this process tells plugins of its tool calls.
    pub(super) tool_hook: bool,
    /// The process runs on a login that is over, and may never look for a
    /// new one: the next message starts another.
    pub(super) signed_out: bool,
    /// Whether this process is kept to the chat's folder.
    pub(super) folder_limited: bool,
    /// The process's way into the model gateway, closed when it goes.
    pub(super) grant: Option<openremote_gateway::server::Grant>,
    pub(super) permission: Option<String>,
    pub(super) pending_steers: Option<super::Steered>,
    /// The turn, and what its chat was last told about a model that does not
    /// answer.
    pub(super) retry_told: Option<(u64, String)>,
}

impl SessionEntry {
    pub(super) fn new(driver: SessionDriver, permission: Option<String>) -> Self {
        Self {
            driver: Arc::new(AsyncMutex::new(driver)),
            process: Arc::new(StdMutex::new(ProcessBinding {
                generation: Uuid::new_v4(),
                plan_generation: None,
                tool_hook: false,
                signed_out: false,
                folder_limited: false,
                grant: None,
                permission,
                pending_steers: None,
                retry_told: None,
            })),
            order: Arc::new(AsyncMutex::new(())),
            stopping: Arc::new(AtomicBool::new(false)),
            leave: Arc::default(),
            sending: Arc::new(AsyncMutex::new(())),
            cancels: Arc::default(),
            hooking: Arc::new(StdMutex::new(None)),
            done: None,
        }
    }
}

// ---- stop's drain window ----
//
// After the kill, the pump may still hold a backlog of the turn's tail -
// up to 256 buffered events, each an append_batch (a log write plus a
// state persist) under the order lock. A flat clock here is a race: too
// short and the fallback removes the entry while the tail is still
// applying, discarding tool results, the turn boundary, and the
// retire that rides it; too long and every stop of a print-mode harness
// between prompts (no process, nothing to drain) waits it out. So the
// wait ends on evidence, not on a guess: the pump answers when it
// drains (it applies StdoutClosed and settles), the transcript's seq
// advances while it is still applying, and only a transcript that has
// stopped advancing for this long is declared quiet.

/// One progress check per slice while waiting for the pump.
pub(super) const STOP_DRAIN_SLICE: Duration = Duration::from_millis(250);
/// No seq advance for this long means nothing is draining - settle here.
pub(super) const STOP_DRAIN_QUIET: Duration = Duration::from_millis(750);
/// The generous total bound: a draining pump gets at most this long.
pub(super) const STOP_DRAIN_BOUND: Duration = Duration::from_secs(10);
/// The fallback's wait for the order lock: a pump wedged mid-event holds
/// it, and the settle must not wedge behind it.
pub(super) const STOP_SETTLE_LOCK: Duration = Duration::from_secs(2);

// ---- the per-session stderr ring ----
//
// A harness that dies with its explanation on stderr ("No conversation
// found") used to leave that line only in the daemon's own log; the
// session recorded the generic fact. The ring keeps the harness's last
// words where the death can quote them.

/// Lines kept per session - enough tail to name the failure, little
/// enough that a chatty harness costs nothing.
pub(super) const STDERR_RING_LINES: usize = 8;
/// Lines spliced into the Failed reason - the last few, not the whole
/// ring; a reason is a sentence, not a log.
pub(super) const STDERR_REASON_LINES: usize = 4;
/// One line's bound on capture - a single runaway stderr line must not
/// ride into the session record whole.
pub(super) const STDERR_LINE_BOUND: usize = 300;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asked(kind: &str, tool: Option<&str>, request: Value, options: &[(&str, &str)]) -> Decision {
        let options: Vec<Value> = options
            .iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect();
        serde_json::from_value(json!({
            "id": DecisionId::new(), "session_id": SessionId::new(), "turn": 1,
            "kind": kind, "state": "pending", "harness_request": request,
            "tool_name": tool, "options": options, "created_at": 0
        }))
        .expect("a decision")
    }

    #[test]
    fn bypass_answers_permissions_and_nothing_else() {
        let yes = |kind, tool, request, options: &[(&str, &str)]| {
            one_time_yes(&asked(kind, tool, request, options))
        };
        let plain = [
            ("allow", "Allow"),
            ("allow_always", "Always allow"),
            ("deny", "Deny"),
        ];
        assert_eq!(
            yes("approval", Some("Bash"), json!({}), &plain).as_deref(),
            Some("allow")
        );
        // An ACP App says which of its own ids allows once.
        let acp = json!({ "params": { "options": [
            { "optionId": "p-1", "kind": "allow_always" },
            { "optionId": "p-2", "kind": "allow_once" },
            { "optionId": "p-3", "kind": "reject_once" }
        ] } });
        let named = [("p-1", "Always"), ("p-2", "Yes"), ("p-3", "No")];
        assert_eq!(
            yes("approval", Some("edit"), acp, &named).as_deref(),
            Some("p-2")
        );
        // The user answers these: a question, a plan, a server's page.
        assert_eq!(
            yes("question", Some("AskUserQuestion"), json!({}), &plain),
            None
        );
        assert_eq!(
            yes("approval", Some("ExitPlanMode"), json!({}), &plain),
            None
        );
        assert_eq!(
            yes(
                "approval",
                None,
                json!({}),
                &[("accept", "Continue"), ("decline", "Decline")]
            ),
            None
        );
        // Nothing here allows just once.
        assert_eq!(
            yes("approval", Some("Bash"), json!({}), &[("deny", "Deny")]),
            None
        );
    }
}
