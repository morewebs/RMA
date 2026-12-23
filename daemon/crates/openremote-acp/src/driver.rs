//! Persistent ACP session driver over newline-delimited JSON-RPC 2.0 stdio.
//!
//! One child process serves one OpenRemote session:
//! 1. `spawn` starts the validated command with static `config.args` and
//!    `config.env` (no shell; prompts never ride argv), then runs `initialize`
//!    and `session/new` (or `session/load` when resuming) raced against child
//!    exit.
//! 2. `send_prompt` writes a `session/prompt` request and returns immediately
//!    without waiting for the turn to settle. Because ACP `session/prompt`
//!    stays open for the entire turn, awaiting it under the driver lock would
//!    deadlock mid-turn `answer` and `interrupt` calls. When stdout carries
//!    the matching JSON-RPC response, the reader emits `TurnCompleted`.
//! 3. `answer` writes a JSON-RPC 2.0 response carrying the operator's verbatim
//!    native `optionId`. `interrupt` sends the `session/cancel` notification.
//! 4. `shutdown` terminates the child process tree and reaps it with a bounded
//!    wait, matching the other persistent stdio drivers in this workspace.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_core::model::{
    PERMISSION_ACCEPT_EDITS, PERMISSION_AUTO, PERMISSION_BYPASS, PERMISSION_MANUAL,
    PERMISSION_PLAN, normalize_canonical_permission,
};
use openremote_harness::line_reader::MAX_LINE_BYTES;
use openremote_harness::{
    DriverError, DriverEvent, LineReader, ModelDescriptor, Prompt, Resolution, SessionSettings,
    SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

use crate::config::AcpHarnessConfig;
use crate::dialect::{Dialect, INVALID_PARAMS_CODE, Profile, Stream, Turn, answer_result, grok};
use crate::protocol::{
    AgentCapabilities, ConfigCategory, HOST_CALL_ID_BASE, IncomingFrame, SessionConfig,
    classify_frame, decode_request_id, notification_frame, parse_initialize_result,
    parse_session_load_result, parse_session_new_result, request_frame, result_response_frame,
    session_cancel_params, session_load_params, session_new_params, session_prompt_params,
    session_set_mode_params, session_set_model_params,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BUFFERED_REPLY_BYTES: usize = 1024 * 1024;

/// Why a chat did not start, for a caller that has another way to run the App.
#[derive(Clone, Debug, PartialEq)]
pub enum StartFailure {
    /// The program could not be run.
    Spawn,
    /// The program ended, or closed its pipes, before the chat was ready.
    Exited,
    /// A call got no answer in time.
    TimedOut,
    /// The App refused a call.
    Rpc {
        method: String,
        code: i64,
        data: Value,
    },
    /// The App's answer made no sense.
    Protocol,
    /// What was asked for is not on offer.
    Refused,
}

#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct StartError {
    pub failure: StartFailure,
    pub error: DriverError,
}

impl From<DriverError> for StartError {
    fn from(error: DriverError) -> Self {
        let failure = match &error {
            DriverError::Spawn(_) => StartFailure::Spawn,
            DriverError::Io(_) | DriverError::Gone => StartFailure::Exited,
            DriverError::Protocol(_) => StartFailure::Protocol,
            DriverError::Harness(_) => StartFailure::Refused,
        };
        Self { failure, error }
    }
}

enum CallError {
    Rpc(Value),
    TimedOut,
    Gone,
}

/// Short-lived client-to-agent RPC calls in flight (handshake, settings).
///
/// A call that fails to write or times out removes its entry immediately so
/// dead senders never accumulate over a long session. When stdout closes,
/// `clear` drops every remaining waiter so callers fail fast with `Gone`.
struct PendingCalls {
    map: StdMutex<HashMap<u64, oneshot::Sender<Value>>>,
}

impl PendingCalls {
    fn new() -> Self {
        Self {
            map: StdMutex::new(HashMap::new()),
        }
    }

    fn register(&self, id: u64, waiter: oneshot::Sender<Value>) {
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, waiter);
    }

    fn abandon(&self, id: u64) {
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }

    fn deliver(&self, id: u64, frame: Value) -> bool {
        let waiter = self
            .map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        match waiter {
            Some(waiter) => waiter.send(frame).is_ok(),
            None => false,
        }
    }

    fn clear(&self) {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    async fn await_response(
        &self,
        id: u64,
        rx: oneshot::Receiver<Value>,
        timeout: Duration,
    ) -> Result<Value, CallError> {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(frame)) => {
                if let Some(error) = frame.get("error") {
                    Err(CallError::Rpc(error.clone()))
                } else {
                    Ok(frame.get("result").cloned().unwrap_or(Value::Null))
                }
            }
            Ok(Err(_)) => Err(CallError::Gone),
            Err(_) => {
                self.abandon(id);
                Err(CallError::TimedOut)
            }
        }
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }
}

/// What the reader has learned of the App's own doings.
#[derive(Default)]
struct Live {
    /// The App is in a turn that no prompt of ours holds open.
    turn_open: bool,
    /// The prompt to send when that turn closes, with its request id.
    held: Option<(u64, Value)>,
    /// The App last said it only plans.
    plan_mode: bool,
}

struct Shared {
    child: Option<Arc<AsyncMutex<Child>>>,
    /// Serialized line writer shared between `Driver` and `read_stdout` (which
    /// sends `-32601` error replies to unsupported agent requests) so two
    /// JSON lines never interleave.
    stdin: AsyncMutex<Box<dyn AsyncWrite + Send + Unpin>>,
    pending: PendingCalls,
    /// Open `session/prompt` request ids whose responses mark turn boundaries.
    in_flight_prompts: StdMutex<HashSet<u64>>,
    /// Locked before `in_flight_prompts` where both are needed.
    live: StdMutex<Live>,
    /// Tools a profile lets run without asking.
    allowed_tools: StdMutex<Vec<String>>,
    /// Active ACP `sessionId` used to drop notifications for unrelated sessions.
    session_id: StdMutex<Option<String>>,
    label: String,
}

impl Shared {
    fn new(
        label: String,
        child: Option<Arc<AsyncMutex<Child>>>,
        stdin: Box<dyn AsyncWrite + Send + Unpin>,
        opts: &SpawnOptions,
    ) -> Arc<Self> {
        Arc::new(Self {
            child,
            stdin: AsyncMutex::new(stdin),
            pending: PendingCalls::new(),
            in_flight_prompts: StdMutex::new(HashSet::new()),
            live: StdMutex::new(Live::default()),
            allowed_tools: StdMutex::new(opts.allowed_tools.clone()),
            session_id: StdMutex::new(None),
            label,
        })
    }

