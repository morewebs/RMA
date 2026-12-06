//! Idle session sleep/wake tracking and recovery preflight checks.
//!
//! Long-lived daemons on a VPS or laptop otherwise keep idle harness processes
//! resident in memory indefinitely. `LifecycleTracker` identifies idle sessions
//! that can be gracefully stopped while retaining their native `resume_id`, and
//! coordinates optimistic wake requests (for example on sidebar click or before
//! a queued prompt). `verify_session_file` inspects a harness's native session
//! file on disk before attempting to resume a lost session.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use openremote_core::SessionId;
use serde::{Deserialize, Serialize};

/// Idle threshold when a small number of harness processes are resident (30 min).
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Tighter idle threshold when more than `DEFAULT_CROWDED_THRESHOLD` harnesses
/// are running at the same time (10 min).
pub const CROWDED_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Active process count above which `crowded_timeout_ms` takes effect.
pub const DEFAULT_CROWDED_THRESHOLD: usize = 3;

/// Grace window between closing a harness's stdin and terminating its process
/// tree when putting a session to sleep.
pub const DEFAULT_GRACEFUL_SLEEP_WAIT: Duration = Duration::from_secs(4);

/// Maximum size inspected for single-document JSON session files (16 MiB).
pub const MAX_PREFLIGHT_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum bytes read from a single line of a JSONL session file (4 MiB).
pub const MAX_PREFLIGHT_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum total bytes scanned across a JSONL session file during preflight
/// (64 MiB). Prevents a runaway transcript from stalling an HTTP request.
pub const MAX_PREFLIGHT_SCAN_BYTES: u64 = 64 * 1024 * 1024;

/// Policy governing when resident, idle harness processes may sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdlePolicy {
    /// Whether automatic idle sleep is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Idle timeout in milliseconds under normal load. Zero disables sleep.
    pub idle_timeout_ms: u64,
    /// Idle timeout in milliseconds when `active_process_count > crowded_threshold`.
    pub crowded_timeout_ms: u64,
    /// Strictly exceeded (`>`) before switching from `idle_timeout_ms` to
    /// `crowded_timeout_ms`.
    pub crowded_threshold: usize,
    /// Graceful stop wait in milliseconds before forced termination.
    pub graceful_wait_ms: u64,
}

fn default_true() -> bool {
    true
}

impl Default for IdlePolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_timeout_ms: duration_to_ms(DEFAULT_IDLE_TIMEOUT),
            crowded_timeout_ms: duration_to_ms(CROWDED_IDLE_TIMEOUT),
            crowded_threshold: DEFAULT_CROWDED_THRESHOLD,
            graceful_wait_ms: duration_to_ms(DEFAULT_GRACEFUL_SLEEP_WAIT),
        }
    }
}

impl IdlePolicy {
    /// Builds an enabled policy from explicit durations and crowd threshold.
    pub fn with_timeouts(idle: Duration, crowded: Duration, crowded_threshold: usize) -> Self {
        Self {
            enabled: true,
            idle_timeout_ms: duration_to_ms(idle),
            crowded_timeout_ms: duration_to_ms(crowded),
            crowded_threshold,
            graceful_wait_ms: duration_to_ms(DEFAULT_GRACEFUL_SLEEP_WAIT),
        }
    }

    /// Returns a policy that never marks sessions due for idle sleep.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }

    /// Timeout that applies given the current count of resident harness
    /// processes, or `None` when idle sleep is disabled.
    pub fn effective_timeout_ms(&self, running_count: usize) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        let chosen = if running_count > self.crowded_threshold {
            self.crowded_timeout_ms
        } else {
            self.idle_timeout_ms
        };
        (chosen > 0).then_some(chosen)
    }

    /// Graceful stop wait as a `Duration`.
    pub fn graceful_wait(&self) -> Duration {
        Duration::from_millis(self.graceful_wait_ms)
    }
}

fn duration_to_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Process residency state of one tracked session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepState {
    /// Harness process is alive and waiting between turns.
    Running,
    /// Harness is actively executing a turn or waiting on an open decision.
    Busy,
    /// A wake was requested and the supervisor is re-spawning the harness.
    Waking,
    /// Harness process was put to sleep; history and `resume_id` are intact.
    Sleeping,
}

