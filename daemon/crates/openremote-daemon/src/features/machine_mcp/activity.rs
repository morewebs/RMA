//! What agents did on this computer, for its owner: one entry per tool call,
//! with the diff or output behind it and the file as it was before, so an
//! edit can be undone.
//!
//! ```text
//! activity/
//!   log.jsonl        one record per line, a later line for an id replaces it
//!   details/<id>     the command, output and diff of one entry
//!   before/<id>      the file as it was before one edit
//! ```
//!
//! The list lives in memory and changes at once. Everything on disk, and the
//! diffs, are the work of one thread, in order, because the engine calls the
//! observer inline and must not wait for either.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use openremote_core::{fsx, now_ms};
use openremote_machine::{CallEnd, CallStart, FileChange, Observer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How much is kept. Fixed in the daemon; tests use smaller ones.
#[derive(Clone, Copy)]
pub struct Limits {
    pub entries: usize,
    /// All the files kept for undo, together.
    pub before_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: 1_000,
            before_bytes: 200 * 1024 * 1024,
        }
    }
}

const OUTPUT_BYTES: usize = 64 * 1024;
const DIFF_BYTES: usize = 128 * 1024;
/// A file past this is listed with its line counts and no diff.
const DIFFED_FILE_BYTES: usize = 4 * 1024 * 1024;
const DIFF_TIME: Duration = Duration::from_millis(500);
/// The log is rewritten once it holds this many lines per entry kept.
const LINES_PER_ENTRY: usize = 4;
/// Commands whose end was heard before the call that started them returned.
const EARLY_ENDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Undo {
    Available,
    Undone,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
}

/// One tool call, as the owner sees it. Times are Unix milliseconds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub agent: Agent,
    pub tool: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<usize>,
    pub undo: Undo,
}

/// What undoing an edit takes, besides the kept file itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    /// The file the agent left, by its sha256.
    after: String,
    /// `None` when the edit created the file.
    before_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Record {
    /// Counts up, so the log can be put in order whatever order it is in.
    seq: u64,
    entry: Entry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept: Option<Kept>,
    #[serde(skip)]
    call_id: String,
    /// The whole command, when the summary may have shortened it.
    #[serde(skip)]
    command: Option<String>,
}

#[derive(Default)]
struct State {
    /// Oldest first.
    records: VecDeque<Record>,
    next_seq: u64,
    /// Commands given by [`Activity::expect_command`], by call.
    commands: HashMap<String, String>,
    early_ends: VecDeque<(String, Option<i32>, bool)>,
}