    /// Run `read` on one frame with the turn state held still, then take over
    /// what it changed. `response` is the call a response frame answers; `read`
    /// learns whether that was a prompt. Also returns the prompt that waited
    /// for the App's own turn, once it may go out.
    fn read_frame<T>(
        &self,
        stream: &mut Stream,
        response: Option<u64>,
        read: impl FnOnce(&mut Stream, Turn, bool) -> T,
    ) -> (T, Option<(u64, Value)>) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let mut prompts = self
            .in_flight_prompts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let was_prompt = response.is_some_and(|id| prompts.remove(&id));
        let turn = Turn {
            prompting: !prompts.is_empty(),
            held: live.held.is_some(),
        };
        let out = read(stream, turn, was_prompt);
        live.turn_open = stream.turn_open();
        live.plan_mode = stream.plan_mode();
        let released = if live.turn_open {
            None
        } else {
            live.held.take()
        };
        if let Some((id, _)) = &released {
            prompts.insert(*id);
        }
        (out, released)
    }

    async fn write_frame(&self, value: &Value) -> Result<(), DriverError> {
        let mut line = serde_json::to_string(value)
            .map_err(|e| DriverError::Protocol(format!("failed to serialize ACP frame: {e}")))?;
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }
}

/// Live connection to one ACP-speaking coding agent process.
pub struct Driver {
    shared: Arc<Shared>,
    session_id: String,
    next_id: u64,
    capabilities: AgentCapabilities,
    available_models: Vec<ModelDescriptor>,
    config: SessionConfig,
    profile: Profile,
    /// Why the last failed call failed.
    failure: Option<StartFailure>,
}

impl Driver {
    fn new(shared: Arc<Shared>, profile: Profile) -> Self {
        Self {
            shared,
            session_id: String::new(),
            next_id: HOST_CALL_ID_BASE,
            capabilities: AgentCapabilities::default(),
            available_models: Vec::new(),
            config: SessionConfig::default(),
            profile,
            failure: None,
        }
    }

