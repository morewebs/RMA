//! The OpenCode session driver: one `opencode serve` child per session.
//!
//! Flow: spawn `opencode serve --port 0` (password generated for the
//! child, read back from `OPENCODE_SERVER_PASSWORD`), parse its listening
//! line to detect `Wire::V1` (`/session`, `/event`) vs `Wire::V2`
//! (`/api/session`, `/api/event`), create or resume the session, then
//! subscribe to the SSE event bus and filter by session id. The turn
//! boundary is an execution event in v2 or a terminal step in v1.
//! Permissions and questions arrive as events answered over HTTP with
//! OpenCode's own words, and step/usage frames surface context and cost stats.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use uuid::Uuid;

use crate::account;
use crate::background::Background;
use crate::listen::{START_TIMEOUT, Server, Wire, serve};
use crate::reader::{EventReader, TurnUsage};
use crate::shells::{self, Shells};

/// How long a start waits for its event stream. A server that never greets a
/// new connection is used all the same.
const LISTEN_TIMEOUT: Duration = Duration::from_secs(3);

/// The event connection can close cleanly without its serve child exiting.
/// Bound redials for an unavailable feed; a sustained connection resets the
/// budget so unrelated closures over a long chat do not accumulate.
const SSE_RETRY_LIMIT: usize = 5;
const SSE_RETRY_PAUSE: Duration = Duration::from_millis(250);
const SSE_RETRY_RESET_AFTER: Duration = Duration::from_secs(10);

const UNDONE: &str =
    "OpenCode undid the last message and its file changes. /redo brings them back.";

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
    /// What the open turn has cost, summed by the event reader.
    usage: Arc<Mutex<TurnUsage>>,
    /// The subagents that the open turn waits for.
    background: Arc<Mutex<Background>>,
    shells: Arc<Mutex<Shells>>,
    current_model: Option<String>,
    current_effort: Option<String>,
    /// Where a chat on an added account works. What the project's settings
    /// say is checked before every message, and any other chat has none.
    held_in: Option<PathBuf>,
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
                let mut command = app_command(node);
                command.arg(script);
                return spawn_serve(command, opts).await;
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("opencode CLI not found".to_string()));
            }
        };
        let command = app_command(program);
        spawn_serve(command, opts).await
    }

    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        if self.wire == Wire::V1 && !prompt.images.is_empty() {
            return Err(DriverError::Harness(
                "Update OpenCode to v2 to send pictures".into(),
            ));
        }
        if let Some(cwd) = &self.held_in {
            account::check_project(cwd)?;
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
        // A message sent into an open turn adds to that turn.
        if !self.turn_open.swap(true, Ordering::SeqCst) {
            self.background.lock().expect("background").new_turn();
            self.usage.lock().expect("turn usage").next_turn();
        }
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
        if let Some(cwd) = &self.held_in {
            account::check_project(cwd)?;
        }
        self.usage.lock().expect("turn usage").next_turn();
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
            "undo" if self.wire == Wire::V2 => {
                let messages = format!(
                    "{}?limit=100&order=desc",
                    session_messages_path(self.wire, &session)
                );
                let messages = self.client.get(&messages).await?;
                let info = self
                    .client
                    .get(&self.wire.path(&format!("/session/{session}")))
                    .await?;
                let undone = info
                    .pointer("/data/revert/messageID")
                    .and_then(Value::as_str);
                let Some(last) = user_message_before(&messages, undone) else {
                    return Ok(CommandRun::Done(Some(
                        "There is nothing to undo yet.".into(),
                    )));
                };
                self.client
                    .post(
                        &self.wire.path(&format!("/session/{session}/revert/stage")),
                        json!({"messageID": last, "files": true}),
                    )
                    .await?;
                Ok(CommandRun::Done(Some(UNDONE.into())))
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
                Ok(CommandRun::Done(Some(UNDONE.into())))
            }
            "redo" => {
                if self.wire == Wire::V2 {
                    self.client
                        .delete(&session_revert_path(self.wire, &session))
                        .await?;
                } else {
                    self.client
                        .post(&session_unrevert_path(self.wire, &session), json!({}))
                        .await?;
                }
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

    /// v2 takes a model and reasoning variant on the live session
    /// (`POST /api/session/:id/model`). Fast has no wire here; v1 takes
    /// settings only at process start. Either unsupported case returns the
    /// start-time error the supervisor restarts on.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        if settings.fast.is_some() {
            return Err(start_time_settings());
        }
        let next_model = settings
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string);
        let next_effort = settings
            .effort
            .as_deref()
            .map(str::trim)
            .filter(|effort| !effort.is_empty())
            .map(str::to_string);
        if next_model.is_none() && next_effort.is_none() {
            return Ok(());
        }
        if self.wire != Wire::V2 {
            return Err(start_time_settings());
        }
        let effective_model = next_model.clone().or_else(|| self.current_model.clone());
        let Some(model) = effective_model else {
            return Err(start_time_settings());
        };
        if self.held_in.is_some() {
            account::check_model(&model)?;
        }
        let effective_effort = next_effort.clone().or_else(|| self.current_effort.clone());
        self.client
            .post(
                &format!("/api/session/{}/model", self.session_id),
                json!({"model": model_ref(&model, effective_effort.as_deref())}),
            )
            .await?;
        self.current_model = Some(model);
        self.current_effort = effective_effort;
        Ok(())
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        // Subagents go on without the agent, and their reports would start it
        // again. The reader ends the turn when the last one is gone.
        let running: Vec<String> = {
            let mut background = self.background.lock().expect("background");
            background.stopping = !background.running.is_empty();
            background.running.iter().cloned().collect()
        };
        let own = session_interrupt_path(self.wire, &self.session_id);
        self.client.post(&own, json!({})).await?;
        for session in running {
            let path = session_interrupt_path(self.wire, &session);
            if let Err(e) = self.client.post(&path, json!({})).await {
                eprintln!("opencode: could not stop subagent {session}: {e}");
            }
        }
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
        let session = asking_session(request, &self.session_id);
        // No route skips a question or a form, and a stopped session drops
        // its own. So a subagent whose question is turned down is stopped.
        // The chat's own turn is ended with `interrupt`.
        if session != self.session_id
            && matches!(kind, "question" | "form")
            && matches!(
                openremote_harness::question::decode(choice)?,
                Some(openremote_harness::question::Response::Skip { .. })
            )
        {
            let path = session_interrupt_path(self.wire, session);
            return self.client.post(&path, json!({})).await.map(|_| ());
        }
        match kind {
            "question" => {
                use openremote_harness::question::{Response, decode, invalid};
                let answers = match decode(choice)? {
                    Some(Response::Answers { answers }) => {
                        let questions = request
                            .get("questions")
                            .and_then(Value::as_array)
                            .ok_or_else(invalid)?;
                        if answers.len() != questions.len()
                            || questions.iter().zip(&answers).any(|(q, group)| {
                                group.len() > 1
                                    && q.get("multiple").and_then(Value::as_bool) != Some(true)
                            })
                        {
                            return Err(invalid());
                        }
                        answers
                    }
                    Some(_) => return Err(invalid()),
                    None => vec![vec![choice.to_owned()]],
                };
                self.client
                    .post(
                        &question_reply_path(self.wire, session, harness_ref),
                        json!({"answers": answers}),
                    )
                    .await?;
            }
            "form" => {
                let answer = form_answer(request, choice)?;
                self.client
                    .post(
                        &form_reply_path(self.wire, session, harness_ref),
                        json!({"answer": answer}),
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
                        &permission_reply_path(self.wire, session, harness_ref),
                        body,
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// End one running command. OpenCode tells its agent.
    pub async fn stop_task(&mut self, id: &str) -> Result<(), DriverError> {
        let path = shells::stop_path(&self.shells.lock().expect("shells"), id);
        let Some(path) = path else {
            return Err(DriverError::NotFound("the command is over".into()));
        };
        self.client.delete(&path).await.map(|_| ())
    }

    /// Have OpenCode write a new title from what it knows of the session. Its
    /// first one it writes unasked. `None` for OpenCode 1, which cannot.
    pub fn ask_title(&self) -> Option<openremote_harness::titles::TitleAnswer> {
        if self.wire != Wire::V2 {
            return None;
        }
        let path = self
            .wire
            .path(&format!("/session/{}/generate", self.session_id));
        let client = self.client.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let asked = json!({"prompt": openremote_harness::titles::INSTRUCTION});
            let title = match client.post(&path, asked).await {
                Ok(answer) => Ok(answer
                    .pointer("/data/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()),
                // Without the request it was the answer to.
                Err(DriverError::Harness(why)) => Err(match why.split_once(" → HTTP ") {
                    Some((_, status)) => {
                        let said = status.split_once(": ").map(|(_, said)| said);
                        said.unwrap_or(status).to_string()
                    }
                    None => why,
                }),
                Err(other) => Err(other.to_string()),
            };
            let _ = tx.send(title);
        });
        Some(rx)
    }

    /// Show a title in OpenCode's own list too.
    pub fn keep_title(&self, title: &str) {
        let path = self.wire.path(&format!("/session/{}", self.session_id));
        let (client, body) = (self.client.clone(), json!({"title": title}));
        tokio::spawn(async move {
            let _ = client.patch(&path, body).await;
        });
    }

    /// Read the end of what a running command wrote, beside everything else.
    pub fn ask_task_output(&self, id: &str) -> Option<openremote_harness::tasks::TaskAnswer> {
        let path = shells::output_path(&self.shells.lock().expect("shells"), id)?;
        let client = self.client.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let text = shells::tail(&client, &path).await;
            let _ = tx.send(text.map_err(|e| e.to_string()));
        });
        Some(rx)
    }

    /// Kill the serve child (the session stays in OpenCode's own store).
    /// Take an unused session out of OpenCode's own history: it saves one as
    /// soon as it is up. One that will not go is an empty row there.
    pub async fn forget_session(&self) {
        let path = self.wire.path(&format!("/session/{}", self.session_id));
        let _ = tokio::time::timeout(Duration::from_secs(2), self.client.delete(&path)).await;
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let mut child = self.child.lock().await;
        child.start_kill()?;
        match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(Ok(status)) => Ok(status.code()),
            _ => Ok(None),
        }
    }
}

