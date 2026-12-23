//! The fixture's Grok Build, in both ways RMA runs it. [`main_grok_acp`] is
//! `grok agent stdio`, described there.
//!
//! [`main_grok`] is print mode: one run per prompt, emitting the
//! Anthropic-Messages streaming wire (`system/init`, `assistant`,
//! `result`) exactly as the openremote-grok driver expects. The argv the
//! real driver builds is the truth: `--output-format
//! streaming-messages-json --cwd <dir> [--model <m>]
//! [--permission-mode <mode>] [--resume <id>] --prompt-file <path>`. The
//! prompt is the file's contents, so chat text never stands in an argv
//! slot the CLI's parser could read; the inline `--single <text>` form is
//! still read because the CLI has it.
//!
//! Scenarios: `plain` completes the turn; `die` exits after init with no
//! result (the process died mid-turn - the daemon maps it to a failed
//! turn with a note); `slow` holds the turn open for a moment (the e2e
//! fires a second prompt inside the Working window); `mcp-tool` makes one
//! tool call and reports its result; `compact` marks a compaction first.

use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn scenario() -> String {
    std::env::var("FIXTURE_AGENT_SCENARIO")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("fixture-scenario")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "plain".to_string())
}

pub fn main_grok(argv: &[String]) {
    let scenario = scenario();

    if scenario == "slow" {
        // Long enough for the e2e's second prompt to land inside the
        // turn, short enough not to slow the suite down.
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

    // argv: [--output-format, streaming-messages-json, --cwd, <dir>,
    //        (--model, <m>)?, (--permission-mode, <mode>)?,
    //        (--resume, <id>)?, --prompt-file, <path>]
    // The prompt is the file's contents, including a dash-leading one.
    // The e2e watches that "-v ..." comes back as text, not a flag guess.
    let mut prompt = String::new();
    let mut prompt_file_path: Option<String> = None;
    let mut prompt_json = false;
    let mut resume: Option<String> = None;
    let mut model = String::from("grok-4.7-fixture");
    let mut permission_mode = String::from("default");
    let mut allowed: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--single" => {
                if let Some(text) = argv.get(i + 1) {
                    prompt = text.clone();
                    i += 1;
                }
            }
            "--prompt-json" => {
                prompt_json = true;
            }
            "--prompt-file" => {
                if let Some(path) = argv.get(i + 1) {
                    prompt_file_path = Some(path.clone());
                    i += 1;
                }
            }
            "--resume" => {
                if let Some(id) = argv.get(i + 1) {
                    resume = Some(id.clone());
                    i += 1;
                }
            }
            "--model" => {
                if let Some(m) = argv.get(i + 1) {
                    model = m.clone();
                    i += 1;
                }
            }
            "--allow" => {
                if let Some(rule) = argv.get(i + 1) {
                    allowed.push(rule);
                    i += 1;
                }
            }
            "--permission-mode" => {
                if let Some(mode) = argv.get(i + 1) {
                    permission_mode = mode.clone();
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(path) = prompt_file_path {
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        if prompt_json {
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                if let Some(content) = parsed.get("content").and_then(Value::as_array) {
                    let _ = std::fs::write(
                        "fixture-grok-input",
                        Value::Array(content.clone()).to_string(),
                    );
                    let text: String = content
                        .iter()
                        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                        .filter_map(|b| b.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("");
                    let images = content
                        .iter()
                        .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
                        .count();
                    prompt = if text.is_empty() {
                        format!("[{images} image(s)]")
                    } else {
                        text
                    };
                }
            }
        } else {
            prompt = raw;
        }
    }

    // One line per process, with the permission actually read from argv.
    if let Ok(mut runs) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("fixture-grok-runs")
    {
        let _ = writeln!(runs, "{permission_mode}");
    }
    // The latest process's rules, one a line.
    let _ = std::fs::write("fixture-grok-allowed", allowed.join("\n"));
    if scenario == "hold" {
        // Hold before init to test an old permission echo arriving late.
        crate::wait_for_release();
    }

    // A fresh conversation unless resumed: a fixed id would make a resume
    // the driver dropped look exactly like one it kept.
    let session_id = resume.unwrap_or_else(|| format!("grok-fixture-{}", std::process::id()));
    let out = |value: Value| {
        let mut stdout = std::io::stdout().lock();
        serde_json::to_writer(&mut stdout, &value).ok();
        stdout.write_all(b"\n").ok();
        stdout.flush().ok();
    };

    // Grok's headless guide shows `slash_commands` on every init; the
    // driver passes the names on so the composer can offer them.
    out(json!({
        "type": "system",
        "subtype": "init",
        "session_id": session_id,
        "model": model,
        "permissionMode": permission_mode,
        "cwd": ".",
        "slash_commands": ["review", "fixture-grok-only"]
    }));
    if scenario == "die" {
        // The process dies mid-turn: no assistant, no result.
        eprintln!("fixture-grok: dying mid-turn");
        return;
    }
    if scenario == "compact" {
        // An automatic compaction, marked the way the guide says.
        out(json!({
            "type": "system",
            "subtype": "compact_boundary",
            "session_id": session_id
        }));
    }
    if scenario == "mcp-tool" {
        // One tool call and its result, in the shape of the guide's own
        // example: a `tool_use` block in an assistant message, then a
        // `user` message whose `tool_result` carries the same id.
        out(json!({
            "type": "assistant",
            "session_id": session_id,
            "parent_tool_use_id": null,
            "message": {
                "id": "msg_fixture_tool",
                "role": "assistant",
                "model": model,
                "content": [
                    {"type": "text", "text": "Let me read the file."},
                    {"type": "tool_use", "id": "call_1", "name": "read_file",
                     "input": {"path": "src/main.rs"}}
                ],
                "stop_reason": "tool_use"
            }
        }));
        out(json!({
            "type": "user",
            "session_id": session_id,
            "parent_tool_use_id": null,
            "message": {
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": "call_1",
                     "content": "fn main() {}", "is_error": false}
                ]
            }
        }));
    }
    out(json!({
        "type": "assistant",
        "session_id": session_id,
        "message": {
            "id": "msg_fixture",
            "role": "assistant",
            "model": model,
            "content": [{"type": "text", "text": format!("done: {prompt}")}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5}
        }
    }));
    out(json!({
        "type": "result",
        "subtype": "success",
        "session_id": session_id,
        "result": format!("done: {prompt}"),
        "is_error": false,
        "num_turns": 1,
        "usage": {"input_tokens": 10, "output_tokens": 5},
        "total_cost_usd": 0.02
    }));
    // Keep stdin semantics irrelevant (grok runs with stdin closed); the
    // reader sees EOF and the result frame already ended the turn.
    let _ = std::io::stdin().lock().lines().next();
}

