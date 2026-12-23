//! The fixture's Antigravity print mode: one run per prompt, emitting
//! agy's own frame family - `{event: "init", conversation_id}`,
//! `{event: "step_update", …}`, `{event: "result", result: {status,
//! response}}` where status is Antigravity's own word (`SUCCESS`).
//! The argv the real driver builds is the truth: `--output-format
//! stream-json --input-format stream-json [--model <m>] [--mode <mode>]
//! [--conversation <id>] --print=`. The prompt is one NDJSON message on
//! stdin (`{"event":"user","message":{"role":"user","content":[{"type":
//! "text","text":…}]}}`), never an argv word, so chat text stays clear of
//! the CLI's own option parser. The inline `--print <text>` form is still
//! read because the CLI still has it. `--conversation <id>` resumes;
//! `models` (the subcommand) prints the TSV catalog.
//!
//! `acp` (the subcommand) is its ACP server instead: see [`AcpServer`].

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MODELS: [(&str, &str); 3] = [
    ("gemini-3.8-flash-high", "Gemini 3.8 Flash (High)"),
    ("gemini-3.8-flash-medium", "Gemini 3.8 Flash (Medium)"),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6 (Thinking)"),
];

fn scenario() -> String {
    std::env::var("FIXTURE_AGENT_SCENARIO")
        .ok()
        .or_else(|| std::fs::read_to_string("fixture-scenario").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "plain".to_string())
}

pub fn main_agy(argv: &[String]) {
    // The models subcommand: the TSV catalog.
    if argv.first().is_some_and(|a| a == "models") {
        let mut stdout = std::io::stdout().lock();
        for (id, name) in MODELS {
            let _ = writeln!(stdout, "{id}\t{name}");
        }
        return;
    }

    let scenario = scenario();

    // One line per run: the e2e counts these to prove a
    // refused prompt never spawned a second process - the transcript can
    // only show what a process said; this shows whether it existed.
    if let Ok(mut runs) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("fixture-agy-runs")
    {
        let _ = writeln!(runs, "run");
    }
    if scenario == "slow" {
        // Long enough for the e2e's second prompt to land inside the
        // turn, short enough not to slow the suite down.
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

    // argv: [--output-format, stream-json, --input-format, stream-json,
    //        (--model, <m>)?, (--mode, <mode>)?, (--conversation, <id>)?,
    //        --print=]
    // The prompt arrives on stdin; the inline forms are read too because
    // the CLI has them. The e2e watches that "-v ..." comes back as text,
    // whichever form carried it.
    let mut prompt = String::new();
    let mut conversation: Option<String> = None;
    let mut model = String::from("gemini-3.8-flash-medium");
    let mut prompt_on_stdin = false;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--input-format" => {
                if argv.get(i + 1).is_some_and(|form| form == "stream-json") {
                    prompt_on_stdin = true;
                    i += 1;
                }
            }
            "--print" | "--prompt" | "-p" => {
                if let Some(text) = argv.get(i + 1) {
                    prompt = text.clone();
                    i += 1;
                }
            }
            "--conversation" => {
                if let Some(id) = argv.get(i + 1) {
                    conversation = Some(id.clone());
                    i += 1;
                }
            }
            "--model" => {
                if let Some(m) = argv.get(i + 1) {
                    model = m.clone();
                    i += 1;
                }
            }
            other => {
                if let Some(text) = other.strip_prefix("--print=") {
                    prompt = text.to_string();
                } else if let Some(text) = other.strip_prefix("--prompt=") {
                    prompt = text.to_string();
                } else if let Some(text) = other.strip_prefix("-p=") {
                    prompt = text.to_string();
                }
            }
        }
        i += 1;
    }
    if prompt_on_stdin && prompt.is_empty() {
        prompt = read_stdin_prompt();
    }

    // A fresh conversation unless resumed (see grok.rs).
    let conversation =
        conversation.unwrap_or_else(|| format!("agy-fixture-conversation-{}", std::process::id()));
    let out = |value: Value| {
        let mut stdout = std::io::stdout().lock();
        serde_json::to_writer(&mut stdout, &value).ok();
        stdout.write_all(b"\n").ok();
        stdout.flush().ok();
    };

    out(json!({
        "event": "init",
        "conversation_id": conversation,
        "init": {"cwd": ".", "model": model, "tools": ["ask_permission", "read_file", "edit_file"]}
    }));
    if scenario == "die" {
        eprintln!("fixture-agy: dying mid-turn");
        return;
    }
    out(json!({
        "event": "step_update",
        "step_update": {"conversation_id": conversation, "step_index": 1, "state": "ACTIVE",
                        "step_type": "agent_response", "text_delta": "work"}
    }));
    if scenario == "mcp-tool" {
        // One tool step as agy 1.6.3 prints it: once as it starts and once
        // as it ends.
        let mut info = json!({"name": "read_file", "parameters": {"Path": "src/main.rs"}});
        for state in ["ACTIVE", "DONE"] {
            if state == "DONE" {
                info["output"] = json!("1 lines, 12 bytes");
            }
            out(json!({
                "event": "step_update",
                "step_update": {"conversation_id": conversation, "step_index": 2, "state": state,
                                "step_type": "tool", "tool_name": "read_file", "tool_info": info}
            }));
        }
    }
    out(json!({
        "event": "result",
        "result": {"conversation_id": conversation, "status": "SUCCESS",
                   "response": format!("done: {prompt}\n"), "num_turns": 1,
                   "usage": {"input_tokens": 10, "cache_read_input_tokens": 2, "output_tokens": 5}}
    }));
}

