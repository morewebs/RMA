use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::args::Args;
use crate::catalog::{self, TASK_OUTPUT, TASK_STOP};
use crate::files::FileTools;
use crate::paths::resolve;
use crate::result::{CallCtx, Outcome};
use crate::shell::{self, Shell, cancelled, lock, one_line};
use crate::{Access, CallEnd, CallStart, Observer};

/// How long an answer is kept for a repeat of its call.
const KEEP_ANSWER: Duration = Duration::from_secs(5 * 60);
const MAX_ANSWERS: usize = 256;
/// The most characters of all kept answers together. Pictures are large.
const MAX_KEPT: usize = 32 * 1024 * 1024;
/// The most cancels remembered for calls that have not arrived.
const MAX_EARLY: usize = 256;
/// The most a file tool may take. Commands have their own, shorter limit.
const FILE_LIMIT: Duration = Duration::from_secs(50);
/// How long [`Engine::stop_all`] waits for calls that do not stop.
const STOP_WAIT: Duration = Duration::from_secs(15);

/// Where the engine lives and what it knows about its surroundings.
pub struct EngineOptions {
    /// The engine's own folder: command logs, nothing else.
    pub dir: PathBuf,
    /// Folders file tools refuse (the RMA data folder), except [`Self::dir`].
    pub private_dirs: Vec<PathBuf>,
    pub observer: Arc<dyn Observer>,
}

/// What this computer is, as told to agents. Read fresh for each describe.
#[derive(Clone, Debug)]
pub struct Computer {
    pub name: String,
    /// Where commands start and relative paths begin. Exists and is absolute.
    pub start_in: PathBuf,
    /// Folders the user works in, most recent first.
    pub projects: Vec<PathBuf>,
}

/// The answer to `describe`.
#[derive(Clone, Debug, Serialize)]
pub struct Description {
    pub instructions: String,
    pub tools: Vec<Value>,
}

/// One tool call from one agent.
#[derive(Clone, Debug)]
pub struct Call {
    /// Unique per call; a repeat joins the first.
    pub call_id: String,
    /// One conversation of an app, as far as the app tells them apart.
    pub agent_id: String,
    /// The app, the same in all its conversations. Some apps open a new
    /// conversation for every call, so what must last is kept under this.
    pub client_id: String,
    pub agent_name: String,
    pub tool: String,
    pub arguments: Value,
    /// From `Engine::admit`, taken before the caller checked whether calls
    /// are allowed. `None` skips the check.
    pub admission: Option<Admission>,
}

/// Proof of when a call was let in. A `stop_all` after that refuses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    stops: u64,
}

/// A command that still runs something, or did within the last hour.
#[derive(Clone, Debug, Serialize)]
pub struct TaskView {
    pub id: String,
    pub agent_id: String,
    pub client_id: String,
    pub agent_name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub started_at_ms: i64,
    /// True until the command and everything it started are gone.
    pub running: bool,
    /// Set once the command itself has ended, which can be while something it
    /// started still runs.
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error("the file changed after the agent's edit")]
    ChangedSince,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The tools. Cheap to clone, shared by every agent.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    files: FileTools,
    shell: Shell,
    observer: Arc<dyn Observer>,
    calls: Mutex<Calls>,
}

/// Agent and call id: one agent never gets another's answer.
type Key = (String, String);

struct Calls {
    entries: HashMap<Key, Entry>,
    /// Cancels that came before their call, and when.
    early: HashMap<Key, Instant>,
    /// How often everything was stopped.
    stops: u64,
    /// How long answers and early cancels are kept.
    keep: Duration,
    /// Somebody is waiting to clean up.
    cleaning: bool,
}

/// A call that is running, or whose answer is kept for a repeat.
struct Entry {
    cancel: watch::Sender<bool>,
    answer: watch::Receiver<Option<Answer>>,
}

#[derive(Clone)]
struct Answer {
    result: Arc<Value>,
    stopped: bool,
    at: Instant,
    /// Characters of text and picture data.
    size: usize,
}

impl Answer {
    fn new(result: Value, stopped: bool) -> Self {
        let parts = result["content"].as_array().map_or(&[][..], Vec::as_slice);
        let texts = parts
            .iter()
            .filter_map(|part| part["text"].as_str().or(part["data"].as_str()));
        Self {
            size: texts.map(str::len).sum(),
            result: Arc::new(result),
            stopped,
            at: Instant::now(),
        }
    }
}

impl Entry {
    fn running(&self) -> bool {
        // Without a sender there will be no answer any more.
        self.answer.borrow().is_none() && self.answer.has_changed().is_ok()
    }