// ---- ACP ----

const ASK_METHOD: &str = "session/request_permission";
const QUESTION_METHOD: &str = "_x.ai/ask_user_question";
const PLAN_METHOD: &str = "_x.ai/exit_plan_mode";
/// How long work lasts that a test wants to catch in the middle.
const A_MOMENT: Duration = Duration::from_millis(1500);
/// The fixture's subagent, under a session of its own as Grok's are.
const CHILD: &str = "grok-fixture-child";

/// `grok agent --no-leader … stdio`: one process per chat, speaking ACP with
/// Grok's own additions, in the frames grok 1.0.77 was recorded sending.
///
/// What the driver handed over goes to `fixture-grok-acp`, one JSON value a
/// line: `{"argv", "hooks"}` first (`hooks` is the `hooks.json` of
/// `--plugin-dir`, which is gone once the chat stops), then every frame.
/// `fixture-grok-runs` gets one line per process, as in print mode, and
/// `fixture-grok-input` the content of the last prompt.
///
/// Scenarios, read again for each prompt: `plain`; `slow` and `hold` keep the
/// turn open; `die` ends the process in the turn; `fail` refuses the prompt;
/// `compact` marks a compaction; `mcp-tool` runs one tool unasked. `ask` wants
/// to run a plugin's tool and `read-only` one that is marked as only reading;
/// `edit` wants to write a file; `question` asks the user; `plan-exit` hands in
/// a plan. `subagent` starts one whose own tool asks. `wake` leaves a command
/// running, and works on without a prompt once `fixture-release` exists. When
/// the chat opens, `signed-out` refuses it and `moved` does not find it.
pub fn main_grok_acp(argv: &[String]) {
    let after = |flag: &str| {
        let at = argv.iter().position(|word| word == flag)?;
        argv.get(at + 1).cloned()
    };
    let hooks = after("--plugin-dir")
        .and_then(|dir| std::fs::read(std::path::Path::new(&dir).join("hooks/hooks.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    crate::record(
        "fixture-grok-acp",
        &json!({"argv": argv, "hooks": hooks}).to_string(),
    );

    let (tx, frames) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(frame) = serde_json::from_str::<Value>(&line) {
                crate::record("fixture-grok-acp", &frame.to_string());
                if tx.send(frame).is_err() {
                    break;
                }
            }
        }
    });
    AcpChat {
        frames,
        session: format!("grok-fixture-{}", std::process::id()),
        model: after("-m").unwrap_or_else(|| "grok-4.7-fixture".to_string()),
        effort: DEFAULT_EFFORT.to_string(),
        mode: "default",
        prompts: 0,
        requests: 0,
        woken_by: None,
    }
    .run();
}