impl SleepState {
    /// True when the session holds or is starting a resident harness process.
    pub fn is_resident(self) -> bool {
        matches!(self, Self::Running | Self::Busy | Self::Waking)
    }
}

/// Tracked activity metadata for one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionActivity {
    pub session_id: SessionId,
    pub harness_id: String,
    pub state: SleepState,
    pub last_activity_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slept_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_requested_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_id: Option<String>,
    #[serde(default)]
    pub pin_awake: bool,
}

/// Result of requesting a wake (`POST /sessions/{id}/wake` or incoming prompt).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum WakeOutcome {
    /// Session is already running or busy; its idle timer was refreshed.
    AlreadyActive,
    /// Another caller already started waking this session.
    AlreadyWaking,
    /// Session moved from `Sleeping` to `Waking`; caller should spawn it now.
    ShouldSpawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume_id: Option<String>,
    },
    /// Session has no lifecycle entry yet.
    Untracked,
}

/// In-memory activity table governing idle sleep sweeps and wake coalescing.
///
/// The tracker takes explicit `now_ms` timestamps so tests and sweep loops stay
/// deterministic and never drift across system clock reads inside one sweep.
#[derive(Clone, Debug)]
pub struct LifecycleTracker {
    policy: IdlePolicy,
    sessions: HashMap<SessionId, SessionActivity>,
}

impl Default for LifecycleTracker {
    fn default() -> Self {
        Self::new(IdlePolicy::default())
    }
}

impl LifecycleTracker {
    pub fn new(policy: IdlePolicy) -> Self {
        Self {
            policy,
            sessions: HashMap::new(),
        }
    }

    pub fn policy(&self) -> IdlePolicy {
        self.policy
    }

    pub fn set_policy(&mut self, policy: IdlePolicy) {
        self.policy = policy;
    }

    /// Registers a freshly spawned or woken session in the `Running` state.
    pub fn register_running(
        &mut self,
        session_id: SessionId,
        harness_id: impl Into<String>,
        resume_id: Option<String>,
        now_ms: i64,
    ) {
        let pin_awake = self
            .sessions
            .get(&session_id)
            .map(|entry| entry.pin_awake)
            .unwrap_or(false);
        self.sessions.insert(
            session_id,
            SessionActivity {
                session_id,
                harness_id: harness_id.into(),
                state: SleepState::Running,
                last_activity_ms: now_ms,
                slept_at_ms: None,
                wake_requested_at_ms: None,
                resume_id,
                pin_awake,
            },
        );
    }

    /// Refreshes `last_activity_ms` monotonically so backwards wall-clock jumps
    /// never rewind a session's idle deadline.
    pub fn record_activity(&mut self, session_id: SessionId, now_ms: i64) -> bool {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        if now_ms > entry.last_activity_ms {
            entry.last_activity_ms = now_ms;
        }
        true
    }

    /// Marks whether a resident session is currently executing a turn or waiting
    /// on an unresolved decision. Sleeping sessions are left untouched.
    pub fn set_busy(&mut self, session_id: SessionId, busy: bool, now_ms: i64) -> bool {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        if entry.state == SleepState::Sleeping {
            return false;
        }
        entry.state = if busy {
            SleepState::Busy
        } else {
            SleepState::Running
        };
        entry.wake_requested_at_ms = None;
        if now_ms > entry.last_activity_ms {
            entry.last_activity_ms = now_ms;
        }
        true
    }

    /// Updates the native resume identifier retained across sleep cycles.
    pub fn set_resume_id(&mut self, session_id: SessionId, resume_id: Option<String>) -> bool {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        entry.resume_id = resume_id;
        true
    }

    /// Prevents or re-allows automatic idle sleep for one session.
    pub fn set_pin_awake(&mut self, session_id: SessionId, pinned: bool) -> bool {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        entry.pin_awake = pinned;
        true
    }

