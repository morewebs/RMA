//! The Muse Code session driver: one `muse serve` process per chat.

use std::path::Path;
use std::sync::{Arc, Mutex};

use openremote_harness::tasks::TaskAnswer;
use openremote_harness::{
    CommandRun, DriverError, DriverEvent, Image, Prompt, Resolution, SessionSettings, SpawnOptions,
};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::catalog::{Skill, skills};
use crate::events::Chat;
use crate::rpc::{Connection, Incoming, Open, STOPPED, command_id};
use crate::{asks, tool_hook};

/// The id of RMA's own MCP server on a chat.
const OWN_MCP_SERVER: &str = "openremote";
/// How long Muse waits for one call to RMA's own server, in seconds: longer
/// than that server's longest wait, for a plugin tool.
const OWN_TOOL_TIMEOUT_SECS: u64 = 670;

/// Said once in a chat whose Muse does not run the chat's tool hook.
const NOT_WATCHED: &str =
    "This Muse Code does not let RMA watch its tools, so plugins that do are off in this chat";

/// What `/init` asks of Muse: OpenRemote's own words for the file its
/// terminal would have it write.
const INIT_PROMPT: &str = "Look through this repository and write an AGENTS.md at its root for coding agents working here: how the project is laid out, how to build, test and lint it, the conventions the code follows, and anything a newcomer would trip over. Keep it short and specific to this project; if an AGENTS.md already exists, improve it rather than starting over.";

pub struct Driver {
    connection: Arc<Connection>,
    chat: Arc<Mutex<Chat>>,
    session: String,
}