/// The turn was cancelled or refused, or the pipe closed.
struct Stopped;

struct AcpChat {
    frames: mpsc::Receiver<Value>,
    session: String,
    model: String,
    effort: String,
    /// The permission word print mode would have been given.
    mode: &'static str,
    prompts: u64,
    requests: u64,
    /// The background command that has not finished.
    woken_by: Option<String>,
}

impl AcpChat {
    fn run(mut self) {
        loop {
            match self.frames.recv_timeout(Duration::from_millis(20)) {
                Ok(frame) => self.on_frame(&frame),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.woken_by.is_some() && std::path::Path::new("fixture-release").is_file()
                    {
                        self.wake();
                    }
                }
            }
        }
    }

    fn on_frame(&mut self, frame: &Value) {
        let params = &frame["params"];
        match frame["method"].as_str().unwrap_or_default() {
            "initialize" => self.result(
                frame,
                json!({
                    "protocolVersion": 1,
                    "agentCapabilities": {
                        "loadSession": true,
                        "promptCapabilities": {"image": true, "audio": false, "embeddedContext": true}
                    },
                    "authMethods": [{"id": "grok.com", "name": "Grok"}]
                }),
            ),
            "session/new" | "session/load" => self.open(frame),
            "session/set_mode" => {
                let planning = params["modeId"] == "plan";
                self.mode = if planning { "plan" } else { "default" };
                self.result(frame, json!({}));
                self.update(json!({
                    "sessionUpdate": "current_mode_update", "currentModeId": params["modeId"]
                }));
            }
            "session/set_config_option" => {
                let value = params["value"].as_str().unwrap_or_default().to_string();
                match params["configId"].as_str() {
                    Some("model") => {
                        // A new model starts on an effort of its own.
                        self.model = value;
                        self.effort = DEFAULT_EFFORT.to_string();
                    }
                    Some("reasoning_effort") if EFFORTS.contains(&value.as_str()) => {
                        self.effort = value;
                    }
                    _ => {
                        let error = json!({"code": -32602, "message": "Invalid params",
                            "data": "unknown reasoning_effort value"});
                        return self.error(frame, error);
                    }
                }
                self.result(frame, json!({"configOptions": self.config_options()}));
            }
            "session/prompt" => self.prompt(frame),
            // Nothing runs that a cancel could stop.
            "session/cancel" | "" => {}
            method => {
                let error = json!({"code": -32601, "message": format!("no method {method}")});
                self.error(frame, error);
            }
        }
    }

    fn open(&mut self, frame: &Value) {
        let params = &frame["params"];
        let scenario = scenario();
        if scenario == "signed-out" {
            let error = json!({"code": -32000, "message": "Authentication required",
                "data": "no auth method id provided"});
            return self.error(frame, error);
        }
        if frame["method"] == "session/load" {
            if scenario == "moved" {
                let error = json!({"code": -32603, "message": "Path not found.", "data": {
                    "detail": "The system cannot find the path specified. (os error 3)",
                    "code": "FS_NOT_FOUND"}});
                return self.error(frame, error);
            }
            self.session = params["sessionId"].as_str().unwrap_or_default().to_string();
            // The chat so far, which nobody should show a second time.
            for (kind, text) in [
                ("user_message_chunk", "replayed question"),
                ("agent_message_chunk", "replayed answer"),
            ] {
                notify(
                    "session/update",
                    json!({
                        "sessionId": self.session,
                        "update": {"sessionUpdate": kind, "content": {"type": "text", "text": text}},
                        "_meta": {"promptId": "replayed", "isReplay": true}
                    }),
                );
            }
        }
        if params["_meta"]["yoloMode"] == true {
            self.mode = "bypassPermissions";
        } else if params["_meta"]["autoMode"] == true {
            self.mode = "auto";
        }
        self.result(
            frame,
            json!({
                "sessionId": self.session,
                "models": {
                    "currentModelId": self.model,
                    "availableModels": [{
                        "modelId": self.model, "name": self.model,
                        "_meta": {"totalContextTokens": 500_000}
                    }]
                },
                "configOptions": self.config_options()
            }),
        );
        self.update(json!({
            "sessionUpdate": "available_commands_update",
            "availableCommands": [
                {"name": "review", "description": "Review", "input": null},
                {"name": "fixture-grok-only", "description": "Only here", "input": null}
            ]
        }));
    }

    fn config_options(&self) -> Value {
        let efforts: Vec<Value> = EFFORTS
            .iter()
            .map(|word| json!({"value": word, "name": word}))
            .collect();
        json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select",
             "currentValue": self.model, "options": [{"value": self.model, "name": self.model}]},
            {"id": "reasoning_effort", "name": "Reasoning effort", "category": "thought_level",
             "type": "select", "currentValue": self.effort, "options": efforts}
        ])
    }

    fn prompt(&mut self, frame: &Value) {
        self.prompts += 1;
        if self.prompts == 1 {
            crate::record("fixture-grok-runs", self.mode);
        }
        let id = format!("prompt-{}", self.prompts);
        let content = &frame["params"]["prompt"];
        let _ = std::fs::write("fixture-grok-input", content.to_string());
        let scenario = scenario();
        if scenario == "fail" {
            let error = json!({"code": -32603, "message": "Internal error",
                "data": {"message": "the fixture's model refused"}});
            return self.error(frame, error);
        }
        let stop_reason = match self.turn(&scenario, &id, &said(content)) {
            Ok(()) => "end_turn",
            Err(Stopped) => "cancelled",
        };
        self.turn_completed(&id, stop_reason);
        self.result(
            frame,
            json!({
                "stopReason": stop_reason,
                "_meta": {
                    "sessionId": self.session, "promptId": id, "modelId": self.model,
                    "inputTokens": 10, "outputTokens": 5, "reasoningTokens": 0, "usage": usage()
                }
            }),
        );
    }

    /// One turn, up to the point where Grok reports its end.
    fn turn(&mut self, scenario: &str, prompt: &str, text: &str) -> Result<(), Stopped> {
        let session = self.session.clone();
        let call = format!("call-{prompt}");
        match scenario {
            "slow" => self.wait(A_MOMENT, false)?,
            "hold" => self.wait(Duration::from_secs(30), true)?,
            "die" => {
                eprintln!("fixture-grok: dying mid-turn");
                std::process::exit(1);
            }
            "compact" => {
                self.grok(json!({"sessionUpdate": "auto_compact_started", "tokens_used": 1863,
                    "context_window": 1500, "percentage": 100, "reason": "Context window 100% full"}));
                self.grok(
                    json!({"sessionUpdate": "auto_compact_completed", "tokens_before": 1863,
                    "tokens_after": 1366, "elapsed_ms": 36, "summary_preview": null}),
                );
            }
            "mcp-tool" => {
                self.say(prompt, "Let me read the file.");
                self.call(
                    &session,
                    prompt,
                    &call,
                    "read_file",
                    json!({"path": "src/main.rs"}),
                );
                self.finish_call(&session, prompt, &call, shown("fn main() {}"));
            }
            "ask" | "read-only" => {
                let name = if scenario == "ask" { "change" } else { "look" };
                self.plugin_tool(&session, prompt, &call, name)?;
            }
            "edit" => {
                let input = json!({"file_path": "fixture-edit.txt", "content": "edited"});
                self.call(&session, prompt, &call, "write", input.clone());
                let options = json!([
                    {"optionId": "allow-edits-session", "kind": "allow_always",
                     "name": "Yes, allow all edits during this session"},
                    {"optionId": "allow-once", "name": "Yes", "kind": "allow_once"},
                    {"optionId": "reject-once", "kind": "reject_once",
                     "name": "No, and tell Grok what to do differently"}
                ]);
                let ask = Ask {
                    name: "write",
                    kind: "edit",
                    variant: "Write",
                    input,
                    options,
                };
                if !self.permission(&session, prompt, &call, ask)? {
                    return Err(Stopped);
                }
                let _ = std::fs::write("fixture-edit.txt", "edited");
                self.finish_call(&session, prompt, &call, shown("The file has been created."));
            }
            "question" => {
                let questions = json!([
                    {"question": "Which one?", "multiSelect": false, "options": [
                        {"label": "A", "description": "the first"},
                        {"label": "B", "description": "the second"}]},
                    {"question": "Which of these?", "multiSelect": true, "options": [
                        {"label": "C", "description": "the third"},
                        {"label": "D", "description": "the fourth"}]}
                ]);
                let input = json!({"questions": questions});
                self.call(&session, prompt, &call, "ask_user_question", input);
                let params = json!({"sessionId": session, "toolCallId": call,
                    "questions": questions, "mode": self.mode});
                let answer = self.request(QUESTION_METHOD, params, &session, &call)?;
                let told = if answer["outcome"] == "accepted" {
                    format!("User has answered your questions: {}", answer["answers"])
                } else {
                    "User skipped the questions.".to_string()
                };
                self.finish_call(&session, prompt, &call, shown(&told));
            }
            "plan-exit" => {
                self.call(&session, prompt, &call, "exit_plan_mode", json!({}));
                let params = json!({"sessionId": session, "toolCallId": call,
                    "planContent": "1. Do the thing."});
                let answer = self.request(PLAN_METHOD, params, &session, &call)?;
                let told = if answer["outcome"] == "approved" {
                    self.mode = "default";
                    self.update(json!({
                        "sessionUpdate": "current_mode_update", "currentModeId": "default"
                    }));
                    "Plan mode exited."
                } else {
                    "The user does not want to exit plan mode."
                };
                self.finish_call(&session, prompt, &call, shown(told));
            }
            "subagent" => self.subagent(&session, prompt, &call)?,
            "wake" => {
                let input = json!({"command": "sleep 3; echo woke", "is_background": true});
                self.call(&session, prompt, &call, "run_terminal_command", input);
                let started = shown("Background task fixture started");
                self.finish_call(&session, prompt, &call, started);
                self.woken_by = Some(call);
            }
            _ => {}
        }
        self.say(prompt, &format!("done: {text}"));
        Ok(())
    }

    /// Call one of the plugin's tools, asking first where Grok would.
    fn plugin_tool(
        &mut self,
        asker: &str,
        prompt: &str,
        call: &str,
        tool: &str,
    ) -> Result<(), Stopped> {
        let input = json!({"tool_name": format!("openremote__fixture-memory-{tool}"),
            "tool_input": {"text": "hi"}});
        self.call(asker, prompt, call, "use_tool", input.clone());
        if self.mode != "bypassPermissions" {
            let options = json!([
                {"optionId": "always-allow", "name": "always allow", "kind": "allow_always"},
                {"optionId": "allow-once", "name": "allow once", "kind": "allow_once"},
                {"optionId": "reject-once", "name": "reject once", "kind": "reject_once"}
            ]);
            let ask = Ask {
                name: "use_tool",
                kind: "other",
                variant: "UseTool",
                input,
                options,
            };
            if !self.permission(asker, prompt, call, ask)? {
                // The chat's own turn ends here. A subagent goes on without.
                return if asker == self.session {
                    Err(Stopped)
                } else {
                    Ok(())
                };
            }
        }
        let output = json!({"rawOutput": {"type": "MCP", "server_name": "openremote",
            "tool_name": format!("fixture-memory-{tool}"),
            "output": {"OkayOutput": format!("RAN {tool}")}}});
        self.finish_call(asker, prompt, call, output);
        Ok(())
    }

    fn subagent(&mut self, session: &str, prompt: &str, call: &str) -> Result<(), Stopped> {
        let input = json!({"description": "look around", "prompt": "sub",
            "subagent_type": "general-purpose", "background": false});
        self.call(session, prompt, call, "spawn_subagent", input);
        self.grok(json!({
            "sessionUpdate": "subagent_spawned", "subagent_id": CHILD, "child_session_id": CHILD,
            "parent_session_id": session, "parent_prompt_id": prompt,
            "subagent_type": "general-purpose", "description": "look around"
        }));
        let child_prompt = format!("child-{prompt}");
        self.plugin_tool(CHILD, &child_prompt, "child-call", "change")?;
        update_of(
            CHILD,
            Some(&child_prompt),
            json!({"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "the subagent's own words"}}),
        );
        self.grok(
            json!({"sessionUpdate": "subagent_finished", "subagent_id": CHILD,
            "child_session_id": CHILD, "status": "completed", "will_wake": false}),
        );
        self.finish_call(session, prompt, call, shown("the subagent's report"));
        Ok(())
    }

    /// The background command has ended, and Grok works on without a prompt.
    fn wake(&mut self) {
        let Some(call) = self.woken_by.take() else {
            return;
        };
        let id = format!("task-completed-{call}");
        self.say(&id, "The command ");
        let stop_reason = match self.wait(A_MOMENT, false) {
            Ok(()) => {
                self.say(&id, "finished.");
                "end_turn"
            }
            Err(Stopped) => "cancelled",
        };
        self.turn_completed(&id, stop_reason);
    }

    fn turn_completed(&self, prompt: &str, stop_reason: &str) {
        self.grok(json!({
            "sessionUpdate": "turn_completed", "prompt_id": prompt, "stop_reason": stop_reason,
            "usage": usage()
        }));
    }

    // ---- tool calls ----

    fn call(&self, session: &str, prompt: &str, call: &str, name: &str, input: Value) {
        update_of(
            session,
            Some(prompt),
            json!({"sessionUpdate": "tool_call", "toolCallId": call, "title": name,
                "rawInput": input, "_meta": tool_meta(name)}),
        );
    }

    fn finish_call(&self, session: &str, prompt: &str, call: &str, output: Value) {
        self.end_call(session, prompt, call, "completed", output);
    }

    fn end_call(&self, session: &str, prompt: &str, call: &str, status: &str, output: Value) {
        let mut update = output;
        update["sessionUpdate"] = json!("tool_call_update");
        update["toolCallId"] = json!(call);
        update["status"] = json!(status);
        update_of(session, Some(prompt), update);
    }

    /// Ask to run a call. A refusal fails the call.
    fn permission(
        &mut self,
        asker: &str,
        prompt: &str,
        call: &str,
        ask: Ask,
    ) -> Result<bool, Stopped> {
        let mut input = ask.input;
        input["variant"] = json!(ask.variant);
        let title = input["tool_name"].as_str().unwrap_or(ask.name).to_string();
        let mut meta = tool_meta(ask.name);
        update_of(
            asker,
            Some(prompt),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "kind": ask.kind,
                "title": title, "locations": [], "rawInput": input, "_meta": meta}),
        );
        // Grok asks for a subagent under the chat's own session.
        meta["x.ai/requestingSessionId"] = json!(asker);
        let params = json!({
            "sessionId": self.session,
            "toolCall": {"toolCallId": call, "kind": ask.kind, "title": title,
                "rawInput": input, "_meta": meta},
            "options": ask.options
        });
        let answer = self.request(ASK_METHOD, params, asker, call)?;
        let option = answer["outcome"]["optionId"].as_str().unwrap_or_default();
        if option.contains("allow") {
            return Ok(true);
        }
        let refused = shown(&format!(
            "User rejected the execution for tool `{}`",
            ask.name
        ));
        self.end_call(asker, prompt, call, "failed", refused);
        Ok(false)
    }

    // ---- the pipe ----

    /// Ask the client something, and wait for the answer.
    fn request(
        &mut self,
        method: &str,
        params: Value,
        asker: &str,
        call: &str,
    ) -> Result<Value, Stopped> {
        let id = self.requests;
        self.requests += 1;
        send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let answer = loop {
            let Ok(frame) = self.frames.recv() else {
                return Err(Stopped);
            };
            if frame.get("method").is_none() && frame["id"] == id {
                break Ok(frame["result"].clone());
            }
            if frame["method"] == "session/cancel" {
                break Err(Stopped);
            }
        };
        notify(
            "_x.ai/session_notification",
            json!({"sessionId": asker,
                "update": {"sessionUpdate": "interaction_resolved", "tool_call_id": call}}),
        );
        answer
    }

    /// Let `time` pass, or less once the test releases the turn.
    fn wait(&self, time: Duration, until_released: bool) -> Result<(), Stopped> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if until_released && std::path::Path::new("fixture-release").is_file() {
                break;
            }
            match self.frames.recv_timeout(Duration::from_millis(20)) {
                Ok(frame) if frame["method"] == "session/cancel" => return Err(Stopped),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Stopped),
                _ => {}
            }
        }
        Ok(())
    }

    fn say(&self, prompt: &str, text: &str) {
        update_of(
            &self.session,
            Some(prompt),
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
        );
    }

    fn update(&self, update: Value) {
        update_of(&self.session, None, update);
    }

    /// One of Grok's own updates.
    fn grok(&self, update: Value) {
        notify(
            "_x.ai/session_notification",
            json!({"sessionId": self.session, "update": update}),
        );
    }

    fn result(&self, frame: &Value, result: Value) {
        send(&json!({"jsonrpc": "2.0", "id": frame["id"], "result": result}));
    }

    fn error(&self, frame: &Value, error: Value) {
        send(&json!({"jsonrpc": "2.0", "id": frame["id"], "error": error}));
    }
}

