//! One `muse serve` process and the line it speaks on: the Muse Session
//! Protocol, JSON-RPC 2.0 with one JSON object per line on stdin and stdout.
//! Muse serves whoever started the process and ends once its stdin closes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openremote_harness::paths::app_command;
use openremote_harness::{AccountLaunch, DriverError, LineReader, Resolution, kill_tree};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// How long Muse has to save and leave by itself.
const LEAVE_TIMEOUT: Duration = Duration::from_secs(3);
/// JSON-RPC's "method not found".
const METHOD_NOT_FOUND: i64 = -32601;
/// How many of Muse's last log lines a failed start quotes.
const TAIL_LINES: usize = 4;

/// What Muse sends without being asked.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// A notification, or one of Muse's requests, which carry the same
    /// `params` and have been told that they arrived.
    Said {
        method: String,
        params: Value,
    },
    /// A request this build does not know. Muse was told no.
    Refused(String),
    Log(String),
    Closed,
}

/// How to start `muse serve`.
#[derive(Default)]
pub(crate) struct Open<'a> {
    pub cwd: PathBuf,
    pub account: Option<&'a AccountLaunch>,
    pub extra_env: &'a [(String, String)],
    /// Arguments after `serve`.
    pub args: Vec<String>,
    /// End the process with its owner: for a question that needs no chat.
    pub brief: bool,
}

impl<'a> Open<'a> {
    /// For a question about the App itself, asked outside any workspace.
    pub(crate) fn question(account: Option<&'a AccountLaunch>) -> Self {
        Self {
            cwd: std::env::temp_dir(),
            account,
            args: vec!["--no-session-log".into()],
            brief: true,
            ..Self::default()
        }
    }
}

pub(crate) struct Connection {
    shared: Arc<Shared>,
    granted: HashSet<String>,
    experimental: bool,
    brief: bool,
}

/// A question given up half way must not leave its Muse running. The readers
/// share the process, so only this ends it.
impl Drop for Connection {
    fn drop(&mut self) {
        if !self.brief {
            return;
        }
        if let Ok(mut child) = self.shared.child.try_lock() {
            let _ = child.start_kill();
        }
    }
}

struct Shared {
    child: AsyncMutex<Child>,
    /// Gone once the chat has ended: closing it asks Muse to leave.
    stdin: AsyncMutex<Option<ChildStdin>>,
    pending: Mutex<Pending>,
    next_id: AtomicU64,
    tail: Mutex<VecDeque<String>>,
}

#[derive(Default)]
struct Pending {
    calls: HashMap<u64, oneshot::Sender<Result<Value, Value>>>,
    /// Muse's side is closed, so no answer can come any more.
    over: bool,
}

/// Forgets a call that nobody waits for any more.
struct Waiting<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.shared.pending.lock().unwrap().calls.remove(&self.id);
    }
}

/// A new handle for a command. Muse takes UUIDs whose order is their age.
pub(crate) fn command_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