    /// Spawn the configured ACP CLI, perform `initialize` and `session/new`
    /// (or `session/load` on resume), and emit `DriverEvent::Initialized`.
    pub async fn spawn(
        config: &AcpHarnessConfig,
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        config
            .validate()
            .map_err(|e| DriverError::Spawn(e.to_string()))?;
        validate_spawn_options(&config.label, &opts)?;

        let (program, prefix): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
            Resolution::Executable(path) => (path.clone(), Vec::new()),
            Resolution::NodeScript { node, script } => {
                (node.clone(), vec![script.as_os_str().to_os_string()])
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn(format!(
                    "{} CLI ('{}') not found",
                    config.label, config.command
                )));
            }
        };

        let mut command = Command::new(&program);
        command
            .args(&prefix)
            .args(&config.args)
            .envs(&config.env)
            .current_dir(&opts.cwd);

        Self::spawn_command_with(&config.label, command, opts, None, false).await
    }

    /// Spawn a pre-configured ACP [`Command`] directly (used by built-in
    /// wrappers such as Freehand, including WSL2 bridging on Windows).
    pub async fn spawn_command_with(
        label: &str,
        command: Command,
        opts: SpawnOptions,
        acp_cwd: Option<PathBuf>,
        cli_applied_settings: bool,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        Self::start(
            label,
            command,
            opts,
            Profile::default(),
            acp_cwd,
            cli_applied_settings,
        )
        .await
        .map_err(|start| start.error)
    }

    /// Spawn an App that speaks more than standard ACP. The driver sets the
    /// model, effort and permission mode of `opts` over ACP, so the command
    /// line only needs what ACP has no word for.
    pub async fn spawn_with_profile(
        label: &str,
        command: Command,
        opts: SpawnOptions,
        profile: Profile,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), StartError> {
        Self::start(label, command, opts, profile, None, false).await
    }

    async fn start(
        label: &str,
        mut command: Command,
        opts: SpawnOptions,
        profile: Profile,
        acp_cwd: Option<PathBuf>,
        cli_applied_settings: bool,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), StartError> {
        validate_spawn_options(label, &opts)?;
        command.envs(opts.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Suppress console window flashing and isolate Ctrl-C groups on Windows.
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());

        let mut child = command
            .spawn()
            .map_err(|e| DriverError::Spawn(format!("{label}: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| DriverError::Spawn("stderr not piped".into()))?;

        let (tx, mut rx) = mpsc::channel(256);
        let child_handle = Arc::new(AsyncMutex::new(child));
        let shared = Shared::new(
            label.to_string(),
            Some(Arc::clone(&child_handle)),
            Box::new(stdin),
            &opts,
        );

        tokio::spawn(read_stdout(
            LineReader::with_cap(BufReader::new(stdout), MAX_LINE_BYTES),
            tx.clone(),
            Arc::clone(&shared),
            profile.stream(label, &opts),
        ));
        tokio::spawn(read_stderr(
            LineReader::with_cap(BufReader::new(stderr), MAX_LINE_BYTES),
            tx.clone(),
        ));

        let mut driver = Self::new(shared, profile);

        let boot_result = race_child_death(
            &child_handle,
            label,
            driver.handshake(&opts, &tx, acp_cwd.as_deref(), cli_applied_settings),
        )
        .await;
        if let Err(err) = boot_result {
            let exited = matches!(child_handle.lock().await.try_wait(), Ok(Some(_)));
            let mut start = driver.start_error(err);
            if exited && start.failure == StartFailure::Protocol {
                start.failure = StartFailure::Exited;
            }
            let tail = stderr_tail(&mut rx).await;
            discard_child(&child_handle).await;
            // A profile's App gives its reason in the refusal, and its log
            // would bury it.
            let said_why =
                !driver.profile.is_standard() && matches!(start.failure, StartFailure::Rpc { .. });
            if !said_why {
                start.error = splice_tail(start.error, &tail);
            }
            return Err(start);
        }

        Ok((driver, rx))
    }

    /// Connect an ACP driver over arbitrary async byte streams with an explicit
    /// per-line byte limit. Useful for deterministic in-process pipe tests.
    pub async fn from_streams<R, W>(
        label: impl Into<String>,
        reader: R,
        writer: W,
        line_cap: usize,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self::connect(
            label.into(),
            reader,
            writer,
            line_cap,
            opts,
            Profile::default(),
        )
        .await
        .map_err(|start| start.error)
    }

    pub(crate) async fn connect<R, W>(
        label: String,
        reader: R,
        writer: W,
        line_cap: usize,
        opts: SpawnOptions,
        profile: Profile,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), StartError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        validate_spawn_options(&label, &opts)?;

        let (tx, rx) = mpsc::channel(256);
        let stream = profile.stream(&label, &opts);
        let shared = Shared::new(label, None, Box::new(writer), &opts);

        tokio::spawn(read_stdout(
            LineReader::with_cap(BufReader::new(reader), line_cap),
            tx.clone(),
            Arc::clone(&shared),
            stream,
        ));

        let mut driver = Self::new(shared, profile);
        if let Err(error) = driver.handshake(&opts, &tx, None, false).await {
            return Err(driver.start_error(error));
        }
        Ok((driver, rx))
    }

    fn start_error(&mut self, error: DriverError) -> StartError {
        let mut start = StartError::from(error);
        if let Some(failure) = self.failure.take() {
            start.failure = failure;
        }
        start
    }

    /// Active ACP session identifier returned by `session/new` or `session/load`.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Agent capabilities advertised during `initialize`.
    pub fn capabilities(&self) -> &AgentCapabilities {
        &self.capabilities
    }

    /// Models advertised on `session/new` or `session/load`, if any.
    pub fn available_models(&self) -> &[ModelDescriptor] {
        &self.available_models
    }

    /// Replace the tools a profile lets run without asking
    /// (`mcp__<server>__<tool>`). A standard ACP App asks for every tool.
    pub fn set_allowed_tools(&self, tools: Vec<String>) {
        *self
            .shared
            .allowed_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = tools;
    }

    /// Send one user prompt over JSON-RPC (`session/prompt`) without blocking
    /// until turn completion so mid-turn `answer` and `interrupt` calls remain
    /// responsive. While the App works on a turn it started itself, the prompt
    /// waits and goes out when that turn closes.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        if !self.capabilities.image_prompt {
            let _ = prompt.text_only(&self.shared.label)?;
        }
        let id = self.allocate_id();
        let frame = request_frame(
            id,
            "session/prompt",
            session_prompt_params(&self.session_id, prompt),
        );
        {
            let mut live = self.shared.live.lock().unwrap_or_else(|e| e.into_inner());
            let mut active = self
                .shared
                .in_flight_prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !active.is_empty() || live.held.is_some() {
                return Err(DriverError::Harness(format!(
                    "{} already has a turn running - wait for it to finish or cancel it first",
                    self.shared.label
                )));
            }
            if live.turn_open {
                live.held = Some((id, frame));
                return Ok(());
            }
            active.insert(id);
        }
        if let Err(err) = self.shared.write_frame(&frame).await {
            self.shared
                .in_flight_prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
            return Err(err);
        }
        Ok(())
    }

    /// Apply model and effort through the agent's advertised options.
    /// Older agents keep their legacy model RPC.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        if settings.fast.is_some() {
            return Err(DriverError::Harness(format!(
                "{} has no fast mode",
                self.shared.label
            )));
        }
        if settings.effort.is_some()
            && self.config.get(ConfigCategory::Effort).is_none()
            && (settings.model.is_none() || self.config.get(ConfigCategory::Model).is_none())
        {
            return Err(DriverError::Harness(format!(
                "{} does not accept live effort changes over ACP",
                self.shared.label
            )));
        }
        if settings.permission_mode.is_some() {
            return Err(DriverError::Harness(
                "permission mode applies when the chat starts - stop it and resume to change it"
                    .into(),
            ));
        }
        if let Some(model) = &settings.model {
            validate_rpc_word("model", model)?;
        }
        if let Some(effort) = &settings.effort {
            validate_rpc_word("effort", effort)?;
        }
        let prior_model = self
            .config
            .get(ConfigCategory::Model)
            .map(|option| option.current.clone());
        let prior_effort = self
            .config
            .get(ConfigCategory::Effort)
            .map(|option| option.current.clone());
        if let Some(model) = &settings.model {
            self.set_model(model).await?;
        }
        if let Some(effort) = &settings.effort {
            let error = match self.set_config(ConfigCategory::Effort, effort).await {
                Ok(true) => return Ok(()),
                Ok(false) => DriverError::Harness(format!(
                    "{} does not offer reasoning effort for this model",
                    self.shared.label
                )),
                Err(error) => error,
            };
            // A combined PATCH must not leave the process on a new model
            // while the supervisor rolls the stored settings back.
            if settings.model.is_some() {
                if let Some(model) = prior_model {
                    self.set_model(&model).await?;
                }
                if let Some(effort) = prior_effort {
                    self.set_config(ConfigCategory::Effort, &effort).await?;
                }
            }
            return Err(error);
        }
        Ok(())
    }

    async fn set_model(&mut self, model: &str) -> Result<(), DriverError> {
        if !self.set_config(ConfigCategory::Model, model).await? {
            self.call(
                "session/set_model",
                session_set_model_params(&self.session_id, model),
            )
            .await?;
        }
        Ok(())
    }

    /// Returns false only when the agent has no selector for this category.
    async fn set_config(
        &mut self,
        category: ConfigCategory,
        value: &str,
    ) -> Result<bool, DriverError> {
        let Some(option) = self.config.get(category) else {
            return Ok(false);
        };
        if option.current == value {
            return Ok(true);
        }
        let result = self
            .call(
                "session/set_config_option",
                json!({
                    "sessionId": self.session_id, "configId": option.id, "value": value
                }),
            )
            .await?;
        self.config = SessionConfig::parse(&result).ok_or_else(|| {
            DriverError::Protocol("ACP session/set_config_option returned no configOptions".into())
        })?;
        if let Some(models) = self.config.models() {
            self.available_models = models;
        }
        if self
            .config
            .get(category)
            .map(|option| option.current.as_str())
            != Some(value)
        {
            return Err(DriverError::Harness(format!(
                "{} did not apply the requested setting '{value}'",
                self.shared.label
            )));
        }
        Ok(true)
    }

    /// Request cancellation of the running turn via `session/cancel`.
    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        // A prompt still waiting belongs to the turn being stopped.
        self.shared
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .held = None;
        let frame = notification_frame("session/cancel", session_cancel_params(&self.session_id));
        self.shared.write_frame(&frame).await
    }

    /// Answer an agent `session/request_permission` prompt using one of the
    /// native `optionId` values the agent offered, or a profile's question
    /// with the console's reply.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        let id = decode_request_id(harness_ref)?;
        let frame = result_response_frame(id, answer_result(choice, request)?);
        self.shared.write_frame(&frame).await
    }

    /// Kill the child process tree and wait up to 5 seconds to reap it,
    /// repeating the kill once if the process resists.
    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let Some(child) = self.shared.child.as_ref() else {
            let mut stdin = self.shared.stdin.lock().await;
            let _ = stdin.shutdown().await;
            return Ok(None);
        };
        let guard = child.lock().await;
        kill_and_reap(guard).await
    }

    // ---- handshake and RPC plumbing ----

    async fn handshake(
        &mut self,
        opts: &SpawnOptions,
        tx: &mpsc::Sender<DriverEvent>,
        acp_cwd: Option<&Path>,
        cli_applied_settings: bool,
    ) -> Result<(), DriverError> {
        let session_cwd = self.profile.session_cwd(acp_cwd.unwrap_or(&opts.cwd));
        let init_params = self.profile.initialize_params(env!("CARGO_PKG_VERSION"));
        let init_result = self.call("initialize", init_params).await?;
        let capabilities = parse_initialize_result(&init_result).map_err(DriverError::Protocol)?;

        let mut session = match opts.resume.as_deref() {
            Some(resume_id) => {
                if !capabilities.load_session {
                    return Err(DriverError::Harness(format!(
                        "{} does not advertise ACP session/load resume support",
                        self.shared.label
                    )));
                }
                // Set expected session before calling `session/load` so replay
                // updates emitted during loading are matched against it.
                *self
                    .shared
                    .session_id
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(resume_id.to_string());
                let res = self.load_session(resume_id, &session_cwd, opts).await?;
                parse_session_load_result(resume_id, &res).map_err(DriverError::Protocol)?
            }
            None => {
                let params = self.profile.session_params(
                    session_new_params(&session_cwd, &opts.mcp_servers),
                    opts.permission_mode.as_deref(),
                );
                let res = self.call("session/new", params).await?;
                let res = self.profile.session_result(res);
                parse_session_new_result(&res).map_err(DriverError::Protocol)?
            }
        };

        *self
            .shared
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(session.session_id.clone());

        self.session_id = session.session_id.clone();
        self.available_models = session.available_models;
        self.config = session.config;

        // The mode can change the default model, and the model determines
        // which reasoning levels are available.
        let standard_mode = opts
            .permission_mode
            .as_deref()
            .filter(|_| self.profile.is_standard());
        let mut mode_applied = false;
        if let Some(mode) = standard_mode {
            mode_applied = self.set_config(ConfigCategory::Mode, mode).await?;
        }
        if let Some(model) = opts.model.as_deref() {
            if cli_applied_settings {
                if session.model.is_none() {
                    session.model = Some(model.to_string());
                }
            } else if self.config.get(ConfigCategory::Model).is_some()
                || session.model.as_deref() != Some(model)
            {
                self.set_model(model).await?;
                session.model = Some(model.to_string());
            }
        }
        if let Some(mode) = standard_mode {
            if session.permission_mode.as_deref() != Some(mode) {
                if !mode_applied {
                    self.call(
                        "session/set_mode",
                        session_set_mode_params(&self.session_id, mode),
                    )
                    .await?;
                }
                session.permission_mode = Some(mode.to_string());
            }
        }

        if let Some(effort) = opts.effort.as_deref() {
            if !cli_applied_settings {
                self.set_config(ConfigCategory::Effort, effort).await?;
            }
        }
        self.capabilities = capabilities;
        let mut note = None;
        if !self.profile.is_standard() {
            let current = session.permission_mode.take();
            (session.permission_mode, note) = self
                .apply_mode(opts.permission_mode.as_deref(), current.as_deref())
                .await?;
        }

        let _ = tx
            .send(DriverEvent::Initialized {
                session_ref: session.session_id,
                model: self
                    .config
                    .get(ConfigCategory::Model)
                    .map(|option| option.current.clone())
                    .or(session.model),
                permission_mode: self
                    .config
                    .get(ConfigCategory::Mode)
                    .map(|option| option.current.clone())
                    .or(session.permission_mode),
            })
            .await;
        if let Some(text) = note {
            let _ = tx.send(DriverEvent::Note { text }).await;
        }
        Ok(())
    }

    async fn load_session(
        &mut self,
        resume_id: &str,
        cwd: &Path,
        opts: &SpawnOptions,
    ) -> Result<Value, DriverError> {
        let params = |profile: &Profile, cwd: &Path| {
            profile.session_params(
                session_load_params(resume_id, cwd, &opts.mcp_servers),
                opts.permission_mode.as_deref(),
            )
        };
        let first = params(&self.profile, cwd);
        let result = match self.call("session/load", first).await {
            Ok(result) => result,
            Err(error) => {
                let saved = self.saved_folder(resume_id);
                let Some(folder) = saved.filter(|folder| folder.as_os_str() != cwd.as_os_str())
                else {
                    return Err(error);
                };
                self.failure = None;
                let again = params(&self.profile, &folder);
                self.call("session/load", again).await?
            }
        };
        Ok(self.profile.session_result(result))
    }

    /// Where Grok keeps a chat it just said it cannot find.
    fn saved_folder(&self, resume_id: &str) -> Option<PathBuf> {
        match (&self.profile.dialect, &self.failure) {
            (Dialect::Grok { home: Some(home) }, Some(StartFailure::Rpc { data, .. }))
                if data["code"] == "FS_NOT_FOUND" =>
            {
                grok::saved_folder(home, resume_id)
            }
            _ => None,
        }
    }

    /// Put a profile's App in the permission mode RMA asked for. Returns the
    /// mode it is in, in RMA's words, and what the user should know about it.
    async fn apply_mode(
        &mut self,
        wanted: Option<&str>,
        current: Option<&str>,
    ) -> Result<(Option<String>, Option<String>), DriverError> {
        let grok = matches!(self.profile.dialect, Dialect::Grok { .. });
        let planning = if grok {
            self.shared
                .live
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .plan_mode
        } else {
            current == Some("plan")
        };
        let Some(wanted) = wanted else {
            let mode = if planning {
                Some(PERMISSION_PLAN)
            } else {
                current.and_then(normalize_canonical_permission)
            };
            return Ok((mode.map(String::from), None));
        };
        let Some(mode) = normalize_canonical_permission(wanted) else {
            return Err(DriverError::Harness(format!(
                "{} has no permission mode '{wanted}'",
                self.shared.label
            )));
        };
        // A resumed chat can still be planning from before.
        let leave_plan = planning.then_some("default");
        let native = match mode {
            PERMISSION_PLAN => Some("plan"),
            _ if grok => leave_plan,
            PERMISSION_MANUAL => Some("default"),
            PERMISSION_ACCEPT_EDITS => Some("accept-edits"),
            PERMISSION_AUTO => Some("auto"),
            // Antigravity takes this one on its command line.
            PERMISSION_BYPASS => leave_plan,
            _ => None,
        };
        let applied = match native {
            Some(native) => self.set_mode(native).await,
            None => Ok(()),
        };
        let Err(error) = applied else {
            return Ok((Some(mode.to_string()), None));
        };
        let refused = matches!(
            self.failure,
            Some(StartFailure::Rpc {
                code: INVALID_PARAMS_CODE,
                ..
            })
        );
        if native != Some("auto") || !refused {
            return Err(error);
        }
        // Never looser than asked for: without Auto, the App asks.
        self.failure = None;
        self.set_mode("default").await?;
        let note = format!(
            "{} can't use Auto on this computer, so it runs in Manual.",
            self.shared.label
        );
        Ok((Some(PERMISSION_MANUAL.to_string()), Some(note)))
    }

    async fn set_mode(&mut self, mode: &str) -> Result<(), DriverError> {
        let params = session_set_mode_params(&self.session_id, mode);
        self.call("session/set_mode", params).await.map(drop)
    }

    fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, DriverError> {
        self.call_within(method, params, CALL_TIMEOUT).await
    }

    async fn call_within(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, DriverError> {
        let id = self.allocate_id();
        let (tx, rx) = oneshot::channel();
        self.shared.pending.register(id, tx);
        let frame = request_frame(id, method, params);
        if let Err(err) = self.shared.write_frame(&frame).await {
            self.shared.pending.abandon(id);
            return Err(err);
        }
        let error = match self.shared.pending.await_response(id, rx, timeout).await {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        let (failure, error) = match error {
            CallError::Rpc(error) => (
                StartFailure::Rpc {
                    method: method.to_string(),
                    code: error["code"].as_i64().unwrap_or(0),
                    data: error["data"].clone(),
                },
                DriverError::Harness(self.profile.rpc_error(&self.shared.label, method, &error)),
            ),
            CallError::TimedOut => (
                StartFailure::TimedOut,
                DriverError::Protocol(format!("ACP {method} timed out")),
            ),
            CallError::Gone => (StartFailure::Exited, DriverError::Gone),
        };
        self.failure = Some(failure);
        Err(error)
    }
}

fn validate_spawn_options(label: &str, opts: &SpawnOptions) -> Result<(), DriverError> {
    if opts.endpoint.is_some() {
        return Err(DriverError::Harness(
            "custom endpoints are not available for ACP apps".to_string(),
        ));
    }
    if opts.fast {
        return Err(DriverError::Harness(format!("{label} has no fast mode")));
    }
    if let Some(resume) = opts.resume.as_deref() {
        validate_rpc_word("resume", resume)?;
    }
    if let Some(model) = opts.model.as_deref() {
        validate_rpc_word("model", model)?;
    }
    if let Some(effort) = opts.effort.as_deref() {
        validate_rpc_word("effort", effort)?;
    }
    if let Some(mode) = opts.permission_mode.as_deref() {
        validate_rpc_word("permission_mode", mode)?;
    }
    Ok(())
}

fn validate_rpc_word(field: &str, value: &str) -> Result<(), DriverError> {
    if value.trim().is_empty() {
        return Err(DriverError::Spawn(format!("{field} must not be empty")));
    }
    if value.contains('\0') {
        return Err(DriverError::Spawn(format!(
            "{field} must not contain NUL bytes"
        )));
    }
    Ok(())
}

async fn read_stdout<R>(
    mut reader: LineReader<BufReader<R>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
    mut stream: Stream,
) where
    R: AsyncRead + Unpin,
{
    let mut reply = String::new();
    loop {
        let line = match reader.next_line().await {
            Ok(None) => break,
            Ok(Some(line)) => line,
            Err(err) => {
                let _ = tx
                    .send(DriverEvent::Stderr {
                        line: format!("stdout read error: {err}"),
                    })
                    .await;
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let expected_session = shared
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        let session = expected_session.as_deref();

        let (mut output, answer, released) = match classify_frame(value) {
            IncomingFrame::Response { id, frame } => {
                let (events, released) =
                    shared.read_frame(&mut stream, Some(id), |stream, turn, was_prompt| {
                        if was_prompt {
                            return Some(stream.on_prompt_response(&frame, session, turn));
                        }
                        stream.on_response(&frame);
                        None
                    });
                let Some(events) = events else {
                    shared.pending.deliver(id, frame);
                    continue;
                };
                let output: Vec<_> = take_reply(&mut reply).into_iter().chain(events).collect();
                (output, None, released)
            }
            IncomingFrame::Notification { method, params } => {
                let (events, released) = shared.read_frame(&mut stream, None, |stream, turn, _| {
                    stream.on_notification(&method, &params, session, turn)
                });
                (in_transcript_order(&mut reply, events), None, released)
            }
            IncomingFrame::Request { id, method, frame } => {
                let allowed = shared
                    .allowed_tools
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let (step, released) = shared.read_frame(&mut stream, None, |stream, turn, _| {
                    stream.on_request(&id, &method, &frame, session, turn, &allowed)
                });
                (step.events, step.reply, released)
            }
            IncomingFrame::Ignored => continue,
        };
        if released.is_some() {
            output.extend(take_reply(&mut reply));
        }
        for event in output {
            if tx.send(event).await.is_err() {
                shared.pending.clear();
                return;
            }
        }
        if let Some(answer) = answer {
            let _ = shared.write_frame(&answer).await;
        }
        if let Some((id, prompt)) = released {
            if let Err(error) = shared.write_frame(&prompt).await {
                shared
                    .in_flight_prompts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                let _ = tx
                    .send(DriverEvent::TurnCompleted {
                        subtype: "error".to_string(),
                        coarse: TurnOutcome::Failed,
                        is_error: true,
                        error_message: Some(format!("The message could not be sent: {error}")),
                    })
                    .await;
            }
        }
    }
    shared.pending.clear();
    shared
        .in_flight_prompts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    if let Some(event) = take_reply(&mut reply) {
        let _ = tx.send(event).await;
    }
    let _ = tx.send(DriverEvent::StdoutClosed).await;
}

/// Stream text as it comes, and save it whole above whatever follows it.
fn in_transcript_order(reply: &mut String, events: Vec<DriverEvent>) -> Vec<DriverEvent> {
    let mut output = Vec::new();
    for event in events {
        match event {
            DriverEvent::TextDelta { ref text } => {
                if reply.len() + text.len() > MAX_BUFFERED_REPLY_BYTES {
                    output.extend(take_reply(reply));
                }
                if text.len() > MAX_BUFFERED_REPLY_BYTES {
                    output.push(DriverEvent::AssistantText { text: text.clone() });
                    continue;
                }
                reply.push_str(text);
            }
            // A subagent's call sits on a card that is already there.
            DriverEvent::ToolStarted {
                parent_call_id: None,
                ..
            }
            | DriverEvent::TurnCompleted { .. } => output.extend(take_reply(reply)),
            _ => {}
        }
        output.push(event);
    }
    output
}

fn take_reply(reply: &mut String) -> Option<DriverEvent> {
    (!reply.is_empty()).then(|| DriverEvent::AssistantText {
        text: std::mem::take(reply),
    })
}

async fn read_stderr<R>(mut reader: LineReader<BufReader<R>>, tx: mpsc::Sender<DriverEvent>)
where
    R: AsyncRead + Unpin,
{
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

async fn kill_and_reap(
    mut child: tokio::sync::MutexGuard<'_, Child>,
) -> Result<Option<i32>, DriverError> {
    kill_tree(&mut child).await;
    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => Ok(status.code()),
        Ok(Err(err)) => Err(err.into()),
        Err(_) => {
            kill_tree(&mut child).await;
            let status = child.wait().await?;
            Ok(status.code())
        }
    }
}

/// Race the boot handshake against premature child exit so a broken install
/// reports immediately instead of waiting for `CALL_TIMEOUT`.
async fn race_child_death<T>(
    child: &Arc<AsyncMutex<Child>>,
    label: &str,
    call: impl Future<Output = Result<T, DriverError>>,
) -> Result<T, DriverError> {
    let mut guard = child.lock().await;
    tokio::select! {
        result = call => result,
        waited = guard.wait() => Err(DriverError::Protocol(match waited {
            Ok(status) => format!("{label} exited during ACP handshake ({status})"),
            Err(err) => format!("{label} exited during ACP handshake (exit unreadable: {err})"),
        })),
    }
}

/// Gather up to the last four stderr lines emitted around a handshake failure.
async fn stderr_tail(rx: &mut mpsc::Receiver<DriverEvent>) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let mut lines: Vec<String> = Vec::new();
    while tokio::time::Instant::now() < deadline {
        match rx.try_recv() {
            Ok(DriverEvent::Stderr { line }) => {
                lines.push(line);
                if lines.len() > 4 {
                    lines.remove(0);
                }
            }
            Ok(DriverEvent::StdoutClosed) => {
                // Give stderr reader a brief moment to finish draining after exit.
                tokio::time::sleep(Duration::from_millis(20)).await;
                while let Ok(ev) = rx.try_recv() {
                    if let DriverEvent::Stderr { line } = ev {
                        lines.push(line);
                        if lines.len() > 4 {
                            lines.remove(0);
                        }
                    }
                }
                break;
            }
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Disconnected) => break,
            Err(mpsc::error::TryRecvError::Empty) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
    lines.join("; ")
}

fn splice_tail(error: DriverError, tail: &str) -> DriverError {
    if tail.is_empty() {
        return error;
    }
    let message = match error {
        DriverError::Protocol(message) => message,
        other => other.to_string(),
    };
    DriverError::Protocol(format!("{message}; {tail}"))
}

async fn discard_child(child: &Arc<AsyncMutex<Child>>) {
    let mut guard = child.lock().await;
    kill_tree(&mut guard).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), guard.wait()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::METHOD_NOT_FOUND_CODE;
    use openremote_harness::{Image, McpServer};
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    async fn read_json_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Value {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.expect("read line");
        assert!(n > 0, "unexpected EOF waiting for client frame");
        serde_json::from_str(&line).expect("valid json line")
    }

    async fn write_json_line<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) {
        let mut line = serde_json::to_string(value).unwrap();
        line.push('\n');
        writer.write_all(line.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();
    }

    #[tokio::test]
    async fn full_duplex_turn_with_updates_permission_and_unsupported_request() {
        let (client_read, mut server_write) = tokio::io::duplex(16 * 1024);
        let (mut server_read, client_write) = tokio::io::duplex(16 * 1024);

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_read);

            // 1. initialize
            let init = read_json_line(&mut reader).await;
            assert_eq!(init["jsonrpc"], "2.0");
            assert_eq!(init["method"], "initialize");
            assert_eq!(init["params"]["protocolVersion"], 1);
            assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": init["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": { "image": false }
                        },
                        "agentInfo": { "name": "mock-acp", "version": "0.1.0" }
                    }
                }),
            )
            .await;

            // 2. session/new receives mcpServers
            let new_sess = read_json_line(&mut reader).await;
            assert_eq!(new_sess["method"], "session/new");
            assert_eq!(new_sess["params"]["mcpServers"][0]["name"], "openremote");
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": new_sess["id"],
                    "result": {
                        "sessionId": "acp-sess-1",
                        "models": { "currentModelId": "demo-model" }
                    }
                }),
            )
            .await;

            // 3. session/prompt
            let prompt = read_json_line(&mut reader).await;
            assert_eq!(prompt["method"], "session/prompt");
            assert_eq!(prompt["params"]["sessionId"], "acp-sess-1");
            assert_eq!(prompt["params"]["prompt"][0]["text"], "Fix tests");
            let prompt_id = prompt["id"].clone();

            // Stream thought + tool_call
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "acp-sess-1",
                        "update": {
                            "sessionUpdate": "agent_thought_chunk",
                            "content": { "type": "text", "text": "inspecting" }
                        }
                    }
                }),
            )
            .await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "acp-sess-1",
                        "update": {
                            "sessionUpdate": "tool_call",
                            "toolCallId": "tool-1",
                            "title": "Run cargo test",
                            "kind": "execute",
                            "status": "pending",
                            "rawInput": { "command": "cargo test" }
                        }
                    }
                }),
            )
            .await;

            // Unadvertised agent-to-client call must receive -32601 automatically.
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "fs/read_text_file",
                    "params": { "path": "Cargo.toml" }
                }),
            )
            .await;
            let unsupported = read_json_line(&mut reader).await;
            assert_eq!(unsupported["id"], 1);
            assert_eq!(unsupported["error"]["code"], METHOD_NOT_FOUND_CODE);

            // Permission request with string id and native option ids.
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": "perm-42",
                    "method": "session/request_permission",
                    "params": {
                        "sessionId": "acp-sess-1",
                        "toolCall": { "toolCallId": "tool-1", "title": "Run cargo test" },
                        "options": [
                            { "optionId": "native_allow_once", "name": "Allow once", "kind": "allow_once" },
                            { "optionId": "native_reject", "name": "Reject", "kind": "reject_once" }
                        ]
                    }
                }),
            )
            .await;
            let perm_reply = read_json_line(&mut reader).await;
            assert_eq!(perm_reply["jsonrpc"], "2.0");
            assert_eq!(perm_reply["id"], "perm-42");
            assert_eq!(
                perm_reply["result"],
                json!({
                    "outcome": {
                        "outcome": "selected",
                        "optionId": "native_allow_once"
                    }
                })
            );

            // Tool result + text delta + prompt completion
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "acp-sess-1",
                        "update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "tool-1",
                            "status": "completed",
                            "content": [
                                { "type": "content", "content": { "type": "text", "text": "all green" } }
                            ]
                        }
                    }
                }),
            )
            .await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "acp-sess-1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "Done." }
                        }
                    }
                }),
            )
            .await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": { "stopReason": "end_turn" }
                }),
            )
            .await;
        });

        let opts = SpawnOptions {
            cwd: PathBuf::from("/workspace"),
            mcp_servers: vec![McpServer {
                id: "openremote".to_string(),
                command: "openremote-mcp".to_string(),
                args: vec!["--stdio".to_string()],
            }],
            ..Default::default()
        };
        let (mut driver, mut rx) =
            Driver::from_streams("Mock ACP", client_read, client_write, MAX_LINE_BYTES, opts)
                .await
                .expect("handshake succeeds");

        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::Initialized { ref session_ref, ref model, .. }
                if session_ref == "acp-sess-1" && model.as_deref() == Some("demo-model")
        ));

        // Image prompt is refused honestly because `promptCapabilities.image` is false.
        let with_img = Prompt {
            text: "look".to_string(),
            images: vec![Image {
                mime: "image/png".to_string(),
                data: "AA==".to_string(),
                path: None,
            }],
        };
        assert!(driver.send_prompt(&with_img).await.is_err());

        driver
            .send_prompt(&Prompt::text("Fix tests"))
            .await
            .expect("send_prompt succeeds");

        // Second concurrent prompt is refused while the first turn is active.
        assert!(driver.send_prompt(&Prompt::text("second")).await.is_err());

        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::ReasoningDelta { ref text } if text == "inspecting"
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::ToolStarted { ref tool_use_id, ref name, .. }
                if tool_use_id == "tool-1" && name == "Run cargo test"
        ));
        let approval = match rx.recv().await.unwrap() {
            DriverEvent::ApprovalRequested { approval } => approval,
            other => panic!("expected ApprovalRequested, got {other:?}"),
        };
        assert_eq!(approval.harness_ref, "\"perm-42\"");
        // Invented substitute option id is refused without writing on stdin.
        assert!(
            driver
                .answer(&approval.harness_ref, "allow", &approval.request)
                .await
                .is_err()
        );
        driver
            .answer(
                &approval.harness_ref,
                "native_allow_once",
                &approval.request,
            )
            .await
            .expect("native option accepted");

        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::ToolResult { ref text, is_error: false, .. } if text == "all green"
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TextDelta { ref text } if text == "Done."
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::AssistantText { ref text } if text == "Done."
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TurnCompleted { ref subtype, coarse: TurnOutcome::Completed, is_error: false, .. }
                if subtype == "end_turn"
        ));

        server.await.unwrap();
        assert!(driver.shared.pending.is_empty());
        driver.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn overlong_lines_and_invalid_utf8_do_not_kill_reader() {
        let (client_read, mut server_write) = tokio::io::duplex(16 * 1024);
        let (mut server_read, client_write) = tokio::io::duplex(16 * 1024);

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_read);
            let init = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1}}),
            )
            .await;
            let sess = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":sess["id"],"result":{"sessionId":"s-cap"}}),
            )
            .await;

            let prompt = read_json_line(&mut reader).await;
            // Send an over-long line well past the 256-byte cap.
            let mut giant = vec![b'x'; 2048];
            giant.push(b'\n');
            server_write.write_all(&giant).await.unwrap();
            // Send a line with invalid UTF-8 bytes.
            server_write
                .write_all(b"{\"bad\": \"\xff\xfe\"}\n")
                .await
                .unwrap();
            // Follow with a valid update and completion.
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-cap",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "survived" }
                        }
                    }
                }),
            )
            .await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": prompt["id"],
                    "result": { "stopReason": "end_turn" }
                }),
            )
            .await;
        });

        let (mut driver, mut rx) = Driver::from_streams(
            "Cap Test",
            client_read,
            client_write,
            256,
            SpawnOptions::default(),
        )
        .await
        .unwrap();
        let _ = rx.recv().await.unwrap(); // Initialized

        driver.send_prompt(&Prompt::text("hi")).await.unwrap();
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TextDelta { ref text } if text == "survived"
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::AssistantText { ref text } if text == "survived"
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TurnCompleted {
                coarse: TurnOutcome::Completed,
                ..
            }
        ));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn interrupt_sends_notification_without_id_and_settings_validate() {
        let (client_read, mut server_write) = tokio::io::duplex(16 * 1024);
        let (mut server_read, client_write) = tokio::io::duplex(16 * 1024);

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_read);
            let init = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": init["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": { "promptCapabilities": { "image": true } }
                    }
                }),
            )
            .await;
            let sess = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":sess["id"],"result":{"sessionId":"s-int"}}),
            )
            .await;

            // session/set_model
            let set_model = read_json_line(&mut reader).await;
            assert_eq!(set_model["method"], "session/set_model");
            assert_eq!(set_model["params"]["modelId"], "next-model");
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":set_model["id"],"result":{}}),
            )
            .await;

            // session/prompt with image block
            let prompt = read_json_line(&mut reader).await;
            assert_eq!(prompt["params"]["prompt"][0]["type"], "image");
            assert_eq!(prompt["params"]["prompt"][0]["mimeType"], "image/png");

            // session/cancel notification (must NOT carry an id)
            let cancel = read_json_line(&mut reader).await;
            assert_eq!(cancel["method"], "session/cancel");
            assert!(cancel.get("id").is_none());
            assert_eq!(cancel["params"]["sessionId"], "s-int");

            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": prompt["id"],
                    "result": { "stopReason": "cancelled" }
                }),
            )
            .await;
        });

        let (mut driver, mut rx) = Driver::from_streams(
            "Cancel Test",
            client_read,
            client_write,
            MAX_LINE_BYTES,
            SpawnOptions::default(),
        )
        .await
        .unwrap();
        let _ = rx.recv().await.unwrap();

        assert!(
            driver
                .apply_settings(&SessionSettings {
                    fast: Some(true),
                    ..Default::default()
                })
                .await
                .is_err()
        );
        assert!(
            driver
                .apply_settings(&SessionSettings {
                    effort: Some("high".into()),
                    ..Default::default()
                })
                .await
                .is_err()
        );
        assert!(
            driver
                .apply_settings(&SessionSettings {
                    permission_mode: Some("plan".into()),
                    ..Default::default()
                })
                .await
                .is_err()
        );
        driver
            .apply_settings(&SessionSettings {
                model: Some("next-model".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        // Image-only prompt omits empty filler text block when supported.
        driver
            .send_prompt(&Prompt {
                text: String::new(),
                images: vec![Image {
                    mime: "image/png".into(),
                    data: "AAAA".into(),
                    path: None,
                }],
            })
            .await
            .unwrap();
        driver.interrupt().await.unwrap();

        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TurnCompleted {
                ref subtype,
                coarse: TurnOutcome::Interrupted,
                is_error: false,
                ..
            } if subtype == "cancelled"
        ));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn resume_refuses_when_load_session_is_unsupported_and_eof_wakes_waiters() {
        let (client_read, mut server_write) = tokio::io::duplex(4096);
        let (mut server_read, client_write) = tokio::io::duplex(4096);

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_read);
            let init = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1}}),
            )
            .await;
        });

        let opts = SpawnOptions {
            resume: Some("old-session".to_string()),
            ..Default::default()
        };
        let err =
            match Driver::from_streams("NoResume", client_read, client_write, 4096, opts).await {
                Ok(_) => panic!("expected resume refusal when loadSession is false"),
                Err(err) => err,
            };
        assert!(matches!(err, DriverError::Harness(_)));
        server.await.unwrap();

        // Early EOF during initialize fails immediately with Gone.
        let (client_read, server_write) = tokio::io::duplex(1024);
        let (_server_read, client_write) = tokio::io::duplex(1024);
        drop(server_write);
        let err = match tokio::time::timeout(
            Duration::from_secs(2),
            Driver::from_streams(
                "EofTest",
                client_read,
                client_write,
                1024,
                SpawnOptions::default(),
            ),
        )
        .await
        .expect("must not hang on EOF")
        {
            Ok(_) => panic!("expected Gone on EOF"),
            Err(err) => err,
        };
        assert!(matches!(err, DriverError::Gone));
    }

    #[tokio::test]
    async fn modern_session_options_route_model_mode_and_effort() {
        let (client_read, mut server_write) = tokio::io::duplex(8192);
        let (server_read, client_write) = tokio::io::duplex(8192);
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(server_read);
            let init = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 }
                }),
            )
            .await;
            let new = read_json_line(&mut reader).await;
            assert_eq!(new["method"], "session/new");
            let mut options = json!([
                {"type":"select","category":"mode","id":"agent","currentValue":"code",
                 "options":[{"value":"code"},{"value":"plan"}]},
                {"type":"select","category":"model","id":"provider-model","currentValue":"test/one",
                 "options":[{"group":"test","name":"Test","options":[{"value":"test/one"},{"value":"test/two","name":"Two"}]}]}
            ]);
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0", "id": new["id"],
                    "result": { "sessionId": "modern", "configOptions": options }
                }),
            )
            .await;
            for (id, value) in [
                ("agent", "plan"),
                ("provider-model", "test/two"),
                ("reasoning", "high"),
                ("reasoning", "low"),
            ] {
                let change = read_json_line(&mut reader).await;
                assert_eq!(change["method"], "session/set_config_option");
                assert_eq!(
                    change["params"],
                    json!({"sessionId":"modern","configId":id,"value":value})
                );
                if id == "provider-model" {
                    options.as_array_mut().unwrap().push(json!({
                        "type":"select","category":"thought_level","id":"reasoning","currentValue":"low",
                        "options":[{"value":"low"},{"value":"high"}]
                    }));
                }
                for option in options.as_array_mut().unwrap() {
                    if option["id"] == id {
                        option["currentValue"] = json!(value);
                    }
                }
                write_json_line(
                    &mut server_write,
                    &json!({
                        "jsonrpc": "2.0", "id": change["id"], "result": { "configOptions": options }
                    }),
                )
                .await;
            }
            let mut eof = String::new();
            let _ = reader.read_line(&mut eof).await;
        });
        let opts = SpawnOptions {
            model: Some("test/two".into()),
            permission_mode: Some("plan".into()),
            effort: Some("high".into()),
            ..Default::default()
        };
        let (mut driver, mut rx) =
            Driver::from_streams("Modern ACP", client_read, client_write, 8192, opts)
                .await
                .unwrap();
        assert_eq!(
            driver.available_models()[1].display_name.as_deref(),
            Some("Two")
        );
        assert!(
            matches!(rx.recv().await.unwrap(), DriverEvent::Initialized {
            model: Some(model), permission_mode: Some(mode), ..
        } if model == "test/two" && mode == "plan")
        );
        driver
            .apply_settings(&SessionSettings {
                effort: Some("low".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        driver.shutdown().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn resume_via_session_load_applies_spawn_model_and_mode() {
        let (client_read, mut server_write) = tokio::io::duplex(8192);
        let (mut server_read, client_write) = tokio::io::duplex(8192);

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_read);
            let init = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": init["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": { "loadSession": true }
                    }
                }),
            )
            .await;

            let load = read_json_line(&mut reader).await;
            assert_eq!(load["method"], "session/load");
            assert_eq!(load["params"]["sessionId"], "prev-42");
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "prev-42",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "already in the transcript" }
                        }
                    }
                }),
            )
            .await;
            write_json_line(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": load["id"],
                    "result": {
                        "models": { "currentModelId": "old-model" },
                        "modes": { "currentModeId": "default" }
                    }
                }),
            )
            .await;

            let set_model = read_json_line(&mut reader).await;
            assert_eq!(set_model["method"], "session/set_model");
            assert_eq!(set_model["params"]["modelId"], "new-model");
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc": "2.0", "id": set_model["id"], "result": {}}),
            )
            .await;

            let set_mode = read_json_line(&mut reader).await;
            assert_eq!(set_mode["method"], "session/set_mode");
            assert_eq!(set_mode["params"]["modeId"], "plan");
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc": "2.0", "id": set_mode["id"], "result": {}}),
            )
            .await;

            // Keep the server side open until the client shuts down, like a
            // persistent ACP child process, so EOF does not race `Initialized`.
            let mut eof = String::new();
            let _ = reader.read_line(&mut eof).await;
        });

        let opts = SpawnOptions {
            resume: Some("prev-42".to_string()),
            model: Some("new-model".to_string()),
            permission_mode: Some("plan".to_string()),
            ..Default::default()
        };
        let (mut driver, mut rx) =
            Driver::from_streams("ResumeOk", client_read, client_write, 8192, opts)
                .await
                .expect("session/load handshake succeeds");
        assert_eq!(driver.session_id(), "prev-42");
        let first = rx.recv().await.unwrap();
        assert!(
            matches!(
                first,
                DriverEvent::Initialized {
                    ref session_ref,
                    ref model,
                    ref permission_mode
                } if session_ref == "prev-42"
                    && model.as_deref() == Some("new-model")
                    && permission_mode.as_deref() == Some("plan")
            ),
            "expected Initialized event, got {first:?}"
        );
        driver.shutdown().await.unwrap();
        server.await.unwrap();
    }
}
