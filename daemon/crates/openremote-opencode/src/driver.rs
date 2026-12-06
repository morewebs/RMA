//! The OpenCode session driver: one `opencode serve` child per session.
//!
//! Flow: spawn `opencode serve --port 0` (password generated for the
//! child, read back from `OPENCODE_SERVER_PASSWORD`), parse its listening
//! line to detect `Wire::V1` (`/session`, `/event`) vs `Wire::V2`
//! (`/api/session`, `/api/event`), create or resume the session, then
//! subscribe to the SSE event bus and filter by session id. Permissions
//! and questions arrive as events answered over HTTP with OpenCode's own
//! words, and step/usage frames surface context and cost stats.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use uuid::Uuid;

use crate::listen::{Wire, parse_listen_line};

const START_TIMEOUT: Duration = Duration::from_secs(30);

/// A transport error on the event stream is retried while the serve
/// child stays alive: a momentary loopback hiccup must not end a healthy
/// session's stream. Five attempts with doubling
/// backoff starting at 250ms stays well inside the supervisor's stop
/// drain (3s) when the stream dies during a stop, and the child liveness
/// gate means a dead serve never pays the full ladder.
const SSE_RETRY_LIMIT: usize = 5;
const SSE_RETRY_PAUSE: Duration = Duration::from_millis(250);

pub struct Driver {
    child: Arc<AsyncMutex<Child>>,
    client: crate::http::HttpClient,
    session_id: String,
    /// OpenCode's own command names, asked once, the first time a prompt
    /// starts with `/`.
    commands: Option<Vec<String>>,
    wire: Wire,
    /// v2 publishes a step end and an execution end for one turn. The
    /// first boundary closes the turn; a prompt reopens it.
    turn_open: Arc<AtomicBool>,
}

impl Driver {
    pub async fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        let program = match resolution {
            Resolution::Executable(path) => path.clone(),
            Resolution::NodeScript { node, script } => {
                // opencode's npm layout is a native binary; the node form
                // would need the script as argv - not seen in the wild.
                let mut command = Command::new(node);
                command.arg(script);
                return spawn_serve(command, opts).await;
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("opencode CLI not found".to_string()));
            }
        };
        let command = Command::new(program);
        spawn_serve(command, opts).await
    }

    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        if self.wire == Wire::V1 && !prompt.images.is_empty() {
            return Err(DriverError::Harness(
                "Update OpenCode to v2 to send pictures".into(),
            ));
        }
        // A prompt that starts with one of OpenCode's own commands runs it
        // through OpenCode's command endpoint (its template, its
        // `$ARGUMENTS`); anything else is a plain prompt.
        let (path, mut body) =
            if let Some((name, arguments)) = self.leading_command(&prompt.text).await {
                command_call(self.wire, &self.session_id, &name, &arguments)
            } else {
                (
                    session_prompt_path(self.wire, &self.session_id),
                    prompt_body(self.wire, &prompt.text),
                )
            };
        // The v2 prompt and command endpoints both accept data URI files.
        // OpenCode applies the provider and model's own image rules.
        if !prompt.images.is_empty() {
            body["files"] = Value::Array(prompt.images.iter().map(|image| {
                json!({"uri": format!("data:{};base64,{}", image.mime, image.data)})
            }).collect());
        }
        self.turn_open.store(true, Ordering::SeqCst);
        self.client.post(&path, body).await.map(|_| ())
    }

    /// One of OpenCode's terminal commands, through its server: the
    /// terminal parses those itself, so sent as text they would reach the
    /// model as words. Each answers when its call does; the turn the
    /// supervisor opened for it is closed there, so no boundary is waited
    /// for here.
    pub async fn run_command(
        &mut self,
        action: &str,
        _args: &str,
    ) -> Result<openremote_harness::CommandRun, DriverError> {
        use openremote_harness::CommandRun;
        let session = self.session_id.clone();
        match action {
            "compact" => {
                if self.wire != Wire::V2 {
                    return Err(DriverError::Harness(
                        "this OpenCode version compacts only from its own terminal".into(),
                    ));
                }
                self.client
                    .post(&session_compact_path(self.wire, &session), json!({}))
                    .await?;
                Ok(CommandRun::Done(Some("This session was compacted.".into())))
            }
            "undo" => {
                let messages = self
                    .client
                    .get(&session_messages_path(self.wire, &session))
                    .await?;
                let Some(last) = last_user_message(&messages) else {
                    return Ok(CommandRun::Done(Some(
                        "There is nothing to undo yet.".into(),
                    )));
                };
                self.client
                    .post(
                        &session_revert_path(self.wire, &session),
                        json!({"messageID": last}),
                    )
                    .await?;
                Ok(CommandRun::Done(Some(
                    "OpenCode undid the last message and its file changes. /redo brings them back."
                        .into(),
                )))
            }
            "redo" => {
                self.client
                    .post(&session_unrevert_path(self.wire, &session), json!({}))
                    .await?;
                Ok(CommandRun::Done(Some(
                    "OpenCode brought back what /undo took away.".into(),
                )))
            }
            other => Err(DriverError::Harness(format!(
                "OpenCode has no call for /{other} here"
            ))),
        }
    }

    /// `/name rest` when `name` is one of OpenCode's commands.
    async fn leading_command(&mut self, text: &str) -> Option<(String, String)> {
        let rest = text.trim_start().strip_prefix('/')?;
        let (name, arguments) = rest
            .split_once(char::is_whitespace)
            .map(|(n, a)| (n, a.trim()))
            .unwrap_or((rest.trim(), ""));
        if self.commands.is_none() {
            let path = self.wire.path("/command");
            let listed = self.client.get(&path).await.ok()?;
            self.commands = Some(
                command_list(&listed)
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.get("name").and_then(Value::as_str).map(String::from))
                    .collect(),
            );
        }
        self.commands
            .iter()
            .flatten()
            .any(|known| known == name)
            .then(|| (name.to_string(), arguments.to_string()))
    }

    /// v2 takes a model on the live session (`POST /api/session/:id/model`).
    /// Effort and fast have no wire here; v1 takes the model only at
    /// process start. Either case is the start-time error the supervisor
    /// restarts on, so the stored model is what the next process runs.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        if let Some(model) = settings
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
        {
            if self.wire == Wire::V2 {
                self.client
                    .post(
                        &format!("/api/session/{}/model", self.session_id),
                        json!({"model": model_ref(model)}),
                    )
                    .await?;
            } else {
                return Err(start_time_settings());
            }
        }
        if settings.effort.is_some() || settings.fast.is_some() {
            return Err(start_time_settings());
        }
        Ok(())
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        self.client
            .post(
                &session_interrupt_path(self.wire, &self.session_id),
                json!({}),
            )
            .await?;
        Ok(())
    }

    /// Answer with OpenCode's own words: permissions take
    /// `once | always | reject`; questions take the chosen option label.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("permission");
        match kind {
            "question" => {
                self.client
                    .post(
                        &question_reply_path(self.wire, &self.session_id, harness_ref),
                        json!({"answers": [[choice]]}),
                    )
                    .await?;
            }
            "form" => {
                let field = request
                    .get("field")
                    .and_then(Value::as_str)
                    .unwrap_or("answer");
                let value = if request.get("multiple").and_then(Value::as_bool) == Some(true) {
                    json!([choice])
                } else {
                    json!(choice)
                };
                self.client
                    .post(
                        &form_reply_path(self.wire, &self.session_id, harness_ref),
                        json!({"answer": {field: value}}),
                    )
                    .await?;
            }
            _ => {
                // v1 reads `reply`. v2's schema is strict and reads `decision`.
                let body = if self.wire == Wire::V2 {
                    json!({"decision": choice})
                } else {
                    json!({"reply": choice})
                };
                self.client
                    .post(
                        &permission_reply_path(self.wire, &self.session_id, harness_ref),
                        body,
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// Kill the serve child (the session stays in OpenCode's own store).
    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let mut child = self.child.lock().await;
        child.start_kill()?;
        match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(Ok(status)) => Ok(status.code()),
            _ => Ok(None),
        }
    }
}

