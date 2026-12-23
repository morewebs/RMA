//! One command from start to end.

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::process::Child;
use tokio::sync::watch;

use super::lock;
use super::tree::Tree;
use crate::TaskView;
use crate::output::{Sink, Taken};
use crate::result::CallCtx;

/// How long to look for the last output of a command that has ended. What it
/// left running can keep the pipe open for ever.
const DRAIN: Duration = Duration::from_secs(2);
/// Output that has been quiet this long after the end is complete.
const DRAIN_QUIET: Duration = Duration::from_millis(200);
/// Helpers of a program can end a moment after it. What still runs after
/// this long was left running.
const SETTLE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    Exited,
    Stopped,
    TimedOut,
}

#[derive(Clone, Debug)]
pub(super) struct Ended {
    pub why: Why,
    pub exit_code: Option<i32>,
    /// Something it started still holds its output.
    pub open: bool,
}

pub(super) struct Task {
    pub id: String,
    pub agent_id: String,
    pub client_id: String,
    pub agent_name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub log: PathBuf,
    pub started_at_ms: i64,
    sink: Arc<Mutex<Sink>>,
    /// Counts reads of output; closed when the pipe is.
    reads: Mutex<watch::Receiver<u64>>,
    stop: watch::Sender<bool>,
    end: watch::Sender<Option<Ended>>,
    /// When the command and everything it left running were gone.
    over: watch::Sender<Option<Instant>>,
    /// The result, between the end of the processes and `finish`.
    result: Mutex<Option<Ended>>,
    /// What a finished command left running.
    strays: Mutex<Option<Arc<Tree>>>,
    handed_over: AtomicBool,
    report: Mutex<Report>,
}

#[derive(Default)]
struct Report {
    announced: bool,
    sent: bool,
}