    /// Number of sessions holding or launching a harness process.
    pub fn active_process_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|entry| entry.state.is_resident())
            .count()
    }

    /// Number of sessions currently parked in `Sleeping`.
    pub fn sleeping_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|entry| entry.state == SleepState::Sleeping)
            .count()
    }

    /// Returns idle `Running` sessions that have reached the active timeout at
    /// `now_ms`, ordered oldest-activity first (tie-broken by `session_id`).
    pub fn due_to_sleep(&self, now_ms: i64) -> Vec<SessionId> {
        let Some(timeout_ms) = self
            .policy
            .effective_timeout_ms(self.active_process_count())
        else {
            return Vec::new();
        };
        let mut due: Vec<(i64, SessionId)> = self
            .sessions
            .values()
            .filter(|entry| entry.state == SleepState::Running && !entry.pin_awake)
            .filter(|entry| elapsed_ms(entry.last_activity_ms, now_ms) >= timeout_ms)
            .map(|entry| (entry.last_activity_ms, entry.session_id))
            .collect();
        due.sort_unstable_by_key(|&(ts, id)| (ts, id));
        due.into_iter().map(|(_, id)| id).collect()
    }

    /// Marks an idle `Running` (or failed `Waking`) session as `Sleeping`.
    /// Returns `false` if the session is untracked or currently `Busy`.
    pub fn mark_sleeping(
        &mut self,
        session_id: SessionId,
        resume_id: Option<String>,
        now_ms: i64,
    ) -> bool {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        if entry.state == SleepState::Busy {
            return false;
        }
        entry.state = SleepState::Sleeping;
        entry.slept_at_ms = Some(now_ms);
        entry.wake_requested_at_ms = None;
        if resume_id.is_some() {
            entry.resume_id = resume_id;
        }
        true
    }

    /// Handles a wake request, coalescing concurrent callers so only the first
    /// receives `WakeOutcome::ShouldSpawn`.
    pub fn mark_wake(&mut self, session_id: SessionId, now_ms: i64) -> WakeOutcome {
        let Some(entry) = self.sessions.get_mut(&session_id) else {
            return WakeOutcome::Untracked;
        };
        match entry.state {
            SleepState::Running | SleepState::Busy => {
                if now_ms > entry.last_activity_ms {
                    entry.last_activity_ms = now_ms;
                }
                WakeOutcome::AlreadyActive
            }
            SleepState::Waking => WakeOutcome::AlreadyWaking,
            SleepState::Sleeping => {
                entry.state = SleepState::Waking;
                entry.wake_requested_at_ms = Some(now_ms);
                if now_ms > entry.last_activity_ms {
                    entry.last_activity_ms = now_ms;
                }
                WakeOutcome::ShouldSpawn {
                    resume_id: entry.resume_id.clone(),
                }
            }
        }
    }

    /// Removes a closed or deleted session from tracking.
    pub fn remove(&mut self, session_id: SessionId) -> Option<SessionActivity> {
        self.sessions.remove(&session_id)
    }

    pub fn get(&self, session_id: SessionId) -> Option<&SessionActivity> {
        self.sessions.get(&session_id)
    }

    /// Sorted snapshot of all tracked sessions for diagnostics or API responses.
    pub fn snapshot(&self) -> Vec<SessionActivity> {
        let mut list: Vec<SessionActivity> = self.sessions.values().cloned().collect();
        list.sort_unstable_by_key(|entry| entry.session_id);
        list
    }
}

fn elapsed_ms(since_ms: i64, now_ms: i64) -> u64 {
    if now_ms <= since_ms {
        return 0;
    }
    u64::try_from(now_ms.saturating_sub(since_ms)).unwrap_or(u64::MAX)
}

/// Integrity verdict returned by `GET /sessions/{id}/recovery`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryStatus {
    /// Native session file exists and holds valid resumable state.
    Ready,
    /// Native session file exists on disk but has no usable records.
    Empty,
    /// Native session file does not exist at the expected path.
    Missing,
    /// Session cannot be verified or is corrupted / unreadable.
    Unavailable,
}

/// Expected on-disk format of a harness's native session transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionFileFormat {
    /// One JSON value per line (Claude Code JSONL, Codex rollout, Pi JSONL).
    JsonLines,
    /// Single JSON document.
    Json,
    /// Arbitrary readable, non-empty file.
    Opaque,
}

