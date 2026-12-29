//! Running commands: the shell tool, TaskOutput and TaskStop.
//!
//! Every command is a task with its own process tree and log. A call waits
//! for it a while; what takes longer is handed to the agent as a task.

pub(crate) mod env;
pub(crate) mod find;
#[cfg(windows)]
pub(crate) mod registry;
pub(crate) mod system;
mod task;
mod tree;

pub use env::user_path;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tokio::sync::watch;

#[cfg(windows)]
pub(crate) use find::Kind;
pub(crate) use find::ShellProgram;
use task::{Ended, Task, Why};

use crate::args::Args;
use crate::paths::{resolve, show};
use crate::result::{CallCtx, Outcome};
use crate::{Observer, TaskView};

/// How long a call waits before its command becomes a task.
const FOREGROUND: Duration = Duration::from_secs(45);
/// A background command that fails at once is reported at once.
const EARLY: Duration = Duration::from_millis(500);
/// New output is passed on once the command has been quiet this long, so a
/// busy build is not read line by line.
const QUIET: Duration = Duration::from_millis(1_500);
const MAX_RUNNING: usize = 16;
/// How long a task can be read once nothing of it runs any more.
const KEEP_TASK: Duration = Duration::from_secs(60 * 60);
/// How long logs stay on disk.
const KEEP_LOG: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) const COMMAND: &[&str] = &["command", "cmd", "script"];
const CWD: &[&str] = &[
    "cwd",
    "working_directory",
    "workdir",
    "working_dir",
    "directory",
];
const TIMEOUT: &[&str] = &["timeout", "timeout_ms"];
const BACKGROUND: &[&str] = &["run_in_background", "background", "is_background"];
pub(crate) const TASK_ID: &[&str] = &["task_id", "taskId", "id", "bash_id", "shell_id"];

/// Cheap to clone.
#[derive(Clone)]
pub(crate) struct Shell {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    program: OnceLock<ShellProgram>,
    foreground: Mutex<Duration>,
    observer: Arc<dyn Observer>,
    table: Mutex<Table>,
}

#[derive(Default)]
struct Table {
    /// Commands that still run something, and those handed to an agent within
    /// the last hour.
    tasks: HashMap<String, Arc<Task>>,
    cleaned: Option<Instant>,
}

/// What the shell tool did, and the folder it worked in.
pub(crate) struct Ran {
    pub outcome: Outcome,
    pub cwd: Option<PathBuf>,
}

struct Request {
    command: String,
    cwd: PathBuf,
    timeout: Option<Duration>,
    background: bool,
}

