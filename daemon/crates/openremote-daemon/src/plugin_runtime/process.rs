//! Process plugins: one program per plugin per machine, speaking
//! OpenRemote's plugin protocol (newline-delimited JSON-RPC 2.0 over its
//! stdin and stdout). A plugin starts the first time something needs it -
//! an agent's tool call, a view's request - and before that only when it
//! asked at install to start with the daemon. (A harness
//! plugin's driver is main's `plugin_driver`, one child per chat; it is
//! not this program.) A plugin that stops is started again
//! on the next need; one that keeps stopping waits longer each time (1 s,
//! 2 s, 4 s ... up to a minute), so a broken plugin can't spin the daemon.
//!
//! A process plugin runs as the user, not sandboxed: the user approved
//! that at install (`run_programs`), and its program is a file inside its
//! own folder. Its settings, secrets included, reach it in the
//! `initialize` call and nowhere else - never its command line or its
//! environment, which other programs can read, and never a log.
//!
//! A program that is to stop is told so first, when it said it takes
//! `plugin/shutdown`, and gets a moment to finish (`Ending`). Until whoever
//! stopped it is done (`Held`), nothing starts it again.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use futures_util::future::{BoxFuture, join_all};
use openremote_core::{PluginPower, PluginScope};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard, oneshot, watch};

/// The protocol version this daemon speaks.
pub const PROTOCOL: u64 = 1;

/// One line from a plugin may carry a tool result with pictures in it.
const MAX_LINE: usize = 16 * 1024 * 1024;
/// How long a plugin has to answer `initialize`.
const HANDSHAKE: Duration = Duration::from_secs(20);
/// A plugin that ran this long before it stopped was working: its next
/// start waits only the first step again.
const STABLE: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// A plugin's log line is cut here on the daemon's stderr.
const LOG_LINE: usize = 2000;
/// The error code of a call the plugin did not answer in time.
const TIMED_OUT: i64 = -32001;
/// How long a program that does not take `plugin/shutdown` has to leave once
/// its stdin is closed.
const LINGER: Duration = Duration::from_secs(1);

/// Why a plugin's program is stopped, as `plugin/shutdown` tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ending {
    Exit,
    Disabled,
    Updated,
    Removed { delete_data: bool },
}

impl Ending {
    fn reason(self) -> &'static str {
        match self {
            Self::Exit => "exit",
            Self::Disabled => "disabled",
            Self::Updated => "updated",
            Self::Removed { .. } => "removed",
        }
    }

    /// All the time the program has, its exit included.
    fn grace(self) -> Duration {
        Duration::from_secs(match self {
            Self::Exit => 5,
            Self::Disabled | Self::Updated => 15,
            Self::Removed { .. } => 60,
        })
    }
}

/// A JSON-RPC error: its code and its words.
#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Everything needed to start one plugin's program.
pub struct StartSpec {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub root: PathBuf,
    /// A folder of its own for whatever it keeps.
    pub data: PathBuf,
    /// One folder for every install of the plugin on this computer.
    pub shared_data: PathBuf,
    /// It looks after something of its own (`contributes.start`), and gets
    /// `SETUP_ENV` too.
    pub sets_up: bool,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The user's values, secrets included.
    pub settings: Map<String, Value>,
    pub powers: Vec<PluginPower>,
    pub scope: PluginScope,
}

/// What a plugin may ask OpenRemote (its own calls the other way), and
/// who answers: the runtime, which checks the plugin's powers.
pub type Requests =
    Arc<dyn Fn(String, String, Value) -> BoxFuture<'static, Result<Value, RpcError>> + Send + Sync>;

/// One running plugin program.
pub struct Conn {
    id: String,
    /// None once it was closed, to let the program go.
    stdin: AsyncMutex<Option<ChildStdin>>,
    /// Ends the program at once; `reap` listens.
    kill: Arc<Notify>,
    /// How the program exited, once it has.
    exit: watch::Receiver<Option<String>>,
    /// What it last said of itself (its `status`).
    status: StdMutex<Option<Value>>,
    pending: StdMutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>,
    next_id: AtomicU64,
    alive: AtomicBool,
    /// Stopped on purpose (turned off, updated, removed): not a crash.
    stopping: AtomicBool,
    started: Instant,
    /// The last message either way, and how many of the plugin's own
    /// requests are being answered.
    spoke: StdMutex<Instant>,
    asking: AtomicU64,
    /// What it said it handles beyond protocol 1's first shape, in its answer
    /// to `initialize`.
    accepts: OnceLock<Vec<String>>,
}

