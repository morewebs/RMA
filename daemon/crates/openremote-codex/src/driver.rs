//! The Codex session driver: one `codex app-server` process per session.
//!
//! Wire plumbing: client→server calls carry `id` and are answered by
//! `{id, result|error}`; notifications are `{method, params}`; the server
//! also makes REQUESTS (`{id, method, params}`) - approvals arrive that
//! way and are answered with `{id, result: {decision}}`. The turn boundary
//! is the `turn/completed` notification; never guess turn state.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};
use uuid::Uuid;

use crate::chatgpt_plan;
use crate::tasks::Commands;

/// Default approval policy when the session didn't pick one - Codex's own
/// word for "ask me before running things".
const DEFAULT_APPROVAL_POLICY: &str = "on-request";
/// The sandbox every thread starts in, whatever its approval word. Codex
/// keeps the two settings apart: the approval word says when it asks, the
/// sandbox says what a command can reach. `never` means never ask - a
/// command the workspace sandbox blocks fails back to the model instead of
/// asking - and the app-server runs `never` with `workspace-write` exactly
/// as given (no network, writes inside the workspace). Codex's own Full
/// Access pairs `never` with `danger-full-access`, but that is a second
/// choice; lifting the sandbox for a chat that only picked "Never ask"
/// would let it do more than its word says.
const DEFAULT_SANDBOX: &str = "workspace-write";

/// The id of RMA's own MCP server on a chat.
const OWN_MCP_SERVER: &str = "openremote";

const ASYNC_QUESTION: &str = "request_user_input_async";
/// How long Codex waits for one call to RMA's own server, in seconds. Longer
/// than the server's longest wait, for a plugin tool, where Codex would
/// otherwise give up after 300.
const OWN_TOOL_TIMEOUT_SECS: u64 = 670;

const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a start waits for Codex to list its config before going on
/// without it.
const CONFIG_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Where host call ids begin. The server numbers its own requests from
/// small integers (1, 2, 3, ...), and our approval answers carry those
/// ids back; a method-less frame holding a server id must never match a
/// host call's waiter. Host ids therefore start far above any id a real
/// app-server plausibly mints.
const HOST_CALL_ID_BASE: u64 = 1 << 32;

/// Host calls in flight: our call id → response waiter. A call that
/// gives up (failed write, timeout) removes its own entry, or the map
/// pins dead senders for the session's life.
struct PendingCalls {
    map: StdMutex<HashMap<u64, oneshot::Sender<Value>>>,
}

impl PendingCalls {
    fn new() -> Self {
        Self {
            map: StdMutex::new(HashMap::new()),
        }
    }

    /// Register the waiter for one call id.
    fn register(&self, id: u64, waiter: oneshot::Sender<Value>) {
        self.map.lock().unwrap().insert(id, waiter);
    }

    /// Give up on a call. No response can arrive for an id whose frame
    /// never left or whose waiter timed out, so the entry must not
    /// linger.
    fn abandon(&self, id: u64) {
        self.map.lock().unwrap().remove(&id);
    }

    /// Hand a method-less stdout frame to the waiter registered for its
    /// id, if any. False means the frame matched no call: host ids live
    /// far above the server's, so a frame carrying a server request id
    /// (an approval answer echo, a late reply) drops instead of waking
    /// the wrong waiter.
    fn deliver(&self, id: u64, frame: Value) -> bool {
        match self.map.lock().unwrap().remove(&id) {
            Some(waiter) => waiter.send(frame).is_ok(),
            None => false,
        }
    }

    /// Wait one call out. The timeout abandons the call's entry before
    /// returning the error, never after.
    async fn await_response(
        &self,
        id: u64,
        rx: oneshot::Receiver<Value>,
        method: &str,
        timeout: Duration,
        managed_account: bool,
    ) -> Result<Value, DriverError> {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(value)) => {
                if let Some(error) = value.get("error") {
                    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                    let message = format!("codex rejected {method} (code {code})");
                    if managed_account {
                        return Err(DriverError::Harness(message));
                    }
                    let diagnostic = error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("no message");
                    Err(DriverError::Harness(format!("{message}: {diagnostic}")))
                } else {
                    Ok(value.get("result").cloned().unwrap_or(Value::Null))
                }
            }
            Ok(Err(_)) => Err(DriverError::Gone),
            Err(_) => {
                self.abandon(id);
                Err(DriverError::Protocol(format!("{method} timed out")))
            }
        }
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.map.lock().unwrap().is_empty()
    }
}

pub(crate) struct Shared {
    child: Arc<AsyncMutex<Child>>,
    /// The child's stdin. The reader writes too - it refuses the requests
    /// no one here can answer - so a whole line goes out under this lock
    /// and two writers never interleave one.
    stdin: AsyncMutex<tokio::process::ChildStdin>,
    /// Host calls in flight, keyed by call id.
    pending: PendingCalls,
    /// Provider diagnostics for a managed account can contain private
    /// profile paths. Only structured error codes are forwarded.
    managed_account: bool,
    chatgpt_plan: bool,
    /// The chat runs on a sign-in of Codex's own, not on a model connection
    /// or a ChatGPT plan that RMA hands it.
    codex_sign_in: bool,
    /// The chat is kept to its folder: nothing may be let out of it.
    folder_limited: bool,
    chat: ChatState,
    pub(crate) titles: crate::titles::TitleThreads,
}

/// What the notifications so far say about the chat's own thread and the
/// threads of its subagents. Codex reports them all on the one connection.
#[derive(Default)]
struct ChatState {
    active_turn: StdMutex<ActiveTurn>,
    threads: StdMutex<Threads>,
    commands: StdMutex<Commands>,
}

#[derive(Default)]
struct ActiveTurn {
    id: Option<String>,
    awaiting_start: bool,
    /// The turn's compaction was told of as an item.
    compacted: bool,
}

#[derive(Default)]
struct Threads {
    /// The chat's own thread, once it is known. Until then nothing has run,
    /// so there is no other thread to tell it from.
    own: Option<String>,
    /// A subagent's thread, and the call that started it.
    started_by: HashMap<String, String>,
}

impl Threads {
    /// The thread a notification is about, when that is not the chat's own.
    /// One that names no thread is the chat's.
    fn other<'a>(&self, params: &'a Value) -> Option<&'a str> {
        let thread = params.get("threadId").and_then(Value::as_str)?;
        let own = self.own.as_deref()?;
        (thread != own).then_some(thread)
    }

    /// Keeps which call started which subagent. Codex says it as a
    /// `subAgentActivity` item, and older versions as the finished
    /// `collabAgentToolCall`.
    fn learn(&mut self, item: &Value) {
        let text = |key: &str| item.get(key).and_then(Value::as_str);
        let Some(call) = text("id") else {
            return;
        };
        match (text("type"), text("kind"), text("tool")) {
            (Some("subAgentActivity"), Some("started"), _) => {
                if let Some(thread) = text("agentThreadId") {
                    self.started_by.insert(thread.into(), call.into());
                }
            }
            (Some("collabAgentToolCall"), _, Some("spawnAgent")) => {
                let started = item.get("receiverThreadIds").and_then(Value::as_array);
                for thread in started.into_iter().flatten().filter_map(Value::as_str) {
                    self.started_by.insert(thread.into(), call.into());
                }
            }
            _ => {}
        }
    }
}

pub struct Driver {
    shared: Arc<Shared>,
    thread_id: String,
    next_id: u64,
    /// The workspace: an `@path` names a file under it.
    cwd: PathBuf,
    /// Codex's own skills here (name, SKILL.md path), asked once, the
    /// first time a prompt names one with `/`.
    skills: Option<Vec<(String, String)>>,
    /// How a thread that writes this chat's title starts.
    title_params: Value,
}