impl Connection {
    /// Start `muse serve` and shake hands.
    pub(crate) async fn open(
        resolution: &Resolution,
        open: Open<'_>,
    ) -> Result<(Self, mpsc::Receiver<Incoming>), DriverError> {
        let mut command = command(resolution)?;
        command
            .arg("serve")
            .args(&open.args)
            .current_dir(&open.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // An added account's log can name its private folder.
            .stderr(if open.account.is_some() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .envs(open.extra_env.iter().map(|(k, v)| (k, v)))
            .kill_on_drop(open.brief);
        if let Some(account) = open.account {
            account.apply(&mut command);
        }
        let mut child = command
            .spawn()
            .map_err(|e| DriverError::Spawn(format!("Muse Code: {e}")))?;
        let missing = || DriverError::Spawn("Muse Code started without its pipes".into());
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take();
        let shared = Arc::new(Shared {
            child: AsyncMutex::new(child),
            stdin: AsyncMutex::new(Some(stdin)),
            pending: Mutex::default(),
            next_id: AtomicU64::new(1),
            tail: Mutex::default(),
        });
        let (tx, rx) = mpsc::channel(256);
        if let Some(stderr) = stderr {
            tokio::spawn(read_log(
                LineReader::new(BufReader::new(stderr)),
                tx.clone(),
                Arc::clone(&shared),
            ));
        }
        tokio::spawn(read_frames(
            LineReader::new(BufReader::new(stdout)),
            tx,
            Arc::clone(&shared),
        ));
        let mut connection = Self {
            shared,
            granted: HashSet::new(),
            experimental: false,
            brief: open.brief,
        };
        if let Err(error) = connection.shake_hands().await {
            return Err(connection.failed_start(error).await);
        }
        Ok((connection, rx))
    }

    async fn shake_hands(&mut self) -> Result<(), DriverError> {
        let hello = |experimental: bool| {
            json!({
                "clientInfo": {"name": "openremote", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {
                    "experimentalApi": experimental,
                    "requestedCapabilities": ["sessionMcp", "sessionMcpCallPolicy"],
                    "userInputDialogs": true,
                },
            })
        };
        let welcome = match self.call("initialize", hello(true)).await {
            // A Muse that has no experimental methods still runs chats.
            Err(DriverError::Harness(_)) => self.call("initialize", hello(false)).await?,
            other => other?,
        };
        self.granted = welcome["grantedCapabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(String::from))
            .collect();
        self.experimental = welcome["experimentalApi"] == true;
        self.write(&json!({"jsonrpc": "2.0", "method": "initialized"}))
            .await
    }

    /// Whether Muse allowed this connection the use of a named capability.
    pub(crate) fn may(&self, capability: &str) -> bool {
        self.granted.contains(capability)
    }

    /// Whether Muse takes the parts of its protocol that may still change.
    pub(crate) fn experimental(&self) -> bool {
        self.experimental
    }

    pub(crate) async fn call(&self, method: &str, params: Value) -> Result<Value, DriverError> {
        self.call_within(method, params, CALL_TIMEOUT).await
    }

    pub(crate) async fn call_within(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, DriverError> {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.shared.pending.lock().unwrap();
            if pending.over {
                return Err(DriverError::Gone);
            }
            pending.calls.insert(id, tx);
        }
        let _waiting = Waiting {
            shared: &self.shared,
            id,
        };
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(error))) => Err(refusal(method, &error)),
            Ok(Err(_)) => Err(DriverError::Gone),
            Err(_) => Err(DriverError::Protocol(format!(
                "Muse Code did not answer {method} in time"
            ))),
        }
    }

    async fn write(&self, frame: &Value) -> Result<(), DriverError> {
        write(&self.shared, frame).await
    }

    /// End Muse: ask first, by closing its stdin, so it can save the chat.
    pub(crate) async fn close(&self) -> Result<Option<i32>, DriverError> {
        // A write stuck on a Muse that stopped reading holds the lock.
        if let Ok(mut stdin) = tokio::time::timeout(LEAVE_TIMEOUT, self.shared.stdin.lock()).await {
            stdin.take();
        }
        let mut child = self.shared.child.lock().await;
        if let Ok(status) = tokio::time::timeout(LEAVE_TIMEOUT, child.wait()).await {
            return Ok(status?.code());
        }
        kill_tree(&mut child).await;
        Ok(child.wait().await?.code())
    }

    /// Why a start failed, in the words that help most: how Muse left, then
    /// what it logged last.
    pub(crate) async fn failed_start(&self, error: DriverError) -> DriverError {
        let left = matches!(error, DriverError::Gone | DriverError::Io(_));
        let code = self.close().await.ok().flatten();
        if !left {
            return error;
        }
        match code {
            Some(4) => return DriverError::Harness(IN_USE.into()),
            Some(5) => {
                return DriverError::Harness(
                    "Muse Code's settings on this computer do not let other apps run it".into(),
                );
            }
            _ => {}
        }
        // The log reader can be a moment behind the exit.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let tail: Vec<String> = self.shared.tail.lock().unwrap().iter().cloned().collect();
        let mut said = match code {
            Some(code) => format!("{STOPPED} (exit code {code})"),
            None => STOPPED.to_string(),
        };
        if !tail.is_empty() {
            said.push_str(": ");
            said.push_str(&tail.join("; "));
        }
        DriverError::Protocol(said)
    }
}

/// How the words about a Muse that left while it started begin.
pub(crate) const STOPPED: &str = "Muse Code stopped while it started";
const IN_USE: &str = "this chat is open in another Muse Code. Close it there, then try again";

/// The program with what its launcher would set. RMA offers updates itself,
/// so Muse neither updates nor asks for a sign-in on the way.
pub(crate) fn command(resolution: &Resolution) -> Result<Command, DriverError> {
    let mut command = match resolution {
        Resolution::Executable(path) => {
            let program = crate::resolve::current(path);
            let mut command = app_command(&program);
            match crate::resolve::release_info(&program) {
                Some(info) => command.env("MUSE_RELEASE_INFO", info),
                None => command.env_remove("MUSE_RELEASE_INFO"),
            };
            command
        }
        Resolution::NodeScript { node, script } => {
            let mut command = app_command(node);
            command.arg(script);
            command
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("Muse Code is not installed".into()));
        }
    };
    command
        .env("MUSE_NO_AUTO_UPDATE", "1")
        .env("MUSE_LOGIN", "0");
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    Ok(command)
}