impl Shell {
    pub fn new(dir: PathBuf, observer: Arc<dyn Observer>) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir,
                program: OnceLock::new(),
                foreground: Mutex::new(FOREGROUND),
                observer,
                table: Mutex::default(),
            }),
        }
    }

    pub fn program(&self) -> &ShellProgram {
        self.inner.program.get_or_init(ShellProgram::find)
    }

    /// Uses this shell instead of looking for one. Only before the first use.
    #[cfg(windows)]
    pub fn use_program(&self, program: ShellProgram) {
        let _ = self.inner.program.set(program);
    }

    pub fn set_foreground(&self, limit: Duration) {
        *lock(&self.inner.foreground) = limit;
    }

    /// Gets slow things ready before the first command needs them.
    pub fn prepare(&self) {
        #[cfg(unix)]
        env::prepare();
    }

    /// The command of a task, for the owner's list.
    pub fn command_of(&self, id: &str) -> Option<String> {
        self.task(id).map(|task| task.command.clone())
    }

    /// Runs a command. Returns when it ends, or with a task id when it takes
    /// longer than a call may.
    pub async fn run(
        &self,
        ctx: &CallCtx,
        agent_name: &str,
        args: &Value,
        mut cancel: watch::Receiver<bool>,
    ) -> Ran {
        let request = match self.request(ctx, args) {
            Ok(request) => request,
            Err(text) => {
                return Ran {
                    outcome: Outcome::fail(text),
                    cwd: None,
                };
            }
        };
        let cwd = request.cwd.clone();
        let vars = tokio::select! {
            biased;
            () = cancelled(&mut cancel) => {
                return Ran {
                    outcome: Outcome::stopped("Stopped before it started."),
                    cwd: Some(cwd),
                };
            }
            vars = env::for_command() => vars,
        };
        let outcome = match self.start(ctx, agent_name, &request, vars) {
            Ok(task) => self.follow(&task, &request, cancel).await,
            Err(text) => Outcome::fail(text),
        };
        Ran {
            outcome,
            cwd: Some(cwd),
        }
    }

    fn request(&self, ctx: &CallCtx, args: &Value) -> Result<Request, String> {
        let args = Args::new(args);
        let command = args.need_text(COMMAND)?;
        if command.trim().is_empty() {
            return Err("`command` is empty. Call again with a command to run.".into());
        }
        if command.contains('\0') {
            return Err("`command` contains a NUL character, which no command can have.".into());
        }
        let cwd = match args.text(CWD).filter(|cwd| !cwd.trim().is_empty()) {
            Some(cwd) => resolve(&cwd, &ctx.start_in)?,
            None => ctx.start_in.clone(),
        };
        if !cwd.is_dir() {
            return Err(no_folder(&cwd));
        }
        Ok(Request {
            command,
            cwd,
            timeout: args
                .number(TIMEOUT)?
                .filter(|ms| *ms > 0)
                .map(Duration::from_millis),
            background: args.flag(BACKGROUND)?.unwrap_or(false),
        })
    }

    fn start(
        &self,
        ctx: &CallCtx,
        agent_name: &str,
        request: &Request,
        vars: env::Vars,
    ) -> Result<Arc<Task>, String> {
        let failed = |error: std::io::Error| format!("The command could not be started: {error}");
        let program = self.program();
        let dir = &self.inner.dir;
        std::fs::create_dir_all(dir).map_err(failed)?;
        self.clean();

        let task = {
            // One lock from counting to adding, so the limit holds.
            let mut table = lock(&self.inner.table);
            let running: Vec<&Arc<Task>> = table.tasks.values().filter(|t| t.running()).collect();
            if running.len() >= MAX_RUNNING {
                return Err(too_many(&running, &ctx.client_id));
            }
            let id = loop {
                let id = format!("b{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
                if !table.tasks.contains_key(&id) && !dir.join(format!("{id}.log")).exists() {
                    break id;
                }
            };
            let log = dir.join(format!("{id}.log"));
            let file = std::fs::File::create(&log).map_err(failed)?;
            let task = Arc::new(Task::new(
                id.clone(),
                ctx,
                agent_name.to_owned(),
                request.command.clone(),
                request.cwd.clone(),
                log,
                file,
            ));
            table.tasks.insert(id, task.clone());
            task
        };

        let script = dir.join(format!("{}.{}", task.id, program.script_extension()));
        let started = program
            .command(&request.command, &script)
            .and_then(|mut command| {
                command.current_dir(&request.cwd).env_clear().envs(vars);
                tree::spawn(command)
            });
        let (child, tree, output) = match started {
            Ok(started) => started,
            Err(error) => {
                lock(&self.inner.table).tasks.remove(&task.id);
                task.abandon();
                let _ = std::fs::remove_file(&task.log);
                let _ = std::fs::remove_file(&script);
                return Err(failed(error));
            }
        };
        task.read(output);
        let shell = self.clone();
        let watched = task.clone();
        let timeout = request.timeout;
        tokio::spawn(async move {
            let left = watched.watch(child, tree, timeout).await;
            let _ = std::fs::remove_file(&script);
            if left {
                shell.mind_stray(watched.clone());
            }
            // Last, so that whoever waits for the end finds all of it done.
            watched.finish(left);
            shell.report(&watched);
            if left {
                shell.inner.observer.tasks_changed();
            }
        });
        Ok(task)
    }

    /// Waits for a new command as long as a call may.
    async fn follow(
        &self,
        task: &Arc<Task>,
        request: &Request,
        mut cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let limit = if request.background {
            EARLY
        } else {
            *lock(&self.inner.foreground)
        };
        let ended = tokio::select! {
            biased;
            () = cancelled(&mut cancel) => {
                task.stop();
                Some(task.ended().await)
            }
            ended = tokio::time::timeout(limit, task.ended()) => ended.ok(),
        };
        match ended {
            Some(ended) if !request.background || ended.why == Why::Stopped => {
                self.finished(task, request, &ended)
            }
            Some(ended) => {
                // It was asked for as a task, so it stays one.
                task.hand_over();
                let output = or_none(task.take(&task.client_id).text);
                let mut outcome = Outcome::text(format!(
                    "Task {} has already ended: {}.{}\n{output}",
                    task.id,
                    describe_end(&ended),
                    left_note(task)
                ));
                outcome.exit_code = ended.exit_code;
                outcome.failed = ended.exit_code != Some(0);
                outcome
            }
            None => {
                task.hand_over();
                let output = task.take(&task.client_id).text;
                let (id, log) = (&task.id, show(&task.log));
                let state = if request.background {
                    format!("Running in the background as task {id}.")
                } else {
                    format!(
                        "Still running after {}, so it is now task {id}.",
                        seconds(limit)
                    )
                };
                let gap = if output.is_empty() { "" } else { "\n\n" };
                let mut outcome = Outcome::text(format!(
                    "{output}{gap}{state} Use TaskOutput with task_id \"{id}\" for new output and \
                     to wait for the end, or TaskStop to end it. Full output: {log}"
                ));
                outcome.task_id = Some(id.clone());
                outcome
            }
        }
    }

    /// The result of a command that ended within its call. It leaves no task,
    /// unless something it started still runs.
    fn finished(&self, task: &Arc<Task>, request: &Request, ended: &Ended) -> Outcome {
        let taken = task.take(&task.client_id);
        let left = task.has_strays();
        if left {
            task.hand_over();
        } else {
            lock(&self.inner.table).tasks.remove(&task.id);
        }
        let log = show(&task.log);
        let mut text = match (ended.why, ended.exit_code) {
            (Why::Exited, Some(0)) => String::new(),
            (Why::Exited, Some(code)) => format!("Exit code {code}\n"),
            (Why::Exited, None) => "The command ended without an exit code.\n".into(),
            (Why::TimedOut, _) => format!(
                "Stopped: the command ran longer than its timeout of {} ms.\n",
                request.timeout.unwrap_or_default().as_millis()
            ),
            (Why::Stopped, _) => "Stopped before it finished.\n".into(),
        };
        text.push_str(&or_none(taken.text));
        if left || ended.open {
            text.push_str("\n\n[Something this command started is still running");
            if left {
                text.push_str(&format!(
                    " as a task. Use TaskStop with task_id \"{}\" to end it",
                    task.id
                ));
            }
            if ended.open {
                text.push_str(&format!(". Its later output goes to {log}"));
            }
            text.push(']');
        } else if !taken.cut {
            let _ = std::fs::remove_file(&task.log);
        }
        let mut outcome = Outcome::text(text);
        outcome.exit_code = ended.exit_code;
        outcome.failed = ended.why != Why::Exited || ended.exit_code != Some(0);
        outcome.stopped = ended.why == Why::Stopped;
        outcome
    }

    /// TaskOutput.
    pub async fn output(
        &self,
        ctx: &CallCtx,
        args: &Value,
        mut cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let args = Args::new(args);
        let wait = match wait_time(&args) {
            Ok(wait) => wait,
            Err(text) => return Outcome::fail(text),
        };
        let task = match self.need_task(ctx, &args) {
            Ok(task) => task,
            Err(text) => return Outcome::fail(text),
        };
        tokio::select! {
            biased;
            () = cancelled(&mut cancel) => {
                return Outcome::stopped("Stopped waiting. The task was not stopped.");
            }
            _ = tokio::time::timeout(wait, task.news(&ctx.client_id, QUIET)) => {}
        }
        let ended = task.end_state();
        let output = task.take(&ctx.client_id).text;
        let state = match &ended {
            Some(ended) => format!("has ended: {}.{}", describe_end(ended), left_note(&task)),
            None => "is still running.".into(),
        };
        let output = if output.is_empty() {
            "(no new output)".into()
        } else {
            output
        };
        let mut outcome = Outcome::text(format!(
            "Task {} {state} Full output: {}\n\n{output}",
            task.id,
            show(&task.log)
        ));
        outcome.exit_code = ended.and_then(|ended| ended.exit_code);
        outcome
    }

    /// TaskStop.
    pub async fn stop(&self, ctx: &CallCtx, args: &Value) -> Outcome {
        let task = match self.need_task(ctx, &Args::new(args)) {
            Ok(task) => task,
            Err(text) => return Outcome::fail(text),
        };
        let log = show(&task.log);
        let (was_running, had_left) = (task.running(), task.has_strays());
        let gone = task.end_all().await;
        let end = describe_end(&task.ended().await);
        let state = if was_running {
            format!("has ended: {end}.")
        } else if had_left {
            format!("had already ended: {end}. What it left running was stopped now.")
        } else {
            format!("had already ended: {end}.")
        };
        if (was_running || had_left) && !gone && task.has_strays() {
            return Outcome::fail(format!(
                "Task {} was told to stop, but some of its processes are still running. Full \
                 output: {log}",
                task.id
            ));
        }
        Outcome::text(format!("Task {} {state} Full output: {log}", task.id))
    }

    /// What a task has printed, without taking it from the agent.
    pub fn whole_output(&self, id: &str) -> Option<String> {
        self.task(id).map(|task| task.whole_output())
    }

    pub fn tasks(&self) -> Vec<TaskView> {
        self.expire(KEEP_TASK);
        let mut tasks: Vec<TaskView> = lock(&self.inner.table)
            .tasks
            .values()
            .map(|task| task.view())
            .collect();
        tasks.sort_by_key(|task| std::cmp::Reverse(task.started_at_ms));
        tasks
    }

    /// Stops one task with everything it started, and returns when that is
    /// gone. False when nothing was running, or something would not end.
    pub async fn stop_task(&self, id: &str) -> bool {
        match self.task(id) {
            Some(task) => task.end_all().await,
            None => false,
        }
    }

    /// Whether a task or something it left behind still runs.
    pub fn is_active(&self, id: &str) -> bool {
        self.task(id).is_some_and(|task| task.active())
    }

    /// Stops every command and everything commands left behind. False when
    /// something would not end.
    pub async fn stop_all(&self) -> bool {
        let tasks: Vec<_> = lock(&self.inner.table).tasks.values().cloned().collect();
        let mut ending = tokio::task::JoinSet::new();
        for task in tasks {
            ending.spawn(async move { task.end_all().await || !task.active() });
        }
        let mut gone = true;
        while let Some(ended) = ending.join_next().await {
            gone &= ended.unwrap_or(false);
        }
        gone
    }

    /// The call that handed this task over has been reported, so its end may
    /// be too.
    pub fn announce(&self, id: &str) {
        if let Some(task) = self.task(id) {
            task.set_announced();
            self.report(&task);
        }
    }

    fn report(&self, task: &Task) {
        if let Some(ended) = task.end_to_report() {
            let stopped = ended.why != Why::Exited;
            self.inner
                .observer
                .task_ended(&task.id, ended.exit_code, stopped);
        }
    }

    fn task(&self, id: &str) -> Option<Arc<Task>> {
        self.expire(KEEP_TASK);
        lock(&self.inner.table).tasks.get(id).cloned()
    }

    /// The task an agent names. Whoever was given the id may use it: an app
    /// can open a new conversation at any time and pass the id on. Commands
    /// that a call still waits for have no id yet.
    fn need_task(&self, ctx: &CallCtx, args: &Args) -> Result<Arc<Task>, String> {
        let id = args.need_text(TASK_ID)?;
        let id = id.trim();
        let task = self.task(id).filter(|task| task.handed_over());
        task.ok_or_else(|| {
            let table = lock(&self.inner.table);
            let own: Vec<&Arc<Task>> = table
                .tasks
                .values()
                .filter(|task| task.is_listed_for(&ctx.client_id))
                .collect();
            if own.is_empty() {
                format!("There is no task \"{id}\", and you have no others.")
            } else {
                format!("There is no task \"{id}\". Yours are:\n{}", list(&own))
            }
        })
    }

    /// Holds on to processes a finished command left behind until they end.
    fn mind_stray(&self, task: Arc<Task>) {
        let shell = self.clone();
        tokio::spawn(async move {
            while task.has_strays() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            task.finish_strays();
            shell.inner.observer.tasks_changed();
        });
    }

    fn expire(&self, keep: Duration) {
        lock(&self.inner.table)
            .tasks
            .retain(|_, task| task.over_for().is_none_or(|age| age < keep));
    }

    /// Removes old logs, now and then.
    fn clean(&self) {
        let live: Vec<String> = {
            let mut table = lock(&self.inner.table);
            if table.cleaned.is_some_and(|at| at.elapsed() < KEEP_TASK) {
                return;
            }
            table.cleaned = Some(Instant::now());
            table.tasks.keys().cloned().collect()
        };
        let dir = self.inner.dir.clone();
        tokio::task::spawn_blocking(move || remove_old(&dir, &live, KEEP_LOG));
    }
}

