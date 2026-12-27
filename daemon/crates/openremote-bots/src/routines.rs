//! Unified Routines, Outcome Goals, Proactive Checks, NL RoutineBox parser,
//! scheduler safety floors/fatigue, and Personal Chief of Staff orchestration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::events::{EventKind, RoutineEvent};
use crate::model::{BotError, now_ms};
use crate::store::write_atomic;

/// Hard minimum cadence between consecutive routine firings (15 minutes).
pub const MIN_ROUTINE_INTERVAL_MINS: i64 = 15;
/// Maximum simultaneously enabled routines per user.
pub const MAX_ENABLED_ROUTINES_PER_USER: usize = 20;
/// The most tool calls a run nobody watches may make. High enough that no
/// honest work meets it: it is there for a run that never ends.
pub const MAX_UNATTENDED_STEPS: u32 = 500;
/// Consecutive non-outage failures before a routine auto-disables itself.
pub const FATIGUE_FAILURE_LIMIT: u8 = 10;
/// Offline grace window (15 minutes). Missed firings older than this jump forward silently.
pub const MISSED_WINDOW_GRACE_MS: i64 = 15 * 60 * 1000;
/// Maximum covered Bots swept per Chief of Staff pass.
pub const MAX_CHIEF_BOTS_PER_SWEEP: usize = 8;
/// Default unacknowledged proactive items before auto-pausing proactivity on a Bot.
pub const PROACTIVITY_AUTO_PAUSE_IGNORED: usize = 10;
/// Default retention for Chief of Staff closed items (30 days in ms).
pub const CHIEF_CLOSED_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Said of a goal that waited for an event before RMA could start it.
const OPEN_TO_FINISH: &str = "Open it and pick what starts it.";
/// Said of a check the owner has not looked at for a long time.
const UNREAD: &str = "Paused itself: its last finds went unread";

const ROUTINES_STATE_FILE: &str = "routines-state.json";
const CHECKIN_LEARNED_FILE: &str = "CHECKIN_LEARNED.md";

/// How far ahead the next date of a schedule is looked for: past the eight
/// years that can lie between two 29ths of February.
const SEARCH_DAYS: usize = 8 * 366 + 1;

/// The bot sets the time itself (`CronSchedule::for_bot`).
pub const AUTO_SCHEDULE: &str = "@auto";

/// The time zone of this computer.
pub fn local_zone() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| name.parse().ok())
        .unwrap_or(Tz::UTC)
}

/// The zone a routine names, or this computer's when it names none that is
/// known.
pub fn zone_named(name: &str) -> Tz {
    name.trim().parse().unwrap_or_else(|_| local_zone())
}

/// The moment the clocks of a zone show this time. Where they skip it, the
/// first moment after the gap; where they show it twice, the first of them.
fn moment_of(local: NaiveDateTime, zone: Tz) -> i64 {
    let mut at = local;
    // The longest gap there has been is a day.
    for _ in 0..=24 * 4 {
        if let Some(moment) = zone.from_local_datetime(&at).earliest() {
            return moment.timestamp_millis();
        }
        at += Duration::minutes(15);
    }
    zone.from_utc_datetime(&local).timestamp_millis()
}

/// Errors produced by routine validation and scheduling operations.
#[derive(Debug, Error)]
pub enum RoutineError {
    #[error("invalid cron schedule '{0}': {1}")]
    InvalidCron(String, String),
    #[error(
        "schedule '{0}' fires every {1} minute(s), below the {MIN_ROUTINE_INTERVAL_MINS}-minute minimum cadence"
    )]
    BelowMinInterval(String, i64),
    #[error(
        "user '{0}' already has {MAX_ENABLED_ROUTINES_PER_USER} enabled routines; pause one before enabling another"
    )]
    EnabledCapReached(String),
    #[error("goal cannot be both ends_when_met and recurring")]
    ConflictingGoalMode,
    #[error("routine item not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("bot store error: {0}")]
    Bot(#[from] BotError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Parsed 5-field cron schedule (`minute hour day_of_month month day_of_week`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CronSchedule {
    pub raw: String,
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    days: BTreeSet<u32>,
    months: BTreeSet<u32>,
    weekdays: BTreeSet<u32>,
    dom_wildcard: bool,
    dow_wildcard: bool,
}

impl CronSchedule {
    /// Parses a standard 5-field cron expression or `@hourly`/`@daily`/`@weekly`/`@monthly` alias.
    pub fn parse(expr: &str) -> Result<Self, RoutineError> {
        let trimmed = expr.trim();
        let expanded = match trimmed.to_ascii_lowercase().as_str() {
            "@hourly" => "0 * * * *",
            "@daily" | "@midnight" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            _ => trimmed,
        };
        let parts: Vec<&str> = expanded.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(RoutineError::InvalidCron(
                expr.to_string(),
                "expected 5 fields (minute hour day month weekday)".to_string(),
            ));
        }

        let minutes = parse_field(parts[0], 0, 59, expr)?;
        let hours = parse_field(parts[1], 0, 23, expr)?;
        let dom_wildcard = parts[2] == "*";
        let days = parse_field(parts[2], 1, 31, expr)?;
        let months = parse_field(parts[3], 1, 12, expr)?;
        let dow_wildcard = parts[4] == "*";
        let mut weekdays = parse_field(parts[4], 0, 7, expr)?;
        if weekdays.remove(&7) {
            weekdays.insert(0);
        }

        Ok(Self {
            raw: expanded.to_string(),
            minutes,
            hours,
            days,
            months,
            weekdays,
            dom_wildcard,
            dow_wildcard,
        })
    }

    /// The next firing strictly after `after_ms`, on a UTC clock.
    pub fn next_fire_after_ms(&self, after_ms: i64) -> Option<i64> {
        self.next_fire_in(after_ms, Tz::UTC)
    }

    /// The next firing strictly after `after_ms`, on the clocks of `zone`.
    /// None for a date that never comes, such as 30 February.
    pub fn next_fire_in(&self, after_ms: i64, zone: Tz) -> Option<i64> {
        let after = Utc.timestamp_millis_opt(after_ms).single()?;
        let mut day = after.with_timezone(&zone).date_naive();
        for _ in 0..=SEARCH_DAYS {
            if self.is_on(day) {
                for hour in &self.hours {
                    for minute in &self.minutes {
                        let at = moment_of(day.and_hms_opt(*hour, *minute, 0)?, zone);
                        if at > after_ms {
                            return Some(at);
                        }
                    }
                }
            }
            day = day.succ_opt()?;
        }
        None
    }

    fn is_on(&self, day: NaiveDate) -> bool {
        let dom_ok = self.days.contains(&day.day());
        let dow_ok = self
            .weekdays
            .contains(&day.weekday().num_days_from_sunday());
        self.months.contains(&day.month())
            && match (self.dom_wildcard, self.dow_wildcard) {
                (true, true) => true,
                (false, true) => dom_ok,
                (true, false) => dow_ok,
                (false, false) => dom_ok || dow_ok,
            }
    }

    /// The schedule of one of a bot's own jobs. For `@auto` that is a time of
    /// day at which a computer is likely to be on, another one for every bot,
    /// so they do not all start together.
    pub fn for_bot(expr: &str, bot_id: &str, job: BotJob) -> Result<Self, RoutineError> {
        if !expr.trim().eq_ignore_ascii_case(AUTO_SCHEDULE) {
            let schedule = Self::parse(expr)?;
            schedule.validate_min_cadence()?;
            return Ok(schedule);
        }
        let spread = bot_id
            .bytes()
            .fold(7u32, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into()))
            % 120;
        let first = match job {
            BotJob::LookAround => 9,
            BotJob::MemoryUpkeep => 12,
        };
        Self::parse(&format!("{} {} * * *", spread % 60, first + spread / 60))
    }

    /// Computes the minimum gap in minutes between consecutive occurrences over a 28-day window.
    pub fn min_interval_minutes(&self) -> Option<i64> {
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single()?;
        let end_ms = (start + Duration::days(28)).timestamp_millis();
        let mut prev = self.next_fire_after_ms(start.timestamp_millis())?;
        let mut min_gap: Option<i64> = None;
        let mut samples = 0usize;
        while samples < 4_000 {
            let Some(next) = self.next_fire_after_ms(prev) else {
                break;
            };
            if next > end_ms && min_gap.is_some() {
                break;
            }
            let gap_mins = (next - prev) / 60_000;
            min_gap = Some(match min_gap {
                Some(cur) => cur.min(gap_mins),
                None => gap_mins,
            });
            if gap_mins < MIN_ROUTINE_INTERVAL_MINS {
                return min_gap;
            }
            prev = next;
            samples += 1;
        }
        min_gap
    }

    /// Validates that this schedule respects the 15-minute minimum cadence
    /// floor, and that its date ever comes.
    pub fn validate_min_cadence(&self) -> Result<(), RoutineError> {
        if self.next_fire_after_ms(now_ms()).is_none() {
            return Err(self.never());
        }
        if let Some(min_mins) = self.min_interval_minutes() {
            if min_mins < MIN_ROUTINE_INTERVAL_MINS {
                return Err(RoutineError::BelowMinInterval(self.raw.clone(), min_mins));
            }
        }
        Ok(())
    }

    fn never(&self) -> RoutineError {
        RoutineError::InvalidCron(self.raw.clone(), "that date never comes".to_string())
    }
}