/// The chat's permission word is OpenCode's own permission config (a JSON
/// object such as `{"edit":"ask","bash":"ask"}`), which `opencode serve`
/// reads from `OPENCODE_PERMISSION` when it starts and merges over the
/// user's own config: the keys it names are this chat's, every other key
/// stays as the user set it. Without this the word was recorded on the
/// chat and never reached OpenCode, so the chat ran on OpenCode's default -
/// which lets edits and commands run without asking - whatever it chose.
///
/// OpenCode silently drops a value it cannot parse, and carries one that
/// parses but breaks its schema (`{"edit":"aks"}`) into its rules unchecked,
/// so a word outside that schema refuses to start rather than run on rules
/// nobody chose. A chat with no word has the variable removed, so one set in
/// the daemon's own environment never stands in for the chat's choice.
fn apply_permission(
    command: &mut Command,
    opts: &SpawnOptions,
) -> Result<Option<String>, DriverError> {
    let Some(word) = opts
        .permission_mode
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
    else {
        command.env_remove("OPENCODE_PERMISSION");
        return Ok(None);
    };
    if !serde_json::from_str::<Value>(word).is_ok_and(|v| is_permission_config(&v)) {
        return Err(DriverError::Spawn(
            "opencode takes its permission setting as its own permission config: a JSON \
             object whose values are \"ask\", \"allow\" or \"deny\", or a map of patterns \
             to those, such as {\"edit\":\"ask\",\"bash\":{\"git *\":\"allow\"}}"
                .into(),
        ));
    }
    command.env("OPENCODE_PERMISSION", word);
    Ok(Some(word.to_string()))
}

/// Forward the chat's MCP servers into OpenCode via `OPENCODE_CONFIG_CONTENT`,
/// matching OpenCode's `opencode.ai/config.json` `mcp.<id>` local server schema.
///
/// When the session carries no MCP servers, the variable is explicitly removed
/// so an ambient `OPENCODE_CONFIG_CONTENT` in the daemon's environment never
/// leaks into the child process.
fn apply_mcp_servers(command: &mut Command, opts: &SpawnOptions) -> Result<(), DriverError> {
    if opts.mcp_servers.is_empty() {
        command.env_remove("OPENCODE_CONFIG_CONTENT");
        return Ok(());
    }
    let mut mcp = serde_json::Map::new();
    for server in &opts.mcp_servers {
        validate_mcp_server(server)?;
        let mut argv = Vec::with_capacity(1 + server.args.len());
        argv.push(server.command.clone());
        argv.extend(server.args.iter().cloned());
        mcp.insert(
            server.id.clone(),
            json!({
                "type": "local",
                "command": argv,
                "enabled": true,
            }),
        );
    }
    let payload = json!({ "mcp": mcp }).to_string();
    command.env("OPENCODE_CONFIG_CONTENT", payload);
    Ok(())
}

fn validate_mcp_server(server: &openremote_harness::McpServer) -> Result<(), DriverError> {
    if server.id.trim().is_empty()
        || server.id != server.id.trim()
        || server
            .id
            .chars()
            .any(|c| c == '\0' || c.is_control() || c.is_whitespace())
    {
        return Err(DriverError::Spawn(format!(
            "opencode MCP server id {:?} is invalid",
            server.id
        )));
    }
    if server.command.trim().is_empty()
        || server.command != server.command.trim()
        || server.command.starts_with('-')
        || server.command.chars().any(|c| c == '\0' || c.is_control())
    {
        return Err(DriverError::Spawn(format!(
            "opencode MCP server '{}' has an invalid command",
            server.id
        )));
    }
    for (index, arg) in server.args.iter().enumerate() {
        if arg.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
            return Err(DriverError::Spawn(format!(
                "opencode MCP server '{}' arg[{index}] contains NUL or line breaks",
                server.id
            )));
        }
    }
    Ok(())
}

/// The keys OpenCode's schema takes as a bare action only, never a map of
/// patterns (its `PermissionConfig`, opencode.ai/config.json).
const ACTION_ONLY_PERMISSIONS: [&str; 5] = [
    "todowrite",
    "question",
    "webfetch",
    "websearch",
    "doom_loop",
];

/// OpenCode's permission object, as its schema states it: each key an action
/// (`ask`, `allow`, `deny`) or, outside the action-only keys, a map of
/// patterns to actions. Any other key is allowed, as the schema allows it,
/// because tools that plugins add are named by their own keys.
fn is_permission_config(config: &Value) -> bool {
    let is_action = |v: &Value| matches!(v.as_str(), Some("ask" | "allow" | "deny"));
    let Some(entries) = config.as_object() else {
        return false;
    };
    entries.iter().all(|(key, rule)| match rule {
        Value::String(_) => is_action(rule),
        Value::Object(patterns) if !ACTION_ONLY_PERMISSIONS.contains(&key.as_str()) => {
            patterns.values().all(is_action)
        }
        _ => false,
    })
}