/// The edit behind an entry, ready to be put back.
pub struct Undoable {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    /// The sha256 of the file as the agent left it.
    pub after: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoUndo {
    Unknown,
    AlreadyUndone,
    Unavailable,
}

enum Job {
    Log(String),
    Details {
        id: String,
        details: Value,
    },
    Edit {
        id: String,
        change: FileChange,
    },
    /// Reads what a command printed, for the entry of the call that began it.
    Output {
        id: String,
        read: Box<dyn FnOnce() -> Option<String> + Send>,
    },
    Forget {
        id: String,
        details: bool,
    },
    Flush(tokio::sync::oneshot::Sender<()>),
}

pub struct Activity {
    state: Arc<Mutex<State>>,
    jobs: mpsc::Sender<Job>,
    dir: PathBuf,
    limits: Limits,
    changed: Box<dyn Fn() + Send + Sync>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    openremote_cloud::sha256(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

impl Activity {
    /// Reads the list back. What was running when the daemon last went away
    /// is not running now. `changed` is called after every change.
    pub fn open(
        dir: PathBuf,
        limits: Limits,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let records = load(&dir, limits);
        let state = Arc::new(Mutex::new(State {
            next_seq: records.back().map_or(0, |r| r.seq + 1),
            records,
            ..State::default()
        }));
        let (jobs, inbox) = mpsc::channel();
        let keeper = Keeper {
            dir: dir.clone(),
            limits,
            state: Arc::clone(&state),
            log: None,
            lines: 0,
        };
        // Ends when the last sender goes, with this struct.
        let _ = std::thread::Builder::new()
            .name("machine-mcp-activity".into())
            .spawn(move || keeper.run(&inbox));
        Arc::new(Self {
            state,
            jobs,
            dir,
            limits,
            changed: Box::new(changed),
        })
    }

    /// The newest entries first.
    pub fn list(&self, limit: usize) -> Vec<Entry> {
        lock(&self.state)
            .records
            .iter()
            .rev()
            .take(limit)
            .map(|r| r.entry.clone())
            .collect()
    }

    pub fn entry(&self, id: &str) -> Option<Entry> {
        lock(&self.state)
            .records
            .iter()
            .find(|r| r.entry.id == id)
            .map(|r| r.entry.clone())
    }

    /// One entry with its command, output and diff.
    pub async fn details(&self, id: &str) -> Option<Value> {
        self.flush().await;
        let mut whole = serde_json::to_value(self.entry(id)?).ok()?;
        let stored = std::fs::read(self.dir.join("details").join(id))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Map<String, Value>>(&raw).ok());
        if let Some(stored) = stored {
            for (key, value) in stored {
                whole[key] = value;
            }
        }
        Some(whole)
    }

    /// A command that outlived its call has ended: what it printed in all
    /// takes the place of what that call returned. Read by the thread that
    /// owns the folder, because the log is a file too.
    pub fn keep_output(
        &self,
        task_id: &str,
        read: impl FnOnce() -> Option<String> + Send + 'static,
    ) {
        let id = lock(&self.state)
            .records
            .iter()
            .rev()
            .find(|r| r.entry.task_id.as_deref() == Some(task_id))
            .map(|r| r.entry.id.clone());
        if let Some(id) = id {
            self.send(Job::Output {
                id,
                read: Box::new(read),
            });
        }
    }

    /// The whole text of a command whose call is about to start.
    pub fn expect_command(&self, call_id: &str, command: &str) {
        lock(&self.state)
            .commands
            .insert(call_id.to_string(), clipped(command, OUTPUT_BYTES).0);
    }

    /// The call is over, whether or not it was ever seen to start.
    pub fn forget_command(&self, call_id: &str) {
        lock(&self.state).commands.remove(call_id);
    }

    pub async fn undoable(&self, id: &str) -> Result<Undoable, NoUndo> {
        self.flush().await;
        let (path, kept) = {
            let state = lock(&self.state);
            let record = state
                .records
                .iter()
                .find(|r| r.entry.id == id)
                .ok_or(NoUndo::Unknown)?;
            match (&record.entry.undo, &record.entry.path, &record.kept) {
                (Undo::Undone, ..) => return Err(NoUndo::AlreadyUndone),
                (Undo::Available, Some(path), Some(kept)) => (path.clone(), kept.clone()),
                _ => return Err(NoUndo::Unavailable),
            }
        };
        let before = match kept.before_bytes {
            Some(_) => Some(
                std::fs::read(self.dir.join("before").join(id)).map_err(|_| NoUndo::Unavailable)?,
            ),
            None => None,
        };
        Ok(Undoable {
            path,
            before,
            after: kept.after,
        })
    }

    pub fn undone(&self, id: &str) {
        self.update(
            |r| r.entry.id == id,
            |r| {
                r.entry.undo = Undo::Undone;
                r.kept = None;
            },
        );
        self.send(Job::Forget {
            id: id.to_string(),
            details: false,
        });
        (self.changed)();
    }

    /// Returns once everything so far is on disk.
    pub async fn flush(&self) {
        let (done, wait) = tokio::sync::oneshot::channel();
        self.send(Job::Flush(done));
        let _ = wait.await;
    }

    fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Changes the newest record that matches and logs it. Queued under the
    /// lock, so the log has the changes in the order they were made.
    fn update(
        &self,
        matches: impl Fn(&Record) -> bool,
        change: impl FnOnce(&mut Record),
    ) -> Option<Record> {
        self.update_in(&mut lock(&self.state), matches, change)
    }

    fn update_in(
        &self,
        state: &mut State,
        matches: impl Fn(&Record) -> bool,
        change: impl FnOnce(&mut Record),
    ) -> Option<Record> {
        let record = state.records.iter_mut().rev().find(|r| matches(r))?;
        change(record);
        let record = record.clone();
        self.log(&record);
        Some(record)
    }

    fn log(&self, record: &Record) {
        if let Ok(line) = serde_json::to_string(record) {
            self.send(Job::Log(line));
        }
    }

    /// Drops the oldest finished entries past the limit.
    fn trim(&self, state: &mut State) {
        while state.records.len() > self.limits.entries {
            let oldest = state
                .records
                .iter()
                .position(|r| r.entry.status != Status::Running)
                .unwrap_or(0);
            if let Some(record) = state.records.remove(oldest) {
                self.send(Job::Forget {
                    id: record.entry.id,
                    details: true,
                });
            }
        }
    }

    /// Lets go of the oldest kept files until the rest fit.
    fn trim_before(&self, state: &mut State) {
        let mut total: u64 = state.records.iter().map(kept_bytes).sum();
        for record in &mut state.records {
            if total <= self.limits.before_bytes {
                return;
            }
            let bytes = kept_bytes(record);
            if bytes == 0 {
                continue;
            }
            total -= bytes;
            record.kept = None;
            record.entry.undo = Undo::None;
            self.log(record);
            self.send(Job::Forget {
                id: record.entry.id.clone(),
                details: false,
            });
        }
    }
}

fn kept_bytes(record: &Record) -> u64 {
    record
        .kept
        .as_ref()
        .and_then(|k| k.before_bytes)
        .unwrap_or(0)
}

impl Observer for Activity {
    fn started(&self, start: &CallStart) {
        {
            let mut state = lock(&self.state);
            let command = state.commands.remove(&start.call_id);
            let seq = state.next_seq;
            state.next_seq += 1;
            let record = Record {
                seq,
                entry: Entry {
                    id: uuid::Uuid::new_v4().simple().to_string(),
                    at: now_ms(),
                    agent: Agent {
                        id: start.agent_id.clone(),
                        name: start.agent_name.clone(),
                    },
                    tool: start.tool.clone(),
                    summary: start.summary.clone(),
                    path: start.path.clone(),
                    status: Status::Running,
                    duration_ms: None,
                    exit_code: None,
                    task_id: None,
                    added: None,
                    removed: None,
                    undo: Undo::None,
                },
                kept: None,
                call_id: start.call_id.clone(),
                command,
            };
            self.log(&record);
            if let Some(command) = &record.command {
                self.send(Job::Details {
                    id: record.entry.id.clone(),
                    details: json!({ "command": command }),
                });
            }
            state.records.push_back(record);
            self.trim(&mut state);
        }
        (self.changed)();
    }