impl Task {
    pub fn new(
        id: String,
        ctx: &CallCtx,
        agent_name: String,
        command: String,
        cwd: PathBuf,
        log: PathBuf,
        file: File,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            id,
            agent_id: ctx.agent_id.clone(),
            client_id: ctx.client_id.clone(),
            agent_name,
            command,
            cwd,
            started_at_ms: i64::try_from(now.as_millis()).unwrap_or(i64::MAX),
            sink: Arc::new(Mutex::new(Sink::new(file, crate::paths::show(&log)))),
            log,
            reads: Mutex::new(watch::channel(0).1),
            stop: watch::channel(false).0,
            end: watch::channel(None).0,
            over: watch::channel(None).0,
            result: Mutex::default(),
            strays: Mutex::default(),
            handed_over: AtomicBool::new(false),
            report: Mutex::default(),
        }
    }

    /// Takes in output until nothing can write any more, which may be long
    /// after the command itself has ended.
    pub fn read(&self, mut output: File) {
        let (reads, seen) = watch::channel(0);
        *lock(&self.reads) = seen;
        let sink = self.sink.clone();
        // A thread, because the read can block for as long as a server runs.
        std::thread::spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            loop {
                match output.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => lock(&sink).feed(&buffer[..count]),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
                reads.send_modify(|count| *count += 1);
            }
            lock(&sink).flush(true);
        });
    }

    /// Runs the command to its end. True when it left processes behind.
    pub async fn watch(&self, mut child: Child, tree: Tree, timeout: Option<Duration>) -> bool {
        let mut stop = self.stop.subscribe();
        let expired = async {
            match timeout {
                Some(timeout) => tokio::time::sleep(timeout).await,
                None => std::future::pending().await,
            }
        };
        let (why, status) = tokio::select! {
            biased;
            _ = stop.wait_for(|stop| *stop) => (Why::Stopped, None),
            status = child.wait() => (Why::Exited, status.ok()),
            () = expired => (Why::TimedOut, None),
        };
        if why != Why::Exited {
            tree.end(Some(&mut child)).await;
        }
        let open = !self.drain(&tree).await;
        let left = tree.alive() && (open || !tree.gone_within(None, SETTLE).await);
        *lock(&self.strays) = left.then(|| Arc::new(tree));
        *lock(&self.result) = Some(Ended {
            why,
            exit_code: status.and_then(exit_code),
            open,
        });
        left
    }

    /// Waits for output that is still on its way. True when there can be no
    /// more.
    async fn drain(&self, tree: &Tree) -> bool {
        let mut reads = lock(&self.reads).clone();
        let deadline = Instant::now() + DRAIN;
        loop {
            reads.mark_unchanged();
            match tokio::time::timeout(DRAIN_QUIET, reads.changed()).await {
                // The reader is done.
                Ok(Err(_)) => return true,
                Ok(Ok(())) if Instant::now() < deadline => {}
                // Nobody is left to write, so the end is about to be read.
                Err(_) if !tree.alive() && Instant::now() < deadline => {}
                _ => return false,
            }
        }
    }

    /// Makes the end known. `left` when something it started still runs.
    pub fn finish(&self, left: bool) {
        let ended = lock(&self.result).take();
        self.end.send_replace(ended);
        if !left {
            self.over.send_replace(Some(Instant::now()));
        }
    }

    /// Ends a task that never started.
    pub fn abandon(&self) {
        *lock(&self.result) = Some(Ended {
            why: Why::Stopped,
            exit_code: None,
            open: false,
        });
        self.finish(false);
    }

    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    /// Ends the command and everything it started or left running. True when
    /// there was something to end and all of it is gone.
    pub async fn end_all(&self) -> bool {
        if !self.active() {
            return false;
        }
        self.stop();
        self.ended().await;
        // The command may have ended by itself just before and left something.
        let strays = lock(&self.strays).clone();
        if let Some(tree) = strays.filter(|tree| tree.alive()) {
            tree.end(None).await;
        }
        !self.has_strays()
    }

    pub async fn ended(&self) -> Ended {
        let mut end = self.end.subscribe();
        loop {
            if let Some(ended) = end.borrow_and_update().clone() {
                return ended;
            }
            // The sender is part of self, so this cannot fail.
            let _ = end.changed().await;
        }
    }

    pub fn end_state(&self) -> Option<Ended> {
        self.end.borrow().clone()
    }

    pub fn running(&self) -> bool {
        self.end.borrow().is_none()
    }

    /// Whether the command or something it left behind still runs.
    pub fn active(&self) -> bool {
        self.running() || self.has_strays()
    }

    /// How long the command and everything it left running have been gone.
    pub fn over_for(&self) -> Option<Duration> {
        self.over.borrow().map(|at| at.elapsed())
    }

    /// Returns when the task ends, or has printed something this reader has not
    /// had and then nothing more for `quiet`. When the command itself is done
    /// already, the end is that of what it left running.
    pub async fn news(&self, reader: &str, quiet: Duration) {
        let running = self.running();
        let mut over = self.over.subscribe();
        let ended = async {
            if running {
                self.ended().await;
            } else {
                // The sender is part of self, so this cannot fail.
                let _ = over.wait_for(Option::is_some).await;
            }
        };
        let mut reads = lock(&self.reads).clone();
        let printed = async {
            loop {
                reads.mark_unchanged();
                let (new, last) = {
                    let sink = lock(&self.sink);
                    (sink.has_new(reader), sink.last_output())
                };
                let left = quiet.saturating_sub(last.elapsed());
                if new && left.is_zero() {
                    return;
                }
                let left = if new { left } else { Duration::MAX };
                if let Ok(Err(_)) = tokio::time::timeout(left, reads.changed()).await {
                    // Nothing more will be printed, mostly because the command
                    // is just ending. Leave time to learn how it ended before
                    // passing on what is there. Else only the end is left to
                    // wait for.
                    if lock(&self.sink).has_new(reader) {
                        tokio::time::sleep(quiet).await;
                        return;
                    }
                    std::future::pending::<()>().await;
                }
            }
        };
        tokio::select! {
            biased;
            () = ended => {}
            () = printed => {}
        }
    }

    /// Output this reader has not been given yet.
    pub fn take(&self, reader: &str) -> Taken {
        lock(&self.sink).take(reader)
    }

    /// All output, or its start and end. Readers still get theirs.
    pub fn whole_output(&self) -> String {
        lock(&self.sink).whole()
    }

    /// The agent has been told the id.
    pub fn hand_over(&self) {
        self.handed_over.store(true, Ordering::Release);
    }

    pub fn handed_over(&self) -> bool {
        self.handed_over.load(Ordering::Acquire)
    }

    /// Whether this app may be told of the task when it asks for a list.
    pub fn is_listed_for(&self, client: &str) -> bool {
        self.handed_over() && self.client_id == client
    }

    pub fn set_announced(&self) {
        lock(&self.report).announced = true;
    }

    /// The end, once, when it is there and may be told.
    pub fn end_to_report(&self) -> Option<Ended> {
        let mut report = lock(&self.report);
        let ended = self.end_state()?;
        if !report.announced || report.sent {
            return None;
        }
        report.sent = true;
        Some(ended)
    }

    pub fn has_strays(&self) -> bool {
        lock(&self.strays).as_ref().is_some_and(|tree| tree.alive())
    }

    /// What the command left running is gone too.
    pub fn finish_strays(&self) {
        *lock(&self.strays) = None;
        self.over.send_replace(Some(Instant::now()));
    }

    pub fn view(&self) -> TaskView {
        let ended = self.end_state();
        TaskView {
            id: self.id.clone(),
            agent_id: self.agent_id.clone(),
            client_id: self.client_id.clone(),
            agent_name: self.agent_name.clone(),
            command: self.command.clone(),
            cwd: self.cwd.clone(),
            started_at_ms: self.started_at_ms,
            running: self.active(),
            exit_code: ended.and_then(|ended| ended.exit_code),
        }
    }
}

#[allow(clippy::unnecessary_wraps)]
fn exit_code(status: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.code().or_else(|| status.signal().map(|s| 128 + s))
    }
    #[cfg(not(unix))]
    status.code()
}