/// The jobs a bot has a schedule of its own for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BotJob {
    LookAround,
    MemoryUpkeep,
}

fn parse_field(
    raw: &str,
    min: u32,
    max: u32,
    full_expr: &str,
) -> Result<BTreeSet<u32>, RoutineError> {
    let mut set = BTreeSet::new();
    for segment in raw.split(',') {
        let seg = segment.trim();
        if seg.is_empty() {
            return Err(RoutineError::InvalidCron(
                full_expr.to_string(),
                format!("empty segment in '{raw}'"),
            ));
        }
        let (range_part, step) = if let Some((l, r)) = seg.split_once('/') {
            let s: u32 = r.parse().map_err(|_| {
                RoutineError::InvalidCron(full_expr.to_string(), format!("bad step '{r}'"))
            })?;
            if s == 0 {
                return Err(RoutineError::InvalidCron(
                    full_expr.to_string(),
                    "step cannot be 0".to_string(),
                ));
            }
            (l, s)
        } else {
            (seg, 1)
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sa: u32 = a.parse().map_err(|_| {
                RoutineError::InvalidCron(full_expr.to_string(), format!("bad bound '{a}'"))
            })?;
            let sb: u32 = b.parse().map_err(|_| {
                RoutineError::InvalidCron(full_expr.to_string(), format!("bad bound '{b}'"))
            })?;
            if sa < min || sb > max || sa > sb {
                return Err(RoutineError::InvalidCron(
                    full_expr.to_string(),
                    format!("range {sa}-{sb} out of {min}..={max}"),
                ));
            }
            (sa, sb)
        } else {
            let v: u32 = range_part.parse().map_err(|_| {
                RoutineError::InvalidCron(
                    full_expr.to_string(),
                    format!("bad value '{range_part}'"),
                )
            })?;
            if v < min || v > max {
                return Err(RoutineError::InvalidCron(
                    full_expr.to_string(),
                    format!("value {v} out of {min}..={max}"),
                ));
            }
            if step > 1 { (v, max) } else { (v, v) }
        };

        let mut v = start;
        while v <= end {
            set.insert(v);
            v = v.saturating_add(step);
        }
    }
    if set.is_empty() {
        return Err(RoutineError::InvalidCron(
            full_expr.to_string(),
            format!("field '{raw}' matched no values"),
        ));
    }
    Ok(set)
}

/// Priority status band for sorting rows on the unified Routines view.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineBand {
    Running = 1,
    Warning = 2,
    ScheduledOn = 3,
    EventOrManual = 4,
    OffOrDone = 5,
}

/// Outcome of one routine or unattended run.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    Succeeded,
    StoppedMaxSteps,
    StoppedLoop,
    Failed,
    SkippedOutage,
    /// Someone stopped it.
    Stopped,
}

/// Alert guidance returned by the 10-failure fatigue rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FatigueAlert {
    None,
    FirstFailure,
    AutoPausedAtLimit,
    OutageNotice,
}

/// Recorded execution history entry for a Routine.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RoutineRunRecord {
    pub id: String,
    pub routine_id: String,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub steps: u32,
    pub outcome: RunOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Scheduled Routine bound to a Bot and target conversation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub bot_id: String,
    pub owner_id: String,
    pub name: String,
    pub instruction: String,
    pub cron_5: String,
    #[serde(default = "default_utc_tz")]
    pub timezone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_id: Option<String>,
    #[serde(default)]
    pub linked_goal_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub running: bool,
    pub next_fire_at_ms: i64,
    #[serde(default)]
    pub consecutive_failures: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_status: Option<RunOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// What starts it in place of the clock. `cron_5` is empty then and
    /// `next_fire_at_ms` never comes, so an older RMA leaves it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<RoutineEvent>,
    /// Why it is off, when RMA turned it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_ms: i64,
}

fn default_utc_tz() -> String {
    "UTC".to_string()
}

fn default_true() -> bool {
    true
}

impl Routine {
    /// Computes the priority status band for UI display.
    pub fn band(&self) -> RoutineBand {
        if self.running {
            RoutineBand::Running
        } else if matches!(
            self.last_run_status,
            Some(RunOutcome::Failed | RunOutcome::StoppedMaxSteps | RunOutcome::StoppedLoop)
        ) {
            RoutineBand::Warning
        } else if !self.enabled {
            RoutineBand::OffOrDone
        } else if self.event.is_some() {
            RoutineBand::EventOrManual
        } else {
            RoutineBand::ScheduledOn
        }
    }

    /// Whether this is on and does and waits for what `before` did.
    fn is_still(&self, before: &Self) -> bool {
        self.enabled
            && self.id == before.id
            && self.bot_id == before.bot_id
            && self.instruction == before.instruction
            && self.target_session_id == before.target_session_id
            && self.cron_5 == before.cron_5
            && self.timezone == before.timezone
            && self.event == before.event
    }

    /// When this fires next after `after_ms`, on the clocks of its zone. What
    /// an event starts never does.
    fn next_after(&self, after_ms: i64) -> Result<i64, RoutineError> {
        if self.event.is_some() {
            return Ok(i64::MAX);
        }
        if self.cron_5.trim().is_empty() {
            // An older RMA saved it and dropped the event.
            return Err(RoutineError::InvalidInput(OPEN_TO_FINISH.to_string()));
        }
        let schedule = CronSchedule::parse(&self.cron_5)?;
        schedule
            .next_fire_in(after_ms, zone_named(&self.timezone))
            .ok_or_else(|| schedule.never())
    }

    /// Evaluates whether a missed window should fire once (within 15-min grace)
    /// or skip forward to the next future occurrence.
    pub fn drain_missed_window(&mut self, now_ms_val: i64) -> Result<bool, RoutineError> {
        if !self.enabled || self.next_fire_at_ms > now_ms_val {
            return Ok(false);
        }
        let next = self.next_after(now_ms_val)?;
        let overdue = now_ms_val.saturating_sub(self.next_fire_at_ms);
        self.next_fire_at_ms = next;
        Ok(overdue <= MISSED_WINDOW_GRACE_MS)
    }
}

/// Lifecycle state of an Outcome Goal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    #[default]
    Active,
    Paused,
    Completed,
}

/// Event trigger attached to an Outcome Goal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GoalTrigger {
    pub id: String,
    pub source: String, // e.g. "github", "linear", "webhook"
    pub event: String,  // e.g. "pull_request.opened"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Progress update recorded against a Goal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GoalProgressEntry {
    pub timestamp_ms: i64,
    pub note: String,
}

/// Outcome-driven Goal (`ends_when_met` vs `recurring`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub id: String,
    pub bot_id: String,
    pub owner_id: String,
    pub title: String,
    pub instruction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_criteria: Option<String>,
    #[serde(default)]
    pub ends_when_met: bool,
    #[serde(default)]
    pub recurring: bool,
    #[serde(default)]
    pub status: GoalStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_session_id: Option<String>,
    #[serde(default)]
    pub progress_notes: Vec<GoalProgressEntry>,
    /// Events it was to wait for. Nothing ever started one: a routine with an
    /// `event` takes its place once the owner has said which.
    #[serde(default)]
    pub triggers: Vec<GoalTrigger>,
    pub created_at_ms: i64,
}

impl Goal {
    /// It waits for something RMA cannot start it for as it is.
    fn needs_an_event(&self) -> bool {
        !self.triggers.is_empty() && self.status != GoalStatus::Completed
    }

    fn may_go_on(&self) -> Result<(), RoutineError> {
        match self.needs_an_event() {
            true => Err(RoutineError::InvalidInput(OPEN_TO_FINISH.to_string())),
            false => Ok(()),
        }
    }

    pub fn band(&self) -> RoutineBand {
        match self.status {
            GoalStatus::Active => RoutineBand::EventOrManual,
            GoalStatus::Paused | GoalStatus::Completed => RoutineBand::OffOrDone,
        }
    }
}

/// Allowed cadences for read-only Proactive Checks (`check-ins`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckInCadence {
    EveryHour,
    Every4Hours,
    TwiceDaily,
    OnceDaily,
    ChiefOfStaffSchedule,
}

impl CheckInCadence {
    pub fn interval_ms(self) -> i64 {
        match self {
            Self::EveryHour => 60 * 60 * 1000,
            Self::Every4Hours => 4 * 60 * 60 * 1000,
            Self::TwiceDaily => 12 * 60 * 60 * 1000,
            Self::OnceDaily | Self::ChiefOfStaffSchedule => 24 * 60 * 60 * 1000,
        }
    }
}

/// Read-only proactive check configuration.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckIn {
    pub id: String,
    pub bot_id: String,
    pub owner_id: String,
    pub subject: String,
    pub instruction: String,
    pub cadence: CheckInCadence,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub auto_paused: bool,
    pub next_fire_at_ms: i64,
    pub created_at_ms: i64,
}