impl Conn {
    /// Whether the plugin named `word` in its `accepts`.
    pub fn accepts(&self, word: &str) -> bool {
        let said = self.accepts.get();
        said.is_some_and(|words| words.iter().any(|w| w == word))
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn heard(&self) {
        *self.spoke.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    /// How long since anything was said either way; zero while a call is
    /// waiting for an answer.
    fn idle(&self) -> Duration {
        let waiting = !self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if waiting || self.asking.load(Ordering::SeqCst) > 0 {
            return Duration::ZERO;
        }
        self.spoke
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed()
    }

    async fn write(&self, frame: &Value) -> Result<(), RpcError> {
        self.heard();
        let mut line = serde_json::to_string(frame).expect("a frame serializes");
        line.push('\n');
        let stopped = || RpcError::new(-32000, "the plugin stopped");
        let mut stdin = self.stdin.lock().await;
        let stdin = stdin.as_mut().ok_or_else(stopped)?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| stopped())?;
        stdin.flush().await.map_err(|_| stopped())
    }

    /// Call one of the plugin's methods and wait for its answer.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.call_as(id, method, params, timeout).await
    }

    /// Run one of the plugin's tools. When nobody waits for it any more (the
    /// user stopped the agent, or the time is up) the plugin is told, so its
    /// work can stop too.
    pub async fn call_tool(
        self: &Arc<Self>,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut unanswered = Unanswered(Some(Arc::clone(self)), id);
        // A task of its own: a line is always written whole.
        let conn = Arc::clone(self);
        let call =
            tokio::spawn(async move { conn.call_as(id, "tools/call", params, timeout).await });
        let answer = call
            .await
            .unwrap_or_else(|_| Err(RpcError::new(-32000, "the call failed")));
        if !matches!(&answer, Err(e) if e.code == TIMED_OUT) {
            unanswered.0 = None;
        }
        answer
    }

    async fn call_as(
        &self,
        id: u64,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        if !self.is_alive() {
            return Err(RpcError::new(-32000, "the plugin stopped"));
        }
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, tx);
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.write(&frame).await {
            self.abandon(id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(RpcError::new(-32000, "the plugin stopped")),
            Err(_) => {
                self.abandon(id);
                Err(RpcError::new(
                    TIMED_OUT,
                    format!(
                        "the plugin didn't answer {method} within {}s",
                        timeout.as_secs()
                    ),
                ))
            }
        }
    }

    /// Tell the plugin something that wants no answer.
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await
    }

    fn abandon(&self, id: u64) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }

    /// How the program exited; waits until it has.
    async fn exited(&self) -> String {
        let mut exit = self.exit.clone();
        let status = exit.wait_for(Option::is_some).await;
        let status = status.ok().and_then(|status| status.clone());
        status.unwrap_or_else(|| "no exit status".into())
    }

    async fn kill(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.kill.notify_one();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.exited()).await;
    }

    /// Let the program finish, then end it: it is told, if it takes that, its
    /// stdin is closed, and it is killed when its time is up.
    async fn leave(&self, why: Ending) {
        self.stopping.store(true, Ordering::SeqCst);
        let grace = why.grace();
        let mut until = tokio::time::Instant::now() + grace;
        if self.accepts("shutdown") {
            let params = json!({
                "reason": why.reason(),
                "grace_ms": grace.as_millis() as u64,
                "delete_data": why == Ending::Removed { delete_data: true },
            });
            let told = self.call("plugin/shutdown", params, grace);
            // The write waits too, when the program reads nothing.
            let _ = tokio::time::timeout_at(until, told).await;
        } else {
            until = tokio::time::Instant::now() + LINGER;
        }
        if let Ok(mut stdin) = tokio::time::timeout_at(until, self.stdin.lock()).await {
            *stdin = None;
        }
        if tokio::time::timeout_at(until, self.exited()).await.is_err() {
            self.kill().await;
        }
    }
}