/// Removes this module's own files in `dir` that are older than `age`.
fn remove_old(dir: &Path, live: &[String], age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = path
            .extension()
            .is_some_and(|ext| ext == "log" || ext == "sh" || ext == "ps1");
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|a| a > age));
        if ours && old && !live.iter().any(|id| *id == stem) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `wait` in seconds. Also understands `block` and a `timeout` in
/// milliseconds, which agents know from other tools of this name.
fn wait_time(args: &Args) -> Result<Duration, String> {
    const MOST: Duration = Duration::from_secs(45);
    if args.flag(&["block"])? == Some(false) {
        return Ok(Duration::ZERO);
    }
    let wait = match args.number(&["wait", "wait_seconds"])? {
        Some(seconds) => Duration::from_secs(seconds),
        None => args
            .number(TIMEOUT)?
            .map_or(Duration::from_secs(30), Duration::from_millis),
    };
    Ok(wait.min(MOST))
}

/// Returns once the call is cancelled, and never if it is not.
pub(crate) async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn or_none(output: String) -> String {
    if output.trim().is_empty() {
        "(no output)".into()
    } else {
        output
    }
}

fn describe_end(ended: &Ended) -> String {
    match (ended.why, ended.exit_code) {
        (Why::Exited, Some(code)) => format!("exit code {code}"),
        (Why::Exited, None) => "no exit code".into(),
        (Why::Stopped, _) => "stopped".into(),
        (Why::TimedOut, _) => "stopped by its timeout".into(),
    }
}