    fn age(&self) -> Option<Duration> {
        self.answer
            .borrow()
            .as_ref()
            .map(|answer| answer.at.elapsed())
    }

    fn size(&self) -> usize {
        self.answer
            .borrow()
            .as_ref()
            .map_or(0, |answer| answer.size)
    }
}

impl Default for Calls {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            early: HashMap::new(),
            stops: 0,
            keep: KEEP_ANSWER,
            cleaning: false,
        }
    }
}

impl Calls {
    /// Forgets what is old, and the oldest answers when there are too many or
    /// they take too much room.
    fn make_room(&mut self) {
        let keep = self.keep;
        self.early.retain(|_, at| at.elapsed() < keep);
        self.entries
            .retain(|_, entry| entry.running() || entry.age().is_some_and(|age| age < keep));
        let mut size: usize = self.entries.values().map(Entry::size).sum();
        while self.entries.len() >= MAX_ANSWERS || size > MAX_KEPT {
            let oldest = self
                .entries
                .iter()
                .filter_map(|(key, entry)| Some((entry.age()?, key.clone())))
                .max_by_key(|(age, _)| *age);
            let Some((_, key)) = oldest else { return };
            size -= self.entries.remove(&key).map_or(0, |entry| entry.size());
        }
    }

    /// Remembers a cancel whose call has not arrived yet.
    fn cancel_early(&mut self, key: Key) {
        self.make_room();
        if self.early.len() >= MAX_EARLY {
            let oldest = self.early.iter().min_by_key(|(_, at)| **at);
            if let Some(key) = oldest.map(|(key, _)| key.clone()) {
                self.early.remove(&key);
            }
        }
        self.early.insert(key, Instant::now());
    }
}

/// Cleans up while no call comes that would do it. Does not keep the engine
/// alive.
fn clean_later(inner: &Arc<Inner>) {
    let keep = {
        let mut calls = lock(&inner.calls);
        if std::mem::replace(&mut calls.cleaning, true) {
            return;
        }
        calls.keep
    };
    let engine: Weak<Inner> = Arc::downgrade(inner);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(keep).await;
            let Some(inner) = engine.upgrade() else {
                return;
            };
            let mut calls = lock(&inner.calls);
            calls.make_room();
            if calls.entries.is_empty() && calls.early.is_empty() {
                calls.cleaning = false;
                return;
            }
        }
    });
}

impl Engine {
    /// Must run inside a Tokio runtime. Does no slow work.
    pub fn new(options: EngineOptions) -> Self {
        Self {
            inner: Arc::new(Inner {
                files: FileTools::new(options.private_dirs, options.dir.clone()),
                shell: Shell::new(options.dir, options.observer.clone()),
                observer: options.observer,
                calls: Mutex::default(),
            }),
        }
    }

    /// Changes how long a call waits for its command, which is 45 seconds.
    #[doc(hidden)]
    #[must_use]
    pub fn with_foreground_limit(self, limit: Duration) -> Self {
        self.inner.shell.set_foreground(limit);
        self
    }

    /// Runs commands in PowerShell even if there is a Git Bash.
    #[cfg(windows)]
    #[doc(hidden)]
    #[must_use]
    pub fn with_power_shell(self) -> Self {
        self.inner
            .shell
            .use_program(shell::ShellProgram::power_shell());
        self
    }

    /// The shell commands run in, for the owner's page: "Git Bash", "zsh".
    pub fn shell_name(&self) -> String {
        self.inner.shell.program().name()
    }

    pub async fn describe(&self, computer: &Computer, access: Access) -> Description {
        if access >= Access::Full {
            self.inner.shell.prepare();
        }
        catalog::describe(computer, access, self.inner.shell.program())
    }

    /// Take this first, then check whether calls are allowed, then `call`.
    pub fn admit(&self) -> Admission {
        Admission {
            stops: lock(&self.inner.calls).stops,
        }
    }