/// User feedback on a proactive finding.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckInFeedback {
    Useful,
    NotUseful,
}

/// Finding raised by a read-only proactive check or Chief of Staff sweep.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckInItem {
    pub id: String,
    pub bot_id: String,
    pub check_in_id: Option<String>,
    pub owner_id: String,
    pub title: String,
    pub summary: String,
    pub status: String, // "open" | "started" | "dismissed"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<CheckInFeedback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_session_id: Option<String>,
    pub created_at_ms: i64,
}

/// Unified 4-part projection row returned by `GET /routines`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MergedRoutineRow {
    pub id: String,
    pub kind: String, // "routine" | "goal" | "check_in"
    pub bot_id: String,
    pub name: String,
    pub what: String,
    pub starts: String,
    pub does: String, // "Act for you" | "Only tell you"
    pub until: Option<String>,
    pub band: RoutineBand,
    pub enabled: bool,
    pub next_fire_at_ms: Option<i64>,
    pub last_error: Option<String>,
    /// What starts it. On a goal: what its old event surely meant, for the
    /// owner to confirm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<RoutineEvent>,
    /// Why RMA turned it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What to change about a routine, goal, or proactive check. A field left as
/// `None` stays as it is; one that this kind of row does not have is refused.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RoutineEdit {
    pub name: Option<String>,
    pub instruction: Option<String>,
    /// Routines only.
    pub cron_5: Option<String>,
    /// Routines only.
    pub timezone: Option<String>,
    /// Proactive checks only.
    pub cadence: Option<CheckInCadence>,
    /// Goals only. `Some(None)` makes the goal repeat without an end.
    pub success_criteria: Option<Option<String>>,
    /// Goals only: the source and event that replace its triggers.
    pub trigger: Option<(String, String)>,
    /// Routines only: an event in place of the clock. A new `cron_5` puts the
    /// clock back.
    pub event: Option<RoutineEvent>,
    pub enabled: Option<bool>,
}

/// An event routine to make.
#[derive(Clone, Debug)]
pub struct NewEventRoutine {
    pub bot_id: String,
    pub owner_id: String,
    pub name: String,
    pub instruction: String,
    pub event: RoutineEvent,
    pub enabled: bool,
    /// The routine, goal or check it takes the place of. That one goes.
    pub replaces: Option<String>,
}

/// `None` when the edit leaves this text alone, an error when it empties it.
fn edited_text(value: Option<&String>, field: &str) -> Result<Option<String>, RoutineError> {
    match value.map(|text| text.trim()) {
        None => Ok(None),
        Some("") => Err(RoutineError::InvalidInput(format!("{field} is empty"))),
        Some(text) => Ok(Some(text.to_string())),
    }
}

/// Draft produced by zero-write `POST /routines/read`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RoutineDraft {
    pub bot_id: Option<String>,
    pub name: String,
    pub what: String,
    pub does: String,   // "act" | "only_tell"
    pub starts: String, // "schedule" | "event" | "once"
    pub cron_5: Option<String>,
    pub timezone: String,
    pub done_when: Option<String>,
    pub how_often: Option<CheckInCadence>,
    /// The event the sentence names, when it starts on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EventKind>,
}

/// Tagged response from zero-write `POST /routines/read`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RoutineReadOutcome {
    Ready {
        draft: RoutineDraft,
    },
    NeedsMore {
        missing: String,
        draft: RoutineDraft,
    },
    Refused {
        detail: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fix: Option<String>,
    },
    NotRoutine {
        detail: String,
    },
}

/// Deterministic zero-write natural-language parser for the Routine Box (`POST /routines/read`).
pub fn parse_routine_sentence(
    sentence: &str,
    explicit_bot_id: Option<&str>,
    timezone: &str,
    bot_apps: &[String],
    existing_check_in_subjects: &[String],
) -> RoutineReadOutcome {
    let trimmed = sentence.trim();
    if trimmed.is_empty() || trimmed.len() > 2000 {
        return RoutineReadOutcome::NotRoutine {
            detail: "Couldn't read that as a routine.".to_string(),
        };
    }
    let lower = trimmed.to_ascii_lowercase();

    // Refuse sub-15-minute intervals explicitly without rounding.
    if let Some(mins) = extract_every_n_minutes(&lower) {
        if mins < MIN_ROUTINE_INTERVAL_MINS {
            return RoutineReadOutcome::Refused {
                detail: format!(
                    "Routines cannot run every {mins} minute(s); minimum cadence is every {MIN_ROUTINE_INTERVAL_MINS} minutes."
                ),
                fix: None,
            };
        }
    }

    let named = EventKind::named_in(trimmed);
    // "When a check fails, let me know", and "let me know when a check fails".
    let on_event = lower.starts_with("when ")
        || lower.contains("whenever ")
        || (lower.contains("on new ") && infer_cron_from_nl(&lower).is_none())
        || (named.is_some() && (lower.contains(" me when ") || lower.contains(" me know when ")));

    let only_tell = lower.contains("only tell")
        || lower.contains("let me know")
        || lower.contains("watch ")
        || lower.contains("check in")
        || lower.contains("notify me")
        || lower.contains("alert me")
        || (on_event && lower.contains("tell me"));

    // Refuse proactive checks watching public web URLs.
    if only_tell && (lower.contains("http://") || lower.contains("https://")) {
        return RoutineReadOutcome::Refused {
            detail:
                "Proactive checks inspect connected read-only Apps, not arbitrary public web URLs."
                    .to_string(),
            fix: None,
        };
    }

    // Refuse one-shot future timestamps like "tomorrow at 9am".
    if lower.contains("tomorrow at") || lower.contains("next friday at") {
        return RoutineReadOutcome::Refused {
            detail:
                "One-shot future timestamps cannot be expressed as a repeating 5-field routine."
                    .to_string(),
            fix: None,
        };
    }

    // Check if an explicit SaaS App is named that this Bot does not hold.
    for app in ["linear", "gmail", "slack", "notion", "github", "sheets"] {
        if lower.contains(app) && !bot_apps.is_empty() {
            let has_app = bot_apps.iter().any(|a| a.eq_ignore_ascii_case(app));
            // RMA asks GitHub for its events itself.
            let asked = app == "github" && on_event;
            if !has_app && !asked {
                return RoutineReadOutcome::Refused {
                    detail: format!("This Bot does not currently have access to {app}."),
                    fix: Some("connect_app".to_string()),
                };
            }
        }
    }

    // Extract optional @bot mention if not explicitly passed.
    let bot_id = explicit_bot_id.map(str::to_string).or_else(|| {
        trimmed
            .split_whitespace()
            .find(|w| w.starts_with('@') && w.len() > 1)
            .map(|w| {
                w.trim_start_matches('@')
                    .trim_end_matches([',', ':', '.'])
                    .to_ascii_lowercase()
            })
    });

    // Determine name cleanly.
    let name: String = trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(56)
        .collect::<String>()
        .trim()
        .to_string();

    if only_tell && !on_event {
        // Check duplicate proactive subject.
        if existing_check_in_subjects
            .iter()
            .any(|s| lower.contains(&s.to_ascii_lowercase()) && !s.trim().is_empty())
        {
            return RoutineReadOutcome::Refused {
                detail: "This Bot is already watching that proactive check subject.".to_string(),
                fix: None,
            };
        }
        // Check-in cadences strictly in {1h, 4h, 12h, 24h}.
        let cadence = if lower.contains("every hour") || lower.contains("hourly") {
            Some(CheckInCadence::EveryHour)
        } else if lower.contains("every 4 hours") || lower.contains("every four hours") {
            Some(CheckInCadence::Every4Hours)
        } else if lower.contains("twice a day") || lower.contains("every 12 hours") {
            Some(CheckInCadence::TwiceDaily)
        } else if lower.contains("once a day")
            || lower.contains("every day")
            || lower.contains("daily")
            || lower.contains("every morning")
        {
            Some(CheckInCadence::OnceDaily)
        } else if lower.contains("every 2 hours")
            || lower.contains("every 3 hours")
            || lower.contains("every 30 minutes")
        {
            return RoutineReadOutcome::Refused {
                detail: "Proactive checks support Every hour, Every 4 hours, Twice a day, or Once a day.".to_string(),
                fix: None,
            };
        } else {
            None
        };

        let draft = RoutineDraft {
            bot_id,
            name,
            what: trimmed.to_string(),
            does: "only_tell".to_string(),
            starts: "schedule".to_string(),
            cron_5: None,
            timezone: timezone.to_string(),
            done_when: None,
            how_often: cadence,
            event: None,
        };
        return match cadence {
            Some(_) => RoutineReadOutcome::Ready { draft },
            None => RoutineReadOutcome::NeedsMore {
                missing: "time".to_string(),
                draft,
            },
        };
    }

    // Event-driven triggers.
    if on_event {
        let draft = RoutineDraft {
            bot_id,
            name,
            what: trimmed.to_string(),
            does: if only_tell { "only_tell" } else { "act" }.to_string(),
            starts: "event".to_string(),
            cron_5: None,
            timezone: timezone.to_string(),
            done_when: extract_until(&lower),
            how_often: None,
            event: named,
        };
        return match named {
            Some(_) => RoutineReadOutcome::Ready { draft },
            None => RoutineReadOutcome::NeedsMore {
                missing: "event".to_string(),
                draft,
            },
        };
    }

    // Scheduled routines.
    let cron_5 = infer_cron_from_nl(&lower);
    let done_when = extract_until(&lower);
    let looks_like_routine = cron_5.is_some()
        || lower.contains("every ")
        || lower.contains("weekdays")
        || lower.contains("daily")
        || lower.contains("weekly")
        || lower.contains("hourly")
        || done_when.is_some();

    if !looks_like_routine {
        return RoutineReadOutcome::NotRoutine {
            detail: "Couldn't read that as a routine.".to_string(),
        };
    }

    let draft = RoutineDraft {
        bot_id,
        name,
        what: trimmed.to_string(),
        does: "act".to_string(),
        starts: "schedule".to_string(),
        cron_5: cron_5.clone(),
        timezone: timezone.to_string(),
        done_when,
        how_often: None,
        event: None,
    };

    match cron_5 {
        Some(expr) => match CronSchedule::parse(&expr).and_then(|s| {
            s.validate_min_cadence()?;
            Ok(())
        }) {
            Ok(()) => RoutineReadOutcome::Ready { draft },
            Err(err) => RoutineReadOutcome::Refused {
                detail: err.to_string(),
                fix: None,
            },
        },
        None => RoutineReadOutcome::NeedsMore {
            missing: "time".to_string(),
            draft,
        },
    }
}