/// Muse's refusal as an error. Its `kind` is the part that stays the same
/// between versions; the message is for people.
fn refusal(method: &str, error: &Value) -> DriverError {
    let kind = error.pointer("/data/kind").and_then(Value::as_str);
    let reason = error.pointer("/data/reason").and_then(Value::as_str);
    let message = error["message"].as_str().unwrap_or("no reason given");
    match (kind, reason) {
        (Some("sessionInUse"), _) => DriverError::Harness(IN_USE.into()),
        (Some("sessionNotFound"), _) => {
            DriverError::NotFound("Muse Code no longer has this chat".into())
        }
        (Some("approvalNotFound" | "userInputNotFound"), _)
        | (Some("approvalAlreadyResolved" | "userInputAlreadySettled"), _) => {
            DriverError::NotFound("Muse Code no longer waits for this answer".into())
        }
        (Some("authRequired"), _) => DriverError::Harness(crate::events::SIGN_IN.into()),
        (_, Some("permission_profile_unavailable")) => DriverError::Harness(
            "Muse Code does not allow this permission mode on this computer".into(),
        ),
        (_, Some(reason @ ("missing_goal" | "missing_run"))) => {
            DriverError::NotFound(reason.into())
        }
        _ => DriverError::Harness(format!("Muse Code refused {method}: {message}")),
    }
}

async fn write(shared: &Shared, frame: &Value) -> Result<(), DriverError> {
    let mut line = frame.to_string();
    line.push('\n');
    let mut stdin = shared.stdin.lock().await;
    let stdin = stdin.as_mut().ok_or(DriverError::Gone)?;
    stdin.write_all(line.as_bytes()).await?;
    stdin.flush().await?;
    Ok(())
}

async fn read_frames(
    mut reader: LineReader<BufReader<tokio::process::ChildStdout>>,
    tx: mpsc::Sender<Incoming>,
    shared: Arc<Shared>,
) {
    while let Ok(Some(line)) = reader.next_line().await {
        let Ok(mut frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = frame.get("id").filter(|id| !id.is_null()).cloned();
        let method = frame["method"].as_str().map(String::from);
        match (method, id) {
            (Some(method), id) => {
                let known = matches!(method.as_str(), "approval/request" | "userInput/request");
                if let Some(id) = id {
                    // An answer here only says that the request arrived. What
                    // the person decides goes back as a call of its own.
                    let mut answer = json!({"jsonrpc": "2.0", "id": id});
                    if known {
                        answer["result"] = json!({});
                    } else {
                        answer["error"] = json!({
                            "code": METHOD_NOT_FOUND,
                            "message": format!("OpenRemote does not serve {method}"),
                        });
                    }
                    let _ = write(&shared, &answer).await;
                    if !known {
                        let _ = tx.send(Incoming::Refused(method)).await;
                        continue;
                    }
                }
                let params = frame["params"].take();
                // With nobody listening the answers to calls still count.
                let _ = tx.send(Incoming::Said { method, params }).await;
            }
            (None, Some(id)) => {
                let waiter = id
                    .as_u64()
                    .and_then(|id| shared.pending.lock().unwrap().calls.remove(&id));
                if let Some(waiter) = waiter {
                    let _ = waiter.send(match frame.get_mut("error") {
                        Some(error) => Err(error.take()),
                        None => Ok(frame["result"].take()),
                    });
                }
            }
            (None, None) => {}
        }
    }
    {
        let mut pending = shared.pending.lock().unwrap();
        pending.over = true;
        pending.calls.clear();
    }
    let _ = tx.send(Incoming::Closed).await;
}

async fn read_log(
    mut reader: LineReader<BufReader<tokio::process::ChildStderr>>,
    tx: mpsc::Sender<Incoming>,
    shared: Arc<Shared>,
) {
    while let Ok(Some(line)) = reader.next_line().await {
        let line = openremote_harness::without_ansi(&line);
        if line.trim().is_empty() {
            continue;
        }
        {
            let mut tail = shared.tail.lock().unwrap();
            tail.push_back(line.chars().take(300).collect());
            if tail.len() > TAIL_LINES {
                tail.pop_front();
            }
        }
        // Never waits, and leaves half the room for what matters: Muse would
        // block on its own log otherwise.
        if tx.capacity() > tx.max_capacity() / 2 {
            let _ = tx.try_send(Incoming::Log(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(error: Value) -> String {
        refusal("session/resume", &error).to_string()
    }

    #[test]
    fn errors_a_person_can_act_on_are_worded() {
        let said = |kind: &str, reason: &str| {
            words(json!({"code": -32030, "message": "raw",
                "data": {"kind": kind, "reason": reason}}))
        };
        assert!(said("sessionInUse", "").contains("open in another Muse Code"));
        assert!(said("authRequired", "").contains("Sign in"));
        assert!(
            said("commandRejected", "permission_profile_unavailable").contains("permission mode")
        );
        assert!(said("internal", "").ends_with("Muse Code refused session/resume: raw"));
        assert!(matches!(
            refusal(
                "approval/decide",
                &json!({"data": {"kind": "approvalAlreadyResolved"}})
            ),
            DriverError::NotFound(_)
        ));
    }

    #[test]
    fn command_ids_are_the_kind_muse_takes() {
        let id = uuid::Uuid::parse_str(&command_id()).unwrap();
        assert_eq!(id.get_version_num(), 7);
    }
}