/// Follows the end of a command that left something running.
fn left_note(task: &Task) -> &'static str {
    if task.has_strays() {
        " Something it started is still running; TaskStop ends it."
    } else {
        ""
    }
}

/// Why no more commands can start now. Only the caller's own are named, so
/// that it does not end the work of another agent.
fn too_many(running: &[&Arc<Task>], client: &str) -> String {
    let own: Vec<&Arc<Task>> = running
        .iter()
        .copied()
        .filter(|task| task.is_listed_for(client))
        .collect();
    let others = running.len() - own.len();
    let most =
        format!("{MAX_RUNNING} commands are already running, which is the most at one time.");
    if own.is_empty() {
        return format!("{most} None of them is yours to stop. Try again in a moment.");
    }
    let mut text = format!(
        "{most} Wait for one of yours with TaskOutput or end one with TaskStop, then try \
         again.\n{}",
        list(&own)
    );
    if others > 0 {
        text.push_str(&format!(
            "\nThe other {others} belong to calls that are not done yet or to other agents."
        ));
    }
    text
}

fn seconds(limit: Duration) -> String {
    format!("{} seconds", limit.as_secs_f64())
}

fn list(tasks: &[&Arc<Task>]) -> String {
    let mut tasks = tasks.to_vec();
    tasks.sort_by_key(|task| task.started_at_ms);
    let lines: Vec<String> = tasks
        .iter()
        .map(|task| {
            let state = if task.active() { "running" } else { "ended" };
            format!("{} ({state}): {}", task.id, one_line(&task.command, 100))
        })
        .collect();
    lines.join("\n")
}