    /// Runs a call and returns an MCP tool result. Never panics, never takes
    /// longer than about 50 seconds. A tool failure is a result with
    /// `isError: true`.
    ///
    /// The call goes on if the returned future is dropped, so that a repeat
    /// with the same `call_id` still gets its answer.
    pub async fn call(&self, computer: &Computer, access: Access, call: Call) -> Value {
        let key = (call.agent_id.clone(), call.call_id.clone());
        let mut answer = {
            let mut calls = lock(&self.inner.calls);
            calls.make_room();
            let stops = calls.stops;
            if let Some(entry) = calls.entries.get(&key) {
                entry.answer.clone()
            } else if calls.early.remove(&key).is_some()
                || call
                    .admission
                    .is_some_and(|admission| admission.stops != stops)
            {
                let outcome = Outcome::stopped("Stopped before it started.");
                let done = Answer::new(outcome.to_mcp(), true);
                // Kept, so that a repeat does not start it after all.
                let answer = watch::channel(Some(done)).1;
                calls.entries.insert(
                    key,
                    Entry {
                        cancel: watch::channel(true).0,
                        answer: answer.clone(),
                    },
                );
                answer
            } else {
                let (cancel, cancelled) = watch::channel(false);
                let (send, answer) = watch::channel(None);
                calls.entries.insert(
                    key,
                    Entry {
                        cancel,
                        answer: answer.clone(),
                    },
                );
                let engine = self.clone();
                let computer = computer.clone();
                tokio::spawn(async move {
                    let done = engine.perform(&computer, access, call, cancelled).await;
                    send.send_replace(Some(done));
                    lock(&engine.inner.calls).make_room();
                });
                answer
            }
        };
        clean_later(&self.inner);
        given(&mut answer).await
    }

    /// The answer of a call that was made before under this id, once there is
    /// one. `None` when there was no such call.
    pub async fn join(&self, agent_id: &str, call_id: &str) -> Option<Value> {
        let key = (agent_id.to_owned(), call_id.to_owned());
        let mut answer = {
            let calls = lock(&self.inner.calls);
            calls.entries.get(&key)?.answer.clone()
        };
        Some(given(&mut answer).await)
    }

    /// Answers a call that cannot start with `why`, and any repeat of it too.
    /// If it was started before, the answer is that of the first run.
    pub async fn refuse(&self, agent_id: &str, call_id: &str, why: &str) -> Value {
        let key = (agent_id.to_owned(), call_id.to_owned());
        let mut answer = {
            let mut calls = lock(&self.inner.calls);
            calls.make_room();
            calls.early.remove(&key);
            let refused = || {
                let done = Answer::new(Outcome::fail(why).to_mcp(), false);
                Entry {
                    cancel: watch::channel(false).0,
                    answer: watch::channel(Some(done)).1,
                }
            };
            let entry = calls.entries.entry(key).or_insert_with(refused);
            entry.answer.clone()
        };
        clean_later(&self.inner);
        given(&mut answer).await
    }

    /// Stops a running call, if this agent made it, and the command it runs.
    /// Returns when it has ended. A Write or Edit is not cut short: it is
    /// over in a moment, and half of one would be worse.
    ///
    /// False when no such call is running. If it has not arrived yet, it will
    /// not start when it does.
    pub async fn cancel(&self, agent_id: &str, call_id: &str) -> bool {
        let running = {
            let mut calls = lock(&self.inner.calls);
            let key = (agent_id.to_owned(), call_id.to_owned());
            match calls.entries.get(&key) {
                Some(entry) if entry.running() => {
                    entry.cancel.send_replace(true);
                    Some(entry.answer.clone())
                }
                Some(_) => return false,
                None => {
                    calls.cancel_early(key);
                    None
                }
            }
        };
        let Some(mut answer) = running else {
            clean_later(&self.inner);
            return false;
        };
        let done = answer.wait_for(Option::is_some).await;
        done.is_ok_and(|answer| answer.as_ref().is_some_and(|answer| answer.stopped))
    }

    /// Every command that still runs something, also when the command itself
    /// is done and left a server behind, and those that ended lately.
    pub fn tasks(&self) -> Vec<TaskView> {
        self.inner.shell.tasks()
    }

    /// What a task has printed, for the owner: all of it, or its start and end
    /// when it is long. The agent still gets its output.
    pub fn task_output(&self, task_id: &str) -> Option<String> {
        self.inner.shell.whole_output(task_id)
    }

    /// Stops a task and everything it started or left running. False when
    /// nothing of it was running, or some of it would not end.
    pub async fn stop_task(&self, task_id: &str) -> bool {
        self.inner.shell.stop_task(task_id).await
    }

    /// Whether a task or something it left running still runs.
    pub fn is_active(&self, task_id: &str) -> bool {
        self.inner.shell.is_active(task_id)
    }

    /// Stops every task and every running call, and returns when their
    /// processes are gone. Calls let in before this are refused, later ones are
    /// accepted. False when something would not end.
    pub async fn stop_all(&self) -> bool {
        let running: Vec<_> = {
            let mut calls = lock(&self.inner.calls);
            calls.stops += 1;
            calls
                .entries
                .values()
                .filter(|entry| entry.running())
                .map(|entry| {
                    entry.cancel.send_replace(true);
                    entry.answer.clone()
                })
                .collect()
        };
        self.inner.shell.stop_all().await;
        let answered = tokio::time::timeout(STOP_WAIT, async {
            for mut answer in running {
                let _ = answer.wait_for(Option::is_some).await;
            }
        })
        .await;
        // A call that was just handing its command over has done so by now.
        self.inner.shell.stop_all().await && answered.is_ok()
    }