/// Wait for the program's end, and bring it about when told to.
async fn reap(mut child: Child, kill: Arc<Notify>, exit: watch::Sender<Option<String>>) {
    let status = tokio::select! {
        status = child.wait() => status,
        () = kill.notified() => {
            let _ = child.start_kill();
            child.wait().await
        }
    };
    let status = status.map_or_else(|e| format!("no exit status: {e}"), |s| s.to_string());
    exit.send_replace(Some(status));
}

/// A tool call whose answer has not come. Dropped, it says so to the plugin.
struct Unanswered(Option<Arc<Conn>>, u64);

impl Drop for Unanswered {
    fn drop(&mut self) {
        let (Some(conn), Ok(tokio)) = (self.0.take(), tokio::runtime::Handle::try_current()) else {
            return;
        };
        let id = self.1;
        tokio.spawn(async move {
            let _ = conn.notify("call/cancelled", json!({"id": id})).await;
        });
    }
}

#[derive(Default)]
struct SlotState {
    conn: Option<Arc<Conn>>,
    /// Stops in a row that came before the plugin settled.
    crashes: u32,
    /// No start before this, after a crash.
    retry_at: Option<Instant>,
    last_error: Option<String>,
}

#[derive(Default)]
struct Slot {
    state: Arc<AsyncMutex<SlotState>>,
    /// How many are turning the plugin off or removing it: a call is refused
    /// then, where one during an update waits for the new version.
    leaving: AtomicUsize,
}

/// A plugin whose program was stopped and stays so while this is kept: until
/// the record says it is off or gone, or the new version is in place.
#[must_use = "the program can start again once this is dropped"]
pub struct Held {
    _state: OwnedMutexGuard<SlotState>,
    _leaving: Option<Leaving>,
}

struct Leaving(Arc<Slot>);

impl Leaving {
    fn new(slot: &Arc<Slot>) -> Self {
        slot.leaving.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(slot))
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.leaving.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How a plugin's program stands, for the Plugins page.
#[derive(serde::Serialize, Debug)]
pub struct ProcessStatus {
    /// `running`, `stopped` (not started yet, or stopped on purpose) or
    /// `waiting` (it stopped by itself and starts again after a pause).
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The plugin programs on this machine.
#[derive(Default)]
pub struct ProcessHost {
    slots: StdMutex<HashMap<String, Arc<Slot>>>,
    requests: OnceLock<Requests>,
    /// The daemon is exiting: nothing starts any more.
    closed: AtomicBool,
}

impl ProcessHost {
    pub fn set_requests(&self, requests: Requests) {
        let _ = self.requests.set(requests);
    }

    fn slot(&self, id: &str) -> Arc<Slot> {
        Arc::clone(
            self.slots
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(id.to_string())
                .or_default(),
        )
    }