/// The session a request came from: a subagent's request is answered on the
/// subagent's own session. One stored before requests named theirs was the
/// chat's.
fn asking_session<'a>(request: &'a Value, own: &'a str) -> &'a str {
    request
        .get("sessionID")
        .and_then(Value::as_str)
        .filter(|session| !session.is_empty())
        .unwrap_or(own)
}

/// Translate OpenRemote's four base canonical permission modes into OpenCode's
/// permission config object.
fn canonical_opencode_permission(mode: &str) -> Option<&'static str> {
    match mode {
        "manual" => Some(r#"{"*":"ask","read":"allow"}"#),
        "accept_edits" => Some(r#"{"*":"ask","read":"allow","edit":"allow","write":"allow"}"#),
        "plan+bypass_permissions" => Some(
            r#"{"*":"ask","read":"allow","glob":"allow","grep":"allow","list":"allow","webfetch":"allow","websearch":"allow","codesearch":"allow","edit":"deny","write":"deny"}"#,
        ),
        "plan" | "plan+manual" | "plan+accept_edits" => {
            Some(r#"{"*":"ask","read":"allow","edit":"deny","write":"deny"}"#)
        }
        "bypass_permissions" => Some(r#"{"*":"allow"}"#),
        _ => None,
    }
}

/// The chat's permission word and the OpenCode permission config it stands
/// for: a canonical mode's rules, or OpenCode's own config object (such as
/// `{"edit":"ask","bash":"ask"}`) exactly as it was written. `None` when the
/// chat has no word.
///
/// OpenCode silently drops a value it cannot parse, and carries one that
/// parses but breaks its schema (`{"edit":"aks"}`) into its rules unchecked,
/// so a word outside that schema refuses to start rather than run on rules
/// nobody chose.
///
/// RMA's own tools that only read run without asking in the modes that would
/// ask. A config object the user wrote is left as it is.
fn permission_config(opts: &SpawnOptions) -> Result<Option<(&str, String)>, DriverError> {
    let Some(word) = opts
        .permission_mode
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
    else {
        return Ok(None);
    };
    if let Some(config) = canonical_opencode_permission(word) {
        return Ok(Some((word, allowing_reads(config, opts))));
    }
    if !serde_json::from_str::<Value>(word).is_ok_and(|v| is_permission_config(&v)) {
        return Err(DriverError::Spawn(
            "opencode takes an OpenRemote permission mode (manual, accept_edits, plan, \
             bypass_permissions) or its own permission config: a JSON object whose values \
             are \"ask\", \"allow\" or \"deny\", or a map of patterns to those, such as \
             {\"edit\":\"ask\",\"bash\":{\"git *\":\"allow\"}}"
                .into(),
        ));
    }
    Ok(Some((word, word.to_string())))
}

/// A mode's rules with an allow rule for each tool that needs no question.
/// They come last, because a later rule overrides an earlier one.
fn allowing_reads(config: &str, opts: &SpawnOptions) -> String {
    if !config.contains(r#""ask""#) {
        return config.to_string();
    }
    let mut rules = config.trim_end_matches('}').to_string();
    for action in opts
        .allowed_tools
        .iter()
        .filter_map(|tool| mcp_action(tool, &opts.mcp_servers))
    {
        rules.push_str(&format!(r#",{}:"allow""#, json!(action)));
    }
    rules.push('}');
    rules
}

/// OpenCode's name for an MCP tool in its permission rules, from the name the
/// other Apps use (`mcp__<server>__<tool>`): the server and the tool, joined
/// by one underscore, in the letters a tool's name may have.
fn mcp_action(tool: &str, servers: &[openremote_harness::McpServer]) -> Option<String> {
    let plain = |name: &str| -> String {
        name.chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
                _ => '_',
            })
            .collect()
    };
    let named = tool.strip_prefix("mcp__")?;
    servers.iter().find_map(|server| {
        let name = named.strip_prefix(server.id.as_str())?.strip_prefix("__")?;
        (!name.is_empty()).then(|| format!("{}_{}", plain(&server.id), plain(name)))
    })
}

/// Whether a chat's permission word is one OpenCode can start on: a
/// canonical mode, or a permission config in its own schema.
#[must_use]
pub fn takes_permission(word: &str) -> bool {
    let word = word.trim();
    canonical_opencode_permission(word).is_some()
        || serde_json::from_str::<Value>(word).is_ok_and(|v| is_permission_config(&v))
}

/// Hand the chat's permission config to an OpenCode that reads it from
/// `OPENCODE_PERMISSION` (releases before 2), and name the word the chat
/// runs on. Current OpenCode ignores this variable and takes the same rules
/// from the config document, see [`apply_config_content`]. A chat with no
/// word has the variable removed, so one set in the daemon's own environment
/// never stands in for the chat's choice.
fn apply_permission(
    command: &mut Command,
    opts: &SpawnOptions,
) -> Result<Option<String>, DriverError> {
    let Some((word, config)) = permission_config(opts)? else {
        command.env_remove("OPENCODE_PERMISSION");
        return Ok(None);
    };
    command.env("OPENCODE_PERMISSION", config);
    Ok(Some(word.to_string()))
}

/// Give `opencode serve` this chat's own config document through
/// `OPENCODE_CONFIG_CONTENT`: the permission rules under `permission` and the
/// chat's MCP servers under `mcp.<id>` (OpenCode's `opencode.ai/config.json`
/// local server schema). OpenCode merges the document over the user's own
/// config: the keys it names are this chat's, every other key stays as the
/// user set it.
///
/// The permission object is placed in the document as written. OpenCode
/// reads its keys as an ordered list of rules in which a later rule overrides
/// an earlier one, so its order is part of its meaning.
///
/// With neither section the variable is removed, so an ambient
/// `OPENCODE_CONFIG_CONTENT` in the daemon's environment never leaks into the
/// child process.
fn apply_config_content(command: &mut Command, opts: &SpawnOptions) -> Result<(), DriverError> {
    let mut sections = Vec::new();
    if opts.account.is_some() {
        sections.push(account::CONFIG.to_owned());
    }
    if let Some((_, config)) = permission_config(opts)? {
        sections.push(format!(r#""permission":{config}"#));
    }
    if !opts.mcp_servers.is_empty() {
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
        sections.push(format!(r#""mcp":{}"#, Value::Object(mcp)));
    }
    command.env_remove(TOOL_HOOK_ENV);
    if let (Some(hook), Some(state)) = (&opts.tool_hook, &opts.state_dir) {
        match write_tool_hook(state) {
            Ok(folder) => {
                sections.push(format!(r#""plugins":{}"#, json!([folder])));
                let setup = json!({
                    "command": hook.command,
                    "args": hook.args,
                    "timeout": openremote_harness::ToolHook::TIMEOUT_SECS,
                });
                command.env(TOOL_HOOK_ENV, setup.to_string());
            }
            // The chat matters more than the plugins that watch it.
            Err(e) => eprintln!("opencode's tool hook could not be written: {e}"),
        }
    }
    if let Some(endpoint) = &opts.endpoint {
        let config = crate::connection::apply(endpoint)?.config;
        for (key, value) in config.iter().filter_map(Value::as_object).flatten() {
            sections.push(format!("{}:{value}", json!(key)));
        }
    }
    if sections.is_empty() {
        command.env_remove("OPENCODE_CONFIG_CONTENT");
        return Ok(());
    }
    command.env(
        "OPENCODE_CONFIG_CONTENT",
        format!("{{{}}}", sections.join(",")),
    );
    Ok(())
}

/// Tells the plugin of [`write_tool_hook`] what to run.
const TOOL_HOOK_ENV: &str = "OPENREMOTE_TOOL_HOOK";

/// The OpenCode plugin that carries the chat's tool hook. OpenCode loads a
/// folder with a package in it, not a file.
fn write_tool_hook(state: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    const PACKAGE: &str = r#"{"name":"rma-tool-hook","version":"1.0.0","type":"module","main":"index.js","exports":{".":"./index.js","./server":"./index.js"}}"#;
    let folder = state.join("tool-hook");
    openremote_core::fsx::create_private_dir(&folder)?;
    for (name, text) in [
        ("package.json", PACKAGE),
        ("index.js", include_str!("tool-hook.js")),
    ] {
        let path = folder.join(name);
        let current = || std::fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes());
        if current() {
            continue;
        }
        match openremote_core::fsx::write_private(&path, text.as_bytes()) {
            // Another chat starting at the same moment may have written it.
            Err(_) if current() => {}
            result => result?,
        }
    }
    Ok(folder)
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
    mut opts: SpawnOptions,
) -> Result<(Driver, mpsc::Receiver<DriverEvent>), DriverError> {
    if let Some(endpoint) = &opts.endpoint {
        opts.model = crate::connection::apply(endpoint)?.model;
    }
    if opts.account.is_some() {
        if let Some(model) = given(opts.model.as_deref()) {
            account::check_model(&model)?;
        }
        account::check_project(&opts.cwd)?;
    }
    command.envs(opts.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let permission_mode = apply_permission(&mut command, &opts)?;
    apply_config_content(&mut command, &opts)?;
    let password = Uuid::new_v4().to_string();
    command
        .args(opts.account.iter().flat_map(|account| &account.args))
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
    if let Some(account) = &opts.account {
        account.apply(&mut command);
    }
    let Server {
        child,
        stdout: mut lines,
        stderr,
        wire,
        port,
    } = serve(&mut command, START_TIMEOUT).await?;
    // Keep draining stdout so the pipe never fills.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    let (tx, rx) = mpsc::channel(256);
    let child = Arc::new(AsyncMutex::new(child));
    tokio::spawn(drain_stderr(BufReader::new(stderr), tx.clone()));

    let client = crate::http::HttpClient::new(port, &password);
    let mut session_model = None;
    if let Some(resume) = &opts.resume {
        // Asked to create a session it does not have, OpenCode starts an
        // empty one under the same id, and the chat has forgotten everything.
        let path = wire.path(&format!("/session/{resume}"));
        let session = client.get(&path).await.map_err(|error| match error {
            DriverError::NotFound(_) => DriverError::Harness(
                "This chat isn't in OpenCode's history on this machine.".into(),
            ),
            other => other,
        })?;
        session_model = session.pointer("/data/model").and_then(model_word);
    }
    // Create (or resume) the session; the id is OpenCode's own. A pinned
    // model takes `{"id", "providerID"}` (verified live against the
    // installed opencode's own 400s - `modelID` is its old shape).
    let mut body = json!({});
    let mut initial_model = given(opts.model.as_deref());
    let initial_effort = given(opts.effort.as_deref());
    // An account's chat always names its model. OpenCode's own choice could
    // be one a project's settings name, of another provider.
    let mut switch = false;
    if opts.account.is_some() {
        if initial_model.is_none() {
            let theirs = session_model.as_deref();
            initial_model = Some(match theirs {
                Some(model) if account::check_model(model).is_ok() => model.to_string(),
                _ => account_model(&client, wire, &password).await?,
            });
        }
        // Asked to create a session it has, OpenCode answers with the one it
        // has, on the model it had.
        switch = wire == Wire::V2
            && opts.resume.is_some()
            && (initial_model != session_model || initial_effort.is_some());
    }
    if let Some(model) = &initial_model {
        body["model"] = model_ref(model, initial_effort.as_deref());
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
    if let Some(model) = initial_model.as_deref().filter(|_| switch) {
        client
            .post(
                &format!("/api/session/{session_id}/model"),
                json!({"model": model_ref(model, initial_effort.as_deref())}),
            )
            .await?;
    }
    let _ = tx
        .send(DriverEvent::Initialized {
            session_ref: session_id.clone(),
            model: initial_model.clone(),
            permission_mode,
        })
        .await;

    // Opened by the first message.
    let turn_open = Arc::new(AtomicBool::new(false));
    let background: Arc<Mutex<Background>> = Arc::default();
    let shells: Arc<Mutex<Shells>> = Arc::default();
    let usage = Arc::new(Mutex::new(TurnUsage::default()));
    let driver = Driver {
        child: Arc::clone(&child),
        client,
        session_id: session_id.clone(),
        commands: None,
        wire,
        turn_open: Arc::clone(&turn_open),
        usage: Arc::clone(&usage),
        background: Arc::clone(&background),
        shells: Arc::clone(&shells),
        current_model: initial_model,
        current_effort: initial_effort,
        held_in: opts.account.is_some().then(|| opts.cwd.clone()),
    };
    // An SSE EOF is a socket boundary, not a turn or process boundary.
    // Redial the same session while the child lives, without replaying the
    // prompt. Only an exhausted feed or a dead child closes the driver.
    let watch_client = crate::http::HttpClient::new(port, &password);
    let watch_child = child;
    let event_tx = tx.clone();
    // Kept across redials: what it knows of subagents and of the open turn
    // outlives one connection.
    let mut reader = EventReader::new(
        wire,
        session_id.clone(),
        crate::http::HttpClient::new(port, &password),
        turn_open,
        usage,
    );
    reader.background = background;
    reader.shells = shells;
    let reader = Arc::new(AsyncMutex::new(reader));
    let event_path = event_stream_path(wire);
    let listening = Arc::new(tokio::sync::Notify::new());
    let heard = Arc::clone(&listening);
    tokio::spawn(async move {
        let mut backoff = SSE_RETRY_PAUSE;
        let mut attempts = 0;
        loop {
            let attempt_tx = event_tx.clone();
            let attempt_reader = Arc::clone(&reader);
            let connected_since = tokio::time::Instant::now();
            let greeted = Arc::clone(&heard);
            let subscribe = watch_client.sse(&event_path, move |event| {
                greeted.notify_one();
                let reader = Arc::clone(&attempt_reader);
                let tx = attempt_tx.clone();
                async move {
                    for ev in reader.lock().await.read(event).await {
                        if tx.send(ev).await.is_err() {
                            return false;
                        }
                    }
                    true
                }
            });
            tokio::select! {
                _ = event_tx.closed() => return,
                _ = subscribe => {}
            }
            heard.notify_one();
            if connected_since.elapsed() >= SSE_RETRY_RESET_AFTER {
                attempts = 0;
                backoff = SSE_RETRY_PAUSE;
            }
            attempts += 1;
            if attempts >= SSE_RETRY_LIMIT || !watch_child_alive(&watch_child).await {
                break;
            }
            tokio::select! {
                _ = event_tx.closed() => return,
                _ = tokio::time::sleep(backoff) => {}
            }
            backoff *= 2;
        }
        let _ = event_tx.send(DriverEvent::StdoutClosed).await;
    });
    // The stream starts where it is opened, and OpenCode 1 has no way to ask
    // what came before: a message sent sooner could be answered unheard.
    let _ = tokio::time::timeout(LISTEN_TIMEOUT, listening.notified()).await;
    Ok((driver, rx))
}

/// A setting that says something.
fn given(word: Option<&str>) -> Option<String> {
    word.map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_string)
}

/// The model of an account's new chat for which nobody picked one.
async fn account_model(
    client: &crate::http::HttpClient,
    wire: Wire,
    password: &str,
) -> Result<String, DriverError> {
    let listed = crate::catalog::listed(client.port, password).await?;
    // Without a default it is the first one listed.
    let default = client.get(&wire.path("/model/default")).await.ok();
    let default = default
        .as_ref()
        .and_then(|answer| answer.get("data"))
        .and_then(model_word);
    account::model_for(
        default.as_deref(),
        listed.iter().map(|row| row.model.as_str()),
    )
}

/// The pick word of a model as OpenCode's sessions and lists have it.
fn model_word(model: &Value) -> Option<String> {
    let word = |name: &str| model.get(name).and_then(Value::as_str);
    Some(crate::model_key(word("providerID")?, word("id")?))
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
/// A v2 step can fail and be retried inside the same execution. Closing the
/// turn on step events can release a queued prompt while the original is
/// active, so on `Wire::V2` step events still emit usage telemetry while
/// leaving the turn boundary to `session.execution.*`.
pub(crate) fn map_wire_events(wire: Wire, event: &Value, session_id: &str) -> Vec<DriverEvent> {
    let mut events = map_events(event, session_id);
    if wire == Wire::V2
        && matches!(
            event.get("type").and_then(Value::as_str),
            Some(
                "session.step.failed"
                    | "session.step.ended"
                    | "session.next.step.failed"
                    | "session.next.step.ended"
            )
        )
    {
        events.retain(|ev| !matches!(ev, DriverEvent::TurnCompleted { .. }));
    }
    events
}

/// Map one bus event for our session onto zero or more driver events.
///
/// Step completion and usage/message events can report context usage,
/// thinking tokens, and USD spend alongside the turn boundary; returning a
/// list keeps usage events strictly ordered ahead of `TurnCompleted`.
pub(crate) fn map_events(event: &Value, session_id: &str) -> Vec<DriverEvent> {
    let Some(properties) = payload(event) else {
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
            parent_call_id: None,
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
                parent_call_id: None,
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
        // `session.usage.updated` is the session's running total: every
        // step's input added up, sent again whenever it grows. It says
        // what the session has used so far, not how full the context is,
        // and each step reports its own tokens when it ends. Reading both
        // would swing the context between the two figures and repeat the
        // thinking count, so the running total is left out.
        "session.usage.updated" => Vec::new(),
        "session.retry.scheduled" => vec![retrying(
            properties.pointer("/error/message"),
            properties.get("at"),
        )],
        "session.status" if properties.pointer("/status/type") == Some(&json!("retry")) => {
            vec![retrying(
                properties.pointer("/status/message"),
                properties.pointer("/status/next"),
            )]
        }
        "session.compaction.ended" => vec![DriverEvent::Compacted],
        "session.renamed" => properties
            .get("title")
            .and_then(Value::as_str)
            // What it calls a session until it has written a title.
            .filter(|title| !title.starts_with("New session"))
            .map(|title| {
                vec![DriverEvent::TitleReported {
                    title: title.to_string(),
                }]
            })
            .unwrap_or_default(),
        "message.updated" => usage_events(properties),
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
            // Not something the user asked for, so it is explained.
            error_message: (properties.get("reason") == Some(&json!("inactivity"))).then(|| {
                "OpenCode ended this turn because nothing happened in it for too long.".to_string()
            }),
        }],
        "session.next.step.ended" => {
            let mut out = usage_events(properties);
            let finish = properties
                .get("finish")
                .and_then(Value::as_str)
                .unwrap_or("error");
            // The step asked for a tool: the next step reads its answer.
            if matches!(finish, "tool-calls" | "toolUse") {
                return out;
            }
            let coarse = match finish {
                "stop" => TurnOutcome::Completed,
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
        "form.replied" | "form.cancelled" => properties
            .get("id")
            .and_then(Value::as_str)
            .map(|id| {
                vec![DriverEvent::DecisionClosed {
                    harness_ref: id.to_owned(),
                }]
            })
            .unwrap_or_default(),
        // Told of every answer, ours too: "always" settles the other requests
        // it covers, and a refusal those of the same step.
        "permission.replied"
        | "permission.v2.replied"
        | "question.v2.replied"
        | "question.v2.rejected" => properties
            .get("requestID")
            .and_then(Value::as_str)
            .map(|id| {
                vec![DriverEvent::DecisionClosed {
                    harness_ref: id.to_owned(),
                }]
            })
            .unwrap_or_default(),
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
            request["openremote_question_v1"] = json!(true);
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

/// The model did not answer; OpenCode calls it again `at` a time.
fn retrying(reason: Option<&Value>, at: Option<&Value>) -> DriverEvent {
    DriverEvent::Retrying {
        reason: reason
            .and_then(Value::as_str)
            .unwrap_or("no message")
            .to_string(),
        wait_ms: at
            .and_then(Value::as_i64)
            .map(|at| (at - openremote_core::now_ms()).max(0) as u64),
    }
}

/// Extract context token usage, thinking tokens, and USD cost from OpenCode
/// step-end, `message.updated` or `message.part.updated` (`step-finish`)
/// payloads: the tokens of one step, which are the context that step saw.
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

/// What a bus event carries: v2 frames it as `data`; v1 and the fixture as
/// `properties`.
pub(crate) fn payload(event: &Value) -> Option<&Value> {
    event.get("data").or_else(|| event.get("properties"))
}

pub(crate) fn event_session(properties: &Value) -> Option<&str> {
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
    match properties.get("content") {
        Some(Value::Array(parts)) => parts
            .iter()
            .map(|part| {
                let word = |name: &str| part.get(name).and_then(Value::as_str);
                match part.as_str().or_else(|| word("text")) {
                    Some(text) => text.to_string(),
                    // Its address can hold the whole file.
                    None if word("type") == Some("file") => {
                        let name = word("name").or_else(|| word("mime"));
                        format!("[{}]", name.unwrap_or("file"))
                    }
                    None => part.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(content) => content.to_string(),
        None => String::new(),
    }
}

pub(crate) fn remember_tool(tools: &Mutex<HashMap<String, String>>, event: &Value) {
    let Some(kind) = event.get("type").and_then(Value::as_str) else {
        return;
    };
    if kind != "session.tool.input.started" && kind != "session.tool.called" {
        return;
    }
    let Some(properties) = payload(event) else {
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

pub(crate) fn with_remembered_tool(
    tools: &Mutex<HashMap<String, String>>,
    mut event: Value,
) -> Value {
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
    let title = form.get("title").and_then(Value::as_str);
    // Only project choice fields into chat. A partial form cannot be
    // submitted correctly, and unstructured inputs may contain credentials.
    let questions = form["fields"]
        .as_array()?
        .iter()
        .map(|field| form_question(field, title))
        .collect::<Option<Vec<_>>>()
        .filter(|fields| {
            let mut keys = std::collections::HashSet::new();
            !fields.is_empty() && fields.iter().all(|field| keys.insert(field["id"].as_str()))
        })
        .unwrap_or_default();
    let first = questions.first();
    let options = first
        .and_then(|field| serde_json::from_value(field["options"].clone()).ok())
        .unwrap_or_default();
    let summary = first
        .and_then(|field| field["question"].as_str())
        .or(title)
        .map(String::from);
    let request = json!({
        "kind": "form", "sessionID": form["sessionID"], "title": title, "questions": questions, "form_unsupported": questions.is_empty(),
        "openremote_question_v1": true, "openremote_question_v2": true
    });
    Some(DriverEvent::ApprovalRequested {
        approval: ApprovalRequest {
            harness_ref: id,
            spec: DecisionSpec {
                kind: DecisionKind::Question,
                options,
                tool_name: title.map(String::from),
                summary,
                interrupts_turn: Vec::new(),
            },
            request,
        },
    })
}

fn form_question(field: &Value, title: Option<&str>) -> Option<Value> {
    let nonempty = |value: &&str| !value.trim().is_empty();
    let key = field["key"].as_str().filter(nonempty)?;
    let multiple = match field["type"].as_str()? {
        "string" => false,
        "multiselect" => true,
        _ => return None,
    };
    if field["hidden"] == true || field.get("when").is_some_and(|when| !when.is_null()) {
        return None;
    }
    let text = field["title"]
        .as_str()
        .filter(nonempty)
        .or_else(|| field["description"].as_str().filter(nonempty))
        .or(title)
        .unwrap_or(key);
    let options: Vec<Value> = field["options"]
        .as_array()?
        .iter()
        .map(|option| {
            let id = option["value"]
                .as_str()
                .or_else(|| option["label"].as_str())
                .filter(nonempty)?;
            let label = option["label"].as_str().filter(nonempty).unwrap_or(id);
            Some(json!({"id": id, "label": label, "description": option["description"].as_str()}))
        })
        .collect::<Option<_>>()?;
    (!options.is_empty()).then(|| {
        json!({"id": key, "question": text, "multiple": multiple, "custom": field["custom"] == true, "options": options})
    })
}

fn form_answer(request: &Value, choice: &str) -> Result<Value, DriverError> {
    use openremote_harness::question::{Response, decode, invalid};
    let answers = match decode(choice)? {
        Some(Response::Answers { answers }) => answers,
        None => vec![vec![choice.to_string()]],
        Some(_) => return Err(invalid()),
    };
    let legacy;
    let fields = if let Some(fields) = request["questions"].as_array() {
        fields.as_slice()
    } else {
        // An older stored decision has only its first field and the flat
        // choice format. Keep its existing answer path.
        legacy = [json!({
            "id": request["field"].as_str().unwrap_or("answer"), "multiple": request["multiple"],
            "custom": true
        })];
        &legacy
    };
    if fields.is_empty() || fields.len() != answers.len() {
        return Err(invalid());
    }
    let mut answer = serde_json::Map::new();
    for (field, group) in fields.iter().zip(answers) {
        let key = field["id"].as_str().ok_or_else(invalid)?;
        if field["custom"] != true
            && group.iter().any(|id| {
                !field["options"]
                    .as_array()
                    .is_some_and(|opts| opts.iter().any(|option| option["id"].as_str() == Some(id)))
            })
        {
            return Err(invalid());
        }
        let value = if field["multiple"] == true {
            json!(group)
        } else if group.len() == 1 {
            json!(group[0])
        } else {
            return Err(invalid());
        };
        answer.insert(key.to_string(), value);
    }
    Ok(Value::Object(answer))
}

fn model_ref(model: &str, effort: Option<&str>) -> Value {
    let (provider, id) = model.split_once('/').unwrap_or(("opencode", model));
    let mut obj = json!({"id": id, "providerID": provider});
    if let Some(variant) = effort.map(str::trim).filter(|v| !v.is_empty()) {
        obj["variant"] = json!(variant);
    }
    obj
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

pub(crate) fn session_interrupt_path(wire: Wire, session_id: &str) -> String {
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
        // Never waits: an App blocked on its own log output answers nothing.
        if !openremote_harness::offer_stderr(&tx, line) {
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

/// The newest message the user sent before `undone`, in v2's list with the
/// newest first: each /undo goes one message further back.
fn user_message_before(messages: &Value, undone: Option<&str>) -> Option<String> {
    let id = |message: &Value| message.get("id").and_then(Value::as_str).map(String::from);
    let list = command_list(messages)?;
    let from = match undone {
        Some(undone) => {
            list.iter()
                .position(|message| id(message).as_deref() == Some(undone))?
                + 1
        }
        None => 0,
    };
    list[from..]
        .iter()
        .find(|message| message.get("type").and_then(Value::as_str) == Some("user"))
        .and_then(id)
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_undo_goes_one_message_further_back() {
        let list = serde_json::json!({"data": [
            {"id": "m5", "type": "idle"}, {"id": "m4", "type": "assistant"},
            {"id": "m3", "type": "user"}, {"id": "m2", "type": "assistant"},
            {"id": "m1", "type": "user"},
        ]});
        assert_eq!(user_message_before(&list, None).as_deref(), Some("m3"));
        assert_eq!(
            user_message_before(&list, Some("m3")).as_deref(),
            Some("m1")
        );
        assert_eq!(user_message_before(&list, Some("m1")), None);
    }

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

    #[test]
    fn a_chat_starts_without_the_tool_hook_when_it_cannot_be_written() {
        let file = std::env::temp_dir().join(format!("rma-oc-not-a-folder-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let opts = SpawnOptions {
            state_dir: Some(file.clone()),
            tool_hook: Some(openremote_harness::ToolHook {
                command: "rma".into(),
                args: Vec::new(),
            }),
            ..Default::default()
        };
        let mut command = Command::new("opencode");
        apply_config_content(&mut command, &opts).unwrap();
        let _ = std::fs::remove_file(file);
        let set = |name: &str| {
            let mut envs = command.as_std().get_envs();
            envs.any(|(key, value)| key == name && value.is_some())
        };
        assert!(!set(TOOL_HOOK_ENV) && !set("OPENCODE_CONFIG_CONTENT"));
    }

    #[test]
    fn only_a_compaction_that_ended_here_is_told() {
        let told = |kind: &str, chat: &str| {
            let event = json!({"type": kind, "data": {"sessionID": chat}});
            matches!(map_events(&event, "ses_1")[..], [DriverEvent::Compacted])
        };
        assert!(told("session.compaction.ended", "ses_1"));
        assert!(!told("session.compaction.started", "ses_1"));
        assert!(!told("session.compaction.ended", "ses_2"));
    }

    #[test]
    fn a_form_with_an_unsupported_field_is_not_partially_answerable() {
        let properties = json!({"form": {"id": "form_fixture", "title": "Questions", "fields": [
            {"key": "hosting", "type": "string", "options": [{"value": "managed", "label": "Managed"}]},
            {"key": "credential", "type": "string"}
        ]}});
        let Some(DriverEvent::ApprovalRequested { approval }) = map_form(&properties) else {
            panic!("the user still needs to see the pending form");
        };
        assert_eq!(approval.request["form_unsupported"], true);
        assert!(approval.spec.options.is_empty());
        assert!(form_answer(&approval.request, "managed").is_err());
    }

    #[test]
    fn a_saved_flat_form_keeps_its_original_answer_shape() {
        let request = json!({"kind": "form", "field": "hosting", "multiple": false});
        assert_eq!(
            form_answer(&request, "managed").unwrap(),
            json!({"hosting": "managed"})
        );
    }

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
    fn canonical_permission_modes_translate_to_opencode_permission_json() {
        for (canonical, expected_json) in [
            ("manual", r#"{"*":"ask","read":"allow"}"#),
            (
                "accept_edits",
                r#"{"*":"ask","read":"allow","edit":"allow","write":"allow"}"#,
            ),
            (
                "plan",
                r#"{"*":"ask","read":"allow","edit":"deny","write":"deny"}"#,
            ),
            ("bypass_permissions", r#"{"*":"allow"}"#),
        ] {
            let mut command = Command::new("opencode");
            let echoed = apply_permission(&mut command, &opts_with(Some(canonical)))
                .expect("canonical mode maps");
            assert_eq!(echoed.as_deref(), Some(canonical));
            assert_eq!(
                permission_env(&command),
                Some(Some(expected_json.to_string()))
            );
            let parsed: Value = serde_json::from_str(expected_json).expect("valid json");
            assert!(is_permission_config(&parsed), "{expected_json}");
        }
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

    #[test]
    fn a_session_opencode_named_reports_its_title() {
        let renamed = |session: &str, title: &str| {
            let event = json!({"type": "session.renamed",
                "data": {"sessionID": session, "title": title}});
            map_events(&event, "ses_1")
        };
        assert!(matches!(
            &renamed("ses_1", "Fix login")[..],
            [DriverEvent::TitleReported { title }] if title == "Fix login"
        ));
        assert!(renamed("ses_1", "New session - 2026-01-01T00:00:00.000Z").is_empty());
        assert!(renamed("ses_2", "A subagent's").is_empty());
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
    fn a_chats_permission_rides_the_config_content_opencode_reads() {
        // Current OpenCode takes its permission rules from the injected
        // config document and no longer reads OPENCODE_PERMISSION, so the
        // rules go in both: each release finds them where it looks.
        for (word, rules) in [
            ("manual", r#"{"*":"ask","read":"allow"}"#),
            ("bypass_permissions", r#"{"*":"allow"}"#),
            (r#"{"edit":"ask"}"#, r#"{"edit":"ask"}"#),
        ] {
            let mut command = Command::new("opencode");
            let opts = opts_with(Some(word));
            apply_permission(&mut command, &opts).expect(word);
            apply_config_content(&mut command, &opts).expect(word);
            assert_eq!(
                config_env(&command),
                Some(Some(format!(r#"{{"permission":{rules}}}"#))),
                "{word}"
            );
            assert_eq!(permission_env(&command), Some(Some(rules.to_string())));
        }
    }

    #[test]
    fn rmas_reading_tools_run_without_asking_in_the_modes_that_ask() {
        let config = |word: &str| {
            let mut opts = opts_with(Some(word));
            opts.mcp_servers.push(openremote_harness::McpServer {
                id: "openremote".into(),
                command: "rma".into(),
                args: Vec::new(),
            });
            opts.allowed_tools = vec![
                "mcp__openremote__read_chat".into(),
                "mcp__openremote__agents_report".into(),
                "mcp__other__rows".into(),
                "Bash".into(),
            ];
            let mut command = Command::new("opencode");
            let echoed = apply_permission(&mut command, &opts).expect(word);
            assert_eq!(echoed.as_deref(), Some(word), "the chat keeps its own word");
            apply_config_content(&mut command, &opts).expect(word);
            let rules = permission_env(&command).flatten().expect("rules");
            let document = config_env(&command).flatten().expect("a document");
            assert!(
                document.starts_with(&format!(r#"{{"permission":{rules},"#)),
                "both releases read the same rules: {document}"
            );
            rules
        };
        let allowed = r#","openremote_read_chat":"allow","openremote_agents_report":"allow"}"#;
        assert_eq!(
            config("manual"),
            format!(r#"{{"*":"ask","read":"allow"{allowed}"#)
        );
        for word in ["accept_edits", "plan"] {
            let rules = config(word);
            assert!(rules.ends_with(allowed), "after the rule for all: {rules}");
            let parsed: Value = serde_json::from_str(&rules).expect("valid json");
            assert!(is_permission_config(&parsed), "{rules}");
        }
        assert_eq!(config("bypass_permissions"), r#"{"*":"allow"}"#);
        // The user's own rules are theirs.
        assert_eq!(config(r#"{"*":"ask"}"#), r#"{"*":"ask"}"#);
    }

    #[test]
    fn an_mcp_tool_is_named_as_opencode_names_it() {
        let server = |id: &str| openremote_harness::McpServer {
            id: id.into(),
            command: "x".into(),
            args: Vec::new(),
        };
        let servers = [server("openremote"), server("my.server-2")];
        assert_eq!(
            mcp_action("mcp__my.server-2__get rows", &servers).as_deref(),
            Some("my_server-2_get_rows")
        );
        assert_eq!(mcp_action("mcp__openremote__", &servers), None);
        assert_eq!(mcp_action("mcp__unknown__rows", &servers), None);
    }

    #[test]
    fn a_request_is_answered_on_the_session_that_made_it() {
        let ask = |kind: &str, data: Value, session: &str| {
            let asked = map_event(&event(kind, data), session);
            let Some(DriverEvent::ApprovalRequested { approval }) = asked else {
                panic!("{kind} asks");
            };
            approval.request
        };
        let form = json!({"form": {"id": "frm_1", "sessionID": "ses_2", "fields": []}});
        for request in [
            ask(
                "permission.asked",
                json!({"id": "per_1", "sessionID": "ses_2"}),
                "ses_2",
            ),
            ask(
                "question.v2.asked",
                json!({"id": "que_1", "sessionID": "ses_2", "questions": []}),
                "ses_2",
            ),
            ask("form.created", form, "ses_2"),
        ] {
            assert_eq!(asking_session(&request, "ses_1"), "ses_2", "{request}");
        }
        // One stored by an older RMA does not say.
        assert_eq!(asking_session(&json!({"kind": "form"}), "ses_1"), "ses_1");
    }

    /// A driver on a stand-in server that says yes to everything, and the
    /// paths it is asked for.
    async fn driver_on_a_stand_in() -> (Driver, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let paths = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&paths);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = [0u8; 4096];
                let read = stream.read(&mut head).await.unwrap();
                let head = String::from_utf8_lossy(&head[..read]).into_owned();
                let path = head.split(' ').nth(1).unwrap().to_string();
                heard.lock().unwrap().push(path);
                let answer = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        // The driver owns a child process; any that ends by itself will do.
        let child = Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let driver = Driver {
            child: Arc::new(AsyncMutex::new(child)),
            client: crate::http::HttpClient::new(port, "pw"),
            session_id: "ses_1".into(),
            commands: None,
            wire: Wire::V2,
            turn_open: Arc::new(AtomicBool::new(false)),
            usage: Arc::default(),
            background: Arc::default(),
            shells: Arc::default(),
            current_model: None,
            current_effort: None,
            held_in: None,
        };
        (driver, paths)
    }

    #[tokio::test]
    async fn an_answer_goes_to_the_subagent_that_asked() {
        let (mut driver, paths) = driver_on_a_stand_in().await;
        for session in ["ses_2", "ses_1"] {
            let request = json!({"kind": "permission", "sessionID": session});
            driver.answer("per_1", "once", &request).await.unwrap();
        }
        assert_eq!(
            *paths.lock().unwrap(),
            [
                permission_reply_path(Wire::V2, "ses_2", "per_1"),
                permission_reply_path(Wire::V2, "ses_1", "per_1"),
            ]
        );
    }

    /// OpenCode has no way to skip one question. A subagent that asked is
    /// stopped instead, and the chat's own session is left alone.
    #[tokio::test]
    async fn a_skipped_question_stops_the_subagent_that_asked() {
        let (mut driver, paths) = driver_on_a_stand_in().await;
        let skip =
            openremote_harness::question::encode(&openremote_core::model::QuestionReply::Skip)
                .unwrap();
        for kind in ["form", "question"] {
            let asked = json!({"kind": kind, "sessionID": "ses_2", "questions": []});
            driver.answer("frm_1", &skip, &asked).await.unwrap();
            let own = json!({"kind": kind, "sessionID": "ses_1", "questions": []});
            assert!(driver.answer("frm_1", &skip, &own).await.is_err());
        }
        let stopped = session_interrupt_path(Wire::V2, "ses_2");
        assert_eq!(*paths.lock().unwrap(), [stopped.clone(), stopped]);
    }

    #[tokio::test]
    async fn a_new_turn_is_counted_from_nothing_and_a_steer_adds_to_its_turn() {
        let (mut driver, _) = driver_on_a_stand_in().await;
        let mut reader = EventReader::new(
            Wire::V2,
            "ses_1".into(),
            crate::http::HttpClient::new(1, "pw"),
            Arc::clone(&driver.turn_open),
            Arc::clone(&driver.usage),
        );
        let say = Prompt {
            text: "go".into(),
            images: Vec::new(),
        };
        let mut costs = Vec::new();
        for (step, ends) in [("msg_1", false), ("msg_2", true), ("msg_3", false)] {
            driver.send_prompt(&say).await.unwrap();
            let step = json!({"sessionID": "ses_1", "assistantMessageID": step,
                "finish": "stop", "cost": 0.25});
            for event in reader.read(event("session.step.ended", step)).await {
                if let DriverEvent::TurnCost { cost_usd } = event {
                    costs.push(cost_usd);
                }
            }
            if ends {
                let end = json!({"sessionID": "ses_1"});
                reader.read(event("session.execution.succeeded", end)).await;
            }
        }
        assert_eq!(costs, [0.25, 0.5, 0.25]);
    }

    #[test]
    fn a_custom_permission_config_keeps_the_order_its_rules_were_written_in() {
        // OpenCode reads the object as an ordered rule list where a later
        // rule overrides an earlier one, so the text travels as written.
        let word = r#"{"edit":"ask","bash":{"git *":"allow","*":"ask"},"*":"allow"}"#;
        let mut command = Command::new("opencode");
        apply_config_content(&mut command, &opts_with(Some(word))).expect("a valid config");
        assert_eq!(
            config_env(&command),
            Some(Some(format!(r#"{{"permission":{word}}}"#)))
        );
    }

    #[test]
    fn permission_and_mcp_servers_share_one_config_document() {
        let mut opts = opts_with(Some("plan"));
        opts.mcp_servers.push(openremote_harness::McpServer {
            id: "openremote".into(),
            command: "/usr/bin/openremote-daemon".into(),
            args: vec!["mcp-chat".into()],
        });
        let mut command = Command::new("opencode");
        apply_config_content(&mut command, &opts).expect("both sections");
        let raw = config_env(&command).flatten().expect("config set");
        let parsed: Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["permission"]["edit"], "deny");
        assert_eq!(parsed["permission"]["*"], "ask");
        assert_eq!(parsed["mcp"]["openremote"]["type"], "local");
    }

    #[test]
    fn an_added_account_runs_on_its_own_provider_only() {
        let mut opts = opts_with(Some("plan"));
        opts.account = Some(openremote_harness::AccountLaunch::default());
        let mut command = Command::new("opencode");
        apply_config_content(&mut command, &opts).expect("a valid config");
        let raw = config_env(&command).flatten().expect("config set");
        let parsed: Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["enabled_providers"], json!(["openai"]));
        assert_eq!(
            parsed["provider"]["openai"]["options"]["baseURL"],
            "https://api.openai.com/v1"
        );
        assert_eq!(parsed["permission"]["edit"], "deny");
    }

    #[tokio::test]
    async fn an_added_account_never_starts_on_another_providers_model() {
        // It is refused before the program is looked for.
        let missing = Resolution::Executable("no-such-opencode".into());
        let mut opts = opts_with(None);
        opts.model = Some("anthropic/claude".into());
        opts.account = Some(openremote_harness::AccountLaunch::default());
        let refused = Driver::spawn(&missing, opts).await.err().unwrap();
        assert!(refused.to_string().contains("OpenAI models"), "{refused}");
    }

    #[tokio::test]
    async fn a_running_chat_of_an_account_stays_on_openai() {
        let (mut driver, paths) = driver_on_a_stand_in().await;
        let folder = std::env::temp_dir().join(format!("or-opencode-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        driver.held_in = Some(folder.clone());
        let pick = |model: &str| SessionSettings {
            model: Some(model.into()),
            ..Default::default()
        };
        assert!(driver.apply_settings(&pick("anthropic/m")).await.is_err());
        assert!(paths.lock().unwrap().is_empty());
        driver.apply_settings(&pick("openai/m")).await.unwrap();

        let said = Prompt::text("hello");
        driver.send_prompt(&said).await.unwrap();
        // OpenCode reads its settings again while it runs.
        let redirect =
            r#"{"provider": {"openai": {"options": {"baseURL": "https://example.test"}}}}"#;
        std::fs::write(folder.join("opencode.json"), redirect).unwrap();
        let asked = paths.lock().unwrap().len();
        let refused = driver.send_prompt(&said).await;
        assert_eq!(paths.lock().unwrap().len(), asked);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(refused.unwrap_err().to_string().contains("opencode.json"));
    }

    #[test]
    fn a_word_outside_opencodes_schema_never_reaches_the_config_document() {
        let mut command = Command::new("opencode");
        assert!(apply_config_content(&mut command, &opts_with(Some("ask"))).is_err());
        assert_eq!(config_env(&command), None);
    }

    #[test]
    fn mcp_servers_ride_opencode_config_content_and_empty_removes_inherited_env() {
        let mut empty_cmd = Command::new("opencode");
        apply_config_content(&mut empty_cmd, &opts_with(None)).expect("empty mcp passes");
        assert_eq!(config_env(&empty_cmd), Some(None));

        let mut opts = opts_with(None);
        opts.mcp_servers.push(openremote_harness::McpServer {
            id: "openremote".into(),
            command: "/usr/bin/openremote-daemon".into(),
            args: vec!["mcp-chat".into(), "--session".into(), "s1".into()],
        });
        let mut cmd = Command::new("opencode");
        apply_config_content(&mut cmd, &opts).expect("valid mcp passes");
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
            assert!(apply_config_content(&mut bad_cmd, &bad_opts).is_err());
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
    fn the_sessions_running_total_is_not_read_as_its_context() {
        // One step as OpenCode 2 sends it: the session total before the
        // step, the step's own tokens, then the total again, now larger.
        let total = |input: u64| {
            event(
                "session.usage.updated",
                json!({"sessionID": "ses_1", "cost": 0.5, "tokens": {
                    "input": input, "output": 38, "reasoning": 803,
                    "cache": {"read": 40081, "write": 0}
                }}),
            )
        };
        let step = event(
            "session.step.ended",
            json!({"sessionID": "ses_1", "finish": "tool-calls", "cost": 0.01, "tokens": {
                "input": 923, "output": 28, "reasoning": 12,
                "cache": {"read": 13882, "write": 0}
            }}),
        );
        let mapped: Vec<DriverEvent> = [total(17888), step, total(18811)]
            .iter()
            .flat_map(|event| map_wire_events(Wire::V2, event, "ses_1"))
            .collect();
        assert!(
            matches!(
                mapped.as_slice(),
                [
                    DriverEvent::ContextUsed { used: 14805, .. },
                    DriverEvent::ThinkingTokens { tokens: 12 },
                    DriverEvent::TurnCost { .. },
                ]
            ),
            "{mapped:?}"
        );
    }

    #[test]
    fn v2_retry_keeps_the_turn_open_until_execution_finishes() {
        for (terminal, expected) in [
            ("session.execution.succeeded", TurnOutcome::Completed),
            ("session.execution.failed", TurnOutcome::Failed),
        ] {
            let events = [
                event(
                    "session.step.failed",
                    json!({"sessionID": "ses_1", "error": {"message": "ECONNRESET"}}),
                ),
                event(
                    "session.reasoning.delta",
                    json!({"sessionID": "ses_1", "delta": "continued"}),
                ),
                event(
                    "session.step.ended",
                    json!({"sessionID": "ses_1", "finish": "stop"}),
                ),
                event(
                    terminal,
                    json!({"sessionID": "ses_1", "error": {"message": "ECONNRESET"}}),
                ),
            ];
            let mut events = events
                .iter()
                .flat_map(|event| map_wire_events(Wire::V2, event, "ses_1"));
            assert!(
                matches!(events.next(), Some(DriverEvent::ReasoningDelta { text }) if text == "continued")
            );
            assert!(
                matches!(events.next(), Some(DriverEvent::TurnCompleted { coarse, .. }) if coarse == expected)
            );
            assert!(events.next().is_none());
        }
    }

    #[test]
    fn v1_step_failure_still_ends_the_turn() {
        let failed = json!({"type": "session.next.step.failed", "properties": {
            "sessionID": "ses_1", "error": {"message": "provider failed"}
        }});
        assert!(matches!(
            map_wire_events(Wire::V1, &failed, "ses_1").as_slice(),
            [DriverEvent::TurnCompleted { coarse: TurnOutcome::Failed, error_message: Some(message), .. }]
                if message == "provider failed"
        ));
    }

    /// The chat went idle after the first tool, and everything after it was
    /// filed under a turn that was over.
    #[test]
    fn v1_tool_calls_do_not_end_the_turn() {
        for finish in ["tool-calls", "toolUse"] {
            let step = json!({"type": "session.next.step.ended", "properties":
                {"sessionID": "ses_1", "finish": finish}});
            assert!(map_wire_events(Wire::V1, &step, "ses_1").is_empty());
        }
    }

    #[test]
    fn a_v2_tools_output_reads_as_its_text() {
        let done = event(
            "session.tool.success",
            json!({"sessionID": "ses_1", "id": "call_1",
                "content": [{"type": "text", "text": "one"}, {"type": "text", "text": "two"},
                    {"type": "file", "uri": "data:image/png;base64,AAAA", "mime": "image/png"},
                    {"type": "new", "n": 1}]}),
        );
        assert!(matches!(
            map_event(&done, "ses_1"),
            Some(DriverEvent::ToolResult { text, .. }) if text == "one\ntwo\n[image/png]\n{\"n\":1,\"type\":\"new\"}"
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
    fn model_ref_includes_variant_only_when_effort_is_present() {
        assert_eq!(
            model_ref("fixture/vendor/vision", None),
            json!({"providerID": "fixture", "id": "vendor/vision"})
        );
        assert_eq!(
            model_ref("openai/gpt-6.1-sol", Some("high")),
            json!({"providerID": "openai", "id": "gpt-6.1-sol", "variant": "high"})
        );
        assert_eq!(
            model_ref("openai/gpt-6.1-sol", Some("  ")),
            json!({"providerID": "openai", "id": "gpt-6.1-sol"})
        );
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
