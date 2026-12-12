//! Unified Routines, Outcome Goals, Proactive Checks, NL RoutineBox parser,
//! scheduler safety floors/fatigue, and Personal Chief of Staff orchestration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::model::{BotError, now_ms};
use crate::store::write_atomic;

/// Hard minimum cadence between consecutive routine firings (15 minutes).
pub const MIN_ROUTINE_INTERVAL_MINS: i64 = 15;
/// Maximum simultaneously enabled routines per user.
pub const MAX_ENABLED_ROUTINES_PER_USER: usize = 20;
/// Maximum model steps in an unattended run (`Routine`, `Responsibility`, `CheckIn`, `Handoff`).
pub const MAX_UNATTENDED_STEPS: u32 = 100;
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

const ROUTINES_STATE_FILE: &str = "routines-state.json";
const CHECKIN_LEARNED_FILE: &str = "CHECKIN_LEARNED.md";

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

    /// Returns true if `dt` (UTC) matches this schedule.
    pub fn matches(&self, dt: DateTime<Utc>) -> bool {
        if !self.minutes.contains(&dt.minute())
            || !self.hours.contains(&dt.hour())
            || !self.months.contains(&dt.month())
        {
            return false;
        }
        let dom_ok = self.days.contains(&dt.day());
        let dow = dt.weekday().num_days_from_sunday();
        let dow_ok = self.weekdays.contains(&dow);
        match (self.dom_wildcard, self.dow_wildcard) {
            (true, true) => true,
            (false, true) => dom_ok,
            (true, false) => dow_ok,
            (false, false) => dom_ok || dow_ok,
        }
    }

    /// Finds the next firing strictly after `after_ms` (searched up to 366 days ahead).
    pub fn next_fire_after_ms(&self, after_ms: i64) -> Option<i64> {
        let base = Utc.timestamp_millis_opt(after_ms).single()?;
        // Start on the next whole minute strictly after `after_ms`.
        let mut candidate = Utc
            .with_ymd_and_hms(
                base.year(),
                base.month(),
                base.day(),
                base.hour(),
                base.minute(),
                0,
            )
            .single()?
            + Duration::minutes(1);
        let limit = candidate + Duration::days(366);
        while candidate <= limit {
            if !self.months.contains(&candidate.month()) {
                let (ny, nm) = if candidate.month() == 12 {
                    (candidate.year() + 1, 1)
                } else {
                    (candidate.year(), candidate.month() + 1)
                };
                candidate = Utc.with_ymd_and_hms(ny, nm, 1, 0, 0, 0).single()?;
                continue;
            }
            let dom_ok = self.days.contains(&candidate.day());
            let dow_ok = self
                .weekdays
                .contains(&candidate.weekday().num_days_from_sunday());
            let day_match = match (self.dom_wildcard, self.dow_wildcard) {
                (true, true) => true,
                (false, true) => dom_ok,
                (true, false) => dow_ok,
                (false, false) => dom_ok || dow_ok,
            };
            if !day_match {
                candidate = (candidate + Duration::days(1))
                    .date_naive()
                    .and_hms_opt(0, 0, 0)?
                    .and_utc();
                continue;
            }
            if !self.hours.contains(&candidate.hour()) {
                candidate = Utc
                    .with_ymd_and_hms(
                        candidate.year(),
                        candidate.month(),
                        candidate.day(),
                        candidate.hour(),
                        0,
                        0,
                    )
                    .single()?
                    + Duration::hours(1);
                continue;
            }
            if self.minutes.contains(&candidate.minute()) {
                return Some(candidate.timestamp_millis());
            }
            candidate += Duration::minutes(1);
        }
        None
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

    /// Validates that this schedule respects the 15-minute minimum cadence floor.
    pub fn validate_min_cadence(&self) -> Result<(), RoutineError> {
        if let Some(min_mins) = self.min_interval_minutes() {
            if min_mins < MIN_ROUTINE_INTERVAL_MINS {
                return Err(RoutineError::BelowMinInterval(self.raw.clone(), min_mins));
            }
        }
        Ok(())
    }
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
        } else if self.enabled {
            RoutineBand::ScheduledOn
        } else {
            RoutineBand::OffOrDone
        }
    }

    /// Evaluates whether a missed window should fire once (within 15-min grace)
    /// or skip silently forward to the next future occurrence.
    pub fn drain_missed_window(&mut self, now_ms_val: i64) -> Result<bool, RoutineError> {
        if !self.enabled || self.next_fire_at_ms > now_ms_val {
            return Ok(false);
        }
        let sched = CronSchedule::parse(&self.cron_5)?;
        let overdue = now_ms_val.saturating_sub(self.next_fire_at_ms);
        let next = sched
            .next_fire_after_ms(now_ms_val)
            .unwrap_or(now_ms_val + 24 * 60 * 60 * 1000);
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
    #[serde(default)]
    pub triggers: Vec<GoalTrigger>,
    pub created_at_ms: i64,
}

impl Goal {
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