    /// The plugin's running program, started now if it isn't - unless it
    /// stopped by itself moments ago and its pause isn't over.
    pub async fn connection(
        &self,
        id: &str,
        spec: impl FnOnce() -> Result<StartSpec, String>,
    ) -> Result<Arc<Conn>, String> {
        let slot = self.slot(id);
        if slot.leaving.load(Ordering::SeqCst) > 0 {
            return Err("the plugin is being turned off or removed".into());
        }
        let mut state = slot.state.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err("OpenRemote is stopping".into());
        }
        if let Some(conn) = state.conn.as_ref().filter(|c| c.is_alive()) {
            return Ok(Arc::clone(conn));
        }
        if let Some(at) = state.retry_at {
            let now = Instant::now();
            if at > now {
                return Err(format!(
                    "the plugin stopped {} time{} in a row ({}); it starts again in {}s",
                    state.crashes,
                    if state.crashes == 1 { "" } else { "s" },
                    state.last_error.as_deref().unwrap_or("no reason given"),
                    (at - now).as_secs().max(1)
                ));
            }
        }
        let spec = spec()?;
        match start(spec, self.requests.get().cloned(), Arc::downgrade(&slot)).await {
            Ok(conn) => {
                state.conn = Some(Arc::clone(&conn));
                state.last_error = None;
                Ok(conn)
            }
            Err(e) => {
                state.crashes += 1;
                state.retry_at = Some(Instant::now() + backoff(state.crashes));
                state.last_error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// The program if it is running now; never starts one.
    pub async fn running(&self, id: &str) -> Option<Arc<Conn>> {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()?;
        if slot.leaving.load(Ordering::SeqCst) > 0 {
            return None;
        }
        let state = slot.state.lock().await;
        state.conn.as_ref().filter(|c| c.is_alive()).cloned()
    }

    /// How long a running program has been at rest; none when it isn't
    /// running.
    pub async fn idle_for(&self, id: &str) -> Option<Duration> {
        Some(self.running(id).await?.idle())
    }

    /// Stop a plugin's program, and keep it stopped until the answer is
    /// dropped. Its next need after that starts it again, with no pause: this
    /// was no crash. `wake` starts one that is not running, only so that it
    /// can be told.
    pub async fn end(
        &self,
        id: &str,
        why: Ending,
        wake: impl FnOnce() -> Option<StartSpec> + Send,
    ) -> Held {
        let slot = self.slot(id);
        let leaving =
            matches!(why, Ending::Disabled | Ending::Removed { .. }).then(|| Leaving::new(&slot));
        let mut state = Arc::clone(&slot.state).lock_owned().await;
        let mut conn = state.conn.take().filter(|c| c.is_alive());
        if conn.is_none() {
            if let Some(spec) = wake() {
                match start(spec, self.requests.get().cloned(), Arc::downgrade(&slot)).await {
                    Ok(started) => conn = Some(started),
                    Err(e) => {
                        eprintln!("plugin {id}: could not be told it is {}: {e}", why.reason())
                    }
                }
            }
        }
        *state = SlotState::default();
        if let Some(conn) = conn {
            // A task of its own: the program is let go to the end even when
            // whoever asked for it stops waiting.
            let _ = tokio::spawn(async move { conn.leave(why).await }).await;
        }
        Held {
            _state: state,
            _leaving: leaving,
        }
    }

    /// The daemon is exiting: no plugin program outlives it. All at once, so
    /// they share one `Ending::Exit`'s time.
    pub async fn stop_all(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let ids: Vec<String> = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        join_all(ids.iter().map(|id| self.end(id, Ending::Exit, || None))).await;
    }

    /// What a plugin's running program last said of itself; never starts one.
    pub fn said(&self, id: &str) -> Option<Value> {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()?;
        let state = slot.state.try_lock().ok()?;
        let conn = state.conn.as_ref().filter(|c| c.is_alive())?;
        let said = conn.status.lock().unwrap_or_else(|e| e.into_inner());
        said.clone()
    }

    pub fn status(&self, id: &str) -> ProcessStatus {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        let Some(slot) = slot else {
            return ProcessStatus {
                state: "stopped",
                error: None,
            };
        };
        // Never wait on a start in progress: the page asks often.
        let Ok(state) = slot.state.try_lock() else {
            return ProcessStatus {
                state: "running",
                error: None,
            };
        };
        if state.conn.as_ref().is_some_and(|c| c.is_alive()) {
            return ProcessStatus {
                state: "running",
                error: None,
            };
        }
        ProcessStatus {
            state: if state.retry_at.is_some_and(|at| at > Instant::now()) {
                "waiting"
            } else {
                "stopped"
            },
            error: state.last_error.clone(),
        }
    }
}

fn backoff(crashes: u32) -> Duration {
    Duration::from_secs(1u64 << crashes.saturating_sub(1).min(6)).min(MAX_BACKOFF)
}

async fn start(
    spec: StartSpec,
    requests: Option<Requests>,
    slot: Weak<Slot>,
) -> Result<Arc<Conn>, String> {
    let _ = openremote_core::fsx::create_private_dir(&spec.data);
    let _ = openremote_core::fsx::create_private_dir(&spec.shared_data);
    let mut command = tokio::process::Command::new(&spec.program);
    // Not the daemon's environment: only what a program needs to start and
    // find its tools, so nothing else the daemon was handed (a token, a
    // key) reaches a plugin.
    command.env_clear();
    for (key, value) in std::env::vars_os() {
        if key.to_str().is_some_and(|key| allowed(key, spec.sets_up)) {
            command.env(key, value);
        }
    }
    command
        .args(&spec.args)
        .current_dir(&spec.root)
        .env("OPENREMOTE_PLUGIN_ID", &spec.id)
        .env("OPENREMOTE_PLUGIN_ROOT", &spec.root)
        .env("OPENREMOTE_PLUGIN_DATA", &spec.data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Windows: no console window per plugin, and no Ctrl-C from a shared
    // console; the why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", spec.program.display()))?;
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.start_kill();
        return Err("the plugin's pipes did not open".into());
    };
    let (kill, (exited, exit)) = (Arc::new(Notify::new()), watch::channel(None));
    tokio::spawn(reap(child, Arc::clone(&kill), exited));
    let conn = Arc::new(Conn {
        id: spec.id.clone(),
        stdin: AsyncMutex::new(Some(stdin)),
        kill,
        exit,
        status: StdMutex::new(None),
        pending: StdMutex::new(HashMap::new()),
        next_id: AtomicU64::new(1),
        alive: AtomicBool::new(true),
        stopping: AtomicBool::new(false),
        started: Instant::now(),
        spoke: StdMutex::new(Instant::now()),
        asking: AtomicU64::new(0),
        accepts: OnceLock::new(),
    });
    tokio::spawn(read_stdout(Arc::clone(&conn), stdout, requests, slot));
    tokio::spawn(read_stderr(spec.id.clone(), stderr));
    let hello = json!({
        "protocol": PROTOCOL,
        "openremote": env!("CARGO_PKG_VERSION"),
        "plugin": {
            "id": spec.id,
            "name": spec.name,
            "version": spec.version,
            "root": spec.root,
            "data": spec.data,
            "shared_data": spec.shared_data,
            "scope": spec.scope,
        },
        "powers": spec.powers,
        "settings": spec.settings,
        "platform": super::manifest::this_system(),
    });
    let answer = conn.call("initialize", hello, HANDSHAKE).await;
    let spoken = match answer {
        Ok(reply) => {
            let words = reply.get("accepts").and_then(Value::as_array);
            let words = words.into_iter().flatten().filter_map(Value::as_str);
            let _ = conn.accepts.set(words.map(String::from).collect());
            reply.get("protocol").and_then(Value::as_u64)
        }
        Err(e) => {
            conn.kill().await;
            return Err(format!("the plugin did not start: {e}"));
        }
    };
    if spoken != Some(PROTOCOL) {
        conn.kill().await;
        return Err(format!(
            "the plugin speaks protocol {}, this OpenRemote speaks {PROTOCOL}",
            spoken.map_or("(none named)".into(), |v| v.to_string())
        ));
    }
    eprintln!("plugin {}: started", spec.id);
    Ok(conn)
}

/// The daemon's environment variables a plugin's program is handed: the
/// paths and locale a program needs to start and run on this system.
const ALLOWED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "XDG_RUNTIME_DIR",
    // Windows: a process can't start or find its system folders without
    // these.
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "SystemRoot",
    "SYSTEMDRIVE",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

/// What a plugin that sets something up is handed as well: where the Apps keep
/// their sign-ins, and the way to the network. A proxy's address can hold a
/// password, so the review names these.
const SETUP_ENV: &[&str] = &[
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];

/// Whether a plugin is handed the daemon's variable of this name, matched
/// without regard to case (Windows names them either way, and so do proxies).
fn allowed(key: &str, sets_up: bool) -> bool {
    let setup = if sets_up { SETUP_ENV } else { &[] };
    let mut names = ALLOWED_ENV.iter().chain(setup);
    names.any(|name| name.eq_ignore_ascii_case(key))
}

async fn read_stdout(
    conn: Arc<Conn>,
    stdout: tokio::process::ChildStdout,
    requests: Option<Requests>,
    slot: Weak<Slot>,
) {
    let mut reader = openremote_harness::LineReader::with_cap(BufReader::new(stdout), MAX_LINE);
    while let Ok(Some(line)) = reader.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            eprintln!(
                "plugin {}: a line that is not JSON-RPC was ignored ({} bytes)",
                conn.id,
                line.len()
            );
            continue;
        };
        let method = message.get("method").and_then(Value::as_str);
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        conn.heard();
        match (method, message.get("id").cloned()) {
            // The plugin asks OpenRemote something.
            (Some(method), Some(id)) => {
                let conn = Arc::clone(&conn);
                let method = method.to_string();
                let requests = requests.clone();
                conn.asking.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let answer = match requests {
                        Some(answer) => answer(conn.id.clone(), method, params).await,
                        None => Err(RpcError::new(-32601, "OpenRemote answers nothing yet")),
                    };
                    let frame = match answer {
                        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                        Err(e) => {
                            json!({"jsonrpc": "2.0", "id": id, "error": {"code": e.code, "message": e.message}})
                        }
                    };
                    let _ = conn.write(&frame).await;
                    conn.asking.fetch_sub(1, Ordering::SeqCst);
                });
            }
            (Some(method), None) => notification(&conn, method, &params),
            // An answer to one of OpenRemote's calls.
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else {
                    continue;
                };
                let answer = match message.get("error") {
                    Some(error) => Err(RpcError::new(
                        error.get("code").and_then(Value::as_i64).unwrap_or(-32000),
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("the plugin gave no reason"),
                    )),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                let waiter = conn
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                if let Some(waiter) = waiter {
                    let _ = waiter.send(answer);
                }
            }
            (None, None) => {}
        }
    }
    gone(conn, slot).await;
}