async fn spawn_serve(
    mut command: Command,
    opts: SpawnOptions,
) -> Result<(Driver, mpsc::Receiver<DriverEvent>), DriverError> {
    let permission_mode = apply_permission(&mut command, &opts)?;
    apply_mcp_servers(&mut command, &opts)?;
    let password = Uuid::new_v4().to_string();
    command
        .args(["serve", "--port", "0", "--hostname", "127.0.0.1"])
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .current_dir(&opts.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A dropped driver never orphans a serve child - the daemon's
        // crash takes its harnesses with it.
        .kill_on_drop(true);
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("opencode: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| DriverError::Spawn("stderr not piped".into()))?;

    // v1: "opencode server listening on http://127.0.0.1:<port>".
    // v2: "server listening on http://127.0.0.1:<port>".
    let mut lines = BufReader::new(stdout);
    let mut buffer = String::new();
    let (wire, port) = loop {
        buffer.clear();
        match tokio::time::timeout(START_TIMEOUT, lines.read_line(&mut buffer)).await {
            Ok(Ok(0)) => {
                return Err(exited_before_listening(stderr).await);
            }
            Ok(Ok(_)) => {
                if let Some(heard) = parse_listen_line(&buffer) {
                    break heard;
                }
            }
            Ok(Err(e)) => return Err(e.into()),
            Err(_) => {
                return Err(DriverError::Protocol(
                    "opencode serve did not listen in time".into(),
                ));
            }
        }
    };
    // Keep draining stdout so the pipe never fills.
    tokio::spawn(async move {
        let mut lines = lines;
        loop {
            let mut scratch = String::new();
            match lines.read_line(&mut scratch).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    let (tx, rx) = mpsc::channel(256);
    let child = Arc::new(AsyncMutex::new(child));
    tokio::spawn(drain_stderr(BufReader::new(stderr), tx.clone()));

    let client = crate::http::HttpClient::new(port, &password);
    // Create (or resume) the session; the id is OpenCode's own. A pinned
    // model takes `{"id", "providerID"}` (verified live against the
    // installed opencode's own 400s - `modelID` is its old shape).
    let mut body = json!({});
    if let Some(model) = &opts.model {
        body["model"] = model_ref(model);
    }
    if let Some(resume) = &opts.resume {
        body["id"] = json!(resume);
    }
    let created = client.post(&session_create_path(wire), body).await?;
    let session_id = created
        .pointer("/data/id")
        .or_else(|| created.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| DriverError::Protocol("opencode session id missing".into()))?
        .to_string();
    if let Some(expected) = &opts.resume {
        if &session_id != expected {
            return Err(DriverError::Protocol(
                "opencode resumed a different session".into(),
            ));
        }
    }
    let _ = tx
        .send(DriverEvent::Initialized {
            session_ref: session_id.clone(),
            model: opts.model.clone(),
            permission_mode,
        })
        .await;

    let turn_open = Arc::new(AtomicBool::new(true));
    let driver = Driver {
        child: Arc::clone(&child),
        client,
        session_id: session_id.clone(),
        commands: None,
        wire,
        turn_open: Arc::clone(&turn_open),
    };
    // The bus watcher: every event for our session rides the driver
    // channel. A clean server-side close of the event connection is a
    // real EOF for this stream: the watcher reports it (StdoutClosed) so
    // the session lands on a recorded boundary instead of Working
    // forever behind a live serve child; a transport error is retried a
    // few times while the serve child stays alive (a momentary loopback
    // hiccup must not fail a healthy session) before the same boundary
    // is reported.
    let watch_client = crate::http::HttpClient::new(port, &password);
    let watch_child = child;
    let event_tx = tx.clone();
    let end_tx = tx.clone();
    let watch_session = session_id.clone();
    let tool_names = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let event_path = event_stream_path(wire);
    tokio::spawn(async move {
        let mut backoff = SSE_RETRY_PAUSE;
        for attempt in 0..SSE_RETRY_LIMIT {
            // Route SSE payloads through one sequential forwarder task so
            // multi-event translations (e.g. ContextUsed + TurnCost before
            // TurnCompleted) and stream EOF always preserve strict FIFO order.
            let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<Value>();
            let forward_tx = event_tx.clone();
            let forward_session = watch_session.clone();
            let forward_tools = Arc::clone(&tool_names);
            let forward_open = Arc::clone(&turn_open);
            let forwarder = tokio::spawn(async move {
                while let Some(event) = raw_rx.recv().await {
                    remember_tool(&forward_tools, &event);
                    let event = with_remembered_tool(&forward_tools, event);
                    for mapped in map_events(&event, &forward_session) {
                        if matches!(mapped, DriverEvent::TurnCompleted { .. })
                            && !forward_open.swap(false, Ordering::SeqCst)
                        {
                            continue;
                        }
                        if forward_tx.send(mapped).await.is_err() {
                            return;
                        }
                    }
                }
            });
            let result = watch_client
                .sse(&event_path, move |event| {
                    let _ = raw_tx.send(event);
                })
                .await;
            let _ = forwarder.await;
            match result {
                Ok(()) => break,
                Err(_)
                    if attempt + 1 < SSE_RETRY_LIMIT && watch_child_alive(&watch_child).await =>
                {
                    tokio::time::sleep(backoff).await;
                    backoff *= 2;
                }
                Err(_) => break,
            }
        }
        let _ = end_tx.send(DriverEvent::StdoutClosed).await;
    });
    Ok((driver, rx))
}

/// Whether the serve child is still with us. A stopped/killed child
/// means the stream's death is the process's death: the pump's own
/// boundary events cover it, and the watcher must simply end (harness
/// audit F2).
async fn watch_child_alive(child: &Arc<AsyncMutex<Child>>) -> bool {
    let mut child = child.lock().await;
    child
        .try_wait()
        .map(|status| status.is_none())
        .unwrap_or(false)
}

/// Map one bus event for our session onto zero or more driver events.
///
/// Step completion and usage/message events can report context usage,
/// thinking tokens, and USD spend alongside the turn boundary; returning a
/// list keeps usage events strictly ordered ahead of `TurnCompleted`.
fn map_events(event: &Value, session_id: &str) -> Vec<DriverEvent> {
    // v2 frames the payload as `data`; v1 and the fixture used `properties`.
    let Some(properties) = event.get("data").or_else(|| event.get("properties")) else {
        return Vec::new();
    };
    if event_session(properties) != Some(session_id) {
        return Vec::new();
    }
    let Some(kind) = event.get("type").and_then(Value::as_str) else {
        return Vec::new();
    };
    match kind {
        "session.next.step.started" | "session.step.started" => properties
            .pointer("/model/id")
            .and_then(Value::as_str)
            .map(|model| {
                vec![DriverEvent::ModelReported {
                    model: properties
                        .pointer("/model/providerID")
                        .and_then(Value::as_str)
                        .filter(|provider| !provider.is_empty())
                        .map_or_else(
                            || model.to_string(),
                            |provider| crate::model_key(provider, model),
                        ),
                }]
            })
            .unwrap_or_default(),
        "session.next.text.delta" | "session.text.delta" => properties
            .get("delta")
            .and_then(Value::as_str)
            .map(|text| {
                vec![DriverEvent::TextDelta {
                    text: text.to_string(),
                }]
            })
            .unwrap_or_default(),
        "session.next.text.ended" | "session.text.ended" => properties
            .get("text")
            .and_then(Value::as_str)
            .map(|text| {
                vec![DriverEvent::AssistantText {
                    text: text.to_string(),
                }]
            })
            .unwrap_or_default(),
        "session.next.tool.called" | "session.tool.called" => vec![DriverEvent::ToolStarted {
            tool_use_id: tool_id(properties),
            name: tool_name(properties),
            input: properties.get("input").cloned().unwrap_or(Value::Null),
        }],
        "session.next.tool.success"
        | "session.next.tool.failed"
        | "session.tool.success"
        | "session.tool.failed" => {
            let failed = kind.ends_with("failed");
            vec![DriverEvent::ToolResult {
                tool_use_id: tool_id(properties),
                name: tool_name(properties),
                text: tool_text(properties),
                is_error: failed,
                images: Vec::new(),
            }]
        }
        "session.reasoning.delta" => properties
            .get("delta")
            .and_then(Value::as_str)
            .map(|text| {
                vec![DriverEvent::ReasoningDelta {
                    text: text.to_string(),
                }]
            })
            .unwrap_or_default(),
        "session.usage.updated" | "message.updated" => usage_events(properties),
        "message.part.updated" => {
            if properties.pointer("/part/type").and_then(Value::as_str) == Some("step-finish") {
                usage_events(properties)
            } else {
                Vec::new()
            }
        }
        "session.next.step.failed" | "session.step.failed" | "session.execution.failed" => {
            let mut out = usage_events(properties);
            let error = properties
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("step failed");
            out.push(DriverEvent::TurnCompleted {
                subtype: "error".to_string(),
                coarse: TurnOutcome::Failed,
                is_error: true,
                error_message: Some(error.to_string()),
            });
            out
        }
        "session.step.ended" => {
            let mut out = usage_events(properties);
            let finish = properties
                .get("finish")
                .and_then(Value::as_str)
                .unwrap_or("error");
            if finish == "tool-calls" {
                return out;
            }
            let coarse = match finish {
                "stop" => TurnOutcome::Completed,
                _ => TurnOutcome::Failed,
            };
            out.push(DriverEvent::TurnCompleted {
                subtype: finish.to_string(),
                coarse,
                is_error: coarse == TurnOutcome::Failed,
                error_message: properties
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(String::from),
            });
            out
        }
        "session.execution.succeeded" => {
            let mut out = usage_events(properties);
            out.push(DriverEvent::TurnCompleted {
                subtype: "stop".to_string(),
                coarse: TurnOutcome::Completed,
                is_error: false,
                error_message: None,
            });
            out
        }
        "session.execution.interrupted" => vec![DriverEvent::TurnCompleted {
            subtype: "aborted".to_string(),
            coarse: TurnOutcome::Interrupted,
            is_error: false,
            error_message: None,
        }],
        "session.next.step.ended" => {
            let mut out = usage_events(properties);
            let finish = properties
                .get("finish")
                .and_then(Value::as_str)
                .unwrap_or("error");
            let coarse = match finish {
                "stop" | "toolUse" => TurnOutcome::Completed,
                "aborted" => TurnOutcome::Interrupted,
                _ => TurnOutcome::Failed,
            };
            out.push(DriverEvent::TurnCompleted {
                subtype: finish.to_string(),
                coarse,
                is_error: coarse == TurnOutcome::Failed,
                error_message: properties
                    .get("error")
                    .and_then(Value::as_str)
                    .map(String::from),
            });
            out
        }
        "permission.v2.asked" | "permission.asked" => {
            let Some(id) = properties.get("id").and_then(Value::as_str) else {
                return Vec::new();
            };
            let action = properties
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("permission");
            let resources = properties
                .get("resources")
                .and_then(Value::as_array)
                .map(|r| {
                    r.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                });
            let mut request = properties.clone();
            request["kind"] = json!("permission");
            vec![DriverEvent::ApprovalRequested {
                approval: ApprovalRequest {
                    harness_ref: id.to_string(),
                    spec: DecisionSpec {
                        kind: DecisionKind::Approval,
                        options: vec![
                            DecisionOption {
                                id: "once".into(),
                                label: "Once".into(),
                            },
                            DecisionOption {
                                id: "always".into(),
                                label: "Always".into(),
                            },
                            DecisionOption {
                                id: "reject".into(),
                                label: "Reject".into(),
                            },
                        ],
                        tool_name: Some(action.to_string()),
                        summary: resources,
                        interrupts_turn: Vec::new(),
                    },
                    request,
                },
            }]
        }
        "form.created" => map_form(properties).into_iter().collect(),
        "question.v2.asked" => {
            let Some(id) = properties.get("id").and_then(Value::as_str) else {
                return Vec::new();
            };
            let question = properties
                .pointer("/questions/0")
                .cloned()
                .unwrap_or(Value::Null);
            let options = question
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| {
                            let label = o.get("label").and_then(Value::as_str)?;
                            Some(DecisionOption {
                                id: label.to_string(),
                                label: label.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut request = properties.clone();
            request["kind"] = json!("question");
            vec![DriverEvent::ApprovalRequested {
                approval: ApprovalRequest {
                    harness_ref: id.to_string(),
                    spec: DecisionSpec {
                        kind: DecisionKind::Question,
                        options,
                        tool_name: question
                            .get("header")
                            .and_then(Value::as_str)
                            .map(String::from),
                        summary: question
                            .get("question")
                            .and_then(Value::as_str)
                            .map(String::from),
                        interrupts_turn: Vec::new(),
                    },
                    request,
                },
            }]
        }
        _ => Vec::new(),
    }
}

/// Extract context token usage, thinking tokens, and USD cost from OpenCode
/// step-end, `message.updated`, `message.part.updated` (`step-finish`), or
/// `session.usage.updated` payloads.
fn usage_events(properties: &Value) -> Vec<DriverEvent> {
    let mut events = Vec::new();
    let tokens = properties
        .get("tokens")
        .or_else(|| properties.get("usage"))
        .or_else(|| properties.pointer("/info/tokens"))
        .or_else(|| properties.pointer("/part/tokens"));
    if let Some(tokens) = tokens {
        let field = |names: &[&str]| -> u64 {
            names
                .iter()
                .find_map(|name| tokens.get(*name).and_then(Value::as_u64))
                .unwrap_or(0)
        };
        let input = field(&["input", "inputTokens", "input_tokens"]);
        let cache_read = tokens
            .pointer("/cache/read")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| field(&["cacheRead", "cache_read_input_tokens"]));
        let cache_write = tokens
            .pointer("/cache/write")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| field(&["cacheWrite", "cache_creation_input_tokens"]));
        let reasoning = field(&["reasoning", "reasoningTokens", "thinking_tokens"]);
        let window = properties
            .get("contextWindow")
            .and_then(Value::as_u64)
            .or_else(|| {
                tokens
                    .get("contextWindow")
                    .or_else(|| tokens.get("limit"))
                    .and_then(Value::as_u64)
            })
            .filter(|&w| w > 0);
        let used = input.saturating_add(cache_read).saturating_add(cache_write);
        let used = if used > 0 {
            used
        } else {
            field(&["total", "totalTokens"])
        };
        if used > 0 {
            events.push(DriverEvent::ContextUsed { used, window });
        }
        if reasoning > 0 {
            events.push(DriverEvent::ThinkingTokens { tokens: reasoning });
        }
    }
    let cost = properties
        .get("cost")
        .or_else(|| properties.pointer("/info/cost"))
        .or_else(|| properties.pointer("/part/cost"))
        .or_else(|| properties.pointer("/usage/cost"))
        .and_then(|c| {
            c.as_f64()
                .or_else(|| c.get("total").and_then(Value::as_f64))
                .or_else(|| c.get("usd").and_then(Value::as_f64))
        });
    if let Some(cost_usd) = cost.filter(|&c| c.is_finite() && c > 0.0) {
        events.push(DriverEvent::TurnCost { cost_usd });
    }
    events
}

fn event_session(properties: &Value) -> Option<&str> {
    properties
        .get("sessionID")
        .and_then(Value::as_str)
        .or_else(|| {
            properties
                .pointer("/info/sessionID")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            properties
                .pointer("/part/sessionID")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            properties
                .pointer("/form/sessionID")
                .and_then(Value::as_str)
        })
}

fn tool_id(properties: &Value) -> String {
    properties
        .get("callID")
        .or_else(|| properties.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn tool_name(properties: &Value) -> String {
    properties
        .get("tool")
        .or_else(|| properties.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or("tool")
        .to_string()
}

fn tool_text(properties: &Value) -> String {
    if let Some(result) = properties.get("result") {
        return match result {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
    }
    if let Some(message) = properties.pointer("/error/message").and_then(Value::as_str) {
        return message.to_string();
    }
    properties
        .get("content")
        .map(|content| content.to_string())
        .unwrap_or_default()
}

fn remember_tool(tools: &Mutex<HashMap<String, String>>, event: &Value) {
    let Some(kind) = event.get("type").and_then(Value::as_str) else {
        return;
    };
    if kind != "session.tool.input.started" && kind != "session.tool.called" {
        return;
    }
    let Some(properties) = event.get("data").or_else(|| event.get("properties")) else {
        return;
    };
    let id = tool_id(properties);
    let name = properties
        .get("name")
        .or_else(|| properties.get("tool"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty());
    if id.is_empty() {
        return;
    }
    if let Some(name) = name {
        tools
            .lock()
            .expect("tool names")
            .insert(id, name.to_string());
    }
}

fn with_remembered_tool(tools: &Mutex<HashMap<String, String>>, mut event: Value) -> Value {
    let Some(kind) = event.get("type").and_then(Value::as_str) else {
        return event;
    };
    if !kind.starts_with("session.tool.") {
        return event;
    }
    let key = if event.get("data").is_some() {
        "data"
    } else if event.get("properties").is_some() {
        "properties"
    } else {
        return event;
    };
    let Some(properties) = event.get_mut(key) else {
        return event;
    };
    if tool_name(properties) != "tool" {
        return event;
    }
    let id = tool_id(properties);
    if let Some(name) = tools.lock().expect("tool names").get(&id) {
        properties["tool"] = json!(name);
    }
    event
}

fn map_form(properties: &Value) -> Option<DriverEvent> {
    let form = properties.get("form")?;
    let id = form.get("id").and_then(Value::as_str)?.to_string();
    let field = form
        .get("fields")
        .and_then(Value::as_array)
        .and_then(|fields| fields.iter().find(|field| field.get("options").is_some()))?;
    let key = field.get("key").and_then(Value::as_str)?.to_string();
    let multiple = field.get("type").and_then(Value::as_str) == Some("multiselect");
    let options: Vec<DecisionOption> = field
        .get("options")
        .and_then(Value::as_array)
        .map(|opts| {
            opts.iter()
                .filter_map(|option| {
                    let id = option
                        .get("value")
                        .or_else(|| option.get("label"))
                        .and_then(Value::as_str)?;
                    let label = option.get("label").and_then(Value::as_str).unwrap_or(id);
                    Some(DecisionOption {
                        id: id.to_string(),
                        label: label.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if options.is_empty() {
        return None;
    }
    let request = json!({"kind": "form", "field": key, "multiple": multiple});
    Some(DriverEvent::ApprovalRequested {
        approval: ApprovalRequest {
            harness_ref: id,
            spec: DecisionSpec {
                kind: DecisionKind::Question,
                options,
                tool_name: form.get("title").and_then(Value::as_str).map(String::from),
                summary: field
                    .get("title")
                    .or_else(|| field.get("description"))
                    .and_then(Value::as_str)
                    .map(String::from),
                interrupts_turn: Vec::new(),
            },
            request,
        },
    })
}

fn model_ref(model: &str) -> Value {
    let (provider, id) = model.split_once('/').unwrap_or(("opencode", model));
    json!({"id": id, "providerID": provider})
}

fn start_time_settings() -> DriverError {
    DriverError::Harness(
        "this harness applies model and effort when the chat starts - stop it and resume to change them"
            .into(),
    )
}

fn prompt_body(wire: Wire, text: &str) -> Value {
    match wire {
        // v1's prompt route reads `prompt.text` (the fixture still does).
        Wire::V1 => json!({"prompt": {"text": text}}),
        // v2's schema is the prompt fields themselves, and it rejects extras.
        Wire::V2 => json!({"text": text}),
    }
}

fn session_create_path(wire: Wire) -> String {
    wire.path("/session")
}

fn event_stream_path(wire: Wire) -> String {
    wire.path("/event")
}

fn session_prompt_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/prompt"))
}

fn session_interrupt_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/interrupt"))
}

fn session_compact_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/compact"))
}

fn session_messages_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/message"))
}

fn session_revert_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/revert"))
}

fn session_unrevert_path(wire: Wire, session_id: &str) -> String {
    wire.path(&format!("/session/{session_id}/unrevert"))
}

fn permission_reply_path(wire: Wire, session_id: &str, harness_ref: &str) -> String {
    wire.path(&format!(
        "/session/{session_id}/permission/{harness_ref}/reply"
    ))
}

fn question_reply_path(wire: Wire, session_id: &str, harness_ref: &str) -> String {
    wire.path(&format!(
        "/session/{session_id}/question/{harness_ref}/reply"
    ))
}

fn form_reply_path(wire: Wire, session_id: &str, harness_ref: &str) -> String {
    wire.path(&format!("/session/{session_id}/form/{harness_ref}/reply"))
}

fn command_call(wire: Wire, session_id: &str, name: &str, arguments: &str) -> (String, Value) {
    match wire {
        Wire::V1 => (
            wire.path(&format!("/session/{session_id}/command")),
            json!({"command": name, "arguments": arguments}),
        ),
        Wire::V2 => (
            wire.path(&format!("/session/{session_id}/command")),
            json!({"name": name, "text": arguments}),
        ),
    }
}

fn command_list(value: &Value) -> Option<&Vec<Value>> {
    value
        .as_array()
        .or_else(|| value.get("data").and_then(Value::as_array))
}

async fn exited_before_listening(stderr: tokio::process::ChildStderr) -> DriverError {
    let detail = stderr_excerpt(stderr).await;
    let message = if detail.is_empty() {
        "opencode exited before listening".to_string()
    } else {
        format!("opencode exited before listening: {detail}")
    };
    DriverError::Protocol(message)
}

pub(crate) async fn stderr_excerpt(stderr: tokio::process::ChildStderr) -> String {
    let mut lines = BufReader::new(stderr).lines();
    let mut out = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    while tokio::time::Instant::now() < deadline && out.len() < 240 {
        match tokio::time::timeout(Duration::from_millis(200), lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if !out.is_empty() {
                    out.push_str("; ");
                }
                out.push_str(line);
            }
            _ => break,
        }
    }
    out
}

async fn drain_stderr(
    mut reader: BufReader<tokio::process::ChildStderr>,
    tx: mpsc::Sender<DriverEvent>,
) {
    let mut buffer = String::new();
    loop {
        buffer.clear();
        match reader.read_line(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = buffer.trim_end_matches(['\r', '\n']).to_string();
        if line.is_empty() {
            continue;
        }
        if tx.send(DriverEvent::Stderr { line }).await.is_err() {
            return;
        }
    }
}

/// The id of the newest message the user sent, from OpenCode's message
/// list (v1 returns `[...]`, v2 wraps `{data: [...]}`).
fn last_user_message(messages: &Value) -> Option<String> {
    command_list(messages)?
        .iter()
        .rev()
        .filter_map(|m| m.get("info"))
        .find(|info| info.get("role").and_then(Value::as_str) == Some("user"))
        .and_then(|info| info.get("id").and_then(Value::as_str))
        .map(String::from)
}

#[cfg(test)]
mod tests {

    #[test]
    fn undo_reverts_to_the_newest_message_the_user_sent() {
        let list = serde_json::json!([
            {"info": {"id": "m1", "role": "user"}, "parts": []},
            {"info": {"id": "m2", "role": "assistant"}, "parts": []},
            {"info": {"id": "m3", "role": "user"}, "parts": []},
            {"info": {"id": "m4", "role": "assistant"}, "parts": []},
        ]);
        assert_eq!(last_user_message(&list).as_deref(), Some("m3"));
        assert_eq!(last_user_message(&serde_json::json!([])), None);
    }

    use super::*;

    fn permission_env(command: &Command) -> Option<Option<String>> {
        command
            .as_std()
            .get_envs()
            .find(|(key, _)| *key == "OPENCODE_PERMISSION")
            .map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    }

    fn opts_with(permission: Option<&str>) -> SpawnOptions {
        SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            permission_mode: permission.map(String::from),
            ..Default::default()
        }
    }

    #[test]
    fn a_chats_permission_config_rides_opencode_permission() {
        // The chat's word is OpenCode's own permission config; the serve
        // child reads it from OPENCODE_PERMISSION, merged over the user's.
        let mut command = Command::new("opencode");
        apply_permission(
            &mut command,
            &opts_with(Some(r#"{"edit":"ask","bash":"ask"}"#)),
        )
        .expect("an object is OpenCode's config");
        assert_eq!(
            permission_env(&command),
            Some(Some(r#"{"edit":"ask","bash":"ask"}"#.to_string()))
        );
    }

    #[test]
    fn no_word_leaves_opencodes_own_config_alone() {
        for word in [None, Some(""), Some("  ")] {
            let mut command = Command::new("opencode");
            apply_permission(&mut command, &opts_with(word)).expect("nothing to pass");
            // Removed, not merely unset: an OPENCODE_PERMISSION in the
            // daemon's own environment never reaches a chat that chose none.
            assert_eq!(permission_env(&command), Some(None), "{word:?}");
        }
    }

    #[test]
    fn a_config_outside_opencodes_schema_refuses_to_start() {
        // Valid JSON that OpenCode would carry into its rules unchecked: a
        // misspelt action, a number, a pattern map under a key that takes
        // only an action, a pattern map with a bad action, a map nested
        // twice, and a top-level array inside the object.
        for word in [
            r#"{"edit":"aks"}"#,
            r#"{"bash":5}"#,
            r#"{"bash":null}"#,
            r#"{"bash":["allow"]}"#,
            r#"{"webfetch":{"*":"allow"}}"#,
            r#"{"doom_loop":{"*":"allow"}}"#,
            r#"{"bash":{"git *":"nope"}}"#,
            r#"{"bash":{"git *":{"x":"allow"}}}"#,
            r#"{"bash":{"git *":true}}"#,
        ] {
            let mut command = Command::new("opencode");
            let refused = apply_permission(&mut command, &opts_with(Some(word)));
            assert!(refused.is_err(), "{word} must not start");
            assert_eq!(permission_env(&command), None, "{word}");
        }
    }

    #[test]
    fn opencodes_own_shapes_pass_verbatim() {
        // An action per key, a pattern map of actions (order kept - OpenCode
        // lets the last matching pattern win), the action-only keys as plain
        // actions, an empty object, and a key OpenCode does not list (its
        // schema takes any key as a rule, for tools that plugins add).
        for word in [
            r#"{"bash":{"git *":"allow","*":"ask"}}"#,
            r#"{"*":"ask","read":"allow","edit":"deny"}"#,
            r#"{"webfetch":"ask","websearch":"deny","doom_loop":"ask","todowrite":"allow","question":"allow"}"#,
            r#"{"external_directory":{"/srv/work/*":"allow"}}"#,
            r#"{}"#,
            r#"{"custom_tool":"deny"}"#,
        ] {
            let mut command = Command::new("opencode");
            apply_permission(&mut command, &opts_with(Some(word))).expect(word);
            assert_eq!(permission_env(&command), Some(Some(word.to_string())));
        }
    }

    #[test]
    fn the_refusal_reads_as_one_sentence() {
        let mut command = Command::new("opencode");
        let refused = apply_permission(&mut command, &opts_with(Some("ask")))
            .expect_err("not a config")
            .to_string();
        assert!(!refused.contains("  "), "stray spaces in {refused:?}");
    }

    #[test]
    fn a_word_opencode_would_ignore_refuses_to_start() {
        // OpenCode drops an OPENCODE_PERMISSION it cannot parse without a
        // word, so passing one would run the chat on looser rules than it
        // chose. It does not start instead.
        for word in ["ask", "never", "[\"ask\"]", "\"ask\"", "{\"edit\":"] {
            let mut command = Command::new("opencode");
            let refused = apply_permission(&mut command, &opts_with(Some(word)));
            assert!(refused.is_err(), "{word} must not start");
            assert_eq!(permission_env(&command), None, "{word}");
        }
    }

    fn event(kind: &str, data: Value) -> Value {
        json!({"id": "evt_1", "type": kind, "data": data})
    }

    fn map_event(event: &Value, session_id: &str) -> Option<DriverEvent> {
        map_events(event, session_id).into_iter().next()
    }

    fn config_env(command: &Command) -> Option<Option<String>> {
        command
            .as_std()
            .get_envs()
            .find(|(key, _)| *key == "OPENCODE_CONFIG_CONTENT")
            .map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    }

    #[test]
    fn mcp_servers_ride_opencode_config_content_and_empty_removes_inherited_env() {
        let mut empty_cmd = Command::new("opencode");
        apply_mcp_servers(&mut empty_cmd, &opts_with(None)).expect("empty mcp passes");
        assert_eq!(config_env(&empty_cmd), Some(None));

        let mut opts = opts_with(None);
        opts.mcp_servers.push(openremote_harness::McpServer {
            id: "openremote".into(),
            command: "/usr/bin/openremote-daemon".into(),
            args: vec!["mcp-chat".into(), "--session".into(), "s1".into()],
        });
        let mut cmd = Command::new("opencode");
        apply_mcp_servers(&mut cmd, &opts).expect("valid mcp passes");
        let raw = config_env(&cmd)
            .flatten()
            .expect("OPENCODE_CONFIG_CONTENT set");
        let parsed: Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["mcp"]["openremote"]["type"], "local");
        assert_eq!(parsed["mcp"]["openremote"]["enabled"], true);
        assert_eq!(
            parsed["mcp"]["openremote"]["command"],
            json!(["/usr/bin/openremote-daemon", "mcp-chat", "--session", "s1"])
        );

        // Invalid command or id refuses cleanly before spawn.
        for bad in [
            openremote_harness::McpServer {
                id: "bad id".into(),
                command: "ok".into(),
                args: vec![],
            },
            openremote_harness::McpServer {
                id: "ok".into(),
                command: "-flag".into(),
                args: vec![],
            },
            openremote_harness::McpServer {
                id: "ok".into(),
                command: "bin".into(),
                args: vec!["line\nbreak".into()],
            },
        ] {
            let mut bad_opts = opts_with(None);
            bad_opts.mcp_servers.push(bad);
            let mut bad_cmd = Command::new("opencode");
            assert!(apply_mcp_servers(&mut bad_cmd, &bad_opts).is_err());
        }
    }

    #[test]
    fn wire_v1_and_v2_routes_stay_consistent_across_all_endpoints() {
        assert_eq!(session_create_path(Wire::V1), "/session");
        assert_eq!(session_create_path(Wire::V2), "/api/session");
        assert_eq!(event_stream_path(Wire::V1), "/event");
        assert_eq!(event_stream_path(Wire::V2), "/api/event");
        assert_eq!(session_prompt_path(Wire::V1, "s1"), "/session/s1/prompt");
        assert_eq!(
            session_prompt_path(Wire::V2, "s1"),
            "/api/session/s1/prompt"
        );
        assert_eq!(
            session_interrupt_path(Wire::V1, "s1"),
            "/session/s1/interrupt"
        );
        assert_eq!(
            session_interrupt_path(Wire::V2, "s1"),
            "/api/session/s1/interrupt"
        );
        assert_eq!(
            permission_reply_path(Wire::V1, "s1", "p1"),
            "/session/s1/permission/p1/reply"
        );
        assert_eq!(
            permission_reply_path(Wire::V2, "s1", "p1"),
            "/api/session/s1/permission/p1/reply"
        );
        assert_eq!(
            question_reply_path(Wire::V1, "s1", "q1"),
            "/session/s1/question/q1/reply"
        );
        assert_eq!(
            question_reply_path(Wire::V2, "s1", "q1"),
            "/api/session/s1/question/q1/reply"
        );
        assert_eq!(
            form_reply_path(Wire::V1, "s1", "f1"),
            "/session/s1/form/f1/reply"
        );
        assert_eq!(
            form_reply_path(Wire::V2, "s1", "f1"),
            "/api/session/s1/form/f1/reply"
        );
        assert_eq!(session_messages_path(Wire::V1, "s1"), "/session/s1/message");
        assert_eq!(
            session_messages_path(Wire::V2, "s1"),
            "/api/session/s1/message"
        );
        assert_eq!(session_revert_path(Wire::V1, "s1"), "/session/s1/revert");
        assert_eq!(
            session_revert_path(Wire::V2, "s1"),
            "/api/session/s1/revert"
        );
        assert_eq!(
            session_unrevert_path(Wire::V1, "s1"),
            "/session/s1/unrevert"
        );
        assert_eq!(
            session_unrevert_path(Wire::V2, "s1"),
            "/api/session/s1/unrevert"
        );
        // v2 wrapped message list still finds the last user message for /undo.
        let wrapped = json!({"data": [{"info": {"id": "u1", "role": "user"}}]});
        assert_eq!(last_user_message(&wrapped).as_deref(), Some("u1"));
    }

    #[test]
    fn step_end_and_message_updates_report_context_thinking_and_cost() {
        let evs = map_events(
            &event(
                "session.step.ended",
                json!({
                    "sessionID": "ses_1",
                    "finish": "stop",
                    "tokens": {
                        "input": 1200,
                        "output": 300,
                        "reasoning": 150,
                        "cache": { "read": 400, "write": 100 }
                    },
                    "contextWindow": 200000,
                    "cost": 0.035
                }),
            ),
            "ses_1",
        );
        assert!(matches!(
            evs.as_slice(),
            [
                DriverEvent::ContextUsed { used: 1700, window: Some(200000) },
                DriverEvent::ThinkingTokens { tokens: 150 },
                DriverEvent::TurnCost { cost_usd },
                DriverEvent::TurnCompleted { coarse: TurnOutcome::Completed, .. }
            ] if (*cost_usd - 0.035).abs() < 1e-9
        ));

        // Mid-turn tool-calls step emits usage without ending the turn.
        let mid = map_events(
            &event(
                "session.step.ended",
                json!({
                    "sessionID": "ses_1",
                    "finish": "tool-calls",
                    "tokens": { "input": 500, "output": 50 },
                    "cost": 0.0
                }),
            ),
            "ses_1",
        );
        assert!(matches!(
            mid.as_slice(),
            [DriverEvent::ContextUsed {
                used: 500,
                window: None
            }]
        ));

        // message.updated with nested info.tokens + info.cost also maps cleanly.
        let msg = map_events(
            &json!({
                "type": "message.updated",
                "properties": {
                    "info": {
                        "sessionID": "ses_1",
                        "tokens": { "input": 800, "cache": { "read": 200, "write": 0 } },
                        "cost": 0.012
                    }
                }
            }),
            "ses_1",
        );
        assert_eq!(msg.len(), 2);
        assert!(matches!(
            msg[0],
            DriverEvent::ContextUsed {
                used: 1000,
                window: None
            }
        ));
        assert!(
            matches!(msg[1], DriverEvent::TurnCost { cost_usd } if (cost_usd - 0.012).abs() < 1e-9)
        );
    }

    #[test]
    fn v2_text_and_stop_end_the_turn() {
        let delta = map_event(
            &event(
                "session.text.delta",
                json!({"sessionID": "ses_1", "delta": "hi"}),
            ),
            "ses_1",
        );
        assert!(matches!(delta, Some(DriverEvent::TextDelta { text }) if text == "hi"));

        let done = map_event(
            &event(
                "session.step.ended",
                json!({"sessionID": "ses_1", "finish": "stop"}),
            ),
            "ses_1",
        );
        assert!(matches!(
            done,
            Some(DriverEvent::TurnCompleted {
                coarse: TurnOutcome::Completed,
                ..
            })
        ));
    }

    #[test]
    fn v2_tool_calls_do_not_end_the_turn() {
        let mid = map_event(
            &event(
                "session.step.ended",
                json!({"sessionID": "ses_1", "finish": "tool-calls"}),
            ),
            "ses_1",
        );
        assert!(mid.is_none());
    }

    #[test]
    fn v1_fixture_events_still_map() {
        let asked = map_event(
            &json!({
                "type": "permission.v2.asked",
                "properties": {
                    "id": "per_1",
                    "sessionID": "ses_1",
                    "action": "bash",
                    "resources": ["echo"]
                }
            }),
            "ses_1",
        );
        assert!(matches!(asked, Some(DriverEvent::ApprovalRequested { .. })));
    }

    #[test]
    fn v2_prompt_body_is_flat() {
        assert_eq!(
            prompt_body(Wire::V1, "hi"),
            json!({"prompt": {"text": "hi"}})
        );
        assert_eq!(prompt_body(Wire::V2, "hi"), json!({"text": "hi"}));
    }

    #[test]
    fn remembered_tool_name_fills_a_v2_result() {
        let tools = Mutex::new(HashMap::new());
        let started = event(
            "session.tool.input.started",
            json!({"sessionID": "ses_1", "id": "call_1", "name": "bash"}),
        );
        remember_tool(&tools, &started);
        let result = with_remembered_tool(
            &tools,
            event(
                "session.tool.success",
                json!({"sessionID": "ses_1", "id": "call_1", "content": ["ok"]}),
            ),
        );
        let mapped = map_event(&result, "ses_1").expect("mapped");
        match mapped {
            DriverEvent::ToolResult {
                name,
                text,
                is_error,
                ..
            } => {
                assert_eq!(name, "bash");
                assert!(!is_error);
                assert!(text.contains("ok"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