    /// Puts a file back to `before` if it still holds `after`, under the same
    /// lock edits take. `before: None` deletes it.
    pub async fn undo(
        &self,
        path: &Path,
        before: Option<&[u8]>,
        after: &[u8],
    ) -> Result<(), UndoError> {
        self.inner.files.undo(path, before, after).await
    }

    async fn perform(
        &self,
        computer: &Computer,
        access: Access,
        call: Call,
        cancel: watch::Receiver<bool>,
    ) -> Answer {
        let begun = Instant::now();
        let observer = &self.inner.observer;
        let (summary, path) = catch_unwind(AssertUnwindSafe(|| self.summary(computer, &call)))
            .unwrap_or_else(|_| (call.tool.clone(), None));
        observer.started(&CallStart {
            call_id: call.call_id.clone(),
            agent_id: call.agent_id.clone(),
            agent_name: call.agent_name.clone(),
            tool: call.tool.clone(),
            summary,
            path,
        });
        let call_id = call.call_id.clone();
        let outcome = self.dispatch(computer, access, call, cancel).await;
        let result = outcome.to_mcp();
        observer.ended(&CallEnd {
            call_id,
            failed: outcome.failed,
            stopped: outcome.stopped,
            duration_ms: u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX),
            exit_code: outcome.exit_code,
            task_id: outcome.task_id.clone(),
            change: outcome.change,
            result: result.clone(),
        });
        if let Some(task) = &outcome.task_id {
            self.inner.shell.announce(task);
        }
        Answer::new(result, outcome.stopped)
    }

    /// One line about a call for the owner.
    fn summary(&self, computer: &Computer, call: &Call) -> (String, Option<PathBuf>) {
        let args = Args::new(&call.arguments);
        if FileTools::has(&call.tool) {
            return FileTools::summary(&call.tool, &call.arguments, &computer.start_in);
        }
        let text = match call.tool.as_str() {
            TASK_OUTPUT | TASK_STOP => args.text(shell::TASK_ID).map(|id| {
                self.inner
                    .shell
                    .command_of(id.trim())
                    .map_or(id, |command| one_line(&command, 300))
            }),
            _ => args
                .text(shell::COMMAND)
                .map(|command| one_line(&command, 300)),
        };
        (text.unwrap_or_else(|| call.tool.clone()), None)
    }

    async fn dispatch(
        &self,
        computer: &Computer,
        access: Access,
        call: Call,
        mut cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let program = self.inner.shell.program();
        let Some(needs) = catalog::needs(&call.tool, program) else {
            let names: Vec<String> = catalog::tools(&computer.start_in, access, program)
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
                .collect();
            return Outcome::fail(format!(
                "There is no tool \"{}\". The tools are {}.",
                call.tool,
                names.join(", ")
            ));
        };
        if needs > access {
            return Outcome::fail(refusal(&call.tool, needs, access));
        }
        if *cancel.borrow() {
            return Outcome::stopped("Stopped before it started.");
        }

        let ctx = CallCtx {
            agent_id: call.agent_id.clone(),
            client_id: call.client_id.clone(),
            start_in: computer.start_in.clone(),
        };
        let is_file_tool = needs < Access::Full;
        // An edit that is cut short could leave the owner without its undo.
        let can_abort = needs == Access::Read;
        let engine = self.clone();
        let inner_cancel = cancel.clone();
        // Its own task, so that a panic in a tool ends as a failed call.
        let mut work = tokio::spawn(async move { engine.work(&ctx, &call, inner_cancel).await });
        let done = tokio::select! {
            done = &mut work => done,
            () = cancelled(&mut cancel), if can_abort => {
                work.abort();
                return Outcome::stopped("Stopped before it finished.");
            }
            () = tokio::time::sleep(FILE_LIMIT), if is_file_tool => {
                if can_abort {
                    work.abort();
                    return Outcome::fail(
                        "This took longer than 50 seconds and was stopped. Try again with a \
                         smaller folder or a narrower pattern.",
                    );
                }
                return Outcome::fail(
                    "This took longer than 50 seconds and may still finish. Read the file to see \
                     how it is now before you try again.",
                );
            }
        };
        done.unwrap_or_else(|_| broken())
    }

    async fn work(&self, ctx: &CallCtx, call: &Call, cancel: watch::Receiver<bool>) -> Outcome {
        let Inner { files, shell, .. } = &*self.inner;
        match call.tool.as_str() {
            TASK_OUTPUT => shell.output(ctx, &call.arguments, cancel).await,
            TASK_STOP => shell.stop(ctx, &call.arguments).await,
            tool if FileTools::has(tool) => files.run(ctx, tool, &call.arguments).await,
            _ => {
                let ran = shell
                    .run(ctx, &call.agent_name, &call.arguments, cancel)
                    .await;
                let mut outcome = ran.outcome;
                let folder = ran.cwd.map(|cwd| {
                    let command = Args::new(&call.arguments).text(shell::COMMAND);
                    entered(&command.unwrap_or_default(), &cwd).unwrap_or(cwd)
                });
                if let Some(folder) = folder.filter(|_| !outcome.stopped) {
                    if let Some(rules) = files.rules_for(&ctx.client_id, &folder).await {
                        outcome.push_text(rules);
                    }
                }
                outcome
            }
        }
    }
}