const EFFORTS: &[&str] = &["low", "high", "xhigh"];
const DEFAULT_EFFORT: &str = "high";

struct Ask {
    name: &'static str,
    kind: &'static str,
    variant: &'static str,
    input: Value,
    options: Value,
}

fn tool_meta(name: &str) -> Value {
    json!({"x.ai/tool": {"version": 1, "name": name, "namespace": "grok_build"}})
}

fn shown(text: &str) -> Value {
    json!({"content": [{"type": "content", "content": {"type": "text", "text": text}}]})
}

/// One turn's cost, two US cents as in print mode.
fn usage() -> Value {
    json!({"inputTokens": 10, "outputTokens": 5, "totalTokens": 15, "reasoningTokens": 0,
        "modelCalls": 1, "costUsdTicks": 200_000_000})
}

/// A prompt's text, or how many pictures came without any.
fn said(content: &Value) -> String {
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let text: String = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
    if text.is_empty() {
        format!("[{} image(s)]", blocks.len())
    } else {
        text
    }
}

fn update_of(session: &str, prompt: Option<&str>, update: Value) {
    let mut params = json!({"sessionId": session, "update": update});
    if let Some(prompt) = prompt {
        params["_meta"] = json!({"promptId": prompt});
    }
    notify("session/update", params);
}

fn notify(method: &str, params: Value) {
    send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
}

fn send(value: &Value) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{value}");
    let _ = stdout.flush();
}