/// Suggested user action based on the recovery preflight verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    RetryResume,
    ForkFresh,
}

/// Preflight report describing whether a stopped or lost session can resume
/// from its harness's native transcript file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryPreflight {
    pub status: RecoveryStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_records: Option<usize>,
    #[serde(default)]
    pub truncated_tail: bool,
    pub reason: String,
    pub recommended_action: RecoveryAction,
}

impl RecoveryPreflight {
    fn unavailable(
        resume_id: Option<String>,
        path: Option<PathBuf>,
        size_bytes: Option<u64>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            status: RecoveryStatus::Unavailable,
            resume_id,
            path,
            size_bytes,
            valid_records: None,
            truncated_tail: false,
            reason: reason.into(),
            recommended_action: RecoveryAction::ForkFresh,
        }
    }
}

/// Inspects a harness's native session file without mutating it.
///
/// For `SessionFileFormat::JsonLines`, a single truncated final line (as left
/// by an abrupt process exit mid-write) is reported with `truncated_tail = true`
/// while still returning `Ready` if at least one earlier JSON line is intact.
pub fn verify_session_file(
    resume_id: Option<&str>,
    path: Option<&Path>,
    format: SessionFileFormat,
) -> RecoveryPreflight {
    let resume_clean = resume_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let path_owned = path.map(Path::to_path_buf);

    if resume_clean.is_none() {
        return RecoveryPreflight::unavailable(
            None,
            path_owned,
            None,
            "session has no native resume identifier",
        );
    }
    let Some(file_path) = path else {
        return RecoveryPreflight::unavailable(
            resume_clean,
            None,
            None,
            "native session file location cannot be verified on disk",
        );
    };

    let metadata = match std::fs::metadata(file_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return RecoveryPreflight {
                status: RecoveryStatus::Missing,
                resume_id: resume_clean,
                path: path_owned,
                size_bytes: None,
                valid_records: None,
                truncated_tail: false,
                reason: "native session file was not found".into(),
                recommended_action: RecoveryAction::ForkFresh,
            };
        }
        Err(err) => {
            return RecoveryPreflight::unavailable(
                resume_clean,
                path_owned,
                None,
                format!("could not inspect native session file: {err}"),
            );
        }
    };

    if !metadata.is_file() {
        return RecoveryPreflight::unavailable(
            resume_clean,
            path_owned,
            None,
            "native session path is not a regular file",
        );
    }

    let size_bytes = metadata.len();
    if size_bytes == 0 {
        return RecoveryPreflight {
            status: RecoveryStatus::Empty,
            resume_id: resume_clean,
            path: path_owned,
            size_bytes: Some(0),
            valid_records: Some(0),
            truncated_tail: false,
            reason: "native session file is empty".into(),
            recommended_action: RecoveryAction::ForkFresh,
        };
    }

    let file = match File::open(file_path) {
        Ok(file) => file,
        Err(err) => {
            return RecoveryPreflight::unavailable(
                resume_clean,
                path_owned,
                Some(size_bytes),
                format!("could not open native session file: {err}"),
            );
        }
    };

    match format {
        SessionFileFormat::Opaque => verify_opaque(file, resume_clean, path_owned, size_bytes),
        SessionFileFormat::Json => verify_json(file, resume_clean, path_owned, size_bytes),
        SessionFileFormat::JsonLines => {
            verify_json_lines(file, resume_clean, path_owned, size_bytes)
        }
    }
}

fn verify_opaque(
    mut file: File,
    resume_id: Option<String>,
    path: Option<PathBuf>,
    size_bytes: u64,
) -> RecoveryPreflight {
    let mut probe = [0u8; 1];
    match file.read(&mut probe) {
        Ok(0) => RecoveryPreflight {
            status: RecoveryStatus::Empty,
            resume_id,
            path,
            size_bytes: Some(0),
            valid_records: Some(0),
            truncated_tail: false,
            reason: "native session file is empty".into(),
            recommended_action: RecoveryAction::ForkFresh,
        },
        Ok(_) => RecoveryPreflight {
            status: RecoveryStatus::Ready,
            resume_id,
            path,
            size_bytes: Some(size_bytes),
            valid_records: None,
            truncated_tail: false,
            reason: "native session file is present and readable".into(),
            recommended_action: RecoveryAction::RetryResume,
        },
        Err(err) => RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes),
            format!("could not read native session file: {err}"),
        ),
    }
}