impl Driver {
    /// Start `muse serve` and open the chat's session on it.
    pub async fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        if opts.endpoint.is_some() {
            return Err(DriverError::Harness(
                "Muse Code runs on Meta's own models only".into(),
            ));
        }
        let mut problems = Vec::new();
        let hook = opts.tool_hook.as_ref().map(tool_hook::overrides);
        let opened = match open(resolution, &opts, hook.clone()).await {
            // A Muse that does not take the hook this way still runs chats.
            Err(DriverError::Protocol(why)) if hook.is_some() && why.starts_with(STOPPED) => {
                let opened = open(resolution, &opts, None).await?;
                problems.push(NOT_WATCHED.to_string());
                opened
            }
            opened => opened?,
        };
        let (connection, incoming) = opened;
        let connection = Arc::new(connection);
        let session = match open_session(&connection, &opts, &mut problems).await {
            Ok(session) => session,
            Err(error) => return Err(connection.failed_start(error).await),
        };
        let id = session["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        if hook.is_some() && problems.iter().all(|said| said != NOT_WATCHED) {
            // Muse can also start and leave out a hook it can't read.
            let listed = connection.call("hook/list", json!({"sessionId": id}));
            if listed.await.is_ok_and(|list| !tool_hook::installed(&list)) {
                problems.push(NOT_WATCHED.to_string());
            }
        }
        let chat = Arc::new(Mutex::new(Chat {
            session: Some(id.clone()),
            turn: session["activeTurnId"].as_str().map(String::from),
            ..Chat::default()
        }));
        let (tx, rx) = mpsc::channel(256);
        let _ = tx
            .send(DriverEvent::Initialized {
                session_ref: id.clone(),
                model: session["modelId"].as_str().map(String::from),
                permission_mode: None,
            })
            .await;
        for message in problems {
            let _ = tx.send(DriverEvent::Problem { message }).await;
        }
        tokio::spawn(pump(
            incoming,
            tx,
            Arc::clone(&chat),
            Arc::clone(&connection),
            opts.allowed_tools,
        ));
        Ok((
            Self {
                connection,
                chat,
                session: id,
            },
            rx,
        ))
    }

    /// Send one message. While a turn runs it joins that turn.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        let known = if names_a_command(&prompt.text) {
            skills(&self.connection, &self.session)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let input = input_parts(prompt, &known);
        let first = {
            let mut chat = self.chat.lock().unwrap();
            let first = chat.turn.is_none();
            chat.awaiting = first;
            first
        };
        let sent = self
            .call("turn/start", json!({"input": input, "ifBusy": "steer"}))
            .await;
        self.settle(first, &sent);
        sent.map(|_| ())
    }

    /// The answer to a call that starts a turn can come after the turn's own
    /// events, which then count.
    fn settle(&self, first: bool, answer: &Result<Value, DriverError>) {
        if !first {
            return;
        }
        let mut chat = self.chat.lock().unwrap();
        if std::mem::take(&mut chat.awaiting) {
            chat.turn = answer
                .as_ref()
                .ok()
                .and_then(|answer| answer["turnId"].as_str())
                .map(String::from);
        }
    }

    /// Apply a model or an effort to this chat now.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        if let Some(model) = &settings.model {
            self.call("session/setModel", json!({"model": {"modelId": model}}))
                .await?;
        }
        if let Some(effort) = &settings.effort {
            self.call(
                "session/setReasoningEffort",
                json!({"reasoningEffort": effort}),
            )
            .await?;
        }
        Ok(())
    }

    /// One of Muse's own commands, which its terminal parses itself: sent as
    /// text it would reach the model as words.
    pub async fn run_command(
        &mut self,
        action: &str,
        args: &str,
    ) -> Result<CommandRun, DriverError> {
        match action {
            "compact" => self.compact(args.trim()).await,
            "goal" => self.goal(args.trim()).await,
            "init" => {
                self.send_prompt(&Prompt::text(INIT_PROMPT)).await?;
                Ok(CommandRun::Turn)
            }
            other => Err(DriverError::Harness(format!(
                "Muse Code has no call for /{other} here"
            ))),
        }
    }

    /// `words` say what the summary should keep.
    async fn compact(&mut self, words: &str) -> Result<CommandRun, DriverError> {
        let mut params = json!({});
        if !words.is_empty() {
            if !self.connection.experimental() {
                return Err(DriverError::Harness(
                    "This Muse Code takes no words after /compact. Send it alone, or update Muse Code"
                        .into(),
                ));
            }
            params["instructions"] = json!(words);
        }
        self.chat.lock().unwrap().compacting = true;
        let answer = self.call("session/compact", params).await;
        let nothing = match &answer {
            Ok(answer) => answer["status"] == "noop",
            Err(DriverError::NotFound(reason)) => reason == "missing_run",
            Err(_) => false,
        };
        if nothing || answer.is_err() {
            self.chat.lock().unwrap().compacting = false;
        }
        if nothing {
            return Ok(CommandRun::Done(Some("Nothing to compact yet.".into())));
        }
        answer.map(|_| CommandRun::Turn)
    }

    async fn goal(&mut self, words: &str) -> Result<CommandRun, DriverError> {
        const NONE: &str = "Muse has no goal set. /goal <objective> sets one.";
        let done = |words: String| Ok(CommandRun::Done(Some(words)));
        if words.is_empty() {
            let goal = self.chat.lock().unwrap().goal.clone();
            return done(match goal {
                Some(goal) if goal.status.is_empty() || goal.status == "active" => {
                    format!("Muse's goal: {}", goal.objective)
                }
                Some(goal) => format!("Muse's goal ({}): {}", goal.status, goal.objective),
                None => NONE.into(),
            });
        }
        let (method, params, said) = match words.to_ascii_lowercase().as_str() {
            "clear" => ("goal/clear", json!({}), "Goal cleared.".to_string()),
            "pause" => ("goal/pause", json!({}), "Goal paused.".to_string()),
            "resume" => ("goal/resume", json!({}), "Goal resumed.".to_string()),
            _ => (
                "goal/set",
                json!({"objective": words}),
                format!("Goal set: {words}"),
            ),
        };
        let wakes = matches!(method, "goal/set" | "goal/resume");
        let first = {
            let mut chat = self.chat.lock().unwrap();
            let first = wakes && chat.turn.is_none();
            chat.awaiting |= first;
            first
        };
        let answer = self.call(method, params).await;
        self.settle(first, &answer);
        match answer {
            Err(DriverError::NotFound(reason)) if reason == "missing_goal" => done(NONE.into()),
            // Muse sets to work on it at once.
            Ok(answer) if first && answer["turnId"].is_string() => Ok(CommandRun::Turn),
            Ok(_) => done(said),
            Err(error) => Err(error),
        }
    }

    /// Interrupt the running turn. No running turn = nothing to do.
    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        let (turn, busy) = {
            let chat = self.chat.lock().unwrap();
            let busy = chat.turn.is_some() || chat.awaiting || chat.compacting;
            (chat.turn.clone(), busy)
        };
        if !busy {
            return Ok(());
        }
        let mut params = json!({});
        if let Some(turn) = turn {
            params["turnId"] = json!(turn);
        }
        self.call("turn/interrupt", params).await.map(|_| ())
    }

    /// The end of what a running command wrote.
    pub fn task_output(&self, item: &str) -> Option<TaskAnswer> {
        let written = self.chat.lock().unwrap().written(item)?;
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Ok(written));
        Some(rx)
    }

    /// End one command, by the item that started it.
    pub async fn stop_task(&mut self, item: &str) -> Result<(), DriverError> {
        if !self.chat.lock().unwrap().runs(item) {
            return Err(DriverError::NotFound("the command is over".into()));
        }
        self.call("task/stop", json!({"taskId": item}))
            .await
            .map(|_| ())
    }

    /// Answer an approval or a question with the choice picked.
    pub async fn answer(
        &mut self,
        _harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        let (method, params) = asks::decision(choice, request)?;
        self.call(method, params).await.map(|_| ())
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        self.connection.close().await
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, DriverError> {
        command(&self.connection, &self.session, method, params).await
    }
}