    let only_tell = lower.contains("only tell")
        || lower.contains("let me know")
        || lower.contains("watch ")
        || lower.contains("check in")
        || lower.contains("notify me")
        || lower.contains("alert me");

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
            if !has_app {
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

    if only_tell {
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
    if lower.starts_with("when ") || lower.contains("whenever ") || lower.contains("on new ") {
        let draft = RoutineDraft {
            bot_id,
            name,
            what: trimmed.to_string(),
            does: "act".to_string(),
            starts: "event".to_string(),
            cron_5: None,
            timezone: timezone.to_string(),
            done_when: extract_until(&lower),
            how_often: None,
        };
        if lower.contains("pr")
            || lower.contains("pull request")
            || lower.contains("issue")
            || lower.contains("webhook")
            || lower.contains("ticket")
        {
            return RoutineReadOutcome::Ready { draft };
        }
        return RoutineReadOutcome::NeedsMore {
            missing: "event".to_string(),
            draft,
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
}

impl RoutinesStore {
    pub fn in_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        let dir = data_dir.into();
        let path = dir.join(ROUTINES_STATE_FILE);
        Self {
            data_dir: dir,
            path,
        }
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
                starts: format!("{} ({})", r.cron_5, r.timezone),
                does: "Act for you".to_string(),
                until,
                band: r.band(),
                enabled: r.enabled,
                next_fire_at_ms: if r.enabled {
                    Some(r.next_fire_at_ms)
                } else {
                    None
                },
                last_error: r.last_error.clone(),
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
        let owner = owner_id.into();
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
        let next_fire_at_ms = sched
            .next_fire_after_ms(now)
            .unwrap_or(now + MIN_ROUTINE_INTERVAL_MINS * 60_000);
        let linked_goal_ids = goal_id.iter().cloned().collect();
        let routine = Routine {
            id: format!("rt-{}", Uuid::new_v4().simple()),
            bot_id: bot_id.into(),
            owner_id: owner,
            name: name.into().trim().to_string(),
            instruction: instruction.into().trim().to_string(),
            cron_5: sched.raw,
            timezone: timezone.into(),
            target_session_id,
            goal_id,
            linked_goal_ids,
            enabled,
            running: false,
            next_fire_at_ms,
            consecutive_failures: 0,
            last_run_status: None,
            last_error: None,
            created_at_ms: now,
        };
        state.routines.push(routine.clone());
        self.save(&state)?;
        Ok(routine)
    }

    pub fn pause_routine(&self, id: &str) -> Result<Routine, RoutineError> {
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
        let sched = CronSchedule::parse(&r.cron_5)?;
        r.enabled = true;
        r.consecutive_failures = 0;
        r.last_error = None;
        r.next_fire_at_ms = sched
            .next_fire_after_ms(now)
            .unwrap_or(now + MIN_ROUTINE_INTERVAL_MINS * 60_000);
        let out = r.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn delete_routine(&self, id: &str) -> Result<bool, RoutineError> {
        let mut state = self.load()?;
        let before = state.routines.len();
        state.routines.retain(|r| r.id != id);
        let removed = state.routines.len() != before;
        if removed {
            self.save(&state)?;
        }
        Ok(removed)
    }

    /// Records a completed routine execution and applies the 10-failure fatigue rule.
    /// `SkippedOutage` does NOT increment `consecutive_failures`.
    pub fn record_routine_run(
        &self,
        routine_id: &str,
        outcome: RunOutcome,
        steps: u32,
        session_id: Option<String>,
        error: Option<String>,
    ) -> Result<(Routine, FatigueAlert), RoutineError> {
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
            started_at_ms: now,
            finished_at_ms: now,
            steps: steps.min(MAX_UNATTENDED_STEPS),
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

    /// Evaluates all due routines at `now_ms_val`, skipping stale offline windows
    /// (> 15 min overdue) silently and returning only routines due to fire now.
    pub fn collect_due_routines(&self, now_ms_val: i64) -> Result<Vec<Routine>, RoutineError> {
        let mut state = self.load()?;
        let mut due = Vec::new();
        let mut changed = false;
        for r in &mut state.routines {
            if !r.enabled || r.running || r.next_fire_at_ms > now_ms_val {
                continue;
            }
            changed = true;
            if r.drain_missed_window(now_ms_val)? {
                due.push(r.clone());
            }
        }
        if changed {
            self.save(&state)?;
        }
        Ok(due)
    }

    /// Migrates chat-bound Routines when a 1:1 conversation moves to another Bot,
    /// leaving Proactive Checks and Goals on the original Bot.
    pub fn migrate_session_routines(
        &self,
        session_id: &str,
        new_bot_id: &str,
    ) -> Result<Vec<String>, RoutineError> {
        let mut state = self.load()?;
        let mut migrated = Vec::new();
        for r in &mut state.routines {
            if r.target_session_id.as_deref() == Some(session_id) {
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
        let mut state = self.load()?;
        let g = state
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id)
            .ok_or_else(|| RoutineError::NotFound(goal_id.to_string()))?;
        g.status = status;
        let out = g.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn add_goal_trigger(
        &self,
        goal_id: &str,
        source: impl Into<String>,
        event: impl Into<String>,
        filter: Option<String>,
    ) -> Result<Goal, RoutineError> {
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
        let mut state = self.load()?;
        state.chief_of_staff.enabled = true;
        state.chief_of_staff.cadence = cadence;
        state.chief_of_staff.coverage = covered_bots;
        let out = state.chief_of_staff.clone();
        self.save(&state)?;
        Ok(out)
    }

    pub fn update_chief_instructions(
        &self,
        instructions: &str,
    ) -> Result<ChiefOfStaffConfig, RoutineError> {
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

    /// Selects up to `MAX_CHIEF_BOTS_PER_SWEEP` (8) Bots reporting to Chief of Staff
    /// round-robin and advances the sweep cursor.
    pub fn select_chief_sweep_bots(&self) -> Result<Vec<String>, RoutineError> {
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