    fn ended(&self, end: &CallEnd) {
        // One lock for both halves: a task that ends in between would find no
        // entry and leave this one running for good.
        let mut state = lock(&self.state);
        let early = end.task_id.as_ref().and_then(|task| {
            let at = state.early_ends.iter().position(|(id, ..)| id == task)?;
            state.early_ends.remove(at)
        });
        let record = self.update_in(
            &mut state,
            |r| r.call_id == end.call_id && r.entry.status == Status::Running,
            |r| {
                let entry = &mut r.entry;
                entry.duration_ms = Some(end.duration_ms);
                entry.exit_code = end.exit_code;
                entry.status = if end.stopped {
                    Status::Stopped
                } else if end.failed || end.exit_code.is_some_and(|code| code != 0) {
                    Status::Failed
                } else {
                    Status::Done
                };
                // Reading a task's output also names a running task, but only
                // the call that started it lasts as long as the task does.
                if end.task_id.is_some()
                    && !matches!(entry.tool.as_str(), "TaskOutput" | "TaskStop")
                {
                    entry.task_id = end.task_id.clone();
                    entry.duration_ms = None;
                    entry.status = Status::Running;
                    if let Some((_, exit_code, stopped)) = &early {
                        finish_task(entry, *exit_code, *stopped);
                    }
                }
                if let Some(change) = &end.change {
                    entry.path = Some(change.path.clone());
                    entry.added = Some(change.added);
                    entry.removed = Some(change.removed);
                    if change.before.as_deref() != Some(change.after.as_slice()) {
                        entry.undo = Undo::Available;
                        r.kept = Some(Kept {
                            after: sha256_hex(&change.after),
                            before_bytes: change.before.as_ref().map(|b| b.len() as u64),
                        });
                    }
                }
            },
        );
        drop(state);
        if let Some(record) = record {
            let id = record.entry.id.clone();
            let mut details = json!({});
            if let Some(command) = &record.command {
                details["command"] = json!(command);
            }
            // What a Read returned is the file itself: the path says it all.
            let quiet = matches!(record.entry.tool.as_str(), "Read" | "OpenProject");
            if !quiet || end.failed {
                put_output(&mut details, &text_of(&end.result));
            }
            self.send(Job::Details {
                id: id.clone(),
                details,
            });
            if let Some(change) = &end.change {
                self.send(Job::Edit {
                    id,
                    change: change.clone(),
                });
                self.trim_before(&mut lock(&self.state));
            }
        }
        (self.changed)();
    }