/// A call that changes something: with an id of its own, on the chat's
/// session unless the parameters name one.
async fn command(
    connection: &Connection,
    session: &str,
    method: &str,
    mut params: Value,
) -> Result<Value, DriverError> {
    params["commandId"] = json!(command_id());
    if params.get("sessionId").is_none_or(Value::is_null) {
        params["sessionId"] = json!(session);
    }
    connection.call(method, params).await
}

async fn open(
    resolution: &Resolution,
    opts: &SpawnOptions,
    hook: Option<Vec<String>>,
) -> Result<(Connection, mpsc::Receiver<Incoming>), DriverError> {
    // Muse starts a chat's own MCP servers only in a folder it trusts. The
    // person chose this one for the chat, and the word holds for this
    // process alone.
    let mut args = vec!["--trust-workspace".to_string()];
    args.extend(hook.into_iter().flatten());
    Connection::open(
        resolution,
        Open {
            cwd: opts.cwd.clone(),
            account: opts.account.as_ref(),
            extra_env: &opts.extra_env,
            args,
            brief: false,
        },
    )
    .await
}

/// Start, resume or copy the chat's session, and set it up. Returns Muse's
/// own description of it.
async fn open_session(
    connection: &Connection,
    opts: &SpawnOptions,
    problems: &mut Vec<String>,
) -> Result<Value, DriverError> {
    let mut params = json!({"commandId": command_id()});
    let profile = profile(opts.permission_mode.as_deref());
    params["permissionProfile"] = json!(profile);
    if let Some(model) = &opts.model {
        params["modelId"] = json!(model);
    }
    if !opts.mcp_servers.is_empty() {
        if connection.may("sessionMcp") {
            params["config"] = json!({
                "mcpServers": mcp_servers(opts, connection.may("sessionMcpCallPolicy")),
            });
        } else {
            problems.push(
                "This Muse Code does not take RMA's tools, so they are off in this chat. Update Muse Code to use them"
                    .into(),
            );
        }
    }
    let method = match &opts.resume {
        Some(source) => {
            let session = if opts.fork {
                fork(connection, source).await?
            } else {
                source.clone()
            };
            params["sessionId"] = json!(session);
            params["excludeItems"] = json!(true);
            "session/resume"
        }
        None => {
            params["workspaceRoot"] = json!(workspace(&opts.cwd));
            "session/start"
        }
    };
    let asked = params["sessionId"].as_str().map(String::from);
    let mut result = connection.call(method, params).await?;
    let session = result["session"].take();
    let Some(id) = session["sessionId"].as_str() else {
        return Err(DriverError::Protocol(
            "Muse Code opened a chat without an id".into(),
        ));
    };
    if asked.is_some_and(|asked| asked != id) {
        return Err(DriverError::Protocol(
            "Muse Code opened a different chat".into(),
        ));
    }
    if let Some(effort) = &opts.effort {
        let params = json!({"reasoningEffort": effort});
        if let Err(error) = command(connection, id, "session/setReasoningEffort", params).await {
            if matches!(error, DriverError::Gone) {
                return Err(error);
            }
            problems.push(format!(
                "Muse Code runs this chat on its own effort, not on {effort}: {error}"
            ));
        }
    }
    let mode = session
        .pointer("/approvalMode/mode")
        .and_then(Value::as_str);
    if profile == ASK_ME && mode.is_some_and(|mode| mode != "promptUnmatched") {
        let params = json!({"mode": "promptUnmatched"});
        if let Err(error) = command(connection, id, "session/setApprovalMode", params).await {
            if matches!(error, DriverError::Gone) {
                return Err(error);
            }
            problems.push(format!(
                "Muse Code's own settings decide when this chat asks, not Manual: {error}"
            ));
        }
    }
    Ok(session)
}