/// The program ended: every call in flight fails, and - unless it was stopped on purpose - the slot remembers the
/// crash for the next start's pause.
async fn gone(conn: Arc<Conn>, slot: Weak<Slot>) {
    conn.alive.store(false, Ordering::SeqCst);
    let waiters: Vec<_> = conn
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
        .collect();
    for (_, waiter) in waiters {
        let _ = waiter.send(Err(RpcError::new(-32000, "the plugin stopped")));
    }
    let status = match tokio::time::timeout(Duration::from_secs(5), conn.exited()).await {
        Ok(status) => status,
        // It closed its stdout and stayed: nothing can reach it any more.
        // One that is being stopped has its own time for that.
        Err(_) => {
            if !conn.stopping.load(Ordering::SeqCst) {
                conn.kill.notify_one();
            }
            "no exit status".into()
        }
    };
    let on_purpose = conn.stopping.load(Ordering::SeqCst);
    eprintln!(
        "plugin {}: stopped ({status}){}",
        conn.id,
        if on_purpose { "" } else { " by itself" }
    );
    if on_purpose {
        return;
    }
    if let Some(slot) = slot.upgrade() {
        let mut state = slot.state.lock().await;
        if state.conn.as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn)) {
            state.conn = None;
            state.crashes = if conn.started.elapsed() >= STABLE {
                1
            } else {
                state.crashes + 1
            };
            state.retry_at = Some(Instant::now() + backoff(state.crashes));
            state.last_error = Some(format!("it exited with {status}"));
        }
    }
}