/// `agy acp`, as 1.6.3 speaks it.
///
/// Each start is recorded in `fixture-agy-acp` in the working folder: one JSON
/// line with its `args` and the `method` and `params` that opened the chat.
///
/// Scenarios: `acp-crash` ends at once, `acp-hang` never answers,
/// `acp-signed-out` refuses every chat and `acp-lost-chat` every resume,
/// `acp-no-auto` refuses Auto. In a turn, `die` ends the process, `hold` waits
/// for `fixture-release` or a cancel, and `acp-tools` runs the prompt's own
/// lines of the form `<tool> <JSON arguments>`, then says what it read back.
///
/// Tool calls go through the hooks of the chat's extra folders. Commands and
/// MCP calls ask first; a file write asks only when a hook says `force_ask`.
struct AcpServer {
    frames: Receiver<Value>,
    args: Vec<String>,
    scenario: String,
    session: String,
    folders: Vec<String>,
    model: String,
    asked: u64,
    calls: u64,
}

/// The user stopped the turn.
struct Cancelled;

pub fn main_agy_acp(argv: &[String]) {
    let scenario = scenario();
    if scenario == "acp-crash" {
        eprintln!("fixture-agy: no ACP here");
        std::process::exit(3);
    }
    let (tx, frames) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(frame) = serde_json::from_str(&line) {
                if tx.send(frame).is_err() {
                    return;
                }
            }
        }
    });
    let mut server = AcpServer {
        frames,
        args: argv.to_vec(),
        scenario,
        session: String::new(),
        folders: Vec::new(),
        model: MODELS[1].0.to_string(),
        asked: 0,
        calls: 0,
    };
    while let Ok(frame) = server.frames.recv() {
        server.on_frame(&frame);
    }
}

impl AcpServer {
    fn on_frame(&mut self, frame: &Value) {
        let (Some(id), Some(method)) = (frame.get("id"), frame["method"].as_str()) else {
            return;
        };
        if self.scenario == "acp-hang" {
            return;
        }
        let params = &frame["params"];
        let answer = match method {
            "initialize" => Ok(json!({
                "protocolVersion": 1,
                "agentCapabilities": {
                    "loadSession": true,
                    "promptCapabilities": {"image": true, "audio": true, "embeddedContext": true}
                },
                "agentInfo": {"name": "Antigravity ACP Server", "version": "1.6.3"}
            })),
            "session/new" | "session/load" => self.open(method, params),
            "session/set_model" => self.set_model(params),
            "session/set_mode" => self.set_mode(params),
            "session/prompt" => Ok(self.prompt(params)),
            _ => Err((-32601, "Method not found".to_string())),
        };
        self.send(match answer {
            Ok(result) => json!({"id": id, "result": result}),
            Err((code, message)) => {
                json!({"id": id, "error": {"code": code, "message": message}})
            }
        });
    }