fn verify_json(
    file: File,
    resume_id: Option<String>,
    path: Option<PathBuf>,
    size_bytes: u64,
) -> RecoveryPreflight {
    verify_json_bounded(file, resume_id, path, size_bytes, MAX_PREFLIGHT_JSON_BYTES)
}

fn verify_json_bounded(
    reader: impl Read,
    resume_id: Option<String>,
    path: Option<PathBuf>,
    size_bytes: u64,
    max_bytes: u64,
) -> RecoveryPreflight {
    if size_bytes > max_bytes {
        return RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes),
            "native session file exceeds preflight verification limit",
        );
    }
    let mut raw = Vec::new();
    let mut limited = reader.take(max_bytes.saturating_add(1));
    if let Err(err) = limited.read_to_end(&mut raw) {
        return RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes),
            format!("could not read native session file: {err}"),
        );
    }
    let read_bytes = raw.len() as u64;
    if read_bytes > max_bytes {
        return RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes.max(read_bytes)),
            "native session file exceeds preflight verification limit",
        );
    }
    let content = match String::from_utf8(raw) {
        Ok(text) => text,
        Err(err) => {
            return RecoveryPreflight::unavailable(
                resume_id,
                path,
                Some(size_bytes.max(read_bytes)),
                format!("native session file is not readable UTF-8: {err}"),
            );
        }
    };
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return RecoveryPreflight {
            status: RecoveryStatus::Empty,
            resume_id,
            path,
            size_bytes: Some(size_bytes),
            valid_records: Some(0),
            truncated_tail: false,
            reason: "native session file contains only whitespace".into(),
            recommended_action: RecoveryAction::ForkFresh,
        };
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(_) => RecoveryPreflight {
            status: RecoveryStatus::Ready,
            resume_id,
            path,
            size_bytes: Some(size_bytes.max(read_bytes)),
            valid_records: Some(1),
            truncated_tail: false,
            reason: "native session JSON parsed cleanly".into(),
            recommended_action: RecoveryAction::RetryResume,
        },
        Err(err) => RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes.max(read_bytes)),
            format!("native session JSON is malformed: {err}"),
        ),
    }
}

fn verify_json_lines(
    file: File,
    resume_id: Option<String>,
    path: Option<PathBuf>,
    size_bytes: u64,
) -> RecoveryPreflight {
    verify_json_lines_bounded(
        file,
        resume_id,
        path,
        size_bytes,
        MAX_PREFLIGHT_LINE_BYTES,
        MAX_PREFLIGHT_SCAN_BYTES,
    )
}