fn notification(conn: &Conn, method: &str, params: &Value) {
    match method {
        "log" => {
            let level = params
                .get("level")
                .and_then(Value::as_str)
                .unwrap_or("info");
            let message = params
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            eprintln!("plugin {} [{level}]: {}", conn.id, cut(message));
        }
        "status" => match read_status(params) {
            Some(said) => *conn.status.lock().unwrap_or_else(|e| e.into_inner()) = Some(said),
            None => eprintln!(
                "plugin {}: a status without a known state and a title was ignored",
                conn.id
            ),
        },
        other => eprintln!(
            "plugin {}: sent '{other}', which this OpenRemote doesn't know",
            conn.id
        ),
    }
}

/// A plugin's `status` as the console is given it: only what it may say, cut to
/// size. None without a known state and a title.
fn read_status(raw: &Value) -> Option<Value> {
    const STATES: [&str; 5] = ["needs_setup", "working", "ready", "error", "off"];
    let state = raw["state"].as_str().filter(|s| STATES.contains(s))?;
    let mut out = json!({"state": state, "title": line(&raw["title"], 80)?});
    if let Some(detail) = line(&raw["detail"], 300) {
        out["detail"] = detail.into();
    }
    if let Some(progress) = raw["progress"].as_f64() {
        out["progress"] = progress.clamp(0.0, 1.0).into();
    }
    let url = raw["link"]["url"].as_str().map(reqwest::Url::parse);
    if let Some(Ok(url)) = url {
        if url.scheme() == "https" {
            let mut link = json!({"url": url.as_str()});
            for (key, most) in [("label", 40), ("code", 80)] {
                if let Some(text) = line(&raw["link"][key], most) {
                    link[key] = text.into();
                }
            }
            out["link"] = link;
        }
    }
    // A plugin has at most eight.
    let actions = raw["actions"].as_array().into_iter().flatten().take(8);
    let actions: Vec<&str> = actions.filter_map(Value::as_str).collect();
    if !actions.is_empty() {
        out["actions"] = json!(actions);
    }
    Some(out)
}