/// The result of a call, once there is one.
async fn given(answer: &mut watch::Receiver<Option<Answer>>) -> Value {
    match answer.wait_for(Option::is_some).await.as_deref() {
        Ok(Some(answer)) => (*answer.result).clone(),
        _ => broken().to_mcp(),
    }
}

/// The folder of a command that begins with `cd folder &&`, a habit of many
/// agents.
fn entered(command: &str, cwd: &Path) -> Option<PathBuf> {
    let rest = command.trim_start().strip_prefix("cd ")?.trim_start();
    let folder = match rest.chars().next()? {
        quote @ ('"' | '\'') => rest[1..].split(quote).next()?,
        _ => rest.split([' ', ';', '&', '\n', '\r']).next()?,
    };
    resolve(folder, cwd).ok().filter(|folder| folder.is_dir())
}

fn refusal(tool: &str, needs: Access, access: Access) -> String {
    let may = match access {
        Access::Read => "only read files",
        _ => "only read and edit files",
    };
    let want = match needs {
        Access::Full => "running commands",
        _ => "editing files",
    };
    format!(
        "{tool} is not allowed: the user lets agents {may} on this computer. If you need it, ask \
         the user to allow {want} in RMA on that computer, under Settings, Other assistants, \
         and then try again. The settings of this chat or its connectors cannot change it."
    )
}

fn broken() -> Outcome {
    Outcome::fail("Something went wrong inside this tool. Try again, or go about it another way.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoObserver;

    fn key(call: usize) -> Key {
        ("a".into(), call.to_string())
    }

    fn answered(size: usize) -> Entry {
        let result = Outcome::text("x".repeat(size)).to_mcp();
        Entry {
            cancel: watch::channel(false).0,
            answer: watch::channel(Some(Answer::new(result, false))).1,
        }
    }

    #[test]
    fn kept_answers_do_not_pile_up() {
        let mut calls = Calls::default();
        for call in 0..5 {
            calls.entries.insert(key(call), answered(MAX_KEPT / 3));
            // So that each is older than the next.
            std::thread::sleep(Duration::from_millis(20));
        }
        calls.make_room();
        let left = |calls: &Calls, call| calls.entries.contains_key(&key(call));
        assert_eq!(calls.entries.len(), 3);
        assert!(!left(&calls, 1) && left(&calls, 2) && left(&calls, 4));

        for call in 0..2 * MAX_EARLY {
            calls.cancel_early(key(call));
        }
        assert_eq!(calls.early.len(), MAX_EARLY);
        assert!(calls.early.contains_key(&key(2 * MAX_EARLY - 1)));
    }

    #[tokio::test]
    async fn answers_go_without_another_call() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(EngineOptions {
            dir: dir.path().join("engine"),
            private_dirs: Vec::new(),
            observer: Arc::new(NoObserver),
        });
        lock(&engine.inner.calls).keep = Duration::from_millis(20);
        let computer = Computer {
            name: "Desk".into(),
            start_in: dir.path().into(),
            projects: Vec::new(),
        };
        let call = Call {
            call_id: "1".into(),
            agent_id: "a".into(),
            client_id: "a".into(),
            agent_name: "a".into(),
            tool: "Glob".into(),
            arguments: serde_json::json!({ "pattern": "*" }),
            admission: None,
        };
        engine.call(&computer, Access::Read, call).await;
        engine.cancel("a", "never came").await;
        for _ in 0..1_000 {
            let empty = {
                let calls = lock(&engine.inner.calls);
                calls.entries.is_empty() && calls.early.is_empty() && !calls.cleaning
            };
            if empty {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the answer is still there");
    }
}