impl Driver {
    /// Spawn `codex app-server`, run the initialize handshake, and start
    /// (or resume) the thread. Returns once the harness conversation is
    /// named - the session ref rides out as the first `Initialized` event.
    pub async fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        let (program, mut argv): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
            Resolution::Executable(path) => (path.clone(), Vec::new()),
            Resolution::NodeScript { node, script } => {
                (node.clone(), vec![script.as_os_str().to_os_string()])
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("codex CLI not found".to_string()));
            }
        };
        let connection = opts
            .endpoint
            .as_ref()
            .map(crate::connection::apply)
            .transpose()?;
        if let Some(parts) = &connection {
            argv.extend(parts.args.iter().map(Into::into));
        }
        // A chat on the ChatGPT plan runs without tools.
        if let Some(hook) = opts
            .tool_hook
            .as_ref()
            .filter(|_| opts.codex_plan_token.is_none() && opts.folder_limit.is_none())
        {
            argv.extend(
                crate::tool_hook::overrides(hook)
                    .into_iter()
                    .map(Into::into),
            );
        }
        let folder_limit = crate::folder_limit::of(&opts).cloned();
        if let Some(limit) = &folder_limit {
            let words = crate::folder_limit::overrides(limit, &opts)?;
            argv.extend(words.into_iter().map(Into::into));
        }
        argv.extend(["app-server".into(), "--listen".into(), "stdio://".into()]);

        let plan_token = opts.codex_plan_token.as_ref();
        let chatgpt_plan = plan_token.is_some();
        let managed_account = opts.account.is_some();
        let mut command = app_command(&program);
        command.envs(opts.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        command
            .args(&argv)
            .current_dir(&opts.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if managed_account {
                Stdio::null()
            } else {
                Stdio::piped()
            });
        if let Some(token) = plan_token {
            let home = opts.account_home().ok_or_else(|| {
                DriverError::Spawn("Codex ChatGPT plan requires a private Codex home".into())
            })?;
            chatgpt_plan::configure(&mut command, home, token)?;
            command.kill_on_drop(true);
        } else if let Some(home) = opts.account_home() {
            crate::configure_managed_account(&mut command, home);
        }
        if let Some(parts) = &connection {
            parts.set_env(&mut command);
        }
        // Windows: no console flash, no Ctrl-C from a shared console; the
        // why lives on openremote_harness::creation_flags.
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());
        let mut child = command
            .spawn()
            .map_err(|e| DriverError::Spawn(format!("{program:?}: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
        let stderr = child.stderr.take();

        let (tx, mut rx) = mpsc::channel(256);
        let shared = Arc::new(Shared {
            child: Arc::new(AsyncMutex::new(child)),
            stdin: AsyncMutex::new(stdin),
            pending: PendingCalls::new(),
            managed_account,
            chatgpt_plan,
            codex_sign_in: !chatgpt_plan && connection.is_none(),
            folder_limited: folder_limit.is_some(),
            chat: ChatState::default(),
            titles: Default::default(),
        });
        tokio::spawn(read_stdout(
            openremote_harness::LineReader::new(BufReader::new(stdout)),
            tx.clone(),
            Arc::clone(&shared),
            plan_token.cloned(),
        ));
        if let Some(stderr) = stderr {
            tokio::spawn(read_stderr(
                openremote_harness::LineReader::new(BufReader::new(stderr)),
                tx.clone(),
            ));
        }

        let mut driver = Self {
            shared: Arc::clone(&shared),
            thread_id: String::new(),
            next_id: HOST_CALL_ID_BASE,
            cwd: opts.cwd.clone(),
            skills: None,
            title_params: crate::titles::thread_params(&opts),
        };

        // Handshake (cloudroom lines 22-25): initialize, then the
        // `initialized` notification, then the thread. Each call is
        // raced against the death of the CLI process: a CLI that crashes
        // at boot holds its exit status in the first second, and failing
        // there beats burning the 60s call timeout on an answer that can
        // never come.
        let boot = async {
            race_child_death(
                &shared,
                "initialize",
                driver.call(
                    "initialize",
                    if chatgpt_plan {
                        chatgpt_plan::initialize_params(env!("CARGO_PKG_VERSION"))
                    } else {
                        json!({
                            "clientInfo": {"name": "openremote", "version": env!("CARGO_PKG_VERSION")},
                            "capabilities": {"experimentalApi": true}
                        })
                    },
                ),
            )
            .await?;
            driver.notify("initialized", json!({})).await?;

            // Thread: start or resume (cloudroom lines 70-99).
            let (method, mut params, thread_id) = thread_request(&opts);
            if chatgpt_plan {
                let config = driver
                    .call_within(
                        "config/read",
                        json!({"cwd": opts.account_home()}),
                        CONFIG_READ_TIMEOUT,
                    )
                    .await?;
                chatgpt_plan::verify_config(&config)?;
            } else if folder_limit.is_some() {
                let cwd = opts.cwd.to_string_lossy();
                let config = driver
                    .call_within("config/read", json!({"cwd": cwd}), CONFIG_READ_TIMEOUT)
                    .await?;
                crate::folder_limit::turn_off_the_rest(&mut params, &config, &opts)?;
            } else if asks_before_every_tool(opts.permission_mode.as_deref()) {
                // An older Codex without `config/read` starts the thread as
                // it always did.
                let cwd = opts.cwd.to_string_lossy();
                if let Ok(config) = driver
                    .call_within("config/read", json!({"cwd": cwd}), CONFIG_READ_TIMEOUT)
                    .await
                {
                    ask_before_tools_of(&mut params, &servers_left_to_codex(&config, &opts));
                }
            }
            if !thread_id.is_empty() {
                shared.chat.threads.lock().unwrap().own = Some(thread_id.clone());
            }
            if let Some(limit) = &folder_limit {
                driver.probe_folder_limit(limit, &opts.cwd).await?;
            }
            let asked = params.clone();
            let result = race_child_death(&shared, method, driver.call(method, params)).await?;
            if let Some(limit) = &folder_limit {
                crate::folder_limit::verify(&result, &asked, limit, &opts.cwd)?;
            }
            if chatgpt_plan && result["modelProvider"] != chatgpt_plan::PROVIDER {
                return Err(DriverError::Harness(
                    "Codex did not select the ChatGPT plan provider".into(),
                ));
            }
            if opts.endpoint.is_some() {
                crate::connection::verify(&result)?;
            }
            let id = result
                .pointer("/thread/id")
                .and_then(Value::as_str)
                .ok_or_else(|| DriverError::Protocol("thread/start returned no thread id".into()))?
                .to_string();
            if !thread_id.is_empty() && id != thread_id {
                return Err(DriverError::Protocol(
                    "codex resumed a different conversation".into(),
                ));
            }
            let model = result
                .get("model")
                .and_then(|m| m.as_str())
                .map(String::from);
            driver.thread_id = id.clone();
            shared.chat.threads.lock().unwrap().own = Some(id.clone());
            if let Some(settings) = collaboration_settings(&opts, &result) {
                race_child_death(
                    &shared,
                    "thread/settings/update",
                    driver.call("thread/settings/update", settings),
                )
                .await?;
            }
            // The harness conversation is named: hand the supervisor its
            // session ref through the same channel the reader owns.
            let _ = tx
                .send(DriverEvent::Initialized {
                    session_ref: id,
                    model,
                    permission_mode: chatgpt_plan.then(|| "plan".into()),
                })
                .await;
            Ok(())
        };
        if let Err(e) = boot.await {
            // The CLI's dying words ride stderr; splice the tail into the
            // failure so a broken install explains itself, and a child
            // that survived a rejected handshake must
            // not outlive the session that never was.
            if managed_account {
                discard_child(&shared).await;
                return Err(e);
            }
            let tail = stderr_tail(&mut rx).await;
            discard_child(&shared).await;
            return Err(splice_tail(e, &tail));
        }
        Ok((driver, rx))
    }

    /// Runs a command that must fail under the limit and one that must not,
    /// before the App is given anything to do.
    async fn probe_folder_limit(
        &mut self,
        limit: &openremote_harness::FolderLimit,
        cwd: &std::path::Path,
    ) -> Result<(), DriverError> {
        use crate::folder_limit::{Probe, cannot};
        let probe = Probe::new(limit, cwd)?;
        let refused = |e: DriverError| match e {
            DriverError::Harness(why) => cannot(why.trim_end_matches('.')),
            other => other,
        };
        let outside = self
            .call("command/exec", Probe::call(&probe.outside, cwd))
            .await
            .map_err(refused)?;
        let inside = self
            .call("command/exec", Probe::call(&probe.inside, cwd))
            .await
            .map_err(refused)?;
        probe.verdict(&outside, &inside)
    }

    /// Send one user message as a turn. If a turn is already running, the
    /// message steers it (Codex's own mechanism, `expectedTurnId`).
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        let mut input = self.user_input(&prompt.text).await;
        if let Value::Array(items) = &mut input {
            // A message of pictures alone needs no empty text item.
            if prompt.text.is_empty() && !prompt.images.is_empty() {
                items.retain(|item| item.get("type").and_then(Value::as_str) != Some("text"));
            }
            items.extend(prompt.images.iter().map(image_item));
        }
        let active = self.shared.chat.active_turn.lock().unwrap().id.clone();
        if let Some(turn) = active {
            self.steer(&turn, input).await?;
        } else {
            let params = json!({
                "threadId": self.thread_id,
                "clientUserMessageId": Uuid::new_v4().to_string(),
                "input": input,
            });
            self.shared.chat.active_turn.lock().unwrap().awaiting_start = true;
            let result = self.call("turn/start", params).await?;
            let turn = result
                .pointer("/turn/id")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    DriverError::Protocol(
                        "turn/start returned no turn id; outcome uncertain".into(),
                    )
                })?;
            // Stop can arrive before turn/started. Conversely, the reader
            // may already have consumed turn/completed before we wake up.
            let mut active = self.shared.chat.active_turn.lock().unwrap();
            if active.awaiting_start {
                active.id = Some(turn.to_owned());
                active.awaiting_start = false;
            }
        }
        Ok(())
    }

    /// Apply model, effort, or fast to this thread now. Codex's own wire
    /// is `thread/settings/update` with flat params: a `turn/start`
    /// override only works before the thread has adopted a model - after
    /// that it is silently ignored, so the settings call is the only
    /// honest path for a live change. Verified against the real
    /// app-server (0.160.0): effort and serviceTier ride the same flat
    /// shape, and the fast tier is codex's own `fast` word.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        let fast = settings.fast.filter(|_| !self.shared.chatgpt_plan);
        if settings.model.is_none() && settings.effort.is_none() && fast.is_none() {
            return Ok(());
        }
        let mut params = json!({"threadId": self.thread_id});
        if let Some(model) = &settings.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &settings.effort {
            params["effort"] = json!(effort);
        }
        if let Some(fast) = fast {
            params["serviceTier"] = json!(if fast { "fast" } else { "default" });
        }
        self.call("thread/settings/update", params).await?;
        if let Some(model) = &settings.model {
            self.title_params["model"] = json!(model);
        }
        Ok(())
    }

    /// Have a title written for what the chat is about.
    pub fn ask_title(&mut self, about: &str) -> openremote_harness::titles::TitleAnswer {
        let ids = [self.next_id, self.next_id + 1, self.next_id + 2];
        self.next_id += 3;
        let params = self.title_params.clone();
        crate::titles::write(Arc::clone(&self.shared), params, about, ids)
    }

    /// Show a title in Codex's own list too.
    pub async fn keep_title(&mut self, title: &str) {
        let id = self.next_id;
        self.next_id += 1;
        crate::titles::keep(&self.shared, id, &self.thread_id, title).await;
    }

    /// One of Codex's own slash commands, through the app-server's calls:
    /// its terminal parses those itself, so sent as text they would reach
    /// the model as words. `/compact` and `/review` run as turns Codex
    /// reports the end of; `/goal` answers at once.
    pub async fn run_command(
        &mut self,
        action: &str,
        args: &str,
    ) -> Result<openremote_harness::CommandRun, DriverError> {
        use openremote_harness::CommandRun;
        if self.shared.chatgpt_plan && action != "compact" {
            return Err(DriverError::Harness(
                "This command is not available in the Codex ChatGPT plan preview".into(),
            ));
        }
        match action {
            "compact" => {
                self.call("thread/compact/start", json!({"threadId": self.thread_id}))
                    .await?;
                Ok(CommandRun::Turn)
            }
            "review" => {
                self.call(
                    "review/start",
                    json!({"threadId": self.thread_id, "target": review_target(args)}),
                )
                .await?;
                Ok(CommandRun::Turn)
            }
            "goal" => {
                let words = args.trim();
                if words.is_empty() {
                    let answer = self
                        .call("thread/goal/get", json!({"threadId": self.thread_id}))
                        .await?;
                    let objective = answer
                        .pointer("/goal/objective")
                        .and_then(Value::as_str)
                        .filter(|o| !o.is_empty());
                    return Ok(CommandRun::Done(Some(match objective {
                        Some(goal) => format!("Codex's goal: {goal}"),
                        None => "Codex has no goal set. /goal <objective> sets one.".to_string(),
                    })));
                }
                if words.eq_ignore_ascii_case("clear") {
                    self.call("thread/goal/clear", json!({"threadId": self.thread_id}))
                        .await?;
                    return Ok(CommandRun::Done(Some("Goal cleared.".to_string())));
                }
                self.call(
                    "thread/goal/set",
                    json!({
                        "threadId": self.thread_id,
                        "objective": words,
                        "status": "active",
                        "origin": "user",
                    }),
                )
                .await?;
                Ok(CommandRun::Done(Some(format!("Goal set: {words}"))))
            }
            // Codex's terminal answers /init with a prompt of its own; this
            // is OpenRemote's, in its own words, sent as one.
            "init" => {
                self.send_prompt(&Prompt {
                    text: INIT_PROMPT.to_string(),
                    images: Vec::new(),
                })
                .await?;
                Ok(CommandRun::Turn)
            }
            other => Err(DriverError::Harness(format!(
                "Codex has no call for /{other} here"
            ))),
        }
    }

    /// Interrupt the running turn. No active turn = nothing to do.
    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        let active = self.shared.chat.active_turn.lock().unwrap().id.clone();
        if let Some(turn) = active {
            self.call(
                "turn/interrupt",
                json!({"threadId": self.thread_id, "turnId": turn}),
            )
            .await?;
        }
        Ok(())
    }

    /// The end of what a running command wrote.
    pub fn task_output(&self, item: &str) -> Option<openremote_harness::tasks::TaskAnswer> {
        let written = self.shared.chat.commands.lock().unwrap().written(item)?;
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Ok(written));
        Some(rx)
    }

    /// End one command, by the item that started it.
    pub async fn stop_task(&mut self, item: &str) -> Result<(), DriverError> {
        let process = self.shared.chat.commands.lock().unwrap().process(item);
        let Some(process) = process else {
            return Err(DriverError::NotFound("the command is over".into()));
        };
        self.call(
            "thread/backgroundTerminals/terminate",
            json!({"threadId": self.thread_id, "processId": process}),
        )
        .await
        .map(|_| ())
    }

    async fn steer(&mut self, turn: &str, input: Value) -> Result<(), DriverError> {
        self.call(
            "turn/steer",
            json!({
                "threadId": self.thread_id,
                "expectedTurnId": turn,
                "input": input,
            }),
        )
        .await
        .map(|_| ())
    }

    /// Answer one of Codex's requests with the choice picked. Each kind of
    /// request has its own answer shape; the request as stored names the
    /// kind, and `answer_result` speaks that kind's words.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        // An async message has no RPC waiting for a result. Target the turn
        // that asked, never a new turn if it finished while the user typed.
        if request["method"] == ASYNC_QUESTION {
            let Some(text) = async_answer(choice, request)? else {
                return Ok(());
            };
            let turn = request["turnId"]
                .as_str()
                .ok_or_else(openremote_harness::question::invalid)?;
            let input = json!([{"type": "text", "text": text, "text_elements": []}]);
            return self.steer(turn, input).await;
        }
        // The reference is the request id as its own JSON: `7`, or `"7"`
        // where the app-server numbers its requests with strings.
        let id: Value = serde_json::from_str(harness_ref)
            .ok()
            .filter(|id: &Value| id.is_u64() || id.is_string())
            .ok_or_else(|| {
                DriverError::Protocol("codex request ids are numbers or strings".into())
            })?;
        let result = if request.get("method").and_then(Value::as_str)
            == Some("item/tool/requestUserInput")
        {
            structured_input_result(choice, request)?
                .unwrap_or_else(|| answer_result(choice, request))
        } else {
            answer_result(choice, request)
        };
        self.write(json!({"id": id, "result": result})).await
    }

    /// Kill the harness (its whole process tree on Windows), wait up to 5s
    /// for it to be reaped, and kill again if it was not. No polite signal
    /// goes first: nothing here sends one.
    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let child = self.shared.child.lock().await;
        kill_and_reap(child).await
    }

    // ---- plumbing ----

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, DriverError> {
        self.call_within(method, params, CALL_TIMEOUT).await
    }

    async fn call_within(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, DriverError> {
        let id = self.next_id;
        self.next_id += 1;
        call_shared(&self.shared, id, method, params, timeout).await
    }

    /// The turn's input in Codex's own items: the text as typed, plus a
    /// `skill` item for each `/name` that names one of Codex's skills and a
    /// `mention` item for each `@path` that names a file in the workspace.
    /// Codex runs skills and reads mentioned files through those items;
    /// the text alone would leave both to the model.
    async fn user_input(&mut self, text: &str) -> Value {
        let mut items = vec![json!({"type": "text", "text": text, "text_elements": []})];
        if self.shared.chatgpt_plan {
            return Value::Array(items);
        }
        let words = mention_words(text);
        if self.skills.is_none() && words.iter().any(|w| w.starts_with('/')) {
            let cwd = self.cwd.to_string_lossy().into_owned();
            let listed = self
                .call("skills/list", json!({"cwds": [cwd]}))
                .await
                .map(|r| skills_from(&r))
                .unwrap_or_default();
            self.skills = Some(listed.into_iter().map(|s| (s.0, s.2)).collect());
        }
        for word in words {
            if let Some(name) = word.strip_prefix('/') {
                if let Some((name, path)) = self
                    .skills
                    .iter()
                    .flatten()
                    .find(|(skill, _)| skill == name)
                {
                    items.push(json!({"type": "skill", "name": name, "path": path}));
                }
            } else if let Some(relative) = word.strip_prefix('@') {
                let path = self.cwd.join(relative);
                if path.exists() {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| relative.to_string());
                    items.push(json!({
                        "type": "mention",
                        "name": name,
                        "path": path.to_string_lossy(),
                    }));
                }
            }
        }
        Value::Array(items)
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<(), DriverError> {
        self.write(json!({"method": method, "params": params}))
            .await
    }

    async fn write(&mut self, value: Value) -> Result<(), DriverError> {
        write_frame(&self.shared, &value).await
    }
}

/// One call and its answer. `id` must be one no other call has.
pub(crate) async fn call_shared(
    shared: &Shared,
    id: u64,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, DriverError> {
    let (tx, rx) = oneshot::channel();
    shared.pending.register(id, tx);
    let call = json!({"id": id, "method": method, "params": params});
    if let Err(e) = write_frame(shared, &call).await {
        // The write failed: no response can ever arrive for this id,
        // so the waiter must not linger in the map.
        shared.pending.abandon(id);
        return Err(e);
    }
    shared
        .pending
        .await_response(id, rx, method, timeout, shared.managed_account)
        .await
}

/// One frame to the app-server, whole, under the stdin lock.
pub(crate) async fn write_frame(shared: &Shared, value: &Value) -> Result<(), DriverError> {
    let mut line = serde_json::to_string(value).expect("envelope serializes");
    line.push('\n');
    let mut stdin = shared.stdin.lock().await;
    stdin.write_all(line.as_bytes()).await?;
    stdin.flush().await?;
    Ok(())
}

/// A picture as Codex's own input item: a `localImage` it reads from disk
/// where the daemon kept one as a file, else an `image` carrying the bytes
/// as a data URL - the two picture forms its turn input takes.
fn image_item(image: &openremote_harness::Image) -> Value {
    match &image.path {
        Some(path) => json!({"type": "localImage", "path": path.to_string_lossy()}),
        None => json!({
            "type": "image",
            "url": format!("data:{};base64,{}", image.mime, image.data),
        }),
    }
}

/// An MCP tool call's name in the shape claude gives one
/// (`mcp__<server>__<tool>`), so a tool reads the same in every chat
/// whichever harness called it.
fn mcp_tool_name(item: &Value) -> String {
    let field = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
    format!("mcp__{}__{}", field("server"), field("tool"))
}

/// A finished MCP tool call as a tool result: the words and pictures of
/// its content, or its error's words. A call that failed, or answered
/// with MCP's own error flag, is an error.
fn mcp_tool_result(item: &Value) -> DriverEvent {
    let content = item
        .pointer("/result/content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let error = item
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(String::from);
    let flagged = item.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    let failed = item.get("status").and_then(Value::as_str) == Some("failed");
    let words = openremote_harness::anthropic_wire::content_text(content);
    DriverEvent::ToolResult {
        tool_use_id: item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        name: mcp_tool_name(item),
        text: match (&error, words.is_empty()) {
            (Some(error), true) => error.clone(),
            (Some(error), false) => format!("{words}\n{error}"),
            (None, _) => words,
        },
        is_error: failed || flagged || error.is_some(),
        images: openremote_harness::anthropic_wire::content_images(content),
        parent_call_id: None,
    }
}

/// The `/name` and `@path` words of a prompt: each at the start or after
/// whitespace; an `@"quoted path"` keeps its spaces.
pub fn mention_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let at_start = i == 0 || chars[i - 1].is_whitespace();
        if at_start && (chars[i] == '/' || chars[i] == '@') {
            let sigil = chars[i];
            let mut j = i + 1;
            let word: String = if sigil == '@' && chars.get(j) == Some(&'"') {
                j += 1;
                let start = j;
                while j < chars.len() && chars[j] != '"' {
                    j += 1;
                }
                let inner: String = chars[start..j].iter().collect();
                j += 1;
                inner
            } else {
                let start = j;
                while j < chars.len() && !chars[j].is_whitespace() {
                    j += 1;
                }
                chars[start..j].iter().collect()
            };
            if !word.is_empty() {
                words.push(format!("{sigil}{word}"));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    words
}

/// `skills/list`'s answer as (name, description, SKILL.md path), enabled
/// skills only.
fn skills_from(result: &Value) -> Vec<(String, Option<String>, String)> {
    let mut out = Vec::new();
    for entry in result
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for skill in entry
            .get("skills")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if skill.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let (Some(name), Some(path)) = (
                skill.get("name").and_then(Value::as_str),
                skill.get("path").and_then(Value::as_str),
            ) else {
                continue;
            };
            let description = skill
                .get("shortDescription")
                .and_then(Value::as_str)
                .or_else(|| skill.get("description").and_then(Value::as_str))
                .map(String::from);
            out.push((name.to_string(), description, path.to_string()));
        }
    }
    out
}

/// The skills a Codex chat in `cwd` can run, as commands: a short-lived
/// app-server, its handshake, and `skills/list` - no thread is started
/// and nothing is sent to a model. Codex runs a skill named in a prompt
/// as a `skill` input item, which the driver adds for each `/name`.
pub async fn commands(
    resolution: &Resolution,
    cwd: &std::path::Path,
) -> Result<openremote_harness::CommandCatalog, DriverError> {
    let params = json!({"cwds": [cwd.to_string_lossy()]});
    let limit = Duration::from_secs(30);
    let result = ask_once(resolution, None, cwd, "skills/list", params, limit).await?;
    Ok(openremote_harness::CommandCatalog {
        commands: skills_from(&result)
            .into_iter()
            .map(
                |(name, description, _)| openremote_harness::CommandDescriptor {
                    name,
                    description,
                    argument_hint: None,
                    aliases: Vec::new(),
                },
            )
            .collect(),
        agents: Vec::new(),
    })
}

/// Whether Codex has the sign-in it needs, in the app-server's words. `codex
/// login status` only says whether an OpenAI login is saved, and that is a no
/// for a Codex whose config sends it to another provider. `None` is that one:
/// nobody is signed in, and nobody has to be.
pub async fn signed_in(resolution: &Resolution) -> Result<Option<bool>, DriverError> {
    let limit = Duration::from_secs(10);
    let cwd = std::env::temp_dir();
    let params = json!({"refreshToken": false});
    let answer = ask_once(resolution, None, &cwd, "account/read", params, limit).await?;
    Ok(sign_in_from(&answer))
}

/// Has Codex renew the login it keeps in `home` (its own folder when none),
/// and answers whether that login is over. Codex saves the renewed login
/// itself. An error is a Codex that could not tell: no connection, or no
/// answer in time.
pub async fn sign_in_is_over(
    resolution: &Resolution,
    home: Option<&std::path::Path>,
) -> Result<bool, DriverError> {
    let limit = Duration::from_secs(30);
    let cwd = std::env::temp_dir();
    let params = json!({"refreshToken": true});
    match ask_once(resolution, home, &cwd, "account/read", params, limit).await {
        Ok(answer) => Ok(login_gone_from(&answer)),
        Err(DriverError::Harness(said)) if asks_to_sign_in_again(&said) => Ok(true),
        Err(error) => Err(error),
    }
}

/// Codex dropped the login it was asked to renew, and needs one. It keeps a
/// login it only could not reach the service about.
fn login_gone_from(answer: &Value) -> bool {
    answer.get("account").is_some_and(Value::is_null)
        && answer.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(true)
}

fn sign_in_from(answer: &Value) -> Option<bool> {
    if answer
        .get("account")
        .is_some_and(|account| !account.is_null())
    {
        return Some(true);
    }
    let not_needed = answer.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(false);
    (!not_needed).then_some(false)
}

/// One question to a short-lived app-server: its handshake, `method`, and the
/// result.
async fn ask_once(
    resolution: &Resolution,
    account_home: Option<&std::path::Path>,
    cwd: &std::path::Path,
    method: &str,
    params: Value,
    limit: Duration,
) -> Result<Value, DriverError> {
    use tokio::io::AsyncBufReadExt;
    let (program, mut argv): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("codex CLI not found".to_string()));
        }
    };
    argv.extend(["app-server".into(), "--listen".into(), "stdio://".into()]);
    let mut command = app_command(&program);
    command
        .args(&argv)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(home) = account_home {
        crate::configure_managed_account(&mut command, home);
    }
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("codex {method}: {e}")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    let exchange = async {
        let frames = [
            json!({"id": 1, "method": "initialize", "params": {
                "clientInfo": {"name": "openremote", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true}
            }}),
            json!({"method": "initialized", "params": {}}),
            json!({"id": 2, "method": method, "params": params}),
        ];
        for frame in frames {
            let mut line = serde_json::to_string(&frame).expect("frame serializes");
            line.push('\n');
            stdin.write_all(line.as_bytes()).await?;
        }
        stdin.flush().await?;
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await? {
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if frame.get("id").and_then(Value::as_u64) == Some(2) {
                return Ok::<_, std::io::Error>(Some(frame));
            }
        }
        Ok(None)
    };
    let answer = tokio::time::timeout(limit, exchange).await;
    kill_tree(&mut child).await;
    let frame = match answer {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) => {
            return Err(DriverError::Protocol(format!(
                "codex closed before {method}"
            )));
        }
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => return Err(DriverError::Protocol(format!("codex {method} timed out"))),
    };
    if let Some(error) = frame.get("error") {
        return Err(DriverError::Harness(format!(
            "codex rejected {method}: {error}"
        )));
    }
    Ok(frame.get("result").cloned().unwrap_or(Value::Null))
}

