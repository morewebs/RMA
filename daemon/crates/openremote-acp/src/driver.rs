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
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_harness::line_reader::MAX_LINE_BYTES;
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, LineReader, ModelDescriptor, Prompt, Resolution, SessionSettings,
    SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

use crate::config::AcpHarnessConfig;
use crate::protocol::{
    AgentCapabilities, ConfigCategory, HOST_CALL_ID_BASE, IncomingFrame, METHOD_NOT_FOUND_CODE,
    SessionConfig, SessionStreamState, classify_frame, decode_request_id, error_response_frame,
    format_rpc_error, initialize_params, notification_frame, parse_initialize_result,
    parse_session_load_result, parse_session_new_result, permission_cancelled_result,
    permission_selected_result, prompt_response_events, request_frame, result_response_frame,
    session_cancel_params, session_load_params, session_new_params, session_prompt_params,
    session_set_mode_params, session_set_model_params, validate_permission_choice,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const INVALID_PARAMS_CODE: i64 = -32602;
const MAX_BUFFERED_REPLY_BYTES: usize = 1024 * 1024;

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
        method: &str,
        timeout: Duration,
    ) -> Result<Value, DriverError> {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(frame)) => {
                if let Some(error) = frame.get("error") {
                    Err(DriverError::Harness(format_rpc_error(method, error)))
                } else {
                    Ok(frame.get("result").cloned().unwrap_or(Value::Null))
                }
            }
            Ok(Err(_)) => Err(DriverError::Gone),
            Err(_) => {
                self.abandon(id);
                Err(DriverError::Protocol(format!("ACP {method} timed out")))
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

struct Shared {
    child: Option<Arc<AsyncMutex<Child>>>,
    /// Serialized line writer shared between `Driver` and `read_stdout` (which
    /// sends `-32601` error replies to unsupported agent requests) so two
    /// JSON lines never interleave.
    stdin: AsyncMutex<Box<dyn AsyncWrite + Send + Unpin>>,
    pending: PendingCalls,
    /// Open `session/prompt` request ids whose responses mark turn boundaries.
    in_flight_prompts: StdMutex<HashSet<u64>>,
    /// Whether this process was ever sent a message. What it tells before
    /// that is an old conversation read back.
    prompted: AtomicBool,
    /// The permission requests nobody has answered yet, by request id.
    open_permissions: StdMutex<Vec<Value>>,
    /// Active ACP `sessionId` used to drop notifications for unrelated sessions.
    session_id: StdMutex<Option<String>>,
    label: String,
}

impl Shared {
    fn has_prompt(&self) -> bool {
        !self
            .in_flight_prompts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    fn open_permissions(&self) -> std::sync::MutexGuard<'_, Vec<Value>> {
        self.open_permissions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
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
    models: ModelNames,
}

/// Kilo Code's own provider, as its models are listed everywhere in RMA.
const KILO_LISTED: &str = "kilo/";

/// How a chat's models are called by the App, where that is not what RMA
/// lists. Kilo Code on an added account has them under
/// [`crate::kilo_account_provider`].
#[derive(Clone, Debug, Default)]
struct ModelNames {
    kilo_account: Option<String>,
}

impl ModelNames {
    fn of(config: &AcpHarnessConfig, opts: &SpawnOptions) -> Self {
        let account = opts.account.as_ref().filter(|_| config.id == "kilo");
        Self {
            kilo_account: account.map(|account| crate::kilo_account_provider(&account.home)),
        }
    }

    fn for_app(&self, model: &str) -> String {
        match (model.strip_prefix(KILO_LISTED), &self.kilo_account) {
            (Some(name), Some(provider)) => format!("{provider}/{name}"),
            _ => model.to_owned(),
        }
    }

    fn listed(&self, model: String) -> String {
        let name = self
            .kilo_account
            .as_deref()
            .and_then(|provider| model.strip_prefix(provider)?.strip_prefix('/'));
        match name {
            Some(name) => format!("{KILO_LISTED}{name}"),
            None => model,
        }
    }

    fn listed_all(&self, mut models: Vec<ModelDescriptor>) -> Vec<ModelDescriptor> {
        for row in &mut models {
            row.model = self.listed(std::mem::take(&mut row.model));
        }
        models
    }
}

impl Driver {
    /// Spawn the configured ACP CLI, perform `initialize` and `session/new`
    /// (or `session/load` on resume), and emit `DriverEvent::Initialized`.
    pub async fn spawn(
        config: &AcpHarnessConfig,
        resolution: &Resolution,
        mut opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        config
            .validate()
            .map_err(|e| DriverError::Spawn(e.to_string()))?;
        // An entry the person added is an App RMA knows nothing about, so it
        // cannot say how that one is given an account.
        if !config.is_known_app() {
            opts.refuse_account()?;
        }
        // Devin ignores ACP server descriptors and takes MCP configuration
        // from its own settings instead. Do not send unused launch details.
        if config.id == "devin" && config.is_known_app() {
            opts.mcp_servers.clear();
        }
        let connection = opts
            .endpoint
            .take()
            .map(|endpoint| crate::connection::apply(&config.id, &endpoint))
            .transpose()?
            .unwrap_or_default();
        if connection.model.is_some() {
            opts.model.clone_from(&connection.model);
        }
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

        let mut command = app_command(&program);
        command.args(&prefix);
        if let Some(account) = &opts.account {
            command.args(&account.args);
        }
        command
            .args(&config.args)
            .envs(&config.env)
            .current_dir(&opts.cwd);
        connection.set_env(&mut command);

        let models = ModelNames::of(config, &opts);
        Self::start(&config.label, command, opts, None, false, models).await
    }

    /// Spawn a pre-configured ACP [`Command`] directly (used by built-in
    /// wrappers such as Freehand, including WSL2 bridging on Windows). For an
    /// added account the caller has placed its arguments, and has told WSL of
    /// its variables.
    pub async fn spawn_command_with(
        label: &str,
        command: Command,
        opts: SpawnOptions,
        acp_cwd: Option<PathBuf>,
        cli_applied_settings: bool,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        let models = ModelNames::default();
        Self::start(label, command, opts, acp_cwd, cli_applied_settings, models).await
    }

    async fn start(
        label: &str,
        mut command: Command,
        opts: SpawnOptions,
        acp_cwd: Option<PathBuf>,
        cli_applied_settings: bool,
        models: ModelNames,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        validate_spawn_options(label, &opts)?;
        command.envs(opts.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        // Last, so that nothing set before it points at another credential.
        if let Some(account) = &opts.account {
            account.apply(&mut command);
        }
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
        let shared = Arc::new(Shared {
            child: Some(Arc::clone(&child_handle)),
            stdin: AsyncMutex::new(Box::new(stdin)),
            pending: PendingCalls::new(),
            in_flight_prompts: StdMutex::new(HashSet::new()),
            prompted: AtomicBool::new(false),
            open_permissions: StdMutex::default(),
            session_id: StdMutex::new(None),
            label: label.to_string(),
        });

        tokio::spawn(read_stdout(
            LineReader::with_cap(BufReader::new(stdout), MAX_LINE_BYTES),
            tx.clone(),
            Arc::clone(&shared),
        ));
        tokio::spawn(read_stderr(
            LineReader::with_cap(BufReader::new(stderr), MAX_LINE_BYTES),
            tx.clone(),
        ));

        let mut driver = Self {
            shared: Arc::clone(&shared),
            session_id: String::new(),
            next_id: HOST_CALL_ID_BASE,
            capabilities: AgentCapabilities::default(),
            available_models: Vec::new(),
            config: SessionConfig::default(),
            models,
        };

        let boot_result = race_child_death(
            &child_handle,
            label,
            driver.handshake(&opts, &tx, acp_cwd.as_deref(), cli_applied_settings),
        )
        .await;
        if let Err(err) = boot_result {
            let tail = stderr_tail(&mut rx).await;
            discard_child(&child_handle).await;
            return Err(splice_tail(err, &tail));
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
        let label = label.into();
        // There is no process here to give an account to.
        opts.refuse_account()?;
        validate_spawn_options(&label, &opts)?;

        let (tx, rx) = mpsc::channel(256);
        let shared = Arc::new(Shared {
            child: None,
            stdin: AsyncMutex::new(Box::new(writer)),
            pending: PendingCalls::new(),
            in_flight_prompts: StdMutex::new(HashSet::new()),
            prompted: AtomicBool::new(false),
            open_permissions: StdMutex::default(),
            session_id: StdMutex::new(None),
            label,
        });

        tokio::spawn(read_stdout(
            LineReader::with_cap(BufReader::new(reader), line_cap),
            tx.clone(),
            Arc::clone(&shared),
        ));

        let mut driver = Self {
            shared,
            session_id: String::new(),
            next_id: HOST_CALL_ID_BASE,
            capabilities: AgentCapabilities::default(),
            available_models: Vec::new(),
            config: SessionConfig::default(),
            models: ModelNames::default(),
        };
        driver.handshake(&opts, &tx, None, false).await?;
        Ok((driver, rx))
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

    /// Send one user prompt over JSON-RPC (`session/prompt`) without blocking
    /// until turn completion so mid-turn `answer` and `interrupt` calls remain
    /// responsive.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        if !self.capabilities.image_prompt {
            let _ = prompt.text_only(&self.shared.label)?;
        }
        let id = self.allocate_id();
        {
            let mut active = self
                .shared
                .in_flight_prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !active.is_empty() {
                return Err(DriverError::Harness(format!(
                    "{} already has a turn running - wait for it to finish or cancel it first",
                    self.shared.label
                )));
            }
            active.insert(id);
        }
        self.shared.prompted.store(true, Ordering::SeqCst);
        let frame = request_frame(
            id,
            "session/prompt",
            session_prompt_params(&self.session_id, prompt),
        );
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
            let model = self.models.for_app(model);
            self.set_model(&model).await?;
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
            self.available_models = self.models.listed_all(models);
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
        let frame = notification_frame("session/cancel", session_cancel_params(&self.session_id));
        self.shared.write_frame(&frame).await?;
        // ACP has the client answer what the agent still asks. An agent that
        // waits for that answer would never end the turn.
        let open = std::mem::take(&mut *self.shared.open_permissions());
        for id in open {
            let frame = result_response_frame(id, permission_cancelled_result());
            self.shared.write_frame(&frame).await?;
        }
        Ok(())
    }

    /// Answer an agent `session/request_permission` prompt using one of the
    /// native `optionId` values the agent offered.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        let id = decode_request_id(harness_ref)?;
        validate_permission_choice(choice, request)?;
        {
            let mut open = self.shared.open_permissions();
            let Some(at) = open.iter().position(|waiting| *waiting == id) else {
                return Err(DriverError::Harness(
                    "this request was closed when the turn was stopped".into(),
                ));
            };
            open.remove(at);
        }
        let frame = result_response_frame(id, permission_selected_result(choice));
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
        acp_cwd: Option<&std::path::Path>,
        cli_applied_settings: bool,
    ) -> Result<(), DriverError> {
        let session_cwd = acp_cwd.unwrap_or(&opts.cwd);
        let init_result = self
            .call("initialize", initialize_params(env!("CARGO_PKG_VERSION")))
            .await?;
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
                let res = self
                    .call(
                        "session/load",
                        session_load_params(resume_id, session_cwd, &opts.mcp_servers),
                    )
                    .await?;
                parse_session_load_result(resume_id, &res).map_err(DriverError::Protocol)?
            }
            None => {
                let res = self
                    .call(
                        "session/new",
                        session_new_params(session_cwd, &opts.mcp_servers),
                    )
                    .await?;
                parse_session_new_result(&res).map_err(DriverError::Protocol)?
            }
        };

        *self
            .shared
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(session.session_id.clone());

        self.session_id = session.session_id.clone();
        self.available_models = self.models.listed_all(session.available_models);
        self.config = session.config;

        // The mode can change the default model, and the model determines
        // which reasoning levels are available.
        let mut mode_applied = false;
        if let Some(mode) = opts.permission_mode.as_deref() {
            mode_applied = self.set_config(ConfigCategory::Mode, mode).await?;
        }
        if let Some(model) = opts.model.as_deref() {
            let model = self.models.for_app(model);
            if cli_applied_settings {
                if session.model.is_none() {
                    session.model = Some(model);
                }
            } else if self.config.get(ConfigCategory::Model).is_some()
                || session.model.as_deref() != Some(model.as_str())
            {
                self.set_model(&model).await?;
                session.model = Some(model);
            }
        }
        if let Some(mode) = opts.permission_mode.as_deref() {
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

        let _ = tx
            .send(DriverEvent::Initialized {
                session_ref: session.session_id,
                model: self
                    .config
                    .get(ConfigCategory::Model)
                    .map(|option| option.current.clone())
                    .or(session.model)
                    .map(|model| self.models.listed(model)),
                permission_mode: self
                    .config
                    .get(ConfigCategory::Mode)
                    .map(|option| option.current.clone())
                    .or(session.permission_mode),
            })
            .await;
        Ok(())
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
        self.shared
            .pending
            .await_response(id, rx, method, timeout)
            .await
    }
}

fn validate_spawn_options(label: &str, opts: &SpawnOptions) -> Result<(), DriverError> {
    // Whoever starts the process has applied and taken it by now.
    if opts.endpoint.is_some() {
        return Err(DriverError::Harness(
            "this App can't use model connections".to_string(),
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

/// How long after its last words an agent that speaks outside a turn is taken
/// to have finished.
const LATE_WORDS_PAUSE: Duration = Duration::from_secs(1);

async fn read_stdout<R>(
    mut reader: LineReader<BufReader<R>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
) where
    R: AsyncRead + Unpin,
{
    let mut state = SessionStreamState::default();
    let mut reply = String::new();
    loop {
        // Words that come with no turn open have no end to wait for: a short
        // silence ends them.
        let read = if reply.is_empty() || shared.has_prompt() {
            reader.next_line().await
        } else {
            match tokio::time::timeout(LATE_WORDS_PAUSE, reader.next_line()).await {
                Ok(read) => read,
                Err(_) => {
                    if let Some(event) = take_reply(&mut reply) {
                        if tx.send(event).await.is_err() {
                            shared.pending.clear();
                            return;
                        }
                    }
                    continue;
                }
            }
        };
        let line = match read {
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

        match classify_frame(value) {
            IncomingFrame::Response { id, frame } => {
                let was_prompt = shared
                    .in_flight_prompts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                if was_prompt {
                    state.on_turn_finished();
                    for event in take_reply(&mut reply)
                        .into_iter()
                        .chain(prompt_response_events(&frame))
                    {
                        if tx.send(event).await.is_err() {
                            shared.pending.clear();
                            return;
                        }
                    }
                } else {
                    shared.pending.deliver(id, frame);
                }
            }
            IncomingFrame::Notification { method, params } => {
                if method == "session/update" {
                    // session/load can replay old reasoning and tool calls
                    // as well as text, some of it after its answer. Keep
                    // metadata, not transcript items. Once the chat has sent
                    // a message, what arrives is new, turn or no turn.
                    if !shared.prompted.load(Ordering::SeqCst)
                        && matches!(
                            params
                                .pointer("/update/sessionUpdate")
                                .and_then(Value::as_str),
                            Some(
                                "agent_message_chunk"
                                    | "agent_thought_chunk"
                                    | "tool_call"
                                    | "tool_call_update"
                            )
                        )
                    {
                        continue;
                    }
                    let events = state.on_session_update(&params, expected_session.as_deref());
                    let mut output = Vec::new();
                    for event in events {
                        match event {
                            DriverEvent::TextDelta { ref text } => {
                                if reply.len() + text.len() > MAX_BUFFERED_REPLY_BYTES {
                                    output.extend(take_reply(&mut reply));
                                }
                                if text.len() > MAX_BUFFERED_REPLY_BYTES {
                                    output.push(DriverEvent::AssistantText { text: text.clone() });
                                    continue;
                                }
                                reply.push_str(text);
                            }
                            // Save the text above the tool card in transcript order.
                            DriverEvent::ToolStarted { .. } => {
                                output.extend(take_reply(&mut reply))
                            }
                            _ => {}
                        }
                        output.push(event);
                    }
                    for event in output {
                        if tx.send(event).await.is_err() {
                            shared.pending.clear();
                            return;
                        }
                    }
                }
            }
            IncomingFrame::Request { id, method, frame } => {
                if method == "session/request_permission" {
                    match state.on_permission_request(&id, &frame, expected_session.as_deref()) {
                        Some(event) => {
                            shared.open_permissions().push(id.clone());
                            if tx.send(event).await.is_err() {
                                shared.pending.clear();
                                return;
                            }
                        }
                        None => {
                            let reply = error_response_frame(
                                id,
                                INVALID_PARAMS_CODE,
                                "permission request does not match the active ACP session",
                            );
                            let _ = shared.write_frame(&reply).await;
                        }
                    }
                } else {
                    // Reject unadvertised agent-to-client requests so the child
                    // never stalls waiting for a host capability we set to false.
                    let reply = error_response_frame(
                        id,
                        METHOD_NOT_FOUND_CODE,
                        &format!("unsupported ACP client method '{method}'"),
                    );
                    let _ = shared.write_frame(&reply).await;
                }
            }
            IncomingFrame::Ignored => {}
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
    use openremote_core::TurnOutcome;
    use openremote_harness::{Image, McpServer};
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    #[test]
    fn kilo_models_keep_their_names_on_an_account() {
        let mut config = crate::find_preset("hermes").unwrap();
        config.id = "kilo".into();
        let mut opts = SpawnOptions::default();
        let own = ModelNames::of(&config, &opts);
        assert_eq!(own.for_app("kilo/vendor/model"), "kilo/vendor/model");

        opts.account = Some(openremote_harness::AccountLaunch {
            home: "homes/made-up".into(),
            ..Default::default()
        });
        let added = ModelNames::of(&config, &opts);
        let asked = added.for_app("kilo/vendor/model");
        assert_eq!(asked, "rma-kilo-made-up/vendor/model");
        assert_eq!(added.listed(asked), "kilo/vendor/model");
        // Another provider's model stays one, which the account does not have.
        assert_eq!(added.for_app("vendor/model"), "vendor/model");
        for other in ["rma-kilo/model", "rma-kilo-made-up2/model"] {
            assert_eq!(added.listed(other.into()), other);
        }

        config.id = "hermes".into();
        let other = ModelNames::of(&config, &opts);
        assert_eq!(other.for_app("kilo/vendor/model"), "kilo/vendor/model");
    }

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

    /// Plays an agent that has asked for permission and waits for the answer.
    #[tokio::test]
    async fn stop_answers_what_the_agent_still_asks_and_late_words_show() {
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
            let session = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":session["id"],"result":{"sessionId":"s-1"}}),
            )
            .await;
            let words = |text: &str| {
                json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-1",
                    "update":{"sessionUpdate":"agent_message_chunk",
                              "content":{"type":"text","text":text}}}})
            };
            // Read back from an old conversation: nothing for the chat.
            write_json_line(&mut server_write, &words("Old words.")).await;
            let prompt = read_json_line(&mut reader).await;
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{
                    "sessionId":"s-1","toolCall":{"toolCallId":"t-1","title":"Run"},
                    "options":[{"optionId":"yes","name":"Yes","kind":"allow_once"}]}}),
            )
            .await;
            let cancel = read_json_line(&mut reader).await;
            assert_eq!(cancel["method"], "session/cancel");
            let answer = read_json_line(&mut reader).await;
            assert_eq!(answer["id"], 7);
            assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
            write_json_line(
                &mut server_write,
                &json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"cancelled"}}),
            )
            .await;
            write_json_line(&mut server_write, &words("Said later.")).await;
            // Held open: the words must not wait for the process to end.
            let _ = reader.read_line(&mut String::new()).await;
        });
        let (mut driver, mut rx) = Driver::from_streams(
            "Mock ACP",
            client_read,
            client_write,
            MAX_LINE_BYTES,
            SpawnOptions::default(),
        )
        .await
        .expect("handshake succeeds");
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::Initialized { .. }
        ));
        // Let the old words pass before the first message makes any new.
        tokio::time::sleep(Duration::from_millis(100)).await;
        driver.send_prompt(&Prompt::text("go")).await.unwrap();
        let approval = match rx.recv().await.unwrap() {
            DriverEvent::ApprovalRequested { approval } => approval,
            other => panic!("expected ApprovalRequested, got {other:?}"),
        };
        driver.interrupt().await.expect("stops");
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TurnCompleted {
                coarse: TurnOutcome::Interrupted,
                ..
            }
        ));
        assert!(
            driver
                .answer(&approval.harness_ref, "yes", &approval.request)
                .await
                .is_err(),
            "answered already"
        );
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::TextDelta { ref text } if text == "Said later."
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            DriverEvent::AssistantText { ref text } if text == "Said later."
        ));
        driver.shutdown().await.unwrap();
        server.await.unwrap();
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