fn verify_json_lines_bounded(
    reader: impl Read,
    resume_id: Option<String>,
    path: Option<PathBuf>,
    size_bytes: u64,
    max_line_bytes: usize,
    max_scan_bytes: u64,
) -> RecoveryPreflight {
    if size_bytes > max_scan_bytes {
        return RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes),
            "native session transcript exceeds preflight scan limit",
        );
    }
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    let mut scanned_bytes: u64 = 0;
    let mut valid_records: usize = 0;
    let mut pending_bad_line = false;
    let mut saw_non_empty = false;

    loop {
        buf.clear();
        let remaining = max_scan_bytes.saturating_sub(scanned_bytes);
        let line_cap = usize::try_from(remaining)
            .map(|rem| rem.min(max_line_bytes))
            .unwrap_or(max_line_bytes);
        let read = match read_bounded_line(&mut reader, &mut buf, line_cap) {
            Ok(Some(n)) => n,
            Ok(None) => {
                let hit_scan_cap = remaining < (max_line_bytes as u64);
                let msg = if hit_scan_cap {
                    "native session transcript exceeds preflight scan limit"
                } else {
                    "native session transcript contains an oversized line"
                };
                return RecoveryPreflight::unavailable(
                    resume_id,
                    path,
                    Some(size_bytes.max(scanned_bytes)),
                    msg,
                );
            }
            Err(err) => {
                return RecoveryPreflight::unavailable(
                    resume_id,
                    path,
                    Some(size_bytes.max(scanned_bytes)),
                    format!("could not read native session transcript: {err}"),
                );
            }
        };
        if read == 0 {
            break;
        }
        scanned_bytes = scanned_bytes.saturating_add(read as u64);
        if scanned_bytes > max_scan_bytes {
            return RecoveryPreflight::unavailable(
                resume_id,
                path,
                Some(size_bytes.max(scanned_bytes)),
                "native session transcript exceeds preflight scan limit",
            );
        }
        let line_bytes = trim_ascii_whitespace(&buf);
        if line_bytes.is_empty() {
            continue;
        }
        if pending_bad_line {
            return RecoveryPreflight::unavailable(
                resume_id,
                path,
                Some(size_bytes.max(scanned_bytes)),
                "native session transcript has a corrupt line before end of file",
            );
        }
        saw_non_empty = true;
        match serde_json::from_slice::<serde_json::Value>(line_bytes) {
            Ok(_) => valid_records += 1,
            Err(_) => pending_bad_line = true,
        }
    }

    if !saw_non_empty {
        return RecoveryPreflight {
            status: RecoveryStatus::Empty,
            resume_id,
            path,
            size_bytes: Some(size_bytes),
            valid_records: Some(0),
            truncated_tail: false,
            reason: "native session transcript contains only whitespace".into(),
            recommended_action: RecoveryAction::ForkFresh,
        };
    }

    if valid_records == 0 {
        return RecoveryPreflight::unavailable(
            resume_id,
            path,
            Some(size_bytes),
            "native session transcript contains no valid JSON records",
        );
    }

    let reason = if pending_bad_line {
        format!(
            "native session transcript has {valid_records} valid record(s) with a truncated trailing line"
        )
    } else {
        format!("native session transcript has {valid_records} valid record(s)")
    };

    RecoveryPreflight {
        status: RecoveryStatus::Ready,
        resume_id,
        path,
        size_bytes: Some(size_bytes),
        valid_records: Some(valid_records),
        truncated_tail: pending_bad_line,
        reason,
        recommended_action: RecoveryAction::RetryResume,
    }
}