async fn kill_and_reap(
    mut child: tokio::sync::MutexGuard<'_, Child>,
) -> Result<Option<i32>, DriverError> {
    kill_tree(&mut child).await;
    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => Ok(status.code()),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => {
            kill_tree(&mut child).await;
            let status = child.wait().await?;
            Ok(status.code())
        }
    }
}

/// Race one handshake call against the death of the CLI process (harness
/// audit F13). Holding the child lock for the race is safe here: nothing
/// else takes it until spawn returns. When the call wins, the wait is
/// simply dropped; when the process dies first, the exit status it
/// already holds becomes the failure, in the first second instead of
/// after the call timeout.
async fn race_child_death<T>(
    shared: &Arc<Shared>,
    step: &str,
    call: impl Future<Output = Result<T, DriverError>>,
) -> Result<T, DriverError> {
    let mut child = shared.child.lock().await;
    tokio::select! {
        result = call => result,
        waited = child.wait() => Err(DriverError::Protocol(match waited {
            Ok(status) => format!("codex exited during {step} ({status})"),
            Err(e) => format!("codex exited during {step} (exit unreadable: {e})"),
        })),
    }
}

/// The CLI's dying words: the last stderr lines queued around the
/// process's exit. Best effort with a short grace, since the stderr
/// reader may still be draining when the failure is decided.
async fn stderr_tail(rx: &mut mpsc::Receiver<DriverEvent>) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let mut lines: Vec<String> = Vec::new();
    while tokio::time::Instant::now() < deadline {
        match rx.try_recv() {
            Ok(DriverEvent::Stderr { line }) => {
                lines.push(quotable(&line));
                if lines.len() > 4 {
                    lines.remove(0);
                }
            }
            Ok(_) => {}
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    lines.join("; ")
}

/// A stderr line fit to quote in a failure: plain text, and short enough
/// that a verbose log line does not bury the reason it is spliced onto.
fn quotable(line: &str) -> String {
    const MAX_CHARS: usize = 300;
    let plain = openremote_harness::without_ansi(line);
    if plain.chars().count() <= MAX_CHARS {
        return plain;
    }
    let mut cut: String = plain.chars().take(MAX_CHARS).collect();
    cut.push_str(" ...");
    cut
}

/// Splice the CLI's dying words onto a handshake failure so a broken
/// install explains itself.
fn splice_tail(error: DriverError, tail: &str) -> DriverError {
    if tail.is_empty() {
        return error;
    }
    let message = match error {
        DriverError::Protocol(message) => message,
        limited @ DriverError::Limited(_) => return limited,
        other => other.to_string(),
    };
    DriverError::Protocol(format!("{message}; {tail}"))
}

/// A child that outlived a failed handshake must not outlive the session
/// that never was: kill and reap, best effort, leaving the original
/// failure in place.
async fn discard_child(shared: &Arc<Shared>) {
    let mut child = shared.child.lock().await;
    kill_tree(&mut child).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}

/// Codex's own decision words, in the schema's order.
fn approval_spec(tool: &str, summary: Option<String>) -> DecisionSpec {
    DecisionSpec {
        kind: DecisionKind::Approval,
        options: vec![
            DecisionOption {
                id: "accept".into(),
                label: "Accept".into(),
            },
            DecisionOption {
                id: "acceptForSession".into(),
                label: "Accept for session".into(),
            },
            DecisionOption {
                id: "decline".into(),
                label: "Decline".into(),
            },
            DecisionOption {
                id: "cancel".into(),
                label: "Cancel".into(),
            },
        ],
        tool_name: Some(tool.to_string()),
        summary,
        interrupts_turn: vec!["cancel".to_string()],
    }
}

/// An approval with only the choices that mean something for it: each is
/// a decision word and the label it wears. None of them ends the turn.
fn choice_spec(tool: &str, summary: Option<String>, choices: &[(&str, &str)]) -> DecisionSpec {
    DecisionSpec {
        kind: DecisionKind::Approval,
        options: choices
            .iter()
            .map(|(id, label)| DecisionOption {
                id: (*id).into(),
                label: (*label).into(),
            })
            .collect(),
        tool_name: Some(tool.to_string()),
        summary,
        interrupts_turn: Vec::new(),
    }
}

/// The thread call a spawn makes: `thread/start`, or `thread/resume` on the
/// chat's own thread - with the same params, the chat's folder as `cwd`
/// among them, so a chat that moved to another project resumes its thread
/// working in the new folder.
fn thread_request(opts: &SpawnOptions) -> (&'static str, Value, String) {
    let mut params = thread_params(opts);
    match &opts.resume {
        // The copy gets an id of its own, which the answer names.
        Some(source) if opts.fork => {
            params["threadId"] = json!(source);
            params["excludeTurns"] = json!(true);
            ("thread/fork", params, String::new())
        }
        Some(resume) => {
            params["threadId"] = json!(resume);
            params["excludeTurns"] = json!(true);
            ("thread/resume", params, resume.clone())
        }
        None => ("thread/start", params, String::new()),
    }
}

/// A sandbox controls writes, not the task Codex thinks it was given.
/// The composer's Plan toggle sends `plan+<policy>`. Bare `plan` is also used
/// for read-only jobs (Look Around, Memory Upkeep) that want an answer.
fn collaboration_settings(opts: &SpawnOptions, thread: &Value) -> Option<Value> {
    if opts.codex_plan_token.is_some() {
        return None;
    }
    let planning = opts
        .permission_mode
        .as_deref()
        .and_then(openremote_core::model::plan_base)
        .is_some();
    // A resumed thread can remember Plan after the user unchecked it.
    let was_planning = thread["collaborationMode"]["mode"] == "plan";
    if planning == was_planning {
        return None;
    }
    // A collaboration mode overrides model and effort. Keep the effective
    // settings and ask for Codex's own instructions for the selected mode.
    Some(json!({
        "threadId": thread["thread"]["id"],
        "collaborationMode": {
            "mode": if planning { "plan" } else { "default" },
            "settings": {
                "model": thread["model"],
                "reasoning_effort": thread["reasoningEffort"].as_str().or(opts.effort.as_deref()),
                "developer_instructions": null
            }
        }
    }))
}

/// Translate OpenRemote's canonical permission mode into Codex's app-server
/// `(approvalPolicy, sandbox, approvalsReviewer)` fields. Legacy raw Codex
/// approval words (`untrusted`, `on-failure`, `on-request`, `never`) pass
/// through unchanged in `workspace-write` so existing sessions keep their exact
/// behavior.
fn codex_permission_params(mode: Option<&str>) -> (&str, &str, Option<&str>) {
    match mode {
        None => (DEFAULT_APPROVAL_POLICY, DEFAULT_SANDBOX, None),
        Some("manual") => ("untrusted", DEFAULT_SANDBOX, None),
        Some("accept_edits") => ("on-request", DEFAULT_SANDBOX, None),
        Some("plan+bypass_permissions") => ("never", "read-only", None),
        Some("plan+auto") => ("on-request", "read-only", Some("auto_review")),
        Some("plan" | "plan+manual" | "plan+accept_edits") => ("on-request", "read-only", None),
        Some("auto") => ("on-request", DEFAULT_SANDBOX, Some("auto_review")),
        Some("bypass_permissions") => ("never", "danger-full-access", None),
        Some(other) => (other, DEFAULT_SANDBOX, None),
    }
}

/// Whether a chat's permission mode has every tool ask first: the modes where
/// nothing changes without a yes.
fn asks_before_every_tool(mode: Option<&str>) -> bool {
    // MCP servers run outside the sandbox. Only explicitly approved read
    // tools may skip the prompt, even during unattended research.
    matches!(mode, Some("manual" | "plan" | "untrusted"))
        || mode.and_then(openremote_core::model::plan_base).is_some()
}

/// The MCP servers of the user's own Codex config that decide for themselves
/// when a tool asks: every server `config/read` lists, less the ones this chat
/// starts and the ones whose config already says how their tools ask.
fn servers_left_to_codex(config_read: &Value, opts: &SpawnOptions) -> Vec<String> {
    let Some(servers) = config_read
        .pointer("/config/mcp_servers")
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    servers
        .iter()
        .filter(|(id, server)| {
            // The id becomes one segment of a dotted keyPath.
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && !opts.mcp_servers.iter().any(|s| &s.id == *id)
                && server
                    .get("default_tools_approval_mode")
                    .is_none_or(Value::is_null)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// Has every tool of these servers ask before it runs, through Codex's own
/// per-server `default_tools_approval_mode`. Left alone, Codex skips the ask
/// for a tool whose server calls it read-only, whatever the tool does. A
/// tool the user's config approves by name keeps that answer.
fn ask_before_tools_of(params: &mut Value, servers: &[String]) {
    for server in servers {
        params["config"][format!("mcp_servers.{server}.default_tools_approval_mode")] =
            json!("prompt");
    }
}

/// The `thread/start` (and `thread/resume`) params. Fast mode rides
/// Codex's own service-tier word on the thread - `serviceTier: "fast"`
/// (v0.110.0+; a model that doesn't advertise the tier drops it with a
/// warning, so it is safe to always pass when asked).
fn thread_params(opts: &SpawnOptions) -> Value {
    if opts.codex_plan_token.is_some() {
        let mut params = json!({
            "cwd": opts.account_home(),
            "modelProvider": chatgpt_plan::PROVIDER,
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "ephemeral": false,
        });
        if let Some(model) = &opts.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &opts.effort {
            params["config"]["model_reasoning_effort"] = json!(effort);
        }
        return params;
    }
    let (approval_policy, sandbox, approvals_reviewer) =
        codex_permission_params(opts.permission_mode.as_deref());
    let mut params = json!({
        "cwd": opts.cwd,
        "approvalPolicy": approval_policy,
        "sandbox": sandbox,
        "ephemeral": false,
    });
    if opts.endpoint.is_some() {
        params["modelProvider"] = json!(openremote_harness::connection::PROVIDER);
    }
    if let Some(reviewer) = approvals_reviewer {
        params["approvalsReviewer"] = json!(reviewer);
    }
    if let Some(model) = &opts.model {
        params["model"] = json!(model);
    }
    if opts.fast {
        params["serviceTier"] = json!("fast");
    }
    // Codex's own wire for start-time settings: the config-override map,
    // dotted keyPaths (config.toml keys).
    let mut config = json!({});
    // `mcp_servers.<id>.command` / `.args` (verified against the real
    // app-server: the injected server shows up connected on the thread).
    for server in &opts.mcp_servers {
        config[format!("mcp_servers.{}.command", server.id)] = json!(server.command);
        config[format!("mcp_servers.{}.args", server.id)] = json!(server.args);
        if server.id == OWN_MCP_SERVER {
            config[format!("mcp_servers.{}.tool_timeout_sec", server.id)] =
                json!(OWN_TOOL_TIMEOUT_SECS);
        }
    }
    // Tools that run without asking (OpenRemote's tools that only read):
    // codex's per-tool `approval_mode`, on the servers this chat starts.
    for name in &opts.allowed_tools {
        let Some((server, tool)) = name
            .strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__"))
        else {
            continue;
        };
        if opts.mcp_servers.iter().any(|s| s.id == server) {
            config[format!("mcp_servers.{server}.tools.{tool}.approval_mode")] = json!("approve");
        }
    }
    // The chat's effort, on every start and resume.
    if let Some(effort) = &opts.effort {
        config["model_reasoning_effort"] = json!(effort);
    }
    if config.as_object().is_some_and(|c| !c.is_empty()) {
        params["config"] = config;
    }
    if opts.folder_limit.is_some() {
        crate::folder_limit::limit_thread(&mut params, opts);
    }
    params
}

fn coarse_outcome(status: &str) -> TurnOutcome {
    match status {
        "completed" => TurnOutcome::Completed,
        "interrupted" => TurnOutcome::Interrupted,
        _ => TurnOutcome::Failed,
    }
}

async fn read_stdout(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStdout>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
    plan_token: Option<openremote_core::EndpointSecret>,
) {
    loop {
        // Bounded, lossy reads: an over-long line is
        // dropped and invalid UTF-8 decodes lossily, never a fatal break.
        let line = match reader.next_line().await {
            Ok(None) => break,
            Ok(Some(line)) => line,
            Err(e) => {
                let _ = tx
                    .send(DriverEvent::Stderr {
                        line: format!("stdout read error: {e}"),
                    })
                    .await;
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let line = plan_token
            .as_ref()
            .filter(|token| line.contains(token.expose_secret()))
            .map(|token| line.replace(token.expose_secret(), "[redacted]"))
            .unwrap_or(line);
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let has_method = frame.get("method").is_some();
        let id = frame.get("id").and_then(Value::as_u64);
        // A request id is a number or a string; the app-server uses numbers
        // today, but a request whose id is a string is still a request.
        let request_id = frame
            .get("id")
            .filter(|id| id.is_u64() || id.is_string())
            .cloned();

        if let (true, Some(request_id)) = (has_method, request_id) {
            // A server→client request: approvals land here.
            let method = frame["method"].as_str().unwrap_or_default().to_string();
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            let request = if shared.titles.has(&params) {
                Incoming::Refuse {
                    code: CANNOT_ANSWER,
                    message: "A title needs no tools".into(),
                }
            } else if shared.chatgpt_plan {
                Incoming::Refuse {
                    code: CANNOT_ANSWER,
                    message: "Tools are unavailable in the Codex ChatGPT plan preview".into(),
                }
            } else if shared.folder_limited && leaves_the_folder(&method) {
                Incoming::Refuse {
                    code: CANNOT_ANSWER,
                    message: "This bot is limited to its folder".into(),
                }
            } else {
                server_request(&method, &params, &request_id)
            };
            match from_subagent(&shared.chat, &params, request) {
                Incoming::Ask(event) => {
                    if tx.send(event).await.is_err() {
                        return;
                    }
                }
                // Nobody here can answer it. Say so now: a request left
                // unanswered holds the turn open for as long as the
                // process lives.
                Incoming::Refuse { code, message } => {
                    let refusal = json!({
                        "id": request_id,
                        "error": {"code": code, "message": message},
                    });
                    // A dead stdin ends the stdout read on its own.
                    let _ = write_frame(&shared, &refusal).await;
                }
            }
        } else if has_method {
            let method = frame["method"].as_str().unwrap_or_default().to_string();
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            if shared.titles.read(&method, &params) {
                continue;
            }
            for report in task_reports(&method, &params, &shared.chat) {
                if tx.send(DriverEvent::Task(report)).await.is_err() {
                    return;
                }
            }
            if let Some(event) =
                notification(&method, &params, &shared.chat, shared.managed_account)
            {
                let ended = matches!(event, DriverEvent::TurnCompleted { .. });
                if tx.send(event).await.is_err() {
                    return;
                }
                if ended
                    && shared.codex_sign_in
                    && sign_in_ended(&params)
                    && tx.send(DriverEvent::SignedOut).await.is_err()
                {
                    return;
                }
            }
        } else if let Some(id) = id {
            // A response to one of our calls. Host ids live far above the
            // server's own request ids, so a frame carrying a server id
            // finds no waiter and drops instead of waking the wrong call.
            shared.pending.deliver(id, frame);
        }
    }
    let _ = tx.send(DriverEvent::StdoutClosed).await;
}

/// The requests whose yes runs a command or an edit outside the sandbox. A
/// limited chat's Codex is told not to make them, and gets no yes if it does.
fn leaves_the_folder(method: &str) -> bool {
    method.ends_with("/requestApproval")
        || matches!(method, "execCommandApproval" | "applyPatchApproval")
}

/// What Codex asks of the host, by the reader's reckoning.
enum Incoming {
    /// A person decides. It rides out as a decision and is answered later
    /// through `answer`.
    Ask(DriverEvent),
    /// Nobody here can serve it, and a request left unanswered holds the
    /// turn open: it is refused on the spot with a JSON-RPC error.
    Refuse { code: i64, message: String },
}

/// JSON-RPC's "method not found".
const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC's server-defined error range, for "cannot be answered here".
const CANNOT_ANSWER: i64 = -32000;

/// The server→client requests Codex makes, by the names the app-server
/// speaks (checked against `codex app-server generate-json-schema`, 0.162):
/// - `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`
///   and `item/permissions/requestApproval` - a command, a file change, and
///   a grant of more sandbox, each asking before it runs;
/// - `mcpServer/elicitation/request` - how an MCP tool call asks before it
///   runs (the browser's tools and the team tools are those), and how an
///   MCP server asks for anything else;
/// - `item/tool/requestUserInput` - Codex's own question to the user;
/// - `execCommandApproval` and `applyPatchApproval` - the first protocol's
///   spellings, and `commandExecution/requestApproval` and
///   `applyPatch/requestApproval`, the bare names older builds used.
///
/// Each decision keeps Codex's own params, plus the wire `method` its answer
/// needs and the `tool_name` and `input` the console reads off any approval.
fn server_request(method: &str, params: &Value, id: &Value) -> Incoming {
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(String::from)
    };
    match method {
        "item/commandExecution/requestApproval" | "commandExecution/requestApproval" => {
            let command = text("command");
            // The reason leads the terminal tile as its caption, the way a
            // command's description does for claude.
            let input = input_of([
                ("command", command.clone().map(Value::from)),
                ("description", text("reason").map(Value::from)),
            ]);
            ask(
                id,
                approval_spec("commandExecution", command),
                stored(method, params, "commandExecution", input),
            )
        }
        "item/fileChange/requestApproval" | "applyPatch/requestApproval" => {
            let input = input_of([
                ("reason", text("reason").map(Value::from)),
                ("grantRoot", text("grantRoot").map(Value::from)),
            ]);
            ask(
                id,
                approval_spec("fileChange", text("reason")),
                stored(method, params, "fileChange", input),
            )
        }
        "item/permissions/requestApproval" => {
            let input = input_of([
                ("reason", text("reason").map(Value::from)),
                (
                    "permissions",
                    params.get("permissions").filter(|p| !p.is_null()).cloned(),
                ),
            ]);
            ask(
                id,
                choice_spec(
                    "permissions",
                    text("reason"),
                    &[
                        ("accept", "Accept"),
                        ("acceptForSession", "Accept for session"),
                        ("decline", "Decline"),
                    ],
                ),
                stored(method, params, "permissions", input),
            )
        }
        // The first protocol: a command as an argv, a patch as a map of
        // paths. Answered in its own review words.
        "execCommandApproval" => {
            let command = params
                .get("command")
                .and_then(Value::as_array)
                .map(|argv| {
                    argv.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|c| !c.is_empty());
            let input = input_of([
                ("command", command.clone().map(Value::from)),
                ("description", text("reason").map(Value::from)),
            ]);
            ask(
                id,
                approval_spec("commandExecution", command),
                stored(method, params, "commandExecution", input),
            )
        }
        "applyPatchApproval" => {
            let files = params
                .get("fileChanges")
                .and_then(Value::as_object)
                .map(|changes| changes.keys().cloned().collect::<Vec<_>>());
            let input = input_of([
                ("files", files.map(Value::from)),
                ("reason", text("reason").map(Value::from)),
            ]);
            ask(
                id,
                approval_spec("fileChange", text("reason")),
                stored(method, params, "fileChange", input),
            )
        }
        "mcpServer/elicitation/request" => elicitation(id, method, params),
        "item/tool/requestUserInput" => user_input(id, method, params),
        other => Incoming::Refuse {
            code: METHOD_NOT_FOUND,
            message: format!("OpenRemote does not serve {other}"),
        },
    }
}

/// An MCP server's ask. Codex asks before an MCP tool runs this way (its
/// `_meta` says `codex_approval_kind`, names the tool's arguments, and lists
/// how long a yes may last), so the tool shows as the card claude's tool
/// approvals have: `mcp__<server>__<tool>` and its arguments. Anything else
/// an MCP server asks is a form or a link, and the console cannot fill one
/// in or open one for it: it shows the message and offers a no.
fn elicitation(id: &Value, method: &str, params: &Value) -> Incoming {
    let server = params
        .get("serverName")
        .and_then(Value::as_str)
        .unwrap_or("an MCP server");
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let meta = params.get("_meta").filter(|m| m.is_object());
    if let Some(meta) = meta.filter(|m| m.get("codex_approval_kind").is_some()) {
        // The tool as the message names it ("... to run tool \"name\"?");
        // its display title is the fallback.
        let tool = message
            .split_once(" to run tool \"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(name, _)| name.to_string())
            .or_else(|| {
                meta.get("tool_title")
                    .and_then(Value::as_str)
                    .map(String::from)
            })
            .unwrap_or_else(|| "tool".into());
        let tool_name = format!("mcp__{server}__{tool}");
        // `persist` is a word or a list of words: "session" and "always".
        // Only the session one is offered here - "always" would write a
        // standing grant into Codex's own config from a click in a chat.
        let remembers = match meta.get("persist") {
            Some(Value::String(word)) => word == "session",
            Some(Value::Array(words)) => words.iter().any(|w| w.as_str() == Some("session")),
            _ => false,
        };
        let mut choices = vec![("accept", "Allow")];
        if remembers {
            choices.push(("acceptForSession", "Allow for this session"));
        }
        choices.push(("decline", "Decline"));
        let input = meta.get("tool_params").filter(|p| !p.is_null()).cloned();
        return ask(
            id,
            choice_spec(&tool_name, Some(message.to_string()), &choices),
            stored(method, params, &tool_name, input.unwrap_or(Value::Null)),
        );
    }
    let confirm_only = params.get("mode").and_then(Value::as_str) == Some("form")
        && params
            .pointer("/requestedSchema/properties")
            .and_then(Value::as_object)
            .is_none_or(|fields| fields.is_empty());
    let mut choices = Vec::new();
    if confirm_only {
        choices.push(("accept", "Continue"));
    }
    choices.push(("decline", "Decline"));
    let input = input_of([
        ("message", Some(Value::from(message))),
        ("url", params.get("url").filter(|u| u.is_string()).cloned()),
    ]);
    let tool_name = format!("{server} asks");
    ask(
        id,
        choice_spec(&tool_name, Some(message.to_string()), &choices),
        stored(method, params, &tool_name, input),
    )
}

/// Async questions arrive as completed messages. Normalize their titles and
/// string choices for the same question controls as a server request.
fn async_question(params: &Value, item: &Value) -> Option<DriverEvent> {
    #[derive(serde::Deserialize)]
    struct Question {
        title: String,
        options: Option<Vec<String>>,
    }

    if item["type"] != "agentMessage" || item["delivery"] != "async" {
        return None;
    }
    let turn = params["turnId"].as_str().filter(|id| !id.is_empty())?;
    let id = item["id"].as_str().filter(|id| !id.is_empty())?;
    let fields: Vec<Question> = serde_json::from_value(item["questions"].clone()).ok()?;
    let mut questions = Vec::new();
    for (index, field) in fields.into_iter().enumerate() {
        if field.title.trim().is_empty() {
            return None;
        }
        let options: Vec<_> = field
            .options
            .unwrap_or_default()
            .into_iter()
            .filter(|label| !label.trim().is_empty())
            .map(|label| json!({"label": label}))
            .collect();
        questions.push(json!({
            "id": index.to_string(), "question": field.title, "options": options, "isOther": true
        }));
    }
    let request = json!({"turnId": turn, "isBlocking": false, "questions": questions});
    match user_input(&json!(format!("async:{id}")), ASYNC_QUESTION, &request) {
        Incoming::Ask(event) => Some(event),
        Incoming::Refuse { .. } => None,
    }
}

/// Skipping dismisses the local controls. A reply is plain user text, not
/// the user_note encoding used by blocking tool calls.
fn async_answer(choice: &str, request: &Value) -> Result<Option<String>, DriverError> {
    use openremote_harness::question::{Response, decode, invalid};
    let answers = match decode(choice)? {
        Some(Response::Skip { .. }) => return Ok(None),
        Some(Response::Answers { answers }) => answers,
        None if !choice.trim().is_empty() => vec![vec![choice.to_owned()]],
        _ => return Err(invalid()),
    };
    let questions = request["questions"].as_array().ok_or_else(invalid)?;
    if answers.len() != questions.len() {
        return Err(invalid());
    }
    let mut lines = Vec::new();
    for (question, group) in questions.iter().zip(answers) {
        let [answer] = group.as_slice() else {
            return Err(invalid());
        };
        let title = question["question"].as_str().ok_or_else(invalid)?;
        lines.push(format!("Answer to {title:?}: {answer}"));
    }
    Ok(Some(lines.join("\n")))
}

/// Secret input must not enter the persisted decision or transcript.
fn user_input(id: &Value, method: &str, params: &Value) -> Incoming {
    let refusal = || Incoming::Refuse {
        code: CANNOT_ANSWER,
        message: "OpenRemote cannot show a secret or malformed question; the user was not asked"
            .into(),
    };
    let Some(questions) = params
        .get("questions")
        .and_then(Value::as_array)
        .filter(|q| !q.is_empty())
    else {
        return refusal();
    };
    let mut seen = std::collections::HashSet::new();
    for question in questions {
        if question.get("isSecret").and_then(Value::as_bool) == Some(true)
            || !question
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty() && seen.insert(id))
        {
            return refusal();
        }
    }
    let first = &questions[0];
    let asked = first
        .get("question")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let options = first
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| o.get("label").and_then(Value::as_str))
        .map(|label| DecisionOption {
            id: label.into(),
            label: label.into(),
        })
        .collect();
    let tool = if method == ASYNC_QUESTION {
        ASYNC_QUESTION
    } else {
        "request_user_input"
    };
    let mut request = stored(method, params, tool, json!({"questions": questions}));
    request["openremote_question_v1"] = json!(true);
    if params["isBlocking"] == false {
        request["openremote_nonblocking_question"] = json!(true);
    }
    ask(
        id,
        DecisionSpec {
            kind: DecisionKind::Question,
            options,
            tool_name: Some(tool.into()),
            summary: Some(asked.into()),
            interrupts_turn: Vec::new(),
        },
        request,
    )
}

fn structured_input_result(choice: &str, request: &Value) -> Result<Option<Value>, DriverError> {
    use openremote_harness::question::{Response, decode, invalid};
    let Some(response) = decode(choice)? else {
        return Ok(None);
    };
    let answers = match response {
        Response::Answers { answers } => answers,
        Response::Skip { .. } => return Ok(Some(json!({"answers": {}}))),
        Response::Text { .. } => return Err(invalid()),
    };
    let questions = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if answers.len() != questions.len() {
        return Err(invalid());
    }
    let mut mapped = serde_json::Map::new();
    for (question, mut group) in questions.iter().zip(answers) {
        let id = question
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        if group.len() != 1 {
            return Err(invalid());
        }
        let selected = group.remove(0);
        let options = question.get("options").and_then(Value::as_array);
        let offered = options.is_some_and(|opts| {
            opts.iter().any(|option| {
                option.get("label").and_then(Value::as_str) == Some(selected.as_str())
            })
        });
        let answer = if offered {
            selected
        } else if options.is_none_or(Vec::is_empty) || question["isOther"] == true {
            // Codex uses a user note to distinguish free text from an offered label.
            format!("user_note: {selected}")
        } else {
            return Err(invalid());
        };
        mapped.insert(id.to_string(), json!({"answers": [answer]}));
    }
    Ok(Some(json!({"answers": mapped})))
}

/// A request that a person answers: the decision as the supervisor takes it.
fn ask(id: &Value, spec: DecisionSpec, request: Value) -> Incoming {
    Incoming::Ask(DriverEvent::ApprovalRequested {
        approval: ApprovalRequest {
            // The id as its own JSON, so `answer` can send back exactly it.
            harness_ref: id.to_string(),
            spec,
            request,
        },
    })
}

/// Marks a request another thread than the chat's own made. A subagent can
/// outlive the turn that started it, and its request with it.
fn from_subagent(chat: &ChatState, params: &Value, mut incoming: Incoming) -> Incoming {
    if let Incoming::Ask(DriverEvent::ApprovalRequested { approval }) = &mut incoming {
        if chat.threads.lock().unwrap().other(params).is_some() {
            approval.request["openremote_from_subagent"] = json!(true);
        }
    }
    incoming
}

/// The request as the decision keeps it: Codex's params as they came, plus
/// the wire name its answer needs and what the console reads off an
/// approval (`tool_name`, `input`).
fn stored(method: &str, params: &Value, tool_name: &str, input: Value) -> Value {
    let mut request = params.as_object().cloned().unwrap_or_default();
    request.insert("method".into(), json!(method));
    request.insert("tool_name".into(), json!(tool_name));
    request.insert("input".into(), input);
    Value::Object(request)
}

/// An approval's input: the facts that are there, or nothing at all (the
/// console shows no body for no input).
fn input_of<const N: usize>(facts: [(&str, Option<Value>); N]) -> Value {
    let facts: serde_json::Map<String, Value> = facts
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_string(), value?)))
        .collect();
    if facts.is_empty() {
        Value::Null
    } else {
        Value::Object(facts)
    }
}

/// What to send back for a choice, in the words of the request's own kind.
/// A request stored without its `method` is answered as the first
/// approvals were: a bare decision word.
fn answer_result(choice: &str, request: &Value) -> Value {
    match request.get("method").and_then(Value::as_str) {
        Some("mcpServer/elicitation/request") => match choice {
            "accept" => json!({"action": "accept"}),
            // Codex's own spelling of "remember this for the session".
            "acceptForSession" => json!({"action": "accept", "_meta": {"persist": "session"}}),
            "cancel" => json!({"action": "cancel"}),
            _ => json!({"action": "decline"}),
        },
        Some("item/permissions/requestApproval") => {
            let granted = matches!(choice, "accept" | "acceptForSession");
            json!({
                // Granting is the whole of what was asked for; declining
                // grants nothing.
                "permissions": if granted {
                    request.get("permissions").cloned().unwrap_or_else(|| json!({}))
                } else {
                    json!({})
                },
                "scope": if choice == "acceptForSession" { "session" } else { "turn" },
            })
        }
        Some("item/tool/requestUserInput") => {
            let question = request
                .pointer("/questions/0/id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            json!({"answers": {question: {"answers": [choice]}}})
        }
        Some("execCommandApproval" | "applyPatchApproval") => {
            let decision = match choice {
                "accept" => json!("approved"),
                "acceptForSession" => json!("approved_for_session"),
                "cancel" => json!("abort"),
                _ => json!({"denied": {"rejection": "Declined from RMA"}}),
            };
            json!({"decision": decision})
        }
        _ => json!({"decision": choice}),
    }
}

/// Native subagents have no separate RMA chat. Show the agent itself, not
/// another background task for each of the commands it runs.
fn task_reports(
    method: &str,
    params: &Value,
    chat: &ChatState,
) -> Vec<openremote_harness::tasks::TaskReport> {
    if method == "item/completed" {
        if let Some(report) = crate::tasks::subagent_activity(&params["item"]) {
            return vec![report];
        }
    }
    if let Some(thread) = chat.threads.lock().unwrap().other(params) {
        return crate::tasks::child_reports(thread, method, params);
    }
    chat.commands.lock().unwrap().read(method, params)
}

/// Notifications → driver events, from every thread on the connection.
///
/// A subagent runs on a thread of its own. Its tool calls show in the chat,
/// under the call that started it, and a request of its that closed is
/// closed here too. Its turns, words, token counts and compactions are not
/// the chat's: its turn end would close the chat's turn while that still runs.
fn notification(
    method: &str,
    params: &Value,
    chat: &ChatState,
    managed_account: bool,
) -> Option<DriverEvent> {
    let item = params.get("item");
    let mut parent = None;
    {
        let mut threads = chat.threads.lock().unwrap();
        if let Some(item) = item {
            threads.learn(item);
        }
        if let Some(thread) = threads.other(params) {
            if method != "serverRequest/resolved" && !item.is_some_and(is_tool_item) {
                return None;
            }
            parent = threads.started_by.get(thread).cloned();
        }
    }
    let mut event = chat_event(method, params, chat, managed_account)?;
    if let DriverEvent::ToolStarted { parent_call_id, .. }
    | DriverEvent::ToolResult { parent_call_id, .. } = &mut event
    {
        *parent_call_id = parent;
    }
    Some(event)
}

/// The items that show as tool cards.
fn is_tool_item(item: &Value) -> bool {
    matches!(
        item.get("type").and_then(Value::as_str),
        Some(
            "commandExecution"
                | "fileChange"
                | "mcpToolCall"
                | "collabAgentToolCall"
                | "subAgentActivity"
        )
    )
}

/// Whether the turn failed because the login Codex keeps is over.
fn sign_in_ended(turn_completed: &Value) -> bool {
    turn_completed
        .pointer("/turn/error/message")
        .and_then(Value::as_str)
        .is_some_and(asks_to_sign_in_again)
}

/// Codex says "sign in again" only of a login it could not renew: one that
/// was revoked, spent or has expired. A refused request alone can also be
/// the network's or another provider's doing, and counts for nothing here.
fn asks_to_sign_in_again(message: &str) -> bool {
    message.to_ascii_lowercase().contains("sign in again")
}

/// One notification as an event of the chat. Also tracks the active turn
/// for interrupt/steer.
fn chat_event(
    method: &str,
    params: &Value,
    chat: &ChatState,
    managed_account: bool,
) -> Option<DriverEvent> {
    if let Some(event) = params
        .get("item")
        .and_then(|item| file_change_notification(method, item))
    {
        return Some(event);
    }
    match method {
        "thread/name/updated" => {
            let title = params.get("threadName").and_then(Value::as_str)?;
            Some(DriverEvent::TitleReported {
                title: title.to_string(),
            })
        }
        "serverRequest/resolved" => {
            let id = params.get("requestId")?;
            (id.is_number() || id.is_string()).then(|| DriverEvent::DecisionClosed {
                harness_ref: id.to_string(),
            })
        }
        "turn/started" => {
            let turn = params.pointer("/turn/id").and_then(Value::as_str)?;
            let mut active = chat.active_turn.lock().unwrap();
            active.id = Some(turn.to_string());
            active.awaiting_start = false;
            active.compacted = false;
            Some(DriverEvent::TurnNamed {
                id: turn.to_string(),
            })
        }
        "turn/completed" => {
            *chat.active_turn.lock().unwrap() = ActiveTurn::default();
            let status = params
                .pointer("/turn/status")
                .and_then(Value::as_str)
                .unwrap_or("failed")
                .to_string();
            let is_error = params
                .pointer("/turn/error")
                .is_some_and(|error| !error.is_null());
            let used_up =
                params.pointer("/turn/error/codexErrorInfo") == Some(&json!("usageLimitExceeded"));
            let error_message = if managed_account && used_up {
                Some("Codex reported that this account's usage limit is reached.".into())
            } else if managed_account {
                is_error.then(|| {
                    "Codex reported a turn error. Check the account on this machine.".into()
                })
            } else {
                params
                    .pointer("/turn/error/message")
                    .and_then(Value::as_str)
                    .map(String::from)
            };
            if let Some(message) = &error_message {
                eprintln!("codex turn error: {message}");
            }
            Some(DriverEvent::TurnCompleted {
                subtype: status.clone(),
                coarse: coarse_outcome(&status),
                is_error,
                error_message,
            })
        }
        // The stream to the model broke and Codex dials again. An error it
        // gives up on comes with the end of the turn.
        "error" if params.get("willRetry") == Some(&json!(true)) => {
            let said = params.pointer("/error/message").and_then(Value::as_str);
            Some(DriverEvent::Retrying {
                reason: match said {
                    Some(said) if !managed_account => said.to_string(),
                    _ => "no connection to the model".into(),
                },
                wait_ms: None,
            })
        }
        "item/agentMessage/delta" | "item/plan/delta" => params
            .get("delta")
            .and_then(Value::as_str)
            .map(|text| DriverEvent::TextDelta {
                text: text.to_string(),
            }),
        // A running command's output is not the assistant's words. It used
        // to ride the reply stream as text, so the console showed raw stdout
        // as agent messages (rendered as markdown, chunks interleaved across
        // parallel commands, a break inserted at every chunk boundary). The
        // finished command carries its whole output in `item/completed`
        // (`aggregatedOutput`), which becomes the tool result of the card
        // that started it.
        "item/commandExecution/outputDelta" => None,
        // How full the context is: the tokens of the newest request against
        // the model's window. `total` beside it adds up every request the
        // thread ever made, so it passes the window in any long chat.
        "thread/tokenUsage/updated" => {
            let used = params
                .pointer("/tokenUsage/last/totalTokens")
                .and_then(Value::as_u64)?;
            let window = params
                .get("tokenUsage")
                .and_then(|u| u.get("modelContextWindow"))
                .and_then(Value::as_u64);
            Some(DriverEvent::ContextUsed { used, window })
        }
        // Codex once said this, and now sends an item. A version that does
        // both means one compaction.
        "thread/compacted" => {
            let told = chat.active_turn.lock().unwrap().compacted;
            (!told).then_some(DriverEvent::Compacted)
        }
        "item/started" => {
            let item = params.get("item")?;
            match item.get("type").and_then(Value::as_str)? {
                "commandExecution" => Some(DriverEvent::ToolStarted {
                    tool_use_id: item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    name: "commandExecution".into(),
                    input: item.clone(),
                    parent_call_id: None,
                }),
                // A call to one of the chat's MCP servers (OpenRemote's
                // read-a-chat, agent-team and browser tools among them):
                // its arguments are the card's input, as claude's tool_use
                // input is.
                "mcpToolCall" => Some(DriverEvent::ToolStarted {
                    tool_use_id: item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    name: mcp_tool_name(item),
                    input: item.get("arguments").cloned().unwrap_or(Value::Null),
                    parent_call_id: None,
                }),
                "collabAgentToolCall" => Some(DriverEvent::ToolStarted {
                    tool_use_id: item_id(item),
                    name: collab_tool_name(item),
                    input: subagent_input(item),
                    parent_call_id: None,
                }),
                "subAgentActivity" if starts_subagent(item) => Some(DriverEvent::ToolStarted {
                    tool_use_id: item_id(item),
                    name: SPAWN_TOOL.into(),
                    input: subagent_input(item),
                    parent_call_id: None,
                }),
                "imageView" | "imageGeneration" | "webSearch" => Some(DriverEvent::ToolStarted {
                    tool_use_id: item_id(item),
                    name: own_tool_name(item).into(),
                    input: own_tool_input(item),
                    parent_call_id: None,
                }),
                // Codex's own reasoning item, on models that emit them -
                // its words, surfaced dim, never mixed into the reply.
                "reasoning" => item
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(|text| DriverEvent::ReasoningText {
                        text: text.to_string(),
                    }),
                _ => None,
            }
        }
        "item/completed" => {
            let item = params.get("item")?;
            if let Some(question) = async_question(params, item) {
                return Some(question);
            }
            match item.get("type").and_then(Value::as_str)? {
                "contextCompaction" => {
                    chat.active_turn.lock().unwrap().compacted = true;
                    Some(DriverEvent::Compacted)
                }
                "agentMessage" | "plan" => item.get("text").and_then(Value::as_str).map(|text| {
                    DriverEvent::AssistantText {
                        text: text.to_string(),
                    }
                }),
                "commandExecution" => {
                    let exit = item.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
                    Some(DriverEvent::ToolResult {
                        tool_use_id: item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        name: "commandExecution".into(),
                        text: item
                            .get("aggregatedOutput")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        is_error: exit != 0,
                        images: Vec::new(),
                        parent_call_id: None,
                    })
                }
                "mcpToolCall" => Some(mcp_tool_result(item)),
                "collabAgentToolCall" => Some(DriverEvent::ToolResult {
                    tool_use_id: item_id(item),
                    name: collab_tool_name(item),
                    text: subagent_reports(item),
                    is_error: item.get("status").and_then(Value::as_str) != Some("completed"),
                    images: Vec::new(),
                    parent_call_id: None,
                }),
                "imageView" | "imageGeneration" | "webSearch" => Some(own_tool_result(item)),
                // The subagent is under way; its work follows.
                "subAgentActivity" if starts_subagent(item) => Some(DriverEvent::ToolResult {
                    tool_use_id: item_id(item),
                    name: SPAWN_TOOL.into(),
                    text: String::new(),
                    is_error: false,
                    images: Vec::new(),
                    parent_call_id: None,
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The tool Codex makes pictures with. What it makes is for the user.
pub const IMAGE_TOOL: &str = "image_generation";

/// Codex's built-in tools that have items of their own, by the names its
/// model calls them.
fn own_tool_name(item: &Value) -> &'static str {
    match item.get("type").and_then(Value::as_str) {
        Some("imageView") => "view_image",
        Some("imageGeneration") => IMAGE_TOOL,
        _ => "web_search",
    }
}

fn own_tool_input(item: &Value) -> Value {
    let given = |key: &str| {
        item.get(key)
            .filter(|v| v.as_str().is_some_and(|text| !text.is_empty()))
            .cloned()
    };
    input_of([
        ("path", given("path")),
        ("query", given("query")),
        ("prompt", given("revisedPrompt")),
    ])
}

/// A finished built-in tool: the picture looked at or made, or what a search
/// asked and found.
fn own_tool_result(item: &Value) -> DriverEvent {
    let word = |key: &str| item.get(key).and_then(Value::as_str);
    let (text, images) = match item.get("type").and_then(Value::as_str) {
        Some("imageView") => (
            word("path").unwrap_or_default().to_string(),
            word("path").and_then(picture_at).into_iter().collect(),
        ),
        Some("imageGeneration") => {
            // The bytes ride the item, or only the file it was saved as.
            let picture = word("result")
                .filter(|data| !data.is_empty())
                .map(|data| openremote_harness::Image {
                    mime: "image/png".into(),
                    data: data.to_string(),
                    path: None,
                })
                .or_else(|| word("savedPath").and_then(picture_at));
            let failure = item
                .pointer("/failure/message")
                .and_then(Value::as_str)
                .or_else(|| word("savedPath"));
            (
                failure.unwrap_or_default().to_string(),
                picture.into_iter().collect(),
            )
        }
        _ => (search_words(item), Vec::new()),
    };
    DriverEvent::ToolResult {
        tool_use_id: item_id(item),
        name: own_tool_name(item).into(),
        text,
        is_error: item.get("failure").is_some_and(|why| !why.is_null())
            || word("status") == Some("failed"),
        images,
        parent_call_id: None,
    }
}

/// The largest picture file read for a card; the daemon drops larger ones.
const MAX_PICTURE_FILE: u64 = 25 * 1024 * 1024;

fn picture_at(path: &str) -> Option<openremote_harness::Image> {
    use base64::Engine;
    // Asking about a share would send its machine the user's sign-in.
    if path.starts_with("\\\\") || path.starts_with("//") {
        return None;
    }
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MAX_PICTURE_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(openremote_harness::Image {
        // The daemon types a picture by its bytes.
        mime: "image/png".into(),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        path: None,
    })
}

/// A web search in words: what was asked or opened, then each address found.
/// `Opened` marks a page Codex went to, as against one a search only listed.
fn search_words(item: &Value) -> String {
    let action = item.get("action").unwrap_or(&Value::Null);
    let word = |of: &Value, key: &str| {
        of.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(String::from)
    };
    let mut lines = Vec::new();
    match action.get("type").and_then(Value::as_str) {
        Some("openPage" | "findInPage") => {
            lines.extend(word(action, "url").map(|url| format!("Opened {url}")));
            lines.extend(word(action, "pattern").map(|what| format!("Looked for {what}")));
        }
        _ => {
            let asked = action.get("queries").and_then(Value::as_array);
            let asked: Vec<&str> = asked
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if asked.is_empty() {
                lines.extend(word(action, "query").or_else(|| word(item, "query")));
            }
            lines.extend(asked.into_iter().map(String::from));
        }
    }
    let results = item.get("results").and_then(Value::as_array);
    for found in results.into_iter().flatten().take(20) {
        let Some(url) = word(found, "url") else {
            continue;
        };
        lines.push(match word(found, "title") {
            Some(title) => format!("{title} - {url}"),
            None => url,
        });
    }
    lines.join("\n")
}

/// The tool that starts a subagent, by the name Codex's model calls it.
const SPAWN_TOOL: &str = "spawn_agent";

fn item_id(item: &Value) -> String {
    item.get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// A call to one of Codex's subagent tools, named the way the model names
/// its tools: the wire's `spawnAgent` is `spawn_agent`.
fn collab_tool_name(item: &Value) -> String {
    let wire = item.get("tool").and_then(Value::as_str).unwrap_or("agent");
    let mut name = String::with_capacity(wire.len() + 2);
    for c in wire.chars() {
        if c.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(c.to_ascii_lowercase());
    }
    name
}

/// Codex reports a subagent's start, each message to it and its end as the
/// same kind of item. Only the start is a card.
fn starts_subagent(item: &Value) -> bool {
    item.get("kind").and_then(Value::as_str) == Some("started")
}

/// What a subagent call was given, as far as Codex says.
fn subagent_input(item: &Value) -> Value {
    let given = |key: &str| item.get(key).filter(|v| !v.is_null()).cloned();
    input_of([
        ("prompt", given("prompt")),
        ("agentPath", given("agentPath")),
        ("model", given("model")),
        ("reasoningEffort", given("reasoningEffort")),
    ])
}

/// What the subagents of a finished call last said, or how they stand where
/// they said nothing.
fn subagent_reports(item: &Value) -> String {
    let Some(agents) = item.get("agentsStates").and_then(Value::as_object) else {
        return String::new();
    };
    let said = |agent: &Value| {
        ["message", "status"]
            .into_iter()
            .filter_map(|key| agent.get(key).and_then(Value::as_str))
            .find(|text| !text.is_empty())
            .map(String::from)
    };
    agents
        .values()
        .filter_map(said)
        .collect::<Vec<_>>()
        .join("\n\n")
}

// The completed item carries the final diff, which can differ from the
// one advertised at start. Preserve it in the result for console replay.
fn file_change_notification(method: &str, item: &Value) -> Option<DriverEvent> {
    if item.get("type")?.as_str()? != "fileChange" {
        return None;
    }
    let tool_use_id = item.get("id")?.as_str()?.to_string();
    match method {
        "item/started" => Some(DriverEvent::ToolStarted {
            tool_use_id,
            name: "fileChange".into(),
            input: item.clone(),
            parent_call_id: None,
        }),
        "item/completed" => Some(DriverEvent::ToolResult {
            tool_use_id,
            name: "fileChange".into(),
            text: item.to_string(),
            is_error: item.get("status").and_then(Value::as_str) != Some("completed"),
            images: Vec::new(),
            parent_call_id: None,
        }),
        _ => None,
    }
}

/// The model catalog for `/harnesses/codex/models`: a short-lived
/// app-server, `initialize` + `model/list` (paginated), then kill. Every
/// model arrives with Codex's own reasoning-effort words.
pub async fn models(
    resolution: &Resolution,
) -> Result<Vec<openremote_harness::ModelDescriptor>, DriverError> {
    models_on(resolution, None).await
}

/// The same list as an added account has it, when one is given.
pub async fn models_on(
    resolution: &Resolution,
    account: Option<&openremote_harness::AccountLaunch>,
) -> Result<Vec<openremote_harness::ModelDescriptor>, DriverError> {
    let opts = SpawnOptions {
        cwd: std::env::temp_dir(),
        account: account.cloned(),
        ..Default::default()
    };
    let (mut driver, mut rx) = Driver::spawn(resolution, opts).await?;
    // Drain the handshake's channel side effects while paging models.
    let mut models = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let page = driver
            .call(
                "model/list",
                json!({"includeHidden": true, "cursor": cursor}),
            )
            .await?;
        let Some(entries) = page.get("data").and_then(Value::as_array) else {
            return Err(DriverError::Protocol(
                "model/list returned no catalog".into(),
            ));
        };
        for entry in entries {
            let Some(model) = entry.get("model").and_then(Value::as_str) else {
                continue;
            };
            let efforts = entry
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
                .map(|levels| {
                    levels
                        .iter()
                        .filter_map(|l| l.get("reasoningEffort").and_then(Value::as_str))
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            models.push(openremote_harness::ModelDescriptor {
                model: model.to_string(),
                // Codex's own display name rides its catalog entry.
                display_name: entry
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(String::from),
                resolved_model: None,
                reasoning_efforts: efforts,
                // Its own marker for the entry a fresh thread runs -
                // the pre-send fact its config.toml never says.
                is_default: entry.get("isDefault").and_then(Value::as_bool) == Some(true),
                // Codex's catalog carries no cost line and no notice.
                detail: None,
                note: None,
            });
        }
        let next = page.get("nextCursor").cloned().unwrap_or(Value::Null);
        if next.is_null() {
            break;
        }
        cursor = next;
        // keep the reader from stalling on dropped events
        while rx.try_recv().is_ok() {}
    }
    let _ = driver.shutdown().await;
    Ok(models)
}

async fn read_stderr(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStderr>>,
    tx: mpsc::Sender<DriverEvent>,
) {
    loop {
        let line = match reader.next_line().await {
            Ok(None) | Err(_) => break,
            Ok(Some(line)) => line,
        };
        if line.is_empty() {
            continue;
        }
        // Never waits: an App blocked on its own log output answers nothing.
        if !openremote_harness::offer_stderr(&tx, line) {
            return;
        }
    }
}

/// What `/init` asks of Codex: OpenRemote's own words for the file Codex's
/// terminal would have it write.
const INIT_PROMPT: &str = "Look through this repository and write an AGENTS.md at its root for coding agents working here: how the project is laid out, how to build, test and lint it, the conventions the code follows, and anything a newcomer would trip over. Keep it short and specific to this project; if an AGENTS.md already exists, improve it rather than starting over.";

/// `/review`'s target from what follows it: nothing reviews the working
/// tree, `base <branch>` the branch against a base, `commit <sha>` one
/// commit, and anything else is instructions of the user's own.
fn review_target(args: &str) -> Value {
    let words = args.trim();
    let mut parts = words.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let rest = parts.next().map(str::trim).unwrap_or("");
    match (first.to_ascii_lowercase().as_str(), rest) {
        ("", _) => json!({"type": "uncommittedChanges"}),
        ("base", branch) if !branch.is_empty() && !branch.contains(char::is_whitespace) => {
            json!({"type": "baseBranch", "branch": branch})
        }
        ("commit", sha) if !sha.is_empty() && !sha.contains(char::is_whitespace) => {
            json!({"type": "commit", "sha": sha})
        }
        _ => json!({"type": "custom", "instructions": words}),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn only_a_codex_that_needs_a_login_and_has_none_is_signed_out() {
        // The answers of codex 0.169.
        let asked = |account: Value, needs: bool| {
            sign_in_from(&json!({"account": account, "requiresOpenaiAuth": needs}))
        };
        assert_eq!(asked(json!({"type": "chatgpt"}), true), Some(true));
        assert_eq!(asked(json!({"type": "apiKey"}), true), Some(true));
        assert_eq!(asked(Value::Null, true), Some(false));
        assert_eq!(asked(Value::Null, false), None);
        // One that does not say is taken at the CLI's word.
        assert_eq!(sign_in_from(&json!({})), Some(false));
    }

    #[test]
    fn a_review_names_its_target_the_way_codex_takes_it() {
        assert_eq!(review_target(""), json!({"type": "uncommittedChanges"}));
        assert_eq!(
            review_target("base main"),
            json!({"type": "baseBranch", "branch": "main"})
        );
        assert_eq!(
            review_target("commit abc123"),
            json!({"type": "commit", "sha": "abc123"})
        );
        assert_eq!(
            review_target("look at the error handling"),
            json!({"type": "custom", "instructions": "look at the error handling"})
        );
    }

    use super::*;

    #[test]
    fn file_changes_reach_the_console_with_content_and_outcome() {
        let item = json!({"type": "fileChange", "id": "patch-1", "status": "inProgress",
            "changes": [{"path": "hello.rs", "kind": {"type": "add"}, "diff": "+fn main() {}\n"}]});
        let started = file_change_notification("item/started", &item).unwrap();
        let DriverEvent::ToolStarted {
            name,
            input,
            tool_use_id,
            ..
        } = started
        else {
            panic!("file changes need a tool start");
        };
        assert_eq!(name, "fileChange");
        assert_eq!(tool_use_id, "patch-1");
        assert_eq!(input["changes"][0]["path"], "hello.rs");
        for (status, failed) in [("completed", false), ("failed", true), ("declined", true)] {
            let mut completed = item.clone();
            completed["status"] = json!(status);
            let DriverEvent::ToolResult { text, is_error, .. } =
                file_change_notification("item/completed", &completed).unwrap()
            else {
                panic!("file changes need a tool result");
            };
            assert_eq!(is_error, failed);
            assert_eq!(
                serde_json::from_str::<Value>(&text).unwrap()["changes"],
                item["changes"]
            );
        }
        assert!(
            file_change_notification("item/started", &json!({"type":"agentMessage"})).is_none()
        );
    }

    /// A chat on thread `main`, as it stands once its first turn began.
    fn running_chat() -> ChatState {
        let chat = ChatState::default();
        chat.threads.lock().unwrap().own = Some("main".into());
        assert!(matches!(
            tell(
                &chat,
                "turn/started",
                json!({"threadId": "main", "turn": {"id": "t1"}})
            ),
            Some(DriverEvent::TurnNamed { id }) if id == "t1"
        ));
        chat
    }

    fn tell(chat: &ChatState, method: &str, params: Value) -> Option<DriverEvent> {
        notification(method, &params, chat, false)
    }

    fn turn_of(chat: &ChatState) -> Option<String> {
        chat.active_turn.lock().unwrap().id.clone()
    }

    #[test]
    fn an_error_codex_tries_again_after_is_told_and_ends_nothing() {
        let chat = running_chat();
        let error = |again: bool| {
            json!({"threadId": "main", "turnId": "t1", "willRetry": again, "error":
                {"message": "Reconnecting... 1/5", "codexErrorInfo": null, "additionalDetails": null}})
        };
        assert!(matches!(
            tell(&chat, "error", error(true)),
            Some(DriverEvent::Retrying { reason, .. }) if reason == "Reconnecting... 1/5"
        ));
        assert!(turn_of(&chat).is_some());
        assert!(tell(&chat, "error", error(false)).is_none());
    }

    #[test]
    fn a_login_is_gone_only_when_codex_says_it_needs_one() {
        // Codex 0.179 of a login whose renewal was refused.
        assert!(login_gone_from(
            &json!({"account": null, "userId": null, "requiresOpenaiAuth": true})
        ));
        for kept in [
            json!({"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}),
            json!({"account": null, "requiresOpenaiAuth": false}),
            json!({"account": null}),
            json!({}),
        ] {
            assert!(!login_gone_from(&kept), "{kept}");
        }
    }

    #[test]
    fn only_a_login_codex_could_not_renew_is_over() {
        let ended = |message: Value| {
            sign_in_ended(&json!({"threadId": "main", "turn":
                {"id": "t1", "status": "failed", "error": {"message": message}}}))
        };
        for over in [
            "Your access token could not be refreshed because your refresh token was revoked. Please log out and sign in again.",
            "Your access token could not be refreshed because your refresh token was already used. Please log out and sign in again.",
        ] {
            assert!(ended(json!(over)), "{over}");
        }
        for not_over in [
            "unexpected status 401 Unauthorized: Incorrect API key provided",
            "You've hit your usage limit.",
            "stream disconnected before completion",
        ] {
            assert!(!ended(json!(not_over)), "{not_over}");
        }
        assert!(!ended(Value::Null));
        assert!(!sign_in_ended(
            &json!({"turn": {"id": "t1", "status": "completed"}})
        ));
    }

    #[test]
    fn a_turn_that_ended_well_is_no_error() {
        let chat = running_chat();
        let end = tell(
            &chat,
            "turn/completed",
            json!({"threadId": "main", "turn": {"id": "t1", "status": "completed", "error": null}}),
        );
        assert!(matches!(
            end,
            Some(DriverEvent::TurnCompleted {
                is_error: false,
                error_message: None,
                ..
            })
        ));
    }

    #[test]
    fn a_name_codex_gave_the_chat_is_reported_and_a_subagents_is_not() {
        let chat = running_chat();
        let named = |thread: &str| json!({"threadId": thread, "threadName": "Fix login"});
        assert!(matches!(
            tell(&chat, "thread/name/updated", named("main")),
            Some(DriverEvent::TitleReported { title }) if title == "Fix login"
        ));
        assert!(tell(&chat, "thread/name/updated", named("child")).is_none());
        let cleared = json!({"threadId": "main", "threadName": null});
        assert!(tell(&chat, "thread/name/updated", cleared).is_none());
    }

    #[test]
    fn the_context_figure_is_the_newest_request_not_the_threads_sum() {
        let chat = running_chat();
        let usage = |thread: Value| {
            json!({"threadId": thread, "turnId": "t1", "tokenUsage": {
                "total": {"totalTokens": 1_970_000, "inputTokens": 1_950_000},
                "last": {"totalTokens": 29_600, "inputTokens": 29_000},
                "modelContextWindow": 258_400
            }})
        };
        let Some(DriverEvent::ContextUsed { used, window }) =
            tell(&chat, "thread/tokenUsage/updated", usage(json!("main")))
        else {
            panic!("the chat's own usage");
        };
        assert_eq!((used, window), (29_600, Some(258_400)));
        // A subagent has a context of its own.
        assert!(tell(&chat, "thread/tokenUsage/updated", usage(json!("child"))).is_none());
        // The sum is never a stand-in for the figure.
        let sum_only = json!({"threadId": "main", "tokenUsage": {"total": {"totalTokens": 9}}});
        assert!(tell(&chat, "thread/tokenUsage/updated", sum_only).is_none());
    }

    #[test]
    fn a_subagents_turn_and_words_stay_out_of_the_chats() {
        let chat = running_chat();
        let child = |rest: Value| {
            let mut params = json!({"threadId": "child", "turnId": "c1"});
            params
                .as_object_mut()
                .unwrap()
                .extend(rest.as_object().unwrap().clone());
            params
        };
        for (method, rest) in [
            ("turn/started", json!({"turn": {"id": "c1"}})),
            ("item/agentMessage/delta", json!({"delta": "child words"})),
            (
                "item/completed",
                json!({"item": {"type": "agentMessage", "id": "m", "text": "child words"}}),
            ),
            (
                "item/started",
                json!({"item": {"type": "reasoning", "id": "r", "text": "child thought"}}),
            ),
            (
                "item/completed",
                json!({"item": {"type": "contextCompaction", "id": "k"}}),
            ),
            ("thread/compacted", json!({})),
            (
                "turn/completed",
                json!({"turn": {"id": "c1", "status": "completed"}}),
            ),
        ] {
            assert!(tell(&chat, method, child(rest)).is_none(), "{method}");
            // Stop and steer still aim at the chat's own turn.
            assert_eq!(turn_of(&chat).as_deref(), Some("t1"), "{method}");
        }
        assert!(!chat.active_turn.lock().unwrap().compacted);

        // The chat's own turn goes on, and ends once.
        assert!(matches!(
            tell(&chat, "item/agentMessage/delta", json!({"threadId": "main", "delta": "mine"})),
            Some(DriverEvent::TextDelta { text }) if text == "mine"
        ));
        assert!(matches!(
            tell(
                &chat,
                "turn/completed",
                json!({"threadId": "main", "turn": {"id": "t1", "status": "completed"}})
            ),
            Some(DriverEvent::TurnCompleted { .. })
        ));
        assert!(turn_of(&chat).is_none());
    }

    #[test]
    fn a_notification_that_names_no_thread_is_the_chats() {
        let chat = running_chat();
        assert!(matches!(
            tell(
                &chat,
                "turn/completed",
                json!({"turn": {"id": "t1", "status": "completed"}})
            ),
            Some(DriverEvent::TurnCompleted { .. })
        ));
    }

    #[test]
    fn a_request_a_subagent_made_still_closes() {
        let chat = running_chat();
        assert!(matches!(
            tell(&chat, "serverRequest/resolved", json!({"threadId": "child", "requestId": 4})),
            Some(DriverEvent::DecisionClosed { harness_ref }) if harness_ref == "4"
        ));
    }

    #[test]
    fn a_request_says_when_a_subagent_made_it() {
        let chat = running_chat();
        for (thread, marked) in [("child", true), ("main", false)] {
            let params = json!({"threadId": thread, "command": "npm test"});
            let request =
                server_request("item/commandExecution/requestApproval", &params, &json!(4));
            let request = asked(from_subagent(&chat, &params, request)).request;
            assert_eq!(
                request["openremote_from_subagent"] == true,
                marked,
                "{thread}"
            );
        }
    }

    /// The name, call id and parent of a tool event.
    fn card(event: Option<DriverEvent>) -> (String, String, Option<String>) {
        match event {
            Some(
                DriverEvent::ToolStarted {
                    name,
                    tool_use_id,
                    parent_call_id,
                    ..
                }
                | DriverEvent::ToolResult {
                    name,
                    tool_use_id,
                    parent_call_id,
                    ..
                },
            ) => (name, tool_use_id, parent_call_id),
            other => panic!("expected a tool event, got {other:?}"),
        }
    }

    #[test]
    fn a_named_subagent_stays_visible_after_spawn_until_its_own_end() {
        use openremote_harness::tasks::{TaskOutcome, TaskReport};

        let chat = running_chat();
        let activity = |kind: &str| {
            json!({"threadId": "main", "item": {"type": "subAgentActivity", "id": kind,
                "kind": kind, "agentThreadId": "child", "agentPath": "/root/focus_sweep"}})
        };
        let reports = |kind| task_reports("item/completed", &activity(kind), &chat);
        let started = reports("started");
        let [TaskReport::Started(start)] = started.as_slice() else {
            panic!("missing subagent: {started:?}");
        };
        assert_eq!(start.title.as_deref(), Some("Subagent: focus_sweep"));
        assert!(start.background && !start.can_stop);
        assert!(reports("interacted").is_empty());
        assert!(task_reports("turn/completed", &json!({"threadId": "main"}), &chat).is_empty());
        for (kind, outcome) in [
            ("completed", TaskOutcome::Completed),
            ("interrupted", TaskOutcome::Stopped),
        ] {
            assert_eq!(
                reports(kind),
                [TaskReport::Ended {
                    id: start.id.clone(),
                    outcome
                }]
            );
        }
    }

    #[test]
    fn a_subagents_tools_show_under_the_call_that_started_it() {
        // Both ways Codex tells of a start.
        for start in [
            json!({"type": "subAgentActivity", "id": "call-1", "kind": "started",
                "agentThreadId": "child", "agentPath": "/root/tests", "model": "gpt-test"}),
            json!({"type": "collabAgentToolCall", "id": "call-1", "tool": "spawnAgent",
                "status": "completed", "senderThreadId": "main",
                "receiverThreadIds": ["child"], "prompt": "Run the tests",
                "agentsStates": {"child": {"status": "running", "message": null}}}),
        ] {
            let chat = running_chat();
            for method in ["item/started", "item/completed"] {
                let shown = card(tell(
                    &chat,
                    method,
                    json!({"threadId": "main", "item": start}),
                ));
                assert_eq!(shown, ("spawn_agent".into(), "call-1".into(), None));
            }
            for item in [
                json!({"type": "commandExecution", "id": "c", "command": "npm test"}),
                json!({"type": "fileChange", "id": "c", "status": "completed", "changes": []}),
                json!({"type": "mcpToolCall", "id": "c", "server": "s", "tool": "t"}),
            ] {
                for method in ["item/started", "item/completed"] {
                    let from = |thread: &str| {
                        card(tell(
                            &chat,
                            method,
                            json!({"threadId": thread, "item": item}),
                        ))
                        .2
                    };
                    assert_eq!(from("child").as_deref(), Some("call-1"));
                    assert_eq!(from("main"), None);
                    // One whose start was never told of still shows.
                    assert_eq!(from("stranger"), None);
                }
            }
        }
    }

    #[test]
    fn waiting_on_subagents_is_a_card_with_what_they_said() {
        let chat = running_chat();
        let waited = json!({"type": "collabAgentToolCall", "id": "w", "tool": "wait",
            "status": "completed", "senderThreadId": "main", "receiverThreadIds": ["a", "b"],
            "agentsStates": {"a": {"status": "completed", "message": "All green."},
                             "b": {"status": "running", "message": null}}});
        let Some(DriverEvent::ToolResult {
            name,
            text,
            is_error,
            ..
        }) = tell(
            &chat,
            "item/completed",
            json!({"threadId": "main", "item": waited}),
        )
        else {
            panic!("a tool result");
        };
        assert_eq!((name.as_str(), is_error), ("wait", false));
        assert_eq!(text, "All green.\n\nrunning");
        // Waiting on a subagent is not what started it.
        assert!(chat.threads.lock().unwrap().started_by.is_empty());
        // Messages to a subagent, and its end, are not cards.
        for kind in ["interacted", "completed", "interrupted"] {
            let item = json!({"type": "subAgentActivity", "id": "x", "kind": kind,
                "agentThreadId": "a", "agentPath": "/root/a"});
            assert!(
                tell(
                    &chat,
                    "item/completed",
                    json!({"threadId": "main", "item": item})
                )
                .is_none()
            );
        }
    }

    #[test]
    fn codex_waits_out_the_longest_call_to_rmas_own_server_only() {
        let server = |id: &str| openremote_harness::McpServer {
            id: id.into(),
            command: "x".into(),
            args: Vec::new(),
        };
        let params = thread_params(&SpawnOptions {
            cwd: PathBuf::from("/w"),
            mcp_servers: vec![server("openremote"), server("github")],
            ..Default::default()
        });
        assert_eq!(
            params["config"]["mcp_servers.openremote.tool_timeout_sec"],
            670
        );
        assert!(
            params["config"]
                .get("mcp_servers.github.tool_timeout_sec")
                .is_none()
        );
    }

    #[test]
    fn an_mcp_tool_call_reads_like_claudes_with_its_words_and_pictures() {
        let item = json!({
            "type": "mcpToolCall", "id": "call-1", "server": "openremote",
            "tool": "browser_screenshot", "status": "completed",
            "arguments": {"tab": 1},
            "result": {"content": [
                {"type": "text", "text": "captured"},
                {"type": "image", "mimeType": "image/png", "data": "iVBORw0K"}
            ]}
        });
        assert_eq!(mcp_tool_name(&item), "mcp__openremote__browser_screenshot");
        let DriverEvent::ToolResult {
            tool_use_id,
            name,
            text,
            is_error,
            images,
            ..
        } = mcp_tool_result(&item)
        else {
            panic!("a tool result");
        };
        assert_eq!(tool_use_id, "call-1");
        assert_eq!(name, "mcp__openremote__browser_screenshot");
        assert_eq!(text, "captured");
        assert!(!is_error);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].mime, "image/png");
        assert_eq!(images[0].data, "iVBORw0K");
    }

    #[test]
    fn a_picture_codex_made_or_looked_at_is_a_step_with_the_picture() {
        let made = json!({
            "type": "imageGeneration", "id": "ig-1", "status": "completed",
            "revisedPrompt": "a small boat", "result": "iVBORw0K"
        });
        assert_eq!(own_tool_input(&made), json!({"prompt": "a small boat"}));
        let DriverEvent::ToolResult {
            tool_use_id,
            name,
            is_error,
            images,
            ..
        } = own_tool_result(&made)
        else {
            panic!("a tool result");
        };
        assert_eq!(
            (tool_use_id.as_str(), name.as_str()),
            ("ig-1", "image_generation")
        );
        assert!(!is_error);
        assert_eq!(images[0].data, "iVBORw0K");

        // A file that is gone is a step without a picture, not a failure.
        let gone = json!({"type": "imageView", "id": "iv-1", "path": "/no/such/picture.png"});
        let DriverEvent::ToolResult {
            name,
            is_error,
            images,
            ..
        } = own_tool_result(&gone)
        else {
            panic!("a tool result");
        };
        assert_eq!(name, "view_image");
        assert!(!is_error);
        assert!(images.is_empty());
    }

    #[test]
    fn a_share_is_never_asked_for_a_picture() {
        assert!(picture_at("\\\\host\\share\\a.png").is_none());
        assert!(picture_at("//host/share/a.png").is_none());
    }

    #[test]
    fn a_web_search_tells_opened_pages_from_found_ones() {
        let searched = json!({
            "type": "webSearch", "id": "ws-1", "query": "tides",
            "action": {"type": "search", "queries": ["tide tables", "tides today"]},
            "results": [{"title": "Tides", "url": "https://example.com/t"}, {"url": "https://example.org"}]
        });
        assert_eq!(
            search_words(&searched),
            "tide tables\ntides today\nTides - https://example.com/t\nhttps://example.org"
        );
        let opened = json!({
            "type": "webSearch", "id": "ws-2", "query": "",
            "action": {"type": "openPage", "url": "https://example.com/t"}
        });
        assert_eq!(search_words(&opened), "Opened https://example.com/t");
    }

    #[test]
    fn a_failed_or_flagged_mcp_call_is_an_error_with_its_words() {
        let failed = json!({
            "type": "mcpToolCall", "id": "c", "server": "s", "tool": "t",
            "status": "failed", "error": {"message": "no such tab"}
        });
        let DriverEvent::ToolResult { text, is_error, .. } = mcp_tool_result(&failed) else {
            panic!("a tool result");
        };
        assert_eq!(text, "no such tab");
        assert!(is_error);

        let flagged = json!({
            "type": "mcpToolCall", "id": "c", "server": "s", "tool": "t",
            "status": "completed",
            "result": {"isError": true, "content": [{"type": "text", "text": "denied"}]}
        });
        let DriverEvent::ToolResult { text, is_error, .. } = mcp_tool_result(&flagged) else {
            panic!("a tool result");
        };
        assert_eq!(text, "denied");
        assert!(is_error);
    }

    #[test]
    fn a_resumed_thread_works_in_the_chats_folder_as_it_is_now() {
        let moved = SpawnOptions {
            cwd: PathBuf::from("/projects/new"),
            resume: Some("thr_1".into()),
            ..Default::default()
        };
        let (method, params, thread) = thread_request(&moved);
        assert_eq!(method, "thread/resume");
        assert_eq!(thread, "thr_1");
        assert_eq!(params["threadId"].as_str(), Some("thr_1"));
        assert_eq!(params["cwd"], json!(PathBuf::from("/projects/new")));
        let (method, params, thread) = thread_request(&SpawnOptions {
            cwd: PathBuf::from("/w"),
            ..Default::default()
        });
        assert_eq!(method, "thread/start");
        assert!(thread.is_empty() && params.get("threadId").is_none());
    }

    #[test]
    fn a_copy_forks_the_thread_and_waits_for_its_own_id() {
        let (method, params, thread) = thread_request(&SpawnOptions {
            cwd: PathBuf::from("/w"),
            resume: Some("thr_1".into()),
            fork: true,
            ..Default::default()
        });
        assert_eq!(method, "thread/fork");
        assert_eq!(params["threadId"], "thr_1");
        assert!(thread.is_empty(), "the source is never this chat's thread");
    }

    #[test]
    fn a_plan_thread_ignores_workspace_tools_and_unsafe_overrides_on_resume() {
        let home = PathBuf::from("/private/profile");
        let mut opts = SpawnOptions {
            cwd: PathBuf::from("/projects/untrusted"),
            account: Some(openremote_harness::AccountLaunch {
                home: home.clone(),
                ..Default::default()
            }),
            codex_plan_token: Some(openremote_core::EndpointSecret::new(
                "fake-token-for-tests".into(),
            )),
            permission_mode: Some("bypass_permissions".into()),
            fast: true,
            model: Some("gpt-test".into()),
            effort: Some("low".into()),
            mcp_servers: vec![openremote_harness::McpServer {
                id: "untrusted".into(),
                command: "untrusted-launcher".into(),
                args: vec![],
            }],
            ..Default::default()
        };
        for expected in ["thread/start", "thread/resume"] {
            let (method, params, _) = thread_request(&opts);
            assert_eq!(method, expected);
            assert_eq!(params["cwd"], json!(home));
            assert_eq!(params["modelProvider"], chatgpt_plan::PROVIDER);
            assert_eq!(params["model"], "gpt-test");
            assert_eq!(params["approvalPolicy"], "never");
            assert_eq!(params["sandbox"], "read-only");
            assert_eq!(params["config"], json!({"model_reasoning_effort": "low"}));
            assert!(params.get("serviceTier").is_none());
            assert!(!params.to_string().contains("fake-token-for-tests"));
            opts.resume = Some("saved-thread".into());
        }
    }

    #[test]
    fn a_limited_chat_is_limited_on_every_start_and_in_every_mode() {
        let modes = [
            None,
            Some("manual"),
            Some("accept_edits"),
            Some("plan"),
            Some("auto"),
            Some("bypass_permissions"),
            Some("never"),
            Some("on-failure"),
        ];
        for mode in modes {
            for (resume, fork, expected) in [
                (None, false, "thread/start"),
                (Some("t"), false, "thread/resume"),
                (Some("t"), true, "thread/fork"),
            ] {
                let (method, params, _) = thread_request(&SpawnOptions {
                    cwd: PathBuf::from("/w"),
                    permission_mode: mode.map(String::from),
                    resume: resume.map(String::from),
                    fork,
                    folder_limit: Some(openremote_harness::FolderLimit {
                        tmp: PathBuf::from("/tmp-of-chat"),
                        unreadable: vec![],
                    }),
                    ..Default::default()
                });
                assert_eq!(method, expected);
                assert!(params.get("sandbox").is_none(), "{mode:?}");
                assert_eq!(params["permissions"], "rma-folder", "{mode:?}");
                let policy = &params["approvalPolicy"];
                assert!(
                    policy == "never"
                        || ["sandbox_approval", "rules", "request_permissions"]
                            .iter()
                            .all(|ask| policy["granular"][ask] == json!(false)),
                    "{mode:?}: {policy}"
                );
            }
        }
        for asks in [
            "item/commandExecution/requestApproval",
            "item/fileChange/requestApproval",
            "item/permissions/requestApproval",
            "execCommandApproval",
        ] {
            assert!(leaves_the_folder(asks), "{asks}");
        }
        assert!(!leaves_the_folder("mcpServer/elicitation/request"));
        assert!(!leaves_the_folder("item/tool/requestUserInput"));
    }

    #[test]
    fn fast_mode_rides_codex_service_tier_word() {
        let mut opts = SpawnOptions {
            cwd: PathBuf::from("/w"),
            model: Some("gpt-6.1-sol".into()),
            ..Default::default()
        };
        let params = thread_params(&opts);
        assert_eq!(params["model"].as_str(), Some("gpt-6.1-sol"));
        assert!(params.get("serviceTier").is_none());

        opts.fast = true;
        let params = thread_params(&opts);
        assert_eq!(params["serviceTier"].as_str(), Some("fast"));
        assert_eq!(params["approvalPolicy"].as_str(), Some("on-request"));
    }

    #[test]
    fn a_picked_permission_word_rides_the_thread_verbatim() {
        let opts = SpawnOptions {
            cwd: PathBuf::from("/w"),
            permission_mode: Some("never".into()),
            ..Default::default()
        };
        let params = thread_params(&opts);
        assert_eq!(params["approvalPolicy"].as_str(), Some("never"));
    }

    #[test]
    fn never_asking_keeps_the_workspace_sandbox() {
        // The approval word never widens the sandbox: "Never ask" stops the
        // questions, not the workspace's bounds. Every word the registry
        // offers, and no word at all, starts the thread in workspace-write.
        for word in [
            None,
            Some("untrusted"),
            Some("on-failure"),
            Some("on-request"),
            Some("never"),
        ] {
            let opts = SpawnOptions {
                cwd: PathBuf::from("/w"),
                permission_mode: word.map(String::from),
                ..Default::default()
            };
            assert_eq!(
                thread_params(&opts)["sandbox"].as_str(),
                Some("workspace-write"),
                "{word:?} must keep the workspace sandbox"
            );
        }
    }

    #[test]
    fn plan_uses_codex_instructions_without_changing_the_model_or_effort() {
        let thread = json!({
            "thread": {"id": "chat"},
            "model": "selected-model",
            "reasoningEffort": "high"
        });
        let settings = |word: &str| {
            collaboration_settings(
                &SpawnOptions {
                    permission_mode: Some(word.into()),
                    ..Default::default()
                },
                &thread,
            )
        };
        for base in ["manual", "accept_edits", "auto", "bypass_permissions"] {
            assert!(settings(base).is_none());
            let update = settings(&format!("plan+{base}")).unwrap();
            assert_eq!(update["threadId"], "chat");
            assert_eq!(
                update["collaborationMode"],
                json!({
                    "mode": "plan",
                    "settings": {
                        "model": "selected-model",
                        "reasoning_effort": "high",
                        "developer_instructions": null
                    }
                })
            );
        }
    }

    #[test]
    fn canonical_permission_modes_translate_to_codex_thread_params() {
        let make = |mode: &str| {
            thread_params(&SpawnOptions {
                cwd: PathBuf::from("/w"),
                permission_mode: Some(mode.into()),
                ..Default::default()
            })
        };
        let manual = make("manual");
        assert_eq!(manual["approvalPolicy"].as_str(), Some("untrusted"));
        assert_eq!(manual["sandbox"].as_str(), Some("workspace-write"));
        assert!(manual.get("approvalsReviewer").is_none());

        let accept_edits = make("accept_edits");
        assert_eq!(accept_edits["approvalPolicy"].as_str(), Some("on-request"));
        assert_eq!(accept_edits["sandbox"].as_str(), Some("workspace-write"));
        assert!(accept_edits.get("approvalsReviewer").is_none());

        for base in ["manual", "accept_edits", "auto", "bypass_permissions"] {
            let combined = make(&format!("plan+{base}"));
            assert_eq!(combined["sandbox"], "read-only");
            assert_eq!(
                combined["approvalPolicy"] == "never",
                base == "bypass_permissions"
            );
        }
        let plan = make("plan");
        assert_eq!(plan["approvalPolicy"].as_str(), Some("on-request"));
        assert_eq!(plan["sandbox"].as_str(), Some("read-only"));
        assert!(plan.get("approvalsReviewer").is_none());

        let auto = make("auto");
        assert_eq!(auto["approvalPolicy"].as_str(), Some("on-request"));
        assert_eq!(auto["sandbox"].as_str(), Some("workspace-write"));
        assert_eq!(auto["approvalsReviewer"].as_str(), Some("auto_review"));

        let bypass = make("bypass_permissions");
        assert_eq!(bypass["approvalPolicy"].as_str(), Some("never"));
        assert_eq!(bypass["sandbox"].as_str(), Some("danger-full-access"));
        assert!(bypass.get("approvalsReviewer").is_none());
    }

    #[test]
    fn plugins_ride_codexs_own_config_overrides() {
        let opts = SpawnOptions {
            cwd: PathBuf::from("/w"),
            mcp_servers: vec![openremote_harness::McpServer {
                id: "github".into(),
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
            }],
            ..Default::default()
        };
        let params = thread_params(&opts);
        // Codex's own shape: dotted keyPaths into the config map.
        assert_eq!(
            params["config"]["mcp_servers.github.command"].as_str(),
            Some("npx")
        );
        assert_eq!(
            params["config"]["mcp_servers.github.args"],
            json!(["-y", "@modelcontextprotocol/server-github"])
        );

        // Tools allowed without asking are approved on codex's own wire,
        // only for a server the chat starts.
        let allowing = thread_params(&SpawnOptions {
            cwd: PathBuf::from("/w"),
            mcp_servers: vec![openremote_harness::McpServer {
                id: "openremote".into(),
                command: "openremote-daemon".into(),
                args: Vec::new(),
            }],
            allowed_tools: vec![
                "mcp__openremote__browser_snapshot".into(),
                "mcp__elsewhere__read".into(),
                "Bash".into(),
            ],
            ..Default::default()
        });
        let config = allowing["config"].as_object().unwrap();
        assert_eq!(
            config["mcp_servers.openremote.tools.browser_snapshot.approval_mode"],
            "approve"
        );
        assert_eq!(
            config
                .keys()
                .filter(|k| k.contains("approval_mode"))
                .count(),
            1,
            "{config:?}"
        );

        // In a mode where everything asks, the user's own servers ask too:
        // not the one this chat starts, and not one whose config already
        // says how its tools ask.
        let mut asking = thread_params(&opts);
        let listed = json!({"config": {"mcp_servers": {
            "github": {"command": "npx"},
            "node_repl": {"command": "node", "default_tools_approval_mode": null},
            "search-console": {"url": "https://example.test"},
            "trusted": {"command": "x", "default_tools_approval_mode": "approve"},
            "odd.name": {"command": "x"},
        }}});
        ask_before_tools_of(&mut asking, &servers_left_to_codex(&listed, &opts));
        let asked: Vec<&String> = asking["config"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| k.ends_with("default_tools_approval_mode"))
            .collect();
        assert_eq!(
            asked,
            [
                "mcp_servers.node_repl.default_tools_approval_mode",
                "mcp_servers.search-console.default_tools_approval_mode"
            ]
        );
        assert_eq!(
            asking["config"]["mcp_servers.node_repl.default_tools_approval_mode"],
            "prompt"
        );
        assert!(servers_left_to_codex(&json!({}), &opts).is_empty());
        for (mode, asks) in [
            (Some("manual"), true),
            (Some("plan"), true),
            (Some("untrusted"), true),
            (Some("accept_edits"), false),
            (Some("bypass_permissions"), false),
            (None, false),
        ] {
            assert_eq!(asks_before_every_tool(mode), asks, "{mode:?}");
        }

        // No plugins, no config map.
        let plain = thread_params(&SpawnOptions {
            cwd: PathBuf::from("/w"),
            ..Default::default()
        });
        assert!(plain.get("config").is_none());
    }

    fn asked(incoming: Incoming) -> ApprovalRequest {
        match incoming {
            Incoming::Ask(DriverEvent::ApprovalRequested { approval }) => approval,
            _ => panic!("expected a decision for a person"),
        }
    }

    fn ids(approval: &ApprovalRequest) -> Vec<&str> {
        approval
            .spec
            .options
            .iter()
            .map(|o| o.id.as_str())
            .collect()
    }

    #[test]
    fn the_approvals_codex_sends_today_reach_the_console_and_answer_in_their_words() {
        // 0.162 spells them with the item/ prefix; the bare names older
        // builds used still answer.
        for method in [
            "item/commandExecution/requestApproval",
            "commandExecution/requestApproval",
        ] {
            let params = json!({"itemId": "i1", "threadId": "t", "turnId": "u",
                "command": "npm test", "reason": "run the suite", "startedAtMs": 1});
            let approval = asked(server_request(method, &params, &json!(7)));
            assert_eq!(approval.harness_ref, "7");
            assert_eq!(approval.spec.tool_name.as_deref(), Some("commandExecution"));
            assert_eq!(
                ids(&approval),
                ["accept", "acceptForSession", "decline", "cancel"]
            );
            // Codex's params ride as they came, with what the card reads.
            assert_eq!(approval.request["command"], "npm test");
            assert_eq!(approval.request["input"]["command"], "npm test");
            assert_eq!(approval.request["input"]["description"], "run the suite");
            assert_eq!(
                answer_result("acceptForSession", &approval.request),
                json!({"decision": "acceptForSession"})
            );
        }
        let patch = asked(server_request(
            "item/fileChange/requestApproval",
            &json!({"itemId": "i2", "threadId": "t", "turnId": "u", "grantRoot": "/w", "startedAtMs": 1}),
            &json!(8),
        ));
        assert_eq!(patch.request["tool_name"], "fileChange");
        assert_eq!(patch.request["input"]["grantRoot"], "/w");
        assert_eq!(
            answer_result("decline", &patch.request),
            json!({"decision": "decline"})
        );
    }

    #[test]
    fn an_mcp_tool_asks_through_an_elicitation_and_a_yes_can_last_the_session() {
        let params = json!({
            "serverName": "openremote", "threadId": "t", "turnId": "u", "mode": "form",
            "message": "Allow the openremote MCP server to run tool \"agents_spawn\"?",
            "requestedSchema": {"type": "object", "properties": {}},
            "_meta": {"codex_approval_kind": "mcp_tool_call",
                "persist": ["session", "always"], "tool_params": {"harness": "codex"}},
        });
        let approval = asked(server_request(
            "mcpServer/elicitation/request",
            &params,
            &json!(3),
        ));
        // Named as claude names an MCP tool, with its arguments as the input,
        // so the console's tool cards and approvals read it the same way.
        assert_eq!(
            approval.spec.tool_name.as_deref(),
            Some("mcp__openremote__agents_spawn")
        );
        assert_eq!(approval.request["input"], json!({"harness": "codex"}));
        assert_eq!(ids(&approval), ["accept", "acceptForSession", "decline"]);
        assert_eq!(
            answer_result("accept", &approval.request),
            json!({"action": "accept"})
        );
        assert_eq!(
            answer_result("acceptForSession", &approval.request),
            json!({"action": "accept", "_meta": {"persist": "session"}})
        );
        assert_eq!(
            answer_result("decline", &approval.request),
            json!({"action": "decline"})
        );

        // A server's own form cannot be filled in here: a no is all it gets.
        let form = asked(server_request(
            "mcpServer/elicitation/request",
            &json!({"serverName": "docs", "threadId": "t", "mode": "form", "message": "Your API key?",
                "requestedSchema": {"type": "object", "properties": {"key": {"type": "string"}}}}),
            &json!(4),
        ));
        assert_eq!(ids(&form), ["decline"]);
    }

    #[test]
    fn async_questions_require_structured_fields_and_skip_without_a_reply() {
        let chat = running_chat();
        let mut params = json!({
            "threadId": "main", "turnId": "t1",
            "item": {"type":"agentMessage", "id":"m", "delivery":"async", "text":"Status"}
        });
        for fields in [Value::Null, json!([]), json!([{"title":" "}])] {
            params["item"]["questions"] = fields;
            assert!(matches!(
                tell(&chat, "item/completed", params.clone()),
                Some(DriverEvent::AssistantText { text }) if text == "Status"
            ));
        }
        params["item"]["questions"] = json!([{"title":"Where?", "options":["Local"]}]);
        let Some(DriverEvent::ApprovalRequested { approval }) =
            tell(&chat, "item/completed", params)
        else {
            panic!("expected a question")
        };
        assert_eq!(ids(&approval), ["Local"]);
        assert_eq!(
            async_answer("Local", &approval.request).unwrap().as_deref(),
            Some("Answer to \"Where?\": Local")
        );
        assert_eq!(
            async_answer("\0or-question/1:{\"skip\":true}", &approval.request).unwrap(),
            None
        );
        assert!(
            async_answer(
                "\0or-question/1:{\"answers\":[[\"A\",\"B\"]]}",
                &approval.request
            )
            .is_err()
        );
    }

    #[test]
    fn permissions_and_questions_answer_in_their_own_shape() {
        let permissions = json!({"fileSystem": {"write": ["/w/out"]}, "network": null});
        let ask_for = asked(server_request(
            "item/permissions/requestApproval",
            &json!({"cwd": "/w", "itemId": "i", "threadId": "t", "turnId": "u",
                "permissions": permissions, "reason": "write the build output", "startedAtMs": 1}),
            &json!(5),
        ));
        assert_eq!(
            answer_result("accept", &ask_for.request),
            json!({"permissions": permissions, "scope": "turn"})
        );
        assert_eq!(
            answer_result("decline", &ask_for.request),
            json!({"permissions": {}, "scope": "turn"})
        );

        let question = json!({"itemId": "i", "threadId": "t", "turnId": "u", "isBlocking": true,
            "questions": [{"id": "q1", "header": "DB", "question": "Which database?",
                "options": [{"label": "Postgres", "description": "x"}, {"label": "SQLite", "description": "y"}]}]});
        let approval = asked(server_request(
            "item/tool/requestUserInput",
            &question,
            &json!(6),
        ));
        assert_eq!(approval.spec.kind, DecisionKind::Question);
        assert_eq!(ids(&approval), ["Postgres", "SQLite"]);
        assert_eq!(
            answer_result("SQLite", &approval.request),
            json!({"answers": {"q1": {"answers": ["SQLite"]}}})
        );
        let two = json!({"questions": [question["questions"][0].clone(),
            {"id": "q2", "question": "Name it"}]});
        let approval = asked(server_request(
            "item/tool/requestUserInput",
            &two,
            &json!(9),
        ));
        assert_eq!(
            structured_input_result(
                "\0or-question/1:{\"answers\":[[\"SQLite\"],[\"local db\"]]}",
                &approval.request
            )
            .unwrap(),
            Some(
                json!({"answers": {"q1": {"answers": ["SQLite"]}, "q2": {"answers": ["user_note: local db"]}}})
            )
        );
        assert_eq!(
            structured_input_result("\0or-question/1:{\"skip\":true}", &approval.request).unwrap(),
            Some(json!({"answers": {}}))
        );
        let secret = json!({"questions": [{"id": "q", "isSecret": true}]});
        assert!(matches!(
            server_request("item/tool/requestUserInput", &secret, &json!(10)),
            Incoming::Refuse { .. }
        ));
    }

    #[test]
    fn a_request_nobody_here_serves_is_refused_not_left_waiting() {
        assert!(matches!(
            server_request("attestation/generate", &json!({}), &json!(2)),
            Incoming::Refuse {
                code: METHOD_NOT_FOUND,
                ..
            }
        ));
        // The first protocol's words, for the builds that still speak it.
        let argv = asked(server_request(
            "execCommandApproval",
            &json!({"callId": "c", "command": ["git", "status"], "cwd": "/w", "parsedCmd": []}),
            &json!("r-1"),
        ));
        assert_eq!(argv.harness_ref, "\"r-1\"");
        assert_eq!(argv.request["input"]["command"], "git status");
        assert_eq!(
            answer_result("accept", &argv.request),
            json!({"decision": "approved"})
        );
        assert_eq!(
            answer_result("cancel", &argv.request),
            json!({"decision": "abort"})
        );
    }

    #[test]
    fn host_call_ids_live_above_any_server_request_id() {
        // F9's fix is the base itself: host ids must start outside the
        // small range a real app-server numbers its own requests from.
        // Const-checked so the check rides the build, not the run.
        const _: () = assert!(
            HOST_CALL_ID_BASE > 1_000_000,
            "host call ids must live far above the server's own id space"
        );
    }

    #[test]
    fn a_server_request_id_cannot_wake_a_host_call() {
        // F9: a response frame carrying a server request id (the range
        // the old 1..n host ids occupied) must find no waiter; the host
        // call keeps waiting for its real answer.
        let pending = PendingCalls::new();
        let call_id = HOST_CALL_ID_BASE + 3;
        let (tx, rx) = oneshot::channel();
        pending.register(call_id, tx);
        let misrouted = pending.deliver(2, json!({"id": 2, "result": {"decision": "accept"}}));
        assert!(!misrouted, "a server id must not match a host call");
        assert!(!pending.is_empty(), "the host call must still be waiting");
        // The real response still routes, with the right body.
        assert!(pending.deliver(
            call_id,
            json!({"id": call_id, "result": {"turn": {"id": "t-1"}}}),
        ));
        let frame = rx.blocking_recv().expect("the waiter got its response");
        let expected = json!("t-1");
        assert_eq!(frame.pointer("/result/turn/id"), Some(&expected));
    }

    #[tokio::test]
    async fn a_timed_out_call_leaves_no_waiter_behind() {
        // F15: the entry must go when the timeout fires, not when (if
        // ever) a response arrives for it.
        let pending = PendingCalls::new();
        let (tx, rx) = oneshot::channel();
        pending.register(HOST_CALL_ID_BASE, tx);
        let result = pending
            .await_response(
                HOST_CALL_ID_BASE,
                rx,
                "model/list",
                Duration::from_millis(50),
                false,
            )
            .await;
        assert!(result.is_err());
        assert!(pending.is_empty(), "the timed-out call leaked its waiter");
    }

    #[tokio::test]
    async fn a_managed_rpc_error_keeps_its_method_and_code_without_provider_diagnostics() {
        let pending = PendingCalls::new();
        for managed in [false, true] {
            let (tx, rx) = oneshot::channel();
            pending.register(HOST_CALL_ID_BASE, tx);
            pending.deliver(
                HOST_CALL_ID_BASE,
                json!({"id": HOST_CALL_ID_BASE,
                       "error": {"code": -32603, "message": "could not read profile/auth.json"}}),
            );
            let error = pending
                .await_response(HOST_CALL_ID_BASE, rx, "thread/start", CALL_TIMEOUT, managed)
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("thread/start (code -32603)"));
            assert_eq!(error.contains("profile/auth.json"), !managed);
        }
    }

    #[test]
    fn an_abandoned_call_cannot_be_answered_late() {
        // F15's write-failure path: the abandoned id drops any late
        // response instead of waking a waiter that no longer exists.
        let pending = PendingCalls::new();
        let (tx, rx) = oneshot::channel();
        pending.register(HOST_CALL_ID_BASE, tx);
        pending.abandon(HOST_CALL_ID_BASE);
        assert!(pending.is_empty());
        assert!(!pending.deliver(
            HOST_CALL_ID_BASE,
            json!({"id": HOST_CALL_ID_BASE, "result": {}}),
        ));
        drop(rx);
    }
}