/// Some words of a plugin's for the user, cut at `most` characters.
pub(super) fn line(raw: &Value, most: usize) -> Option<String> {
    let text = raw.as_str()?.trim();
    (!text.is_empty()).then(|| text.chars().take(most).collect())
}

async fn read_stderr(id: String, stderr: tokio::process::ChildStderr) {
    let mut reader = openremote_harness::LineReader::new(BufReader::new(stderr));
    while let Ok(Some(line)) = reader.next_line().await {
        if !line.trim().is_empty() {
            eprintln!("plugin {id}: {}", cut(&line));
        }
    }
}

fn cut(line: &str) -> String {
    if line.chars().count() > LOG_LINE {
        let mut out: String = line.chars().take(LOG_LINE).collect();
        out.push_str(" ...");
        out
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_allowed_variables_are_handed_on() {
        for sets_up in [false, true] {
            assert!(allowed("Path", sets_up));
            for key in ["OPENREMOTE_TOKEN", "GITHUB_TOKEN", "AWS_SECRET_ACCESS_KEY"] {
                assert!(!allowed(key, sets_up), "{key}");
            }
        }
        for key in ["CODEX_HOME", "CLAUDE_CONFIG_DIR", "https_proxy", "NO_PROXY"] {
            assert!(allowed(key, true), "{key}");
            assert!(!allowed(key, false), "{key}");
        }
    }

    #[test]
    fn a_status_is_cut_to_what_the_console_shows() {
        let said = read_status(&json!({
            "state": "working", "title": "t".repeat(200), "detail": "d".repeat(900),
            "progress": 7, "extra": true, "actions": ["cancel", 3],
            "link": {"url": "https://example.com/device", "label": "Sign in", "code": "ABCD"}
        }))
        .unwrap();
        assert_eq!(said["title"].as_str().unwrap().len(), 80);
        assert_eq!(said["detail"].as_str().unwrap().len(), 300);
        assert_eq!(said["progress"], 1.0);
        assert_eq!(said["actions"], json!(["cancel"]));
        assert_eq!(said["link"]["code"], "ABCD");
        assert!(said.get("extra").is_none());
        for url in ["http://example.com", "javascript:alert(1)", "nonsense"] {
            let said = json!({"state": "ready", "title": "Up", "link": {"url": url}});
            let said = read_status(&said).unwrap();
            assert_eq!(said, json!({"state": "ready", "title": "Up"}), "{url}");
        }
        for bad in [
            json!(null),
            json!({"state": "ready"}),
            json!({"state": "ready", "title": "  "}),
            json!({"state": "fine", "title": "Up"}),
        ] {
            assert!(read_status(&bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_plugin_is_kept_stopped_until_whoever_stopped_it_is_done() {
        let host = ProcessHost::default();
        let refused = || Err::<StartSpec, _>("asked to start".to_string());
        let why = async |id: &str| {
            let asked =
                tokio::time::timeout(Duration::from_millis(100), host.connection(id, refused));
            asked.await.map(|answer| answer.err().unwrap())
        };
        assert_eq!(why("p@local").await.unwrap(), "asked to start");
        // Turned off or removed: a call is refused at once.
        let held = host.end("p@local", Ending::Disabled, || None).await;
        assert!(why("p@local").await.unwrap().contains("turned off"));
        drop(held);
        assert_eq!(why("p@local").await.unwrap(), "asked to start");
        // Updated: it waits for the new version.
        let held = host.end("p@local", Ending::Updated, || None).await;
        assert!(why("p@local").await.is_err());
        assert_eq!(why("other@local").await.unwrap(), "asked to start");
        drop(held);
        assert_eq!(why("p@local").await.unwrap(), "asked to start");
        // The daemon is exiting: nothing starts again.
        host.stop_all().await;
        assert!(why("p@local").await.unwrap().contains("stopping"));
    }
}