/// Reads bytes up to `\n` without allocating past `max_bytes`. Returns
/// `Ok(None)` when a single line exceeds `max_bytes`.
fn read_bounded_line(
    reader: &mut impl BufRead,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<Option<usize>> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(Some(total));
        }
        let (take, done) = match available.iter().position(|&b| b == b'\n') {
            Some(idx) => (idx + 1, true),
            None => (available.len(), false),
        };
        if total.saturating_add(take) > max_bytes {
            return Ok(None);
        }
        out.extend_from_slice(&available[..take]);
        reader.consume(take);
        total += take;
        if done {
            return Ok(Some(total));
        }
    }
}

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map(|idx| idx + 1)
        .unwrap_or(start);
    &bytes[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    const MIN_MS: i64 = 60_000;

    #[test]
    fn default_policy_switches_to_10m_above_three_active_harnesses() {
        let policy = IdlePolicy::default();
        assert_eq!(policy.effective_timeout_ms(0), Some(30 * 60_000));
        assert_eq!(policy.effective_timeout_ms(3), Some(30 * 60_000));
        assert_eq!(policy.effective_timeout_ms(4), Some(10 * 60_000));
        assert_eq!(IdlePolicy::disabled().effective_timeout_ms(5), None);
    }

    #[test]
    fn due_to_sleep_respects_busy_pinned_and_crowded_threshold() {
        let mut tracker = LifecycleTracker::default();
        let s1 = SessionId::new();
        let s2 = SessionId::new();
        let s3 = SessionId::new();
        let s4 = SessionId::new();

        tracker.register_running(s1, "claude", Some("res-1".into()), 0);
        tracker.register_running(s2, "codex", Some("res-2".into()), 2 * MIN_MS);
        tracker.register_running(s3, "pi", Some("res-3".into()), 0);
        tracker.set_busy(s3, true, 0);

        // With 3 active processes, threshold is 30 min.
        assert!(tracker.due_to_sleep(15 * MIN_MS).is_empty());

        // Adding a 4th resident process drops threshold to 10 min.
        tracker.register_running(s4, "opencode", None, 0);
        tracker.set_pin_awake(s4, true);

        let due = tracker.due_to_sleep(12 * MIN_MS);
        assert_eq!(due, vec![s1, s2]);

        // Busy sessions cannot be transitioned to Sleeping.
        assert!(!tracker.mark_sleeping(s3, None, 12 * MIN_MS));
        assert!(tracker.mark_sleeping(s1, None, 12 * MIN_MS));
        assert_eq!(tracker.active_process_count(), 3);
        assert_eq!(tracker.sleeping_count(), 1);

        // Back to 3 active processes, timeout returns to 30 min so s2 waits.
        assert!(tracker.due_to_sleep(15 * MIN_MS).is_empty());
        assert_eq!(tracker.due_to_sleep(32 * MIN_MS), vec![s2]);
    }

    #[test]
    fn wake_coalesces_concurrent_requests_and_preserves_resume_id() {
        let mut tracker = LifecycleTracker::default();
        let id = SessionId::new();
        assert_eq!(tracker.mark_wake(id, 100), WakeOutcome::Untracked);

        tracker.register_running(id, "claude", Some("ses_abc".into()), 100);
        assert_eq!(tracker.mark_wake(id, 200), WakeOutcome::AlreadyActive);
        assert_eq!(tracker.get(id).unwrap().last_activity_ms, 200);

        assert!(tracker.mark_sleeping(id, None, 500));
        assert_eq!(
            tracker.mark_wake(id, 600),
            WakeOutcome::ShouldSpawn {
                resume_id: Some("ses_abc".into())
            }
        );
        assert_eq!(tracker.mark_wake(id, 650), WakeOutcome::AlreadyWaking);

        // Backwards clock step does not rewind last_activity_ms or trigger sleep.
        tracker.register_running(id, "claude", Some("ses_abc".into()), 1_000);
        tracker.record_activity(id, 500);
        assert_eq!(tracker.get(id).unwrap().last_activity_ms, 1_000);
        assert!(tracker.due_to_sleep(100).is_empty());
    }

    #[test]
    fn preflight_classifies_missing_empty_ready_truncated_and_corrupt() {
        let dir = tempdir().unwrap();

        let missing = verify_session_file(
            Some("r1"),
            Some(&dir.path().join("missing.jsonl")),
            SessionFileFormat::JsonLines,
        );
        assert_eq!(missing.status, RecoveryStatus::Missing);
        assert_eq!(missing.recommended_action, RecoveryAction::ForkFresh);

        let no_resume = verify_session_file(
            Some("   "),
            Some(&dir.path().join("missing.jsonl")),
            SessionFileFormat::JsonLines,
        );
        assert_eq!(no_resume.status, RecoveryStatus::Unavailable);

        let empty_path = dir.path().join("empty.jsonl");
        File::create(&empty_path).unwrap();
        let empty =
            verify_session_file(Some("r1"), Some(&empty_path), SessionFileFormat::JsonLines);
        assert_eq!(empty.status, RecoveryStatus::Empty);

        let good_path = dir.path().join("good.jsonl");
        std::fs::write(&good_path, "{\"type\":\"init\"}\n{\"type\":\"turn\"}\n").unwrap();
        let good = verify_session_file(Some("r1"), Some(&good_path), SessionFileFormat::JsonLines);
        assert_eq!(good.status, RecoveryStatus::Ready);
        assert_eq!(good.valid_records, Some(2));
        assert!(!good.truncated_tail);
        assert_eq!(good.recommended_action, RecoveryAction::RetryResume);

        let truncated_path = dir.path().join("truncated.jsonl");
        std::fs::write(&truncated_path, "{\"type\":\"init\"}\n{\"type\":\"partial").unwrap();
        let truncated = verify_session_file(
            Some("r1"),
            Some(&truncated_path),
            SessionFileFormat::JsonLines,
        );
        assert_eq!(truncated.status, RecoveryStatus::Ready);
        assert_eq!(truncated.valid_records, Some(1));
        assert!(truncated.truncated_tail);

        let mid_corrupt_path = dir.path().join("mid-corrupt.jsonl");
        let mut f = File::create(&mid_corrupt_path).unwrap();
        writeln!(f, "{{\"ok\":1}}").unwrap();
        writeln!(f, "not json").unwrap();
        writeln!(f, "{{\"ok\":2}}").unwrap();
        let mid_corrupt = verify_session_file(
            Some("r1"),
            Some(&mid_corrupt_path),
            SessionFileFormat::JsonLines,
        );
        assert_eq!(mid_corrupt.status, RecoveryStatus::Unavailable);
        assert_eq!(mid_corrupt.recommended_action, RecoveryAction::ForkFresh);

        let json_path = dir.path().join("session.json");
        std::fs::write(&json_path, "{\"id\":\"s1\"}").unwrap();
        let json_ok = verify_session_file(Some("s1"), Some(&json_path), SessionFileFormat::Json);
        assert_eq!(json_ok.status, RecoveryStatus::Ready);

        let opaque_path = dir.path().join("opaque.bin");
        std::fs::write(&opaque_path, [0u8, 1, 2, 3]).unwrap();
        let opaque_ok =
            verify_session_file(Some("s1"), Some(&opaque_path), SessionFileFormat::Opaque);
        assert_eq!(opaque_ok.status, RecoveryStatus::Ready);

        let no_path = verify_session_file(Some("s1"), None, SessionFileFormat::JsonLines);
        assert_eq!(no_path.status, RecoveryStatus::Unavailable);
        assert!(!no_path.reason.to_ascii_lowercase().contains("harness"));
    }

    #[test]
    fn preflight_enforces_byte_caps_when_files_grow_mid_read() {
        let exact_json = b"{\"id\":1}";
        let ok_json = verify_json_bounded(
            std::io::Cursor::new(exact_json),
            Some("r1".into()),
            None,
            4,
            exact_json.len() as u64,
        );
        assert_eq!(ok_json.status, RecoveryStatus::Ready);

        // Metadata claimed 4 bytes, but stream holds more than max_bytes (8).
        let grown_json = b"{\"id\":123456789}";
        let over_json = verify_json_bounded(
            std::io::Cursor::new(grown_json),
            Some("r1".into()),
            None,
            4,
            8,
        );
        assert_eq!(over_json.status, RecoveryStatus::Unavailable);
        assert!(over_json.reason.contains("preflight verification limit"));

        // Exact cumulative scan limit passes.
        let exact_jsonl = b"{\"a\":1}\n{\"b\":2}\n";
        let ok_jsonl = verify_json_lines_bounded(
            std::io::Cursor::new(exact_jsonl),
            Some("r1".into()),
            None,
            8,
            32,
            exact_jsonl.len() as u64,
        );
        assert_eq!(ok_jsonl.status, RecoveryStatus::Ready);
        assert_eq!(ok_jsonl.valid_records, Some(2));

        // Stream grows past max_scan_bytes (16) even though initial metadata was 8.
        let grown_jsonl = b"{\"a\":1}\n{\"b\":2}\n{\"c\":3}\n";
        let over_scan = verify_json_lines_bounded(
            std::io::Cursor::new(grown_jsonl),
            Some("r1".into()),
            None,
            8,
            32,
            16,
        );
        assert_eq!(over_scan.status, RecoveryStatus::Unavailable);
        assert!(over_scan.reason.contains("preflight scan limit"));

        // Single line exceeding max_line_bytes (10) under a larger scan cap (64).
        let long_line = b"{\"key\":\"value_too_long\"}\n";
        let over_line = verify_json_lines_bounded(
            std::io::Cursor::new(long_line),
            Some("r1".into()),
            None,
            8,
            10,
            64,
        );
        assert_eq!(over_line.status, RecoveryStatus::Unavailable);
        assert!(over_line.reason.contains("oversized line"));
    }
}
