use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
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
}

/// A command that is running, or finished within the last hour.
#[derive(Clone, Debug, Serialize)]
pub struct TaskView {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub started_at_ms: i64,
    pub running: bool,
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
    /// By agent and call id: one agent never gets another's answer.
    calls: Mutex<HashMap<(String, String), Entry>>,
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
            make_room(&mut calls);
            if let Some(entry) = calls.get(&key) {
                entry.answer.clone()
            } else {
                let (cancel, cancelled) = watch::channel(false);
                let (send, answer) = watch::channel(None);
                calls.insert(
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
                });
                answer
            }
        };
        let done = answer.wait_for(Option::is_some).await;
        match done.as_deref() {
            Ok(Some(answer)) => (*answer.result).clone(),
            _ => broken().to_mcp(),
        }
    }

    /// Stops a running call, if this agent made it, and the command it runs.
    /// Returns when it has ended. A Write or Edit is not cut short: it is
    /// over in a moment, and half of one would be worse.
    pub async fn cancel(&self, agent_id: &str, call_id: &str) -> bool {
        let mut answer = {
            let calls = lock(&self.inner.calls);
            let key = (agent_id.to_owned(), call_id.to_owned());
            match calls.get(&key) {
                Some(entry) if entry.running() => {
                    entry.cancel.send_replace(true);
                    entry.answer.clone()
                }
                _ => return false,
            }
        };
        let done = answer.wait_for(Option::is_some).await;
        done.is_ok_and(|answer| answer.as_ref().is_some_and(|answer| answer.stopped))
    }

    pub fn tasks(&self) -> Vec<TaskView> {
        self.inner.shell.tasks()
    }

    pub async fn stop_task(&self, task_id: &str) -> bool {
        self.inner.shell.stop_task(task_id).await
    }

    /// Stops every task and every running call, and returns when their
    /// processes are gone. New calls are still accepted afterwards.
    pub async fn stop_all(&self) {
        let running: Vec<_> = lock(&self.inner.calls)
            .values()
            .filter(|entry| entry.running())
            .map(|entry| {
                entry.cancel.send_replace(true);
                entry.answer.clone()
            })
            .collect();
        self.inner.shell.stop_all().await;
        let _ = tokio::time::timeout(STOP_WAIT, async {
            for mut answer in running {
                let _ = answer.wait_for(Option::is_some).await;
            }
        })
        .await;
        // A call that was just handing its command over has done so by now.
        self.inner.shell.stop_all().await;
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
        Answer {
            result: Arc::new(result),
            stopped: outcome.stopped,
            at: Instant::now(),
        }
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
                let mut outcome = Outcome::fail("Stopped before it finished.");
                outcome.stopped = true;
                return outcome;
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
            TASK_OUTPUT => shell.output(&call.arguments, cancel).await,
            TASK_STOP => shell.stop(&call.arguments).await,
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

/// Forgets answers that are old, and the oldest when there are too many.
fn make_room(calls: &mut HashMap<(String, String), Entry>) {
    calls.retain(|_, entry| entry.running() || entry.age().is_some_and(|age| age < KEEP_ANSWER));
    while calls.len() >= MAX_ANSWERS {
        let oldest = calls
            .iter()
            .filter_map(|(key, entry)| Some((entry.age()?, key.clone())))
            .max_by_key(|(age, _)| *age);
        let Some((_, key)) = oldest else { return };
        calls.remove(&key);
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
         the user to allow {want} in the settings of this connection, then try again."
    )
}

fn broken() -> Outcome {
    Outcome::fail("Something went wrong inside this tool. Try again, or go about it another way.")
}