fn extract_every_n_minutes(lower: &str) -> Option<i64> {
    let idx = lower.find("every ")?;
    let rest = &lower[idx + 6..];
    let mut parts = rest.split_whitespace();
    let num_str = parts.next()?;
    if num_str == "minute" {
        return Some(1);
    }
    let num: i64 = num_str.parse().ok()?;
    let unit = parts.next()?;
    if unit.starts_with("min") {
        Some(num)
    } else {
        None
    }
}

fn extract_until(lower: &str) -> Option<String> {
    let idx = lower.find("until ")?;
    let rest = lower[idx + 6..].trim().trim_end_matches('.');
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

fn infer_cron_from_nl(lower: &str) -> Option<String> {
    if let Some(mins) = extract_every_n_minutes(lower) {
        if (MIN_ROUTINE_INTERVAL_MINS..60).contains(&mins) {
            return Some(format!("*/{mins} * * * *"));
        }
    }
    if lower.contains("hourly") || lower.contains("every hour") {
        return Some("0 * * * *".to_string());
    }
    let (hour, min) = extract_clock_time(lower).unwrap_or((9, 0));
    if lower.contains("weekday") || lower.contains("monday to friday") {
        return Some(format!("{min} {hour} * * 1-5"));
    }
    if lower.contains("every monday") || lower.contains("mondays") {
        return Some(format!("{min} {hour} * * 1"));
    }
    if lower.contains("every friday") || lower.contains("fridays") {
        return Some(format!("{min} {hour} * * 5"));
    }
    if lower.contains("daily") || lower.contains("every day") || lower.contains("every morning") {
        return Some(format!("{min} {hour} * * *"));
    }
    if lower.contains("weekly") || lower.contains("every week") {
        return Some(format!("{min} {hour} * * 1"));
    }
    None
}

fn extract_clock_time(lower: &str) -> Option<(u32, u32)> {
    for tok in lower.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        if let Some((h_str, m_str)) = clean.split_once(':') {
            let is_pm = m_str.ends_with("pm");
            let is_am = m_str.ends_with("am");
            let m_digits = m_str.trim_end_matches("am").trim_end_matches("pm");
            if let (Ok(mut h), Ok(m)) = (h_str.parse::<u32>(), m_digits.parse::<u32>()) {
                if is_pm && h < 12 {
                    h += 12;
                } else if is_am && h == 12 {
                    h = 0;
                }
                if h <= 23 && m <= 59 {
                    return Some((h, m));
                }
            }
        } else if clean.ends_with("am") || clean.ends_with("pm") {
            let is_pm = clean.ends_with("pm");
            let digits = clean.trim_end_matches("am").trim_end_matches("pm");
            if let Ok(mut h) = digits.parse::<u32>() {
                if (1..=12).contains(&h) {
                    if is_pm && h < 12 {
                        h += 12;
                    } else if !is_pm && h == 12 {
                        h = 0;
                    }
                    return Some((h, 0));
                }
            }
        }
    }
    None
}

/// How a Bot reports proactive findings when Chief of Staff is enabled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageMode {
    #[default]
    ReportToChief,
    ReachDirectly,
    Excluded,
}

/// Versioned Chief of Staff triage instruction snapshot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InstructionVersion {
    pub version: u32,
    pub content: String,
    pub saved_at_ms: i64,
}

/// Disposition recorded for each candidate evaluated during a Chief of Staff sweep.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChiefItemDisposition {
    Raised,
    HeldBack,
}

/// 30-day audit entry for items triaged by Chief of Staff.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChiefClosedItem {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub reason: String,
    pub disposition: ChiefItemDisposition,
    pub recorded_at_ms: i64,
}

/// Personal Chief of Staff aggregator configuration.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChiefOfStaffConfig {
    pub enabled: bool,
    pub bot_id: String,
    pub cadence: CheckInCadence,
    pub coverage: BTreeMap<String, CoverageMode>,
    pub instructions: String,
    pub instructions_history: Vec<InstructionVersion>,
    pub sweep_cursor: usize,
    pub closed_items: Vec<ChiefClosedItem>,
    /// When the next sweep is due. 0 in a file from before sweeps ran by
    /// themselves.
    #[serde(default)]
    pub next_sweep_at_ms: i64,
}

impl Default for ChiefOfStaffConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_id: "chief-of-staff".to_string(),
            cadence: CheckInCadence::Every4Hours,
            coverage: BTreeMap::new(),
            instructions: DEFAULT_CHIEF_INSTRUCTIONS.to_string(),
            instructions_history: Vec::new(),
            sweep_cursor: 0,
            closed_items: Vec::new(),
            next_sweep_at_ms: 0,
        }
    }
}

pub const DEFAULT_CHIEF_INSTRUCTIONS: &str = "Sweep covered Bots in read-only mode. Raise only urgent blockers, security alerts, failed releases, or decisions waiting on the user. Hold back routine chatter and duplicate updates.";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct RoutinesStateFile {
    #[serde(default)]
    routines: Vec<Routine>,
    #[serde(default)]
    runs: Vec<RoutineRunRecord>,
    #[serde(default)]
    goals: Vec<Goal>,
    #[serde(default)]
    check_ins: Vec<CheckIn>,
    #[serde(default)]
    check_in_items: Vec<CheckInItem>,
    #[serde(default)]
    chief_of_staff: ChiefOfStaffConfig,
}

/// File-first atomic store for Routines, Goals, CheckIns, and Chief of Staff.
#[derive(Clone, Debug)]
pub struct RoutinesStore {
    data_dir: PathBuf,
    path: PathBuf,
    /// Held from reading the file to writing it: the scheduler, the routes and
    /// the bots' tools all change it.
    lock: Arc<Mutex<()>>,
}

fn remove_row(state: &mut RoutinesStateFile, id: &str) -> bool {
    let count = |s: &RoutinesStateFile| s.routines.len() + s.goals.len() + s.check_ins.len();
    let before = count(state);
    state.routines.retain(|r| r.id != id);
    state.goals.retain(|g| g.id != id);
    state.check_ins.retain(|c| c.id != id);
    for r in &mut state.routines {
        r.linked_goal_ids.retain(|goal| goal != id);
        if r.goal_id.as_deref() == Some(id) {
            r.goal_id = None;
        }
    }
    count(state) != before
}

fn room_for_one(state: &RoutinesStateFile, owner: &str) -> Result<(), RoutineError> {
    let of_owner = |r: &&Routine| r.owner_id == owner && r.enabled;
    match state.routines.iter().filter(of_owner).count() < MAX_ENABLED_ROUTINES_PER_USER {
        true => Ok(()),
        false => Err(RoutineError::EnabledCapReached(owner.to_string())),
    }
}

/// What `collect_due` found.
#[derive(Debug, Default)]
pub struct DueRoutines {
    pub due: Vec<Routine>,
    /// Their time passed while nothing could run them.
    pub missed: Vec<Routine>,
}