/// The start of a text as one line.
pub(crate) fn one_line(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text,
    }
}

fn no_folder(path: &Path) -> String {
    if path.exists() {
        return format!(
            "{} is a file, not a folder. Give a folder as cwd.",
            show(path)
        );
    }
    let nearest = path.ancestors().skip(1).find(|above| above.is_dir());
    match nearest {
        Some(above) => format!(
            "The folder {} does not exist. The nearest one that does is {}.",
            show(path),
            show(above)
        ),
        None => format!("The folder {} does not exist.", show(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoObserver;

    #[test]
    fn a_task_is_kept_from_the_end_of_all_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let shell = Shell::new(dir.path().into(), Arc::new(NoObserver));
        let log = dir.path().join("b1.log");
        let file = std::fs::File::create(&log).unwrap();
        let ctx = CallCtx {
            agent_id: "a".into(),
            client_id: "a".into(),
            start_in: dir.path().into(),
        };
        let task = Arc::new(Task::new(
            "b1".into(),
            &ctx,
            "a".into(),
            "serve &".into(),
            dir.path().into(),
            log,
            file,
        ));
        let kept = || lock(&shell.inner.table).tasks.contains_key("b1");
        lock(&shell.inner.table)
            .tasks
            .insert("b1".into(), task.clone());
        // The command is done, and its server is not known to be gone.
        task.finish(true);
        std::thread::sleep(Duration::from_millis(20));
        shell.expire(Duration::ZERO);
        assert!(kept());

        let gone = Instant::now();
        task.finish_strays();
        let over = task.over_for().unwrap();
        assert!(over <= gone.elapsed(), "counted from the end of the server");
        shell.expire(KEEP_TASK);
        assert!(kept());
        shell.expire(Duration::ZERO);
        assert!(!kept());
    }

    #[test]
    fn only_old_files_of_ours_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b1.log", "b2.log", "b3.sh", "notes.txt"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        remove_old(dir.path(), &[], Duration::from_secs(60));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4);
        std::thread::sleep(Duration::from_millis(30));
        remove_old(dir.path(), &["b2".into()], Duration::from_millis(5));
        let left = |name: &str| dir.path().join(name).exists();
        assert!(!left("b1.log") && !left("b3.sh"));
        assert!(left("b2.log") && left("notes.txt"));
    }

    #[test]
    fn a_wait_is_read_in_every_usual_form() {
        let wait = |value: Value| wait_time(&Args::new(&value)).unwrap().as_millis();
        assert_eq!(wait(serde_json::json!({})), 30_000);
        assert_eq!(wait(serde_json::json!({"wait": "5"})), 5_000);
        assert_eq!(wait(serde_json::json!({"wait": 600})), 45_000);
        assert_eq!(
            wait(serde_json::json!({"block": false, "timeout": 9000})),
            0
        );
        assert_eq!(
            wait(serde_json::json!({"block": true, "timeout": 9000})),
            9_000
        );
    }
}