/// A copy of a conversation, by its id.
async fn fork(connection: &Connection, source: &str) -> Result<String, DriverError> {
    let copy = command(
        connection,
        source,
        "session/fork",
        json!({"excludeItems": true}),
    )
    .await?;
    copy.pointer("/session/sessionId")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| DriverError::Protocol("Muse Code copied a chat without an id".into()))
}

/// Muse's strictest profile that may still write.
const ASK_ME: &str = ":ask-me";

/// Muse's built-in permission profile for a permission mode. A chat without
/// one is in Manual, whatever the person's own Muse is set to.
fn profile(mode: Option<&str>) -> &'static str {
    match mode {
        Some(word) if openremote_core::model::plan_base(word).is_some() => ":read-only",
        Some("plan") => ":read-only",
        Some("auto") => ":auto-review",
        Some("bypass_permissions") => ":unrestricted",
        _ => ASK_ME,
    }
}

/// The folder in the form Muse takes: absolute, and on Windows without the
/// prefix of an extended path.
pub(crate) fn workspace(cwd: &Path) -> String {
    let cwd = cwd.to_string_lossy();
    cwd.strip_prefix(r"\\?\")
        .filter(|rest| !rest.starts_with("UNC"))
        .unwrap_or(&cwd)
        .to_string()
}

fn mcp_servers(opts: &SpawnOptions, call_policy: bool) -> Value {
    let mut servers = json!({});
    for server in &opts.mcp_servers {
        // Optional: a plugin whose server fails must not end the chat.
        let mut config = json!({
            "transport": "stdio",
            "command": server.command,
            "args": server.args,
            "mode": "optional",
        });
        if call_policy && server.id == OWN_MCP_SERVER {
            config["toolTimeoutSec"] = json!(OWN_TOOL_TIMEOUT_SECS);
            config["automaticYield"] = json!(false);
        }
        servers[&server.id] = config;
    }
    servers
}

/// The `/name` words of a message, each with where it begins and ends.
fn command_words(text: &str) -> Vec<(usize, usize, &str)> {
    let mut words = Vec::new();
    let mut at = 0;
    for word in text.split(char::is_whitespace) {
        if let Some(name) = word.strip_prefix('/').filter(|name| !name.is_empty()) {
            words.push((at, at + word.len(), name));
        }
        // The separator can be longer than a byte.
        at += word.len();
        at += text[at..].chars().next().map_or(0, char::len_utf8);
    }
    words
}

fn names_a_command(text: &str) -> bool {
    !command_words(text).is_empty()
}

/// A message in Muse's own parts. Muse runs a skill only through a part that
/// names it: one at the start takes the rest as its arguments, and one inside
/// the text comes along with it.
fn input_parts(prompt: &Prompt, skills: &[Skill]) -> Vec<Value> {
    let text = prompt.text.as_str();
    let named = |name: &str| skills.iter().find(|skill| skill.answers_to(name));
    let mut parts = Vec::new();
    let words = command_words(text);
    let leading = words
        .first()
        .filter(|(at, _, _)| text[..*at].trim().is_empty())
        .and_then(|(_, end, name)| named(name).map(|skill| (skill, text[*end..].trim())));
    if let Some((skill, rest)) = leading {
        let mut part = json!({"type": "skill", "selector": skill.selector});
        if !rest.is_empty() {
            part["arguments"] = json!(rest);
        }
        parts.push(part);
    } else {
        // A message of pictures alone needs no empty text.
        if !text.is_empty() || prompt.images.is_empty() {
            parts.push(json!({"type": "text", "text": text}));
        }
        let mut added: Vec<&str> = Vec::new();
        for (_, _, name) in words {
            if let Some(skill) = named(name).filter(|s| !added.contains(&s.selector.as_str())) {
                added.push(&skill.selector);
                parts.push(json!({"type": "skill", "selector": skill.selector}));
            }
        }
    }
    parts.extend(prompt.images.iter().map(picture));
    parts
}

fn picture(image: &Image) -> Value {
    json!({"type": "image", "mediaType": image.mime, "base64Data": image.data})
}

/// Muse's side of the chat, until it closes.
async fn pump(
    mut incoming: mpsc::Receiver<Incoming>,
    tx: mpsc::Sender<DriverEvent>,
    chat: Arc<Mutex<Chat>>,
    connection: Arc<Connection>,
    allowed: Vec<String>,
) {
    let mut refused = Vec::new();
    while let Some(incoming) = incoming.recv().await {
        let told = match incoming {
            // Said once for each kind: Muse can ask again and again.
            Incoming::Refused(method) if refused.contains(&method) => continue,
            Incoming::Refused(method) => {
                let message = format!(
                    "Muse Code asked for something this RMA does not know ({method}), so RMA said no. If the chat does not go on, update RMA"
                );
                refused.push(method);
                vec![DriverEvent::Problem { message }]
            }
            Incoming::Said { method, params } => chat.lock().unwrap().said(&method, &params),
            Incoming::Log(line) => {
                openremote_harness::offer_stderr(&tx, line);
                continue;
            }
            Incoming::Closed => break,
        };
        for event in told {
            if let DriverEvent::ApprovalRequested { approval } = &event {
                if let Some(choice) = free_pass(&approval.request, &allowed) {
                    let answer = asks::decision(choice, &approval.request);
                    let (tx, connection) = (tx.clone(), Arc::clone(&connection));
                    // Waiting for the answer here would stop the line it
                    // comes on.
                    tokio::spawn(async move {
                        let sent = match answer {
                            Ok((method, params)) => command(&connection, "", method, params).await,
                            Err(error) => Err(error),
                        };
                        if sent.is_err() {
                            let _ = tx.send(event).await;
                        }
                    });
                    continue;
                }
            }
            if tx.send(event).await.is_err() {
                return;
            }
        }
    }
    let _ = tx.send(DriverEvent::StdoutClosed).await;
}

/// The choice for a tool that runs without asking: one of RMA's own that only
/// read.
fn free_pass<'a>(request: &'a Value, allowed: &[String]) -> Option<&'a str> {
    let tool = request["tool_name"].as_str()?;
    allowed
        .iter()
        .any(|name| name == tool)
        .then(|| asks::one_time_yes(request))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_harness::McpServer;

    fn skill(selector: &str, aliases: &[&str]) -> Skill {
        Skill {
            selector: selector.into(),
            aliases: aliases.iter().map(ToString::to_string).collect(),
            ..Skill::default()
        }
    }

    #[test]
    fn a_leading_skill_takes_the_rest_as_its_arguments() {
        let skills = [skill("fix-bug", &["fb"]), skill("acme:deploy", &[])];
        let parts = |text: &str| input_parts(&Prompt::text(text), &skills);
        assert_eq!(
            parts("/fix-bug the login page"),
            [json!({"type": "skill", "selector": "fix-bug", "arguments": "the login page"})]
        );
        assert_eq!(
            parts("/fb"),
            [json!({"type": "skill", "selector": "fix-bug"})]
        );
        assert_eq!(
            parts("Build it,\u{a0}then /acme:deploy it"),
            [
                json!({"type": "text", "text": "Build it,\u{a0}then /acme:deploy it"}),
                json!({"type": "skill", "selector": "acme:deploy"}),
            ]
        );
        assert_eq!(
            parts("look in /etc/hosts"),
            [json!({"type": "text", "text": "look in /etc/hosts"})]
        );
    }

    #[test]
    fn pictures_ride_as_base64_and_need_no_words() {
        let prompt = Prompt {
            text: String::new(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "aGk=".into(),
                path: None,
            }],
        };
        assert_eq!(
            input_parts(&prompt, &[]),
            [json!({"type": "image", "mediaType": "image/png", "base64Data": "aGk="})]
        );
    }

    #[test]
    fn each_permission_mode_has_muses_own_profile() {
        assert_eq!(profile(Some("manual")), ":ask-me");
        assert_eq!(profile(Some("plan")), ":read-only");
        assert_eq!(profile(Some("auto")), ":auto-review");
        assert_eq!(profile(Some("bypass_permissions")), ":unrestricted");
        assert_eq!(profile(Some("something new")), ":ask-me");
        assert_eq!(profile(None), ":ask-me");
    }

    #[test]
    fn rmas_own_server_gets_time_and_no_server_is_required() {
        let server = |id: &str| McpServer {
            id: id.into(),
            command: "rma".into(),
            args: vec!["mcp".into()],
        };
        let opts = SpawnOptions {
            mcp_servers: vec![server("openremote"), server("weather")],
            ..SpawnOptions::default()
        };
        let servers = mcp_servers(&opts, true);
        assert_eq!(servers["openremote"]["toolTimeoutSec"], 670);
        assert_eq!(servers["openremote"]["automaticYield"], false);
        assert_eq!(
            servers["weather"],
            json!({"transport": "stdio", "command": "rma", "args": ["mcp"], "mode": "optional"})
        );
        // An older Muse refuses fields it does not know.
        assert_eq!(
            mcp_servers(&opts, false)["openremote"].get("toolTimeoutSec"),
            None
        );
    }

    #[test]
    fn only_the_tools_named_for_it_pass_without_asking() {
        let request = json!({"tool_name": "mcp__openremote__browser_read",
            "availableChoices": [
                {"choiceId": "s", "decision": "approvedForSession", "scope": "session"},
                {"choiceId": "o", "decision": "approved", "scope": "once"}]});
        let allowed = ["mcp__openremote__browser_read".to_string()];
        assert_eq!(free_pass(&request, &allowed), Some("o"));
        assert_eq!(free_pass(&request, &[]), None);
        let other = json!({"tool_name": "bash", "availableChoices": request["availableChoices"]});
        assert_eq!(free_pass(&other, &allowed), None);
    }

    #[test]
    fn a_windows_folder_loses_its_long_prefix() {
        assert_eq!(workspace(Path::new(r"\\?\C:\work")), r"C:\work");
        assert_eq!(
            workspace(Path::new(r"\\?\UNC\nas\work")),
            r"\\?\UNC\nas\work"
        );
        assert_eq!(workspace(Path::new("/home/me/work")), "/home/me/work");
    }
}