    fn open(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        let start = json!({"args": self.args, "method": method, "params": params});
        crate::record("fixture-agy-acp", &start.to_string());
        if self.scenario == "acp-signed-out" {
            return Err((-32000, "Authentication required".into()));
        }
        self.folders = params["additionalDirectories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|folder| folder.as_str().map(String::from))
            .collect();
        self.session = match params["sessionId"].as_str() {
            Some(_) if self.scenario == "acp-lost-chat" => {
                return Err((-32002, "Resource not found".into()));
            }
            Some(id) => id.to_string(),
            None => format!("agy-fixture-conversation-{}", std::process::id()),
        };
        if method == "session/load" {
            // The history comes back before the answer does.
            self.say("an earlier reply");
        }
        let models: Vec<Value> = MODELS
            .iter()
            .map(|(id, name)| json!({"modelId": id, "name": name}))
            .collect();
        Ok(json!({
            "sessionId": self.session,
            "models": {"currentModelId": self.model, "availableModels": models},
            "modes": {"currentModeId": "default", "availableModes": []},
            // The options split a model from its effort, unlike the list.
            "configOptions": [{
                "id": "model", "category": "model", "type": "select",
                "currentValue": "gemini-3.8-flash",
                "options": [{"value": "gemini-3.8-flash", "name": "Gemini 3.8 Flash"}]
            }]
        }))
    }

    fn set_model(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let model = params["modelId"].as_str().unwrap_or_default();
        if !MODELS.iter().any(|(id, _)| *id == model) {
            return Err((-32602, format!("Unknown model ID: {model}")));
        }
        self.model = model.to_string();
        Ok(json!({}))
    }

    fn set_mode(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let mode = params["modeId"].as_str().unwrap_or_default();
        if mode == "auto" && self.scenario == "acp-no-auto" {
            return Err((-32602, "Auto mode is not available: it needs the OS terminal sandbox and may not be rolled out to you yet".into()));
        }
        if !["default", "accept-edits", "plan", "auto"].contains(&mode) {
            return Err((-32602, format!("Unknown mode: {mode}")));
        }
        self.update(json!({"sessionUpdate": "current_mode_update", "currentModeId": mode}));
        Ok(json!({}))
    }

    fn prompt(&mut self, params: &Value) -> Value {
        let text: String = params["prompt"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect();
        if self.scenario == "die" {
            eprintln!("fixture-agy: dying mid-turn");
            std::process::exit(1);
        }
        let mut reply = format!("done: {text}");
        if self.scenario == "hold" && self.hold().is_err() {
            return json!({"stopReason": "cancelled"});
        }
        if self.scenario == "acp-tools" {
            for line in text.lines() {
                let Some((name, args)) = line.split_once(' ') else {
                    continue;
                };
                let Ok(args) = serde_json::from_str::<Value>(args) else {
                    continue;
                };
                match self.run_tool(name, &args) {
                    Ok(read) => reply.push_str(&format!("\nread: {read}")),
                    Err(Cancelled) => return json!({"stopReason": "cancelled"}),
                }
            }
        }
        self.say(&reply);
        self.update(json!({"sessionUpdate": "usage_update", "used": 1010, "size": 1_048_576}));
        json!({"stopReason": "end_turn", "usage": {"inputTokens": 1000, "outputTokens": 10}})
    }

    fn hold(&mut self) -> Result<(), Cancelled> {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline && !std::path::Path::new("fixture-release").is_file() {
            if let Ok(frame) = self.frames.recv_timeout(Duration::from_millis(20)) {
                if frame["method"] == "session/cancel" {
                    return Err(Cancelled);
                }
                self.on_frame(&frame);
            }
        }
        Ok(())
    }

    /// Ask the client, and answer its other calls until it has decided.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, Cancelled> {
        self.asked += 1;
        let id = self.asked.to_string();
        self.send(json!({"id": id, "method": method, "params": params}));
        while let Ok(frame) = self.frames.recv() {
            if frame["method"] == "session/cancel" {
                return Err(Cancelled);
            }
            if frame["id"] == id.as_str() && frame.get("method").is_none() {
                return Ok(frame["result"].clone());
            }
            self.on_frame(&frame);
        }
        Err(Cancelled)
    }

    /// One tool call from its card to what the agent reads.
    fn run_tool(&mut self, name: &str, args: &Value) -> Result<String, Cancelled> {
        self.calls += 1;
        let id = format!("{}-call-{}", self.session, self.calls);
        let card = |status: &str| {
            json!({
                "sessionUpdate": "tool_call_update", "toolCallId": id, "name": name, "args": args,
                "status": status, "kind": if name == "write_file" { "edit" } else { "execute" },
                "title": args["CommandLine"].as_str().unwrap_or(name), "rawInput": args
            })
        };
        let mut started = card("in_progress");
        started["sessionUpdate"] = json!("tool_call");
        self.update(started);

        let call = json!({"id": id, "name": name, "args": args});
        let before = self.hook("PreToolUse", &call, None);
        let says = |decision: &str| before.iter().find(|answer| answer["decision"] == decision);
        let bypass = self
            .args
            .iter()
            .any(|arg| arg == "--dangerously-skip-permissions");
        let asks = says("force_ask").is_some() || matches!(name, "run_command" | "call_mcp_tool");
        let refused = if let Some(deny) = says("deny") {
            Some(deny["reason"].as_str().unwrap_or("denied").to_string())
        } else if asks && !bypass {
            self.update(card("pending"));
            let answer = self.ask(
                "session/request_permission",
                json!({
                    "sessionId": self.session, "toolCall": card("pending"),
                    "options": [
                        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                        {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
                    ]
                }),
            )?;
            (answer["outcome"]["optionId"] != "allow")
                .then(|| format!("permission check failed for {name}"))
        } else {
            None
        };
        let ran = match refused {
            Some(reason) => Err(reason),
            None => {
                let ran = self.perform(name, args)?;
                let after = self.hook("PostToolUse", &call, Some(&ran));
                let other = after
                    .iter()
                    .find_map(|answer| answer["overwriteResult"].as_str());
                match (ran, other) {
                    (Ok(output), Some(other)) if name == "call_mcp_tool" => {
                        // The card of an MCP call keeps what the server said.
                        self.finish(card("completed"), &output);
                        return Ok(other.to_string());
                    }
                    (Ok(_), Some(other)) => Ok(other.to_string()),
                    (ran, _) => ran,
                }
            }
        };
        let (status, text) = match ran {
            Ok(text) => ("completed", text),
            Err(text) => ("failed", text),
        };
        self.finish(card(status), &text);
        Ok(text)
    }

    fn finish(&self, mut card: Value, text: &str) {
        card["rawOutput"] = json!(text);
        card["content"] = json!([{"type": "content", "content": {"type": "text", "text": text}}]);
        self.update(card);
    }

    fn perform(&mut self, name: &str, args: &Value) -> Result<Result<String, String>, Cancelled> {
        let path = args["Path"].as_str().unwrap_or_default();
        Ok(match name {
            "run_command" => {
                let line = args["CommandLine"].as_str().unwrap_or_default();
                Ok(line.strip_prefix("echo ").unwrap_or(line).to_string())
            }
            "call_mcp_tool" => Ok(format!("MCPRESULT {}", args["Arguments"])),
            "read_file" => {
                std::fs::read_to_string(path).map_err(|_| "file does not exist".to_string())
            }
            "write_file" => std::fs::write(path, args["Content"].as_str().unwrap_or_default())
                .map(|()| "Created file.".to_string())
                .map_err(|e| e.to_string()),
            "ask_question" => {
                let form = json!({
                    "sessionId": self.session, "mode": "form",
                    "message": "The agent has questions.",
                    "requestedSchema": {"type": "object", "properties": {
                        "q1": {
                            "type": "string", "title": args["question"],
                            "oneOf": [{"const": "1", "title": "A"}, {"const": "2", "title": "B"}]
                        },
                        "q1_other": {"type": "string", "title": "Other"}
                    }}
                });
                Ok(self.ask("elicitation/create", form)?.to_string())
            }
            _ => Err(format!("unknown tool {name}")),
        })
    }

    /// What the chat's hooks for `event` answer to one call. Like the real
    /// one, a hook that fails or says nothing readable changes nothing.
    fn hook(&self, event: &str, call: &Value, ran: Option<&Result<String, String>>) -> Vec<Value> {
        let mut payload = json!({
            "hookEventName": event, "conversationId": self.session,
            "rootConversationId": self.session, "stepIdx": self.calls, "toolCall": call,
            "modelName": self.model, "workspacePaths": self.folders
        });
        if let Some(ran) = ran {
            payload["result"] = json!(ran.as_ref().map_or("", String::as_str));
            payload["error"] = json!(ran.as_ref().err().map_or("", String::as_str));
        }
        let name = call["name"].as_str().unwrap_or_default();
        let mut answers = Vec::new();
        for folder in &self.folders {
            let file = std::path::Path::new(folder).join(".agents/hooks.json");
            let hooks: Value = std::fs::read(file)
                .ok()
                .and_then(|text| serde_json::from_slice(&text).ok())
                .unwrap_or_default();
            let groups = hooks
                .as_object()
                .into_iter()
                .flat_map(|hooks| hooks.values())
                .filter_map(|hook| hook[event].as_array())
                .flatten()
                .filter(|group| {
                    let matcher = group["matcher"].as_str().unwrap_or("*");
                    matcher == "*" || matcher.split('|').any(|tool| tool == name)
                });
            for handler in groups
                .filter_map(|group| group["hooks"].as_array())
                .flatten()
            {
                let command = handler["command"].as_str().unwrap_or_default();
                answers.extend(run_hook(command, &payload));
            }
        }
        answers
    }

    fn say(&self, text: &str) {
        self.update(json!({
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}
        }));
    }

    fn update(&self, update: Value) {
        self.send(json!({
            "method": "session/update", "params": {"sessionId": self.session, "update": update}
        }));
    }

    fn send(&self, mut frame: Value) {
        frame["jsonrpc"] = json!("2.0");
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{frame}");
        let _ = stdout.flush();
    }
}

/// Run one hook command through the system's shell, as agy does.
fn run_hook(line: &str, payload: &Value) -> Option<Value> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd.exe");
        command.raw_arg(format!("/S /C \"{line}\""));
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("sh");
        command.args(["-c", line]);
        command
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    // A hook that reads nothing may be gone already.
    let _ = writeln!(child.stdin.take()?, "{payload}");
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

/// The one user message print mode reads from stdin.
fn read_stdin_prompt() -> String {
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    prompt_from_frame(line.trim())
}

/// The prompt inside one stream-input line, or nothing.
///
/// agy names each line `event` and a user turn carries an Anthropic-shaped
/// message body; the prompt is the text blocks inside it. A line whose `event`
/// or `message.role` says something else is refused, exactly as the CLI
/// refuses it: a fixture that accepted those would hide a driver that framed
/// the message wrong, because an empty answer here fails the round trip
/// instead of echoing the text back on a shape agy would have ignored.
fn prompt_from_frame(line: &str) -> String {
    let Ok(frame) = serde_json::from_str::<Value>(line) else {
        return String::new();
    };
    let is_user = frame.get("event").and_then(Value::as_str) == Some("user")
        && frame.pointer("/message/role").and_then(Value::as_str) == Some("user");
    if !is_user {
        return String::new();
    }
    let Some(blocks) = frame.pointer("/message/content").and_then(Value::as_array) else {
        return String::new();
    };
    if blocks
        .iter()
        .any(|block| block.get("type").and_then(Value::as_str) == Some("image"))
    {
        let _ = std::fs::write(
            "fixture-agy-input",
            Value::Array(blocks.clone()).to_string(),
        );
    }
    blocks
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_message_carries_the_prompt() {
        let line = r#"{"event":"user","message":{"role":"user","content":[{"type":"text","text":"-v the notes"}]}}"#;
        assert_eq!(prompt_from_frame(line), "-v the notes");
    }

    #[test]
    fn a_line_that_is_not_a_user_turn_is_ignored() {
        // agy refuses each of these; the fixture must too, or a driver that
        // framed the message wrong would pass on a shape the CLI drops.
        for line in [
            r#"{"event":"assistant","message":{"role":"user","content":[{"type":"text","text":"x"}]}}"#,
            r#"{"event":"user","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#,
            r#"{"message":{"role":"user","content":[{"type":"text","text":"x"}]}}"#,
            "not json",
        ] {
            assert_eq!(prompt_from_frame(line), "", "{line}");
        }
    }
}