impl RoutinesStore {
    pub fn in_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        let dir = data_dir.into();
        let path = dir.join(ROUTINES_STATE_FILE);
        Self {
            data_dir: dir,
            path,
            lock: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self) -> Result<RoutinesStateFile, RoutineError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(RoutinesStateFile::default())
            }
            Err(err) => Err(RoutineError::Io(err)),
        }
    }

    fn save(&self, state: &RoutinesStateFile) -> Result<(), RoutineError> {
        let mut encoded = serde_json::to_string_pretty(state)?;
        encoded.push('\n');
        write_atomic(&self.path, encoded.as_bytes())?;
        Ok(())
    }

    pub fn list_routines(&self) -> Result<Vec<Routine>, RoutineError> {
        Ok(self.load()?.routines)
    }

    pub fn list_merged(&self) -> Result<Vec<MergedRoutineRow>, RoutineError> {
        let state = self.load()?;
        let mut rows = Vec::new();
        for r in &state.routines {
            let until = r.goal_id.as_ref().and_then(|gid| {
                state
                    .goals
                    .iter()
                    .find(|g| &g.id == gid)
                    .and_then(|g| g.success_criteria.clone())
            });
            rows.push(MergedRoutineRow {
                id: r.id.clone(),
                kind: "routine".to_string(),
                bot_id: r.bot_id.clone(),
                name: r.name.clone(),
                what: r.instruction.clone(),
                starts: match &r.event {
                    Some(event) => event.words(),
                    None => format!("{} ({})", r.cron_5, r.timezone),
                },
                does: match &r.event {
                    Some(event) if event.only_tells => "Only tell you",
                    _ => "Act for you",
                }
                .to_string(),
                until: until.or_else(|| r.event.as_ref()?.until.clone()),
                band: r.band(),
                enabled: r.enabled,
                next_fire_at_ms: (r.enabled && r.event.is_none()).then_some(r.next_fire_at_ms),
                last_error: r.last_error.clone(),
                event: r.event.clone(),
                note: r.note.clone(),
            });
        }
        for g in &state.goals {
            rows.push(MergedRoutineRow {
                id: g.id.clone(),
                kind: "goal".to_string(),
                bot_id: g.bot_id.clone(),
                name: g.title.clone(),
                what: g.instruction.clone(),
                starts: if g.triggers.is_empty() {
                    "Manual or linked routine".to_string()
                } else {
                    format!("{} trigger(s)", g.triggers.len())
                },
                does: "Act for you".to_string(),
                until: g.success_criteria.clone(),
                band: g.band(),
                enabled: g.status == GoalStatus::Active,
                next_fire_at_ms: None,
                last_error: None,
                event: g.triggers.first().and_then(|t| {
                    Some(RoutineEvent {
                        kind: EventKind::of_old_trigger(&t.source, &t.event)?,
                        repository: None,
                        only_tells: false,
                        until: g.success_criteria.clone(),
                    })
                }),
                note: g.needs_an_event().then(|| OPEN_TO_FINISH.to_string()),
            });
        }
        for c in &state.check_ins {
            rows.push(MergedRoutineRow {
                id: c.id.clone(),
                kind: "check_in".to_string(),
                bot_id: c.bot_id.clone(),
                name: c.subject.clone(),
                what: c.instruction.clone(),
                starts: format!("{:?}", c.cadence),
                does: "Only tell you".to_string(),
                until: None,
                band: if c.enabled && !c.auto_paused {
                    RoutineBand::ScheduledOn
                } else {
                    RoutineBand::OffOrDone
                },
                enabled: c.enabled && !c.auto_paused,
                next_fire_at_ms: if c.enabled && !c.auto_paused {
                    Some(c.next_fire_at_ms)
                } else {
                    None
                },
                last_error: None,
                event: None,
                note: None,
            });
        }
        rows.sort_by(|a, b| {
            a.band
                .cmp(&b.band)
                .then_with(|| a.next_fire_at_ms.cmp(&b.next_fire_at_ms))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_routine(
        &self,
        bot_id: impl Into<String>,
        owner_id: impl Into<String>,
        name: impl Into<String>,
        instruction: impl Into<String>,
        cron_5: &str,
        timezone: impl Into<String>,
        target_session_id: Option<String>,
        goal_id: Option<String>,
        enabled: bool,
    ) -> Result<Routine, RoutineError> {
        let sched = CronSchedule::parse(cron_5)?;
        sched.validate_min_cadence()?;
        let timezone = timezone.into();
        let zone: Tz = timezone.trim().parse().map_err(|_| {
            RoutineError::InvalidInput(format!(
                "'{timezone}' is no time zone, such as Europe/Paris"
            ))
        })?;
        let owner = owner_id.into();
        let _guard = self.lock();
        let mut state = self.load()?;
        if enabled {
            let count = state
                .routines
                .iter()
                .filter(|r| r.owner_id == owner && r.enabled)
                .count();
            if count >= MAX_ENABLED_ROUTINES_PER_USER {
                return Err(RoutineError::EnabledCapReached(owner));
            }
        }
        let now = now_ms();
        let next_fire_at_ms = sched.next_fire_in(now, zone).ok_or_else(|| sched.never())?;
        let linked_goal_ids = goal_id.iter().cloned().collect();
        let routine = Routine {
            id: format!("rt-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            owner_id: owner,
            name: name.into().trim().to_string(),
            instruction: instruction.into().trim().to_string(),
            cron_5: sched.raw,
            timezone: zone.name().to_string(),
            target_session_id,
            goal_id,
            linked_goal_ids,
            enabled,
            running: false,
            next_fire_at_ms,
            consecutive_failures: 0,
            last_run_status: None,
            last_error: None,
            event: None,
            note: None,
            created_at_ms: now,
        };
        state.routines.push(routine.clone());
        self.save(&state)?;
        Ok(routine)
    }

    /// Makes a routine an event starts. It takes the place of `replaces` in
    /// one write, so neither both nor none of them is ever there.
    pub fn create_event_routine(&self, new: NewEventRoutine) -> Result<Routine, RoutineError> {
        let event = new.event.checked().map_err(RoutineError::InvalidInput)?;
        let name = edited_text(Some(&new.name), "the name")?.unwrap_or_default();
        let instruction =
            edited_text(Some(&new.instruction), "the instruction")?.unwrap_or_default();
        let _guard = self.lock();
        let mut state = self.load()?;
        if let Some(old) = &new.replaces {
            if !remove_row(&mut state, old) {
                return Err(RoutineError::NotFound(old.clone()));
            }
        }
        if new.enabled {
            room_for_one(&state, &new.owner_id)?;
        }
        let routine = Routine {
            id: format!("rt-{}", Uuid::new_v4().simple()),
            bot_id: new.bot_id,
            owner_id: new.owner_id,
            name,
            instruction,
            cron_5: String::new(),
            timezone: local_zone().name().to_string(),
            target_session_id: None,
            goal_id: None,
            linked_goal_ids: Vec::new(),
            enabled: new.enabled,
            running: false,
            next_fire_at_ms: i64::MAX,
            consecutive_failures: 0,
            last_run_status: None,
            last_error: None,
            event: Some(event),
            note: None,
            created_at_ms: now_ms(),
        };
        state.routines.push(routine.clone());
        self.save(&state)?;
        Ok(routine)
    }

    /// Ends a routine whose "until" has come true.
    pub fn complete_routine(&self, id: &str) -> Result<Routine, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let r = state
            .routines
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| RoutineError::NotFound(id.to_string()))?;
        r.enabled = false;
        r.note = Some("Done".to_string());
        let out = r.clone();
        self.save(&state)?;
        Ok(out)
    }

    /// Turns off what waits for an event and cannot be started as it is: goals
    /// from before events worked, and routines whose event an older RMA
    /// dropped. They stay, and their rows say what to do.
    pub fn set_aside_old_events(&self) -> Result<usize, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let mut changed = 0;
        for g in &mut state.goals {
            if g.needs_an_event() && g.status == GoalStatus::Active {
                g.status = GoalStatus::Paused;
                changed += 1;
            }
        }
        for r in &mut state.routines {
            if r.enabled && r.event.is_none() && r.cron_5.trim().is_empty() {
                r.enabled = false;
                r.note = Some(OPEN_TO_FINISH.to_string());
                changed += 1;
            }
        }
        if changed > 0 {
            self.save(&state)?;
        }
        Ok(changed)
    }

    pub fn pause_routine(&self, id: &str) -> Result<Routine, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let r = state
            .routines
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| RoutineError::NotFound(id.to_string()))?;
        r.enabled = false;
        let out = r.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn resume_routine(&self, id: &str) -> Result<Routine, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let owner = state
            .routines
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.owner_id.clone())
            .ok_or_else(|| RoutineError::NotFound(id.to_string()))?;
        let already_enabled = state
            .routines
            .iter()
            .find(|r| r.id == id)
            .is_some_and(|r| r.enabled);
        if !already_enabled {
            let count = state
                .routines
                .iter()
                .filter(|r| r.owner_id == owner && r.enabled)
                .count();
            if count >= MAX_ENABLED_ROUTINES_PER_USER {
                return Err(RoutineError::EnabledCapReached(owner));
            }
        }
        let now = now_ms();
        let r = state
            .routines
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| RoutineError::NotFound(id.to_string()))?;
        r.next_fire_at_ms = r.next_after(now)?;
        r.enabled = true;
        r.consecutive_failures = 0;
        r.last_error = None;
        r.note = None;
        let out = r.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn delete_routine(&self, id: &str) -> Result<bool, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let before = state.routines.len();
        state.routines.retain(|r| r.id != id);
        let removed = state.routines.len() != before;
        if removed {
            self.save(&state)?;
        }
        Ok(removed)
    }

    /// Changes a routine, goal, or proactive check in place, so it keeps its id,
    /// its runs, and what was learned from it.
    pub fn edit_row(&self, id: &str, edit: &RoutineEdit) -> Result<(), RoutineError> {
        let name = edited_text(edit.name.as_ref(), "the name")?;
        let instruction = edited_text(edit.instruction.as_ref(), "the instruction")?;
        let refuse = |field: &str| {
            Err(RoutineError::InvalidInput(format!(
                "'{id}' has no {field} to change"
            )))
        };
        let for_routine = edit.cron_5.is_some() || edit.timezone.is_some() || edit.event.is_some();
        let for_goal = edit.success_criteria.is_some() || edit.trigger.is_some();
        let _guard = self.lock();
        let mut state = self.load()?;
        let now = now_ms();

        if let Some(at) = state.routines.iter().position(|r| r.id == id) {
            if edit.cadence.is_some() || for_goal {
                return refuse("cadence, end, or event");
            }
            let mut r = state.routines[at].clone();
            if let Some(event) = &edit.event {
                if edit.cron_5.is_some() {
                    return refuse("time and event at once");
                }
                let event = event.clone().checked();
                let event = event.map_err(RoutineError::InvalidInput)?;
                // What only tells its owner something keeps to a chat of its own.
                r.target_session_id = r.target_session_id.filter(|_| !event.only_tells);
                r.event = Some(event);
                r.cron_5 = String::new();
                r.next_fire_at_ms = i64::MAX;
                r.note = None;
            } else if edit.cron_5.is_some() || (edit.timezone.is_some() && r.event.is_none()) {
                let sched = CronSchedule::parse(edit.cron_5.as_deref().unwrap_or(&r.cron_5))?;
                sched.validate_min_cadence()?;
                let named = edit.timezone.as_deref().unwrap_or(&r.timezone);
                let zone: Tz = named.trim().parse().map_err(|_| {
                    RoutineError::InvalidInput(format!(
                        "'{named}' is no time zone, such as Europe/Paris"
                    ))
                })?;
                r.next_fire_at_ms = sched.next_fire_in(now, zone).ok_or_else(|| sched.never())?;
                r.timezone = zone.name().to_string();
                r.cron_5 = sched.raw;
                r.event = None;
                r.note = None;
            }
            if edit.enabled == Some(true) && !r.enabled {
                let count = state
                    .routines
                    .iter()
                    .filter(|other| other.owner_id == r.owner_id && other.enabled)
                    .count();
                if count >= MAX_ENABLED_ROUTINES_PER_USER {
                    return Err(RoutineError::EnabledCapReached(r.owner_id));
                }
                r.next_fire_at_ms = r.next_after(now)?;
                r.consecutive_failures = 0;
                r.last_error = None;
                r.note = None;
            }
            r.enabled = edit.enabled.unwrap_or(r.enabled);
            r.name = name.unwrap_or(r.name);
            r.instruction = instruction.unwrap_or(r.instruction);
            state.routines[at] = r;
        } else if let Some(g) = state.goals.iter_mut().find(|g| g.id == id) {
            if edit.cadence.is_some() || for_routine {
                return refuse("schedule");
            }
            if let Some(name) = name {
                g.title = name;
            }
            if let Some(instruction) = instruction {
                g.instruction = instruction;
            }
            if let Some(criteria) = &edit.success_criteria {
                let criteria = criteria
                    .as_deref()
                    .map(str::trim)
                    .filter(|text| !text.is_empty());
                g.ends_when_met = criteria.is_some();
                g.recurring = criteria.is_none();
                g.success_criteria = criteria.map(str::to_string);
            }
            if let Some((source, event)) = &edit.trigger {
                g.triggers = vec![GoalTrigger {
                    id: format!("trg-{}", Uuid::new_v4().simple()),
                    source: source.trim().to_string(),
                    event: event.trim().to_string(),
                    filter: None,
                    enabled: true,
                }];
                if g.status == GoalStatus::Active {
                    g.status = GoalStatus::Paused;
                }
            }
            match edit.enabled {
                Some(true) => {
                    g.may_go_on()?;
                    g.status = GoalStatus::Active;
                }
                Some(false) if g.status == GoalStatus::Active => g.status = GoalStatus::Paused,
                _ => {}
            }
        } else if let Some(c) = state.check_ins.iter_mut().find(|c| c.id == id) {
            if for_routine || for_goal {
                return refuse("schedule, end, or event");
            }
            if let Some(name) = name {
                c.subject = name;
            }
            if let Some(instruction) = instruction {
                c.instruction = instruction;
            }
            if let Some(cadence) = edit.cadence {
                c.cadence = cadence;
                c.next_fire_at_ms = now + cadence.interval_ms();
            }
            if let Some(enabled) = edit.enabled {
                if enabled && (!c.enabled || c.auto_paused) {
                    c.next_fire_at_ms = now + c.cadence.interval_ms();
                }
                c.enabled = enabled;
                c.auto_paused = false;
            }
        } else {
            return Err(RoutineError::NotFound(id.to_string()));
        }
        self.save(&state)
    }

    /// Deletes a routine, goal, or proactive check. A routine that worked
    /// towards a deleted goal goes on without it.
    pub fn delete_row(&self, id: &str) -> Result<bool, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        if !remove_row(&mut state, id) {
            return Ok(false);
        }
        self.save(&state)?;
        Ok(true)
    }

    /// A run of this routine has begun. Its end is told by `finish_run`.
    pub fn start_run(&self, routine_id: &str) -> Result<(), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        if let Some(r) = state.routines.iter_mut().find(|r| r.id == routine_id) {
            r.running = true;
            self.save(&state)?;
        }
        Ok(())
    }

    /// Whether a routine that came due is still what it was then, and not off,
    /// gone or another.
    pub fn is_still(&self, due: &Routine) -> Result<bool, RoutineError> {
        Ok(self.list_routines()?.iter().any(|r| r.is_still(due)))
    }

    /// As `start_run`, if the routine is still what it was when it came due.
    /// One write: what was turned off before it does not begin.
    pub fn start_run_of(&self, due: &Routine) -> Result<bool, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let Some(r) = state.routines.iter_mut().find(|r| r.is_still(due)) else {
            return Ok(false);
        };
        r.running = true;
        self.save(&state)?;
        Ok(true)
    }

    /// The run that was to begin did not, and that is nobody's failure.
    pub fn call_off_run(&self, routine_id: &str) -> Result<(), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let of_it = |r: &&mut Routine| r.id == routine_id && r.running;
        if let Some(r) = state.routines.iter_mut().find(of_it) {
            r.running = false;
            self.save(&state)?;
        }
        Ok(())
    }

    /// Records a run that began and ended just now.
    pub fn record_routine_run(
        &self,
        routine_id: &str,
        outcome: RunOutcome,
        steps: u32,
        session_id: Option<String>,
        error: Option<String>,
    ) -> Result<(Routine, FatigueAlert), RoutineError> {
        self.finish_run(routine_id, outcome, steps, session_id, error, now_ms())
    }

    /// Records a completed routine execution and applies the 10-failure fatigue rule.
    /// `SkippedOutage` does NOT increment `consecutive_failures`.
    pub fn finish_run(
        &self,
        routine_id: &str,
        outcome: RunOutcome,
        steps: u32,
        session_id: Option<String>,
        error: Option<String>,
        started_at_ms: i64,
    ) -> Result<(Routine, FatigueAlert), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let now = now_ms();
        let r = state
            .routines
            .iter_mut()
            .find(|r| r.id == routine_id)
            .ok_or_else(|| RoutineError::NotFound(routine_id.to_string()))?;
        r.running = false;
        r.last_run_status = Some(outcome);
        r.last_error = error.clone();

        let alert = match outcome {
            RunOutcome::Succeeded | RunOutcome::StoppedMaxSteps | RunOutcome::StoppedLoop => {
                r.consecutive_failures = 0;
                FatigueAlert::None
            }
            RunOutcome::SkippedOutage => FatigueAlert::OutageNotice,
            RunOutcome::Stopped => FatigueAlert::None,
            RunOutcome::Failed => {
                r.consecutive_failures = r.consecutive_failures.saturating_add(1);
                if r.consecutive_failures >= FATIGUE_FAILURE_LIMIT {
                    r.enabled = false;
                    FatigueAlert::AutoPausedAtLimit
                } else if r.consecutive_failures == 1 {
                    FatigueAlert::FirstFailure
                } else {
                    FatigueAlert::None
                }
            }
        };

        let out = r.clone();
        state.runs.push(RoutineRunRecord {
            id: format!("run-{}", Uuid::new_v4().simple()),
            routine_id: routine_id.to_string(),
            started_at_ms: started_at_ms.min(now),
            finished_at_ms: now,
            steps,
            outcome,
            session_id,
            error,
        });
        if state.runs.len() > 2_000 {
            let drain = state.runs.len() - 2_000;
            state.runs.drain(0..drain);
        }
        self.save(&state)?;
        Ok((out, alert))
    }

    pub fn list_runs(&self, routine_id: &str) -> Result<Vec<RoutineRunRecord>, RoutineError> {
        let state = self.load()?;
        let mut runs: Vec<RoutineRunRecord> = state
            .runs
            .into_iter()
            .filter(|r| r.routine_id == routine_id)
            .collect();
        runs.reverse();
        Ok(runs)
    }

    /// The routines to fire at `now_ms_val`, as `collect_due` with the runs
    /// the file knows of.
    pub fn collect_due_routines(&self, now_ms_val: i64) -> Result<Vec<Routine>, RoutineError> {
        let running: BTreeSet<String> = self
            .list_routines()?
            .into_iter()
            .filter(|r| r.running)
            .map(|r| r.id)
            .collect();
        Ok(self.collect_due(now_ms_val, |id| running.contains(id))?.due)
    }

    /// The routines whose time has come, each moved on to its next. One whose
    /// last run still goes on (`running`) is left for when that has ended. One
    /// more than 15 minutes late is missed, and one whose schedule cannot be
    /// read is turned off and says why: neither holds up the others.
    pub fn collect_due(
        &self,
        now_ms_val: i64,
        running: impl Fn(&str) -> bool,
    ) -> Result<DueRoutines, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let mut found = DueRoutines::default();
        let mut changed = false;
        for r in &mut state.routines {
            let goes_on = running(&r.id);
            changed |= r.running != goes_on;
            r.running = goes_on;
            if !r.enabled || goes_on || r.next_fire_at_ms > now_ms_val {
                continue;
            }
            changed = true;
            match r.drain_missed_window(now_ms_val) {
                Ok(true) => found.due.push(r.clone()),
                Ok(false) => found.missed.push(r.clone()),
                Err(e) => {
                    r.enabled = false;
                    r.last_run_status = Some(RunOutcome::Failed);
                    r.last_error = Some(e.to_string());
                }
            }
        }
        if changed {
            self.save(&state)?;
        }
        Ok(found)
    }

    /// Set the times still to come by the clocks of each routine's zone. An
    /// earlier version took them all for UTC.
    pub fn refresh_next_fires(&self, now_ms_val: i64) -> Result<(), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let mut changed = false;
        for r in &mut state.routines {
            if !r.enabled || r.next_fire_at_ms <= now_ms_val {
                continue;
            }
            if let Ok(next) = r.next_after(now_ms_val) {
                changed |= next != r.next_fire_at_ms;
                r.next_fire_at_ms = next;
            }
        }
        if changed {
            self.save(&state)?;
        }
        Ok(())
    }

    /// Turn off everything that would set this bot to work.
    pub fn disable_bot(&self, bot_id: &str) -> Result<(), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        for r in state.routines.iter_mut().filter(|r| r.bot_id == bot_id) {
            r.enabled = false;
        }
        for c in state.check_ins.iter_mut().filter(|c| c.bot_id == bot_id) {
            c.enabled = false;
        }
        state.chief_of_staff.coverage.remove(bot_id);
        self.save(&state)
    }

    /// Forget what belongs to bots that are gone, so a new bot of the same
    /// name does not inherit it.
    pub fn keep_bots(&self, exists: impl Fn(&str) -> bool) -> Result<(), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let count = |s: &RoutinesStateFile| {
            s.routines.len() + s.goals.len() + s.check_ins.len() + s.check_in_items.len()
        };
        let before = count(&state);
        state.routines.retain(|r| exists(&r.bot_id));
        state.goals.retain(|g| exists(&g.bot_id));
        state.check_ins.retain(|c| exists(&c.bot_id));
        state.check_in_items.retain(|i| exists(&i.bot_id));
        if count(&state) != before {
            self.save(&state)?;
        }
        Ok(())
    }

    /// Migrates chat-bound Routines when a 1:1 conversation moves to another Bot,
    /// leaving Proactive Checks and Goals on the original Bot. Only the
    /// previous Bot's own: another Bot's Routine that names this chat stays
    /// with the Bot it was made for.
    pub fn migrate_session_routines(
        &self,
        session_id: &str,
        previous_bot_id: Option<&str>,
        new_bot_id: &str,
    ) -> Result<Vec<String>, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let mut migrated = Vec::new();
        for r in &mut state.routines {
            if r.target_session_id.as_deref() == Some(session_id)
                && Some(r.bot_id.as_str()) == previous_bot_id
            {
                r.bot_id = new_bot_id.to_string();
                migrated.push(r.id.clone());
            }
        }
        if !migrated.is_empty() {
            self.save(&state)?;
        }
        Ok(migrated)
    }

    // ---- Goals ----

    pub fn list_goals(&self) -> Result<Vec<Goal>, RoutineError> {
        Ok(self.load()?.goals)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_goal(
        &self,
        bot_id: impl Into<String>,
        owner_id: impl Into<String>,
        title: impl Into<String>,
        instruction: impl Into<String>,
        success_criteria: Option<String>,
        ends_when_met: bool,
        recurring: bool,
        target_session_id: Option<String>,
    ) -> Result<Goal, RoutineError> {
        if ends_when_met && recurring {
            return Err(RoutineError::ConflictingGoalMode);
        }
        let _guard = self.lock();
        let mut state = self.load()?;
        let goal = Goal {
            id: format!("goal-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            owner_id: owner_id.into(),
            title: title.into().trim().to_string(),
            instruction: instruction.into().trim().to_string(),
            success_criteria,
            ends_when_met,
            recurring,
            status: GoalStatus::Active,
            target_session_id,
            progress_notes: Vec::new(),
            triggers: Vec::new(),
            created_at_ms: now_ms(),
        };
        state.goals.push(goal.clone());
        self.save(&state)?;
        Ok(goal)
    }

    pub fn report_goal_progress(
        &self,
        goal_id: &str,
        note: impl Into<String>,
    ) -> Result<Goal, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let g = state
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id)
            .ok_or_else(|| RoutineError::NotFound(goal_id.to_string()))?;
        g.progress_notes.push(GoalProgressEntry {
            timestamp_ms: now_ms(),
            note: note.into().trim().to_string(),
        });
        let out = g.clone();
        self.save(&state)?;
        Ok(out)
    }

    /// Marks `goal_id` Completed and automatically disables any linked Routine
    /// whose remaining active goals are now empty (keeping multi-goal routines
    /// active until their last goal completes).
    pub fn complete_goal(&self, goal_id: &str) -> Result<(Goal, Vec<String>), RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let goal_idx = state
            .goals
            .iter()
            .position(|g| g.id == goal_id)
            .ok_or_else(|| RoutineError::NotFound(goal_id.to_string()))?;
        state.goals[goal_idx].status = GoalStatus::Completed;
        let completed_goal = state.goals[goal_idx].clone();

        let active_goals: BTreeSet<String> = state
            .goals
            .iter()
            .filter(|g| g.status != GoalStatus::Completed)
            .map(|g| g.id.clone())
            .collect();

        let mut disabled_routines = Vec::new();
        for r in &mut state.routines {
            let linked = r.goal_id.as_deref() == Some(goal_id)
                || r.linked_goal_ids.iter().any(|gid| gid == goal_id);
            if !linked || !r.enabled {
                continue;
            }
            let any_other_active = r
                .linked_goal_ids
                .iter()
                .filter(|gid| gid.as_str() != goal_id)
                .any(|gid| active_goals.contains(gid));
            if !any_other_active {
                r.enabled = false;
                disabled_routines.push(r.id.clone());
            }
        }
        self.save(&state)?;
        Ok((completed_goal, disabled_routines))
    }

    pub fn set_goal_status(&self, goal_id: &str, status: GoalStatus) -> Result<Goal, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let g = state
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id)
            .ok_or_else(|| RoutineError::NotFound(goal_id.to_string()))?;
        if status == GoalStatus::Active {
            g.may_go_on()?;
        }
        g.status = status;
        let out = g.clone();
        self.save(&state)?;
        Ok(out)
    }

    /// An older console still saves an event this way. It is kept, off.
    pub fn add_goal_trigger(
        &self,
        goal_id: &str,
        source: impl Into<String>,
        event: impl Into<String>,
        filter: Option<String>,
    ) -> Result<Goal, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let g = state
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id)
            .ok_or_else(|| RoutineError::NotFound(goal_id.to_string()))?;
        g.triggers.push(GoalTrigger {
            id: format!("trg-{}", Uuid::new_v4().simple()),
            source: source.into(),
            event: event.into(),
            filter,
            enabled: true,
        });
        if g.status == GoalStatus::Active {
            g.status = GoalStatus::Paused;
        }
        let out = g.clone();
        self.save(&state)?;
        Ok(out)
    }

    // ---- Proactive Checks (Check-ins) ----

    pub fn list_check_ins(&self) -> Result<Vec<CheckIn>, RoutineError> {
        Ok(self.load()?.check_ins)
    }

    pub fn create_check_in(
        &self,
        bot_id: impl Into<String>,
        owner_id: impl Into<String>,
        subject: impl Into<String>,
        instruction: impl Into<String>,
        cadence: CheckInCadence,
    ) -> Result<CheckIn, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let now = now_ms();
        let ci = CheckIn {
            id: format!("chk-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            owner_id: owner_id.into(),
            subject: subject.into().trim().to_string(),
            instruction: instruction.into().trim().to_string(),
            cadence,
            enabled: true,
            auto_paused: false,
            next_fire_at_ms: now + cadence.interval_ms(),
            created_at_ms: now,
        };
        state.check_ins.push(ci.clone());
        self.save(&state)?;
        Ok(ci)
    }

    /// The checks whose time has come, each moved on to its next. One that is
    /// late runs once, however often it was missed.
    pub fn collect_due_check_ins(&self, now_ms_val: i64) -> Result<Vec<CheckIn>, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let mut due = Vec::new();
        for c in &mut state.check_ins {
            if !c.enabled || c.auto_paused || c.next_fire_at_ms > now_ms_val {
                continue;
            }
            c.next_fire_at_ms = now_ms_val + c.cadence.interval_ms();
            due.push(c.clone());
        }
        if !due.is_empty() {
            self.save(&state)?;
        }
        Ok(due)
    }

    pub fn list_check_in_items(
        &self,
        bot_id: Option<&str>,
    ) -> Result<Vec<CheckInItem>, RoutineError> {
        let state = self.load()?;
        Ok(state
            .check_in_items
            .into_iter()
            .filter(|it| bot_id.is_none_or(|b| it.bot_id == b))
            .collect())
    }

    pub fn record_check_in_item(
        &self,
        bot_id: impl Into<String>,
        check_in_id: Option<String>,
        owner_id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Result<CheckInItem, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let item = CheckInItem {
            id: format!("ci-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            check_in_id,
            owner_id: owner_id.into(),
            title: title.into().trim().to_string(),
            summary: summary.into().trim().to_string(),
            status: "open".to_string(),
            feedback: None,
            started_session_id: None,
            created_at_ms: now_ms(),
        };
        state.check_in_items.push(item.clone());
        // Nobody has looked at what it found for a long time.
        if let Some(id) = &item.check_in_id {
            let of_it = |i: &&CheckInItem| i.check_in_id.as_ref() == Some(id);
            let ignored = state
                .check_in_items
                .iter()
                .rev()
                .filter(of_it)
                .take_while(|i| i.status == "open" && i.feedback.is_none())
                .count();
            if ignored >= PROACTIVITY_AUTO_PAUSE_IGNORED {
                for c in state.check_ins.iter_mut().filter(|c| &c.id == id) {
                    c.auto_paused = true;
                }
                for r in state.routines.iter_mut().filter(|r| &r.id == id) {
                    r.enabled = false;
                    r.note = Some(UNREAD.to_string());
                }
            }
        }
        self.save(&state)?;
        Ok(item)
    }

    /// Applies `Useful` or `NotUseful` feedback to a proactive item and appends a
    /// learned filter bullet to `<data_dir>/bots/<bot_id>/CHECKIN_LEARNED.md`.
    pub fn submit_check_in_feedback(
        &self,
        item_id: &str,
        feedback: CheckInFeedback,
    ) -> Result<CheckInItem, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let item = state
            .check_in_items
            .iter_mut()
            .find(|i| i.id == item_id)
            .ok_or_else(|| RoutineError::NotFound(item_id.to_string()))?;
        item.feedback = Some(feedback);
        let bot_id = item.bot_id.clone();
        let title = item.title.clone();
        let out = item.clone();
        self.save(&state)?;

        let current_note = self.read_check_in_note(&bot_id)?;
        let prefix = match feedback {
            CheckInFeedback::Useful => "- Keep raising items like:",
            CheckInFeedback::NotUseful => "- Do not raise items like:",
        };
        let bullet = format!("{prefix} {title}");
        if !current_note.contains(&bullet) {
            let next = if current_note.trim().is_empty() {
                format!("{bullet}\n")
            } else {
                format!("{}\n{bullet}\n", current_note.trim_end())
            };
            self.write_check_in_note(&bot_id, &next)?;
        }
        Ok(out)
    }

    pub fn dismiss_check_in_item(&self, item_id: &str) -> Result<CheckInItem, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let item = state
            .check_in_items
            .iter_mut()
            .find(|i| i.id == item_id)
            .ok_or_else(|| RoutineError::NotFound(item_id.to_string()))?;
        item.status = "dismissed".to_string();
        let out = item.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn read_check_in_note(&self, bot_id: &str) -> Result<String, RoutineError> {
        let path = self
            .data_dir
            .join("bots")
            .join(bot_id)
            .join(CHECKIN_LEARNED_FILE);
        match fs::read_to_string(&path) {
            Ok(s) => Ok(s),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(err) => Err(RoutineError::Io(err)),
        }
    }

    pub fn write_check_in_note(&self, bot_id: &str, content: &str) -> Result<(), RoutineError> {
        let path = self
            .data_dir
            .join("bots")
            .join(bot_id)
            .join(CHECKIN_LEARNED_FILE);
        write_atomic(&path, content.as_bytes())?;
        Ok(())
    }

    // ---- Personal Chief of Staff ----

    pub fn get_chief_of_staff(&self) -> Result<ChiefOfStaffConfig, RoutineError> {
        Ok(self.load()?.chief_of_staff)
    }

    pub fn setup_chief_of_staff(
        &self,
        cadence: CheckInCadence,
        covered_bots: BTreeMap<String, CoverageMode>,
    ) -> Result<ChiefOfStaffConfig, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        state.chief_of_staff.enabled = true;
        state.chief_of_staff.cadence = cadence;
        state.chief_of_staff.coverage = covered_bots;
        state.chief_of_staff.next_sweep_at_ms = now_ms() + cadence.interval_ms();
        let out = state.chief_of_staff.clone();
        self.save(&state)?;
        Ok(out)
    }

    /// Stops the sweeps and keeps everything that was set up for them.
    pub fn stop_chief_of_staff(&self) -> Result<ChiefOfStaffConfig, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        state.chief_of_staff.enabled = false;
        let out = state.chief_of_staff.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn update_chief_instructions(
        &self,
        instructions: &str,
    ) -> Result<ChiefOfStaffConfig, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let next_ver = state
            .chief_of_staff
            .instructions_history
            .iter()
            .map(|v| v.version)
            .max()
            .unwrap_or(0)
            + 1;
        state
            .chief_of_staff
            .instructions_history
            .push(InstructionVersion {
                version: next_ver,
                content: state.chief_of_staff.instructions.clone(),
                saved_at_ms: now_ms(),
            });
        state.chief_of_staff.instructions = instructions.trim().to_string();
        let out = state.chief_of_staff.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn reset_chief_instructions(&self) -> Result<ChiefOfStaffConfig, RoutineError> {
        self.update_chief_instructions(DEFAULT_CHIEF_INSTRUCTIONS)
    }

    /// Whether the Chief of Staff's next sweep is due, and if so set the one
    /// after it.
    pub fn chief_sweep_due(&self, now_ms_val: i64) -> Result<bool, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let chief = &mut state.chief_of_staff;
        if !chief.enabled || chief.next_sweep_at_ms > now_ms_val {
            return Ok(false);
        }
        let due = chief.next_sweep_at_ms > 0;
        chief.next_sweep_at_ms = now_ms_val + chief.cadence.interval_ms();
        self.save(&state)?;
        Ok(due)
    }

    /// Selects up to `MAX_CHIEF_BOTS_PER_SWEEP` (8) Bots reporting to Chief of Staff
    /// round-robin and advances the sweep cursor.
    pub fn select_chief_sweep_bots(&self) -> Result<Vec<String>, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        if !state.chief_of_staff.enabled {
            return Ok(Vec::new());
        }
        let eligible: Vec<String> = state
            .chief_of_staff
            .coverage
            .iter()
            .filter(|(_, mode)| **mode == CoverageMode::ReportToChief)
            .map(|(id, _)| id.clone())
            .collect();
        if eligible.is_empty() {
            return Ok(Vec::new());
        }
        let n = eligible.len();
        let take = n.min(MAX_CHIEF_BOTS_PER_SWEEP);
        let start = state.chief_of_staff.sweep_cursor % n;
        let mut picked = Vec::with_capacity(take);
        for i in 0..take {
            picked.push(eligible[(start + i) % n].clone());
        }
        state.chief_of_staff.sweep_cursor = (start + take) % n;
        self.save(&state)?;
        Ok(picked)
    }

    /// Records a Raised or HeldBack candidate in Chief of Staff's 30-day ledger.
    pub fn record_chief_closed_item(
        &self,
        bot_id: impl Into<String>,
        title: impl Into<String>,
        reason: impl Into<String>,
        disposition: ChiefItemDisposition,
    ) -> Result<ChiefClosedItem, RoutineError> {
        let _guard = self.lock();
        let mut state = self.load()?;
        let now = now_ms();
        let cutoff = now.saturating_sub(CHIEF_CLOSED_RETENTION_MS);
        state
            .chief_of_staff
            .closed_items
            .retain(|it| it.recorded_at_ms >= cutoff);
        let item = ChiefClosedItem {
            id: format!("cos-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            title: title.into(),
            reason: reason.into(),
            disposition,
            recorded_at_ms: now,
        };
        state.chief_of_staff.closed_items.push(item.clone());
        self.save(&state)?;
        Ok(item)
    }
}