    fn task_ended(&self, task_id: &str, exit_code: Option<i32>, stopped: bool) {
        let mut state = lock(&self.state);
        let known = self.update_in(
            &mut state,
            |r| r.entry.task_id.as_deref() == Some(task_id) && r.entry.status == Status::Running,
            |r| finish_task(&mut r.entry, exit_code, stopped),
        );
        if known.is_none() {
            state
                .early_ends
                .push_back((task_id.to_string(), exit_code, stopped));
            if state.early_ends.len() > EARLY_ENDS {
                state.early_ends.pop_front();
            }
        }
        drop(state);
        (self.changed)();
    }
}

fn finish_task(entry: &mut Entry, exit_code: Option<i32>, stopped: bool) {
    entry.duration_ms = u64::try_from(now_ms() - entry.at).ok();
    entry.exit_code = exit_code;
    entry.status = match exit_code {
        _ if stopped => Status::Stopped,
        Some(0) => Status::Done,
        _ => Status::Failed,
    };
}

/// Sets an entry's output, in place of any it had.
pub fn put_output(details: &mut Value, output: &str) {
    let (output, cut) = clipped(output, OUTPUT_BYTES);
    details["output"] = json!(output);
    if cut {
        details["output_truncated"] = json!(true);
    } else if let Some(details) = details.as_object_mut() {
        details.remove("output_truncated");
    }
}

/// The text an MCP tool result carries.
fn text_of(result: &Value) -> String {
    let mut out = String::new();
    for part in result["content"].as_array().into_iter().flatten() {
        if !out.is_empty() {
            out.push('\n');
        }
        match part["text"].as_str() {
            Some(text) => out.push_str(text),
            None => out.push_str("[picture]"),
        }
    }
    out
}

/// At most `max` bytes, cut between characters, and whether it was cut.
fn clipped(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

/// A file's text, when it is text: UTF-8, or UTF-16 with its mark.
fn decoded(bytes: &[u8]) -> Option<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| unit([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            let text = std::str::from_utf8(bytes).ok()?;
            (!text.contains('\0')).then(|| text.to_string())
        }
    }
}

/// The unified diff of an edit, or `None` for a file that has none to show.
fn diff_of(change: &FileChange) -> Option<String> {
    let before = change.before.as_deref().unwrap_or_default();
    if before.len().max(change.after.len()) > DIFFED_FILE_BYTES {
        return None;
    }
    let (before, after) = (decoded(before)?, decoded(&change.after)?);
    let diff = similar::TextDiff::configure()
        .timeout(DIFF_TIME)
        .diff_lines(&before, &after);
    Some(diff.unified_diff().context_radius(3).to_string())
}

/// The log as it stands, cleaned up: the newest entries only, nothing
/// running, and no file on disk that no entry owns.
fn load(dir: &Path, limits: Limits) -> VecDeque<Record> {
    let raw = match std::fs::read(dir.join("log.jsonl")) {
        Ok(raw) => raw,
        Err(_) => return VecDeque::new(),
    };
    let mut records: Vec<Record> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for line in raw.split(|b| *b == b'\n') {
        // A line cut short by a crash is not a record.
        let Ok(record) = serde_json::from_slice::<Record>(line) else {
            continue;
        };
        match at.get(&record.entry.id) {
            Some(&i) => records[i] = record,
            None => {
                at.insert(record.entry.id.clone(), records.len());
                records.push(record);
            }
        }
    }
    // A dropped entry's last line can follow a rewrite that left it out.
    records.sort_by_key(|r| r.seq);
    let extra = records.len().saturating_sub(limits.entries);
    let mut records: VecDeque<Record> = records.into_iter().skip(extra).collect();
    for record in &mut records {
        if record.entry.status == Status::Running {
            record.entry.status = Status::Stopped;
        }
        let missing = record.kept.as_ref().is_none_or(|kept| {
            kept.before_bytes.is_some() && !dir.join("before").join(&record.entry.id).is_file()
        });
        if record.entry.undo == Undo::Available && missing {
            record.entry.undo = Undo::None;
            record.kept = None;
        }
    }
    let kept = |folder: &str| -> HashSet<&str> {
        records
            .iter()
            .filter(|r| folder == "details" || r.kept.is_some())
            .map(|r| r.entry.id.as_str())
            .collect()
    };
    for folder in ["details", "before"] {
        let owned = kept(folder);
        for file in std::fs::read_dir(dir.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            if !file.file_name().to_str().is_some_and(|n| owned.contains(n)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
    let _ = write_log(dir, &records);
    records
}

fn write_log(dir: &Path, records: &VecDeque<Record>) -> io::Result<()> {
    let mut out = Vec::new();
    for record in records {
        serde_json::to_writer(&mut out, record).map_err(io::Error::other)?;
        out.push(b'\n');
    }
    fsx::create_private_dir(dir)?;
    fsx::write_private(&dir.join("log.jsonl"), &out)
}

/// The thread that owns the folder.
struct Keeper {
    dir: PathBuf,
    limits: Limits,
    state: Arc<Mutex<State>>,
    log: Option<File>,
    lines: usize,
}

impl Keeper {
    fn run(mut self, inbox: &mpsc::Receiver<Job>) {
        while let Ok(job) = inbox.recv() {
            match job {
                Job::Log(line) => {
                    if let Err(e) = self.append(&line) {
                        crate::shutdown::note(&format!(
                            "warning: could not save what agents did on this computer: {e}"
                        ));
                    }
                }
                Job::Details { id, details } => {
                    let _ = self.write("details", &id, details.to_string().as_bytes());
                }
                Job::Edit { id, change } => self.edit(&id, &change),
                Job::Output { id, read } => {
                    if let Some(output) = read() {
                        self.change_details(&id, |details| put_output(details, &output));
                    }
                }
                Job::Forget { id, details } => {
                    let _ = std::fs::remove_file(self.dir.join("before").join(&id));
                    if details {
                        let _ = std::fs::remove_file(self.dir.join("details").join(&id));
                    }
                }
                Job::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }

    fn append(&mut self, line: &str) -> io::Result<()> {
        if self.log.is_none() || self.lines >= self.limits.entries * LINES_PER_ENTRY {
            // Closed first: Windows does not replace an open file.
            self.log = None;
            let records = lock(&self.state).records.clone();
            write_log(&self.dir, &records)?;
            self.lines = records.len();
            self.log = Some(
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(self.dir.join("log.jsonl"))?,
            );
        }
        self.lines += 1;
        if let Some(log) = &mut self.log {
            log.write_all(format!("{line}\n").as_bytes())?;
        }
        Ok(())
    }

    fn write(&self, folder: &str, id: &str, bytes: &[u8]) -> io::Result<()> {
        let folder = self.dir.join(folder);
        fsx::create_private_dir(&self.dir)?;
        fsx::create_private_dir(&folder)?;
        fsx::write_private(&folder.join(id), bytes)
    }

    fn edit(&mut self, id: &str, change: &FileChange) {
        let wanted = lock(&self.state)
            .records
            .iter()
            .any(|r| r.entry.id == id && r.kept.is_some());
        if let (true, Some(before)) = (wanted, &change.before) {
            if self.write("before", id, before).is_err() {
                // Without the old file there is nothing to put back.
                let line = {
                    let mut state = lock(&self.state);
                    state
                        .records
                        .iter_mut()
                        .find(|r| r.entry.id == id)
                        .and_then(|record| {
                            record.kept = None;
                            record.entry.undo = Undo::None;
                            serde_json::to_string(record).ok()
                        })
                };
                if let Some(line) = line {
                    let _ = self.append(&line);
                }
            }
        }
        let Some(diff) = diff_of(change) else {
            return;
        };
        let (diff, cut) = clipped(&diff, DIFF_BYTES);
        self.change_details(id, |details| {
            details["diff"] = json!(diff);
            if cut {
                details["diff_truncated"] = json!(true);
            }
        });
    }

    /// Changes what is stored for an entry, unless it has left the list.
    fn change_details(&self, id: &str, change: impl FnOnce(&mut Value)) {
        if !lock(&self.state).records.iter().any(|r| r.entry.id == id) {
            return;
        }
        let mut details = std::fs::read(self.dir.join("details").join(id))
            .ok()
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .unwrap_or_else(|| json!({}));
        change(&mut details);
        let _ = self.write("details", id, details.to_string().as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path, limits: Limits) -> Arc<Activity> {
        Activity::open(dir.to_path_buf(), limits, || {})
    }

    fn start(activity: &Activity, call: &str, tool: &str) {
        activity.started(&CallStart {
            call_id: call.into(),
            agent_id: "a1".into(),
            agent_name: "Claude".into(),
            tool: tool.into(),
            summary: format!("{tool} {call}"),
            path: None,
        });
    }

    fn end(call: &str) -> CallEnd {
        CallEnd {
            call_id: call.into(),
            failed: false,
            stopped: false,
            duration_ms: 5,
            exit_code: None,
            task_id: None,
            change: None,
            result: json!({"content": [{"type": "text", "text": "ok"}]}),
        }
    }

    fn edit(activity: &Activity, call: &str, before: Option<&str>, after: &str) -> String {
        start(activity, call, "Edit");
        activity.ended(&CallEnd {
            change: Some(FileChange {
                path: PathBuf::from("/work/a.txt"),
                before: before.map(|b| b.as_bytes().to_vec()),
                after: after.as_bytes().to_vec(),
                added: 1,
                removed: 1,
            }),
            ..end(call)
        });
        activity.list(1)[0].id.clone()
    }

    #[tokio::test]
    async fn an_edit_survives_a_restart_with_its_diff_and_can_be_undone() {
        let tmp = tempfile::TempDir::new().unwrap();
        let first = open(tmp.path(), Limits::default());
        let id = edit(&first, "c1", Some("one\ntwo\n"), "one\n2\n");
        first.flush().await;
        drop(first);

        let again = open(tmp.path(), Limits::default());
        let whole = again.details(&id).await.expect("still listed");
        assert_eq!(whole["status"], "done");
        assert_eq!(whole["undo"], "available");
        assert_eq!(whole["added"], 1);
        let diff = whole["diff"].as_str().expect("a diff");
        assert!(diff.contains("-two") && diff.contains("+2"), "{diff}");
        let undo = again.undoable(&id).await.expect("undoable");
        assert_eq!(undo.before.as_deref(), Some(&b"one\ntwo\n"[..]));
        assert_eq!(undo.after, sha256_hex(b"one\n2\n"));

        again.undone(&id);
        again.flush().await;
        assert_eq!(again.undoable(&id).await.err(), Some(NoUndo::AlreadyUndone));
        assert!(
            !tmp.path().join("before").join(&id).exists(),
            "the kept file goes once it is put back"
        );
    }

    #[tokio::test]
    async fn what_was_running_when_the_daemon_died_is_stopped_after_it() {
        let tmp = tempfile::TempDir::new().unwrap();
        let first = open(tmp.path(), Limits::default());
        first.expect_command("c1", "cargo build\ncargo test");
        start(&first, "c1", "Bash");
        assert_eq!(first.list(9)[0].status, Status::Running);
        first.flush().await;
        // The daemon died while writing the next line.
        std::fs::OpenOptions::new()
            .append(true)
            .open(tmp.path().join("log.jsonl"))
            .unwrap()
            .write_all(b"{\"entry\":{\"id\":\"half")
            .unwrap();

        let again = open(tmp.path(), Limits::default());
        let list = again.list(9);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, Status::Stopped);
        let whole = again.details(&list[0].id).await.unwrap();
        assert_eq!(whole["command"], "cargo build\ncargo test");
        // And what comes next is readable after another restart.
        start(&again, "c2", "Glob");
        again.ended(&end("c2"));
        again.flush().await;
        assert_eq!(open(tmp.path(), Limits::default()).list(9).len(), 2);
    }

    #[test]
    fn a_command_that_outlives_its_call_runs_until_its_task_ends() {
        let tmp = tempfile::TempDir::new().unwrap();
        let activity = open(tmp.path(), Limits::default());
        let handed_over = |call: &str, task: &str| CallEnd {
            task_id: Some(task.into()),
            ..end(call)
        };
        start(&activity, "c1", "Bash");
        activity.ended(&handed_over("c1", "t1"));
        assert_eq!(activity.list(1)[0].status, Status::Running);
        // Looking at a running task is over when the look is.
        start(&activity, "c2", "TaskOutput");
        activity.ended(&handed_over("c2", "t1"));
        assert_eq!(activity.list(1)[0].status, Status::Done);

        activity.task_ended("t1", Some(3), false);
        let first = &activity.list(9)[1];
        assert_eq!((first.status, first.exit_code), (Status::Failed, Some(3)));

        // Its end can be heard before the call that started it returns.
        start(&activity, "c3", "Bash");
        activity.task_ended("t3", None, true);
        activity.ended(&handed_over("c3", "t3"));
        assert_eq!(activity.list(1)[0].status, Status::Stopped);
    }

    #[tokio::test]
    async fn the_whole_output_of_a_long_command_replaces_what_its_call_returned() {
        let tmp = tempfile::TempDir::new().unwrap();
        let activity = open(tmp.path(), Limits::default());
        activity.expect_command("c1", "cargo build");
        start(&activity, "c1", "Bash");
        activity.ended(&CallEnd {
            task_id: Some("t1".into()),
            result: json!({"content": [
                {"type": "text", "text": "x".repeat(OUTPUT_BYTES + 1)}
            ]}),
            ..end("c1")
        });
        let id = activity.list(1)[0].id.clone();
        let whole = activity.details(&id).await.unwrap();
        assert_eq!(whole["output_truncated"], true);

        activity.task_ended("t1", Some(1), false);
        activity.keep_output("t1", || Some("compiling\nerror: no".into()));
        // One nobody started, and one whose log is gone, change nothing.
        activity.keep_output("t9", || Some("not this".into()));
        activity.keep_output("t1", || None);
        activity.flush().await;
        drop(activity);

        let again = open(tmp.path(), Limits::default());
        let whole = again.details(&id).await.unwrap();
        assert_eq!(whole["output"], "compiling\nerror: no");
        assert_eq!(whole["command"], "cargo build");
        assert_eq!(whole["exit_code"], 1);
        assert!(whole.get("output_truncated").is_none(), "{whole}");
    }

    #[tokio::test]
    async fn the_list_and_the_kept_files_stay_within_their_limits() {
        let tmp = tempfile::TempDir::new().unwrap();
        let limits = Limits {
            entries: 5,
            before_bytes: 25,
        };
        let activity = open(tmp.path(), limits);
        let ids: Vec<String> = (0..40)
            .map(|n| edit(&activity, &format!("c{n}"), Some("ten bytes!"), "x"))
            .collect();
        activity.flush().await;
        let list = activity.list(99);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].id, ids[39], "newest first");
        let undo: Vec<Undo> = list.iter().map(|e| e.undo).collect();
        assert_eq!(
            undo,
            [
                Undo::Available,
                Undo::Available,
                Undo::None,
                Undo::None,
                Undo::None
            ],
            "two ten byte files fit in twenty five bytes"
        );
        let files = |folder: &str| std::fs::read_dir(tmp.path().join(folder)).unwrap().count();
        assert_eq!(files("before"), 2);
        assert_eq!(files("details"), 5);
        let log = std::fs::read_to_string(tmp.path().join("log.jsonl")).unwrap();
        assert!(log.lines().count() <= limits.entries * (LINES_PER_ENTRY + 1));

        let again: Vec<String> = open(tmp.path(), limits)
            .list(99)
            .into_iter()
            .map(|e| e.id)
            .collect();
        let now: Vec<String> = list.into_iter().map(|e| e.id).collect();
        assert_eq!(again, now);
    }

    #[tokio::test]
    async fn what_a_read_returned_is_not_kept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let activity = open(tmp.path(), Limits::default());
        start(&activity, "c1", "Read");
        activity.ended(&end("c1"));
        start(&activity, "c2", "Grep");
        activity.ended(&end("c2"));
        let list = activity.list(9);
        let read = activity.details(&list[1].id).await.unwrap();
        assert!(read.get("output").is_none(), "{read}");
        let grep = activity.details(&list[0].id).await.unwrap();
        assert_eq!(grep["output"], "ok");
    }
}
