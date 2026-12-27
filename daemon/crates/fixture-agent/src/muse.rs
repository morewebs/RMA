//! The fixture's `muse serve`: the Muse Session Protocol as the
//! openremote-muse driver speaks it. JSON-RPC 2.0, one object per line:
//! `initialize`/`initialized`, `session/start`|`session/resume`,
//! `turn/start` (which steers while a turn runs), items that open, grow and
//! complete, and approvals and questions that Muse sends as requests and
//! takes the answers to as calls. The shapes follow Meta's own recordings.
//!
//! Scenarios (via `FIXTURE_AGENT_SCENARIO` / `fixture-scenario`):
//! `plain` thinks and answers; `tools` also runs a command, edits a file and
//! sends out a subagent; `hold` keeps the turn open until the test creates
//! `fixture-release`, and takes what is sent meanwhile into the same turn;
//! `approve` asks before a command, `approve-parts` before each part of one;
//! `question` asks the person two things; `signed-out` ends the turn for want
//! of a login; `in-use` refuses to resume a chat that is open elsewhere;
//! `no-hook` stops at once when it is given a hook, `deaf-hook` starts and
//! leaves it out; `unknown-ask` asks for something no client knows yet.
//!
//! Every call lands in `fixture-muse-calls` in the workspace, one JSON object
//! a line, so a test can read what the driver really sent. The login is
//! `muse/auth.json` under `XDG_CONFIG_HOME`; without that variable nothing is
//! written, so a test never touches the login of whoever runs it.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

/// The page and code of a browser sign-in.
const LOGIN_PAGE: &str = "https://auth.meta.ai/device";
const LOGIN_CODE: &str = "MUSE-1234";
/// A key that Meta would not take.
const BAD_KEY: &str = "refused-key";

/// Whether this is Muse's `serve` and not OpenCode's, which always names a
/// port.
pub fn is_muse(argv: &[String]) -> bool {
    argv.first().is_some_and(|arg| arg == "serve")
        && argv
            .iter()
            .any(|arg| arg == "--trust-workspace" || arg == "--no-session-log")
}

pub fn main_muse(argv: &[String]) {
    let scenario = std::env::var("FIXTURE_AGENT_SCENARIO")
        .ok()
        .or_else(|| std::fs::read_to_string("fixture-scenario").ok())
        .map_or_else(|| "plain".to_string(), |name| name.trim().to_string());
    // A question about the App runs in the machine's temporary folder, where
    // nothing should be left.
    let chat = !argv.iter().any(|arg| arg == "--no-session-log");
    if chat {
        crate::record("fixture-muse-argv", &json!(argv).to_string());
    }
    if scenario == "no-hook" && argv.iter().any(|arg| arg.starts_with("hooks.")) {
        eprintln!("muse: unknown configuration key");
        std::process::exit(2);
    }
    let (tx, rx) = mpsc::channel();
    let lines = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(frame) = serde_json::from_str(&line) {
                let _ = lines.send(Said::Frame(frame));
            }
        }
        let _ = lines.send(Said::Closed);
    });
    let mut muse = Muse {
        scenario,
        chat,
        tx,
        session: String::new(),
        model: "muse-spark-1.3".into(),
        turns: 0,
        items: 0,
        requests: 0,
        turn: None,
        heard: Vec::new(),
        asked: None,
    };
    while let Ok(said) = rx.recv() {
        match said {
            Said::Frame(frame) => muse.frame(&frame),
            Said::Released => muse.released(),
            Said::Granted(who) => muse.granted(&who),
            Said::Closed => return,
        }
    }
}

enum Said {
    Frame(Value),
    /// The test created `fixture-release`.
    Released,
    /// The test played the browser's part of a sign-in.
    Granted(String),
    Closed,
}

struct Muse {
    scenario: String,
    chat: bool,
    tx: mpsc::Sender<Said>,
    session: String,
    model: String,
    turns: u64,
    items: u64,
    requests: u64,
    turn: Option<String>,
    /// What the person said in the turn that runs.
    heard: Vec<String>,
    asked: Option<Asked>,
}

enum Asked {
    Approval { item: String, part: u64, parts: u64 },
    Question,
}

fn write(frame: &Value) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{frame}");
    let _ = stdout.flush();
}

fn answer(id: &Value, result: Value) {
    write(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn refuse(id: &Value, message: &str, data: Value) {
    write(&json!({"jsonrpc": "2.0", "id": id,
        "error": {"code": -32000, "message": message, "data": data}}));
}

fn login_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")?;
    Some(PathBuf::from(config).join("muse").join("auth.json"))
}

fn login() -> Value {
    login_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|login| serde_json::from_str::<Value>(&login).ok())
        .map_or(Value::Null, |login| login["providers"]["meta"].clone())
}

fn save_login(meta: &Value) {
    if let Some(file) = login_file() {
        let _ = std::fs::create_dir_all(file.parent().expect("a folder"));
        let _ = std::fs::write(file, json!({"providers": {"meta": meta}}).to_string());
    }
}

impl Muse {
    fn tell(&self, method: &str, mut params: Value) {
        params["sessionId"] = json!(self.session);
        write(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn ask(&mut self, method: &str, mut params: Value) {
        self.requests += 1;
        params["sessionId"] = json!(self.session);
        let id = format!("ask-{}", self.requests);
        write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn frame(&mut self, frame: &Value) {
        // An answer to a request of ours only says that it arrived.
        let Some(method) = frame["method"].as_str() else {
            return;
        };
        let params = &frame["params"];
        if self.chat {
            let call = json!({"method": method, "params": params});
            crate::record("fixture-muse-calls", &call.to_string());
        }
        let id = &frame["id"];
        match method {
            "initialized" => {}
            "initialize" => answer(
                id,
                json!({
                    "serverInfo": {"name": "muse", "version": "9.9.9"},
                    "grantedCapabilities": ["sessionMcp", "sessionMcpCallPolicy"],
                    "experimentalApi": true,
                    "sessionDurability": if self.chat { "durable" } else { "ephemeral" },
                }),
            ),
            "session/start" => {
                self.session = format!("muse-fixture-{}", std::process::id());
                self.opened(id, params);
            }
            "session/resume" if self.scenario == "in-use" => refuse(
                id,
                "session is open in another process",
                json!({"kind": "sessionInUse"}),
            ),
            "session/resume" => {
                self.session = params["sessionId"].as_str().unwrap_or_default().into();
                self.opened(id, params);
            }
            "turn/start" => self.turn_start(id, params),
            "turn/interrupt" => {
                answer(id, json!({"status": "accepted"}));
                self.asked = None;
                self.end("cancelled", Value::Null);
            }
            "approval/decide" => self.decided(id, params),
            "userInput/answer" | "userInput/cancel" => self.told(id, method, params),
            "session/setModel" => {
                self.model = params["model"]["modelId"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                answer(id, json!({"status": "accepted"}));
                self.tell("session/modelChanged", json!({"modelId": self.model}));
            }
            "session/setReasoningEffort" | "session/setApprovalMode" => {
                answer(id, json!({"status": "accepted"}));
            }
            "session/compact" => {
                answer(id, json!({"status": "accepted"}));
                let item = self.item();
                let mut row = json!({"itemId": item, "kind": "compaction", "status": "inProgress"});
                self.tell("item/started", json!({"item": row}));
                row["status"] = json!("completed");
                row["outcome"] = json!("compacted");
                self.tell("item/completed", json!({"item": row}));
            }
            "hook/list" => {
                let events = ["preToolUse", "postToolUse", "postToolUseFailure"];
                let rows: Vec<Value> = events
                    .iter()
                    .filter(|_| self.scenario != "deaf-hook")
                    .map(|event| {
                        json!({"key": event, "event": event, "handlerKind": "user",
                            "enabled": true})
                    })
                    .collect();
                answer(id, json!({"hooks": rows}));
            }
            "skill/list" => answer(
                id,
                json!({"skills": [
                    {"selector": "review-notes", "description": "Reads the notes over",
                        "argumentHint": "<file>", "aliases": ["rn"]},
                ]}),
            ),
            "model/list" => answer(id, json!({"models": self.models()})),
            "account/read" => answer(id, account()),
            "account/loginStart" => self.login_start(id, params),
            "account/loginCancel" => answer(id, json!({"status": "accepted"})),
            "account/logout" => {
                if let Some(file) = login_file() {
                    let _ = std::fs::remove_file(file);
                }
                answer(id, json!({"status": "accepted"}));
            }
            "usage/refresh" | "usage/read" => answer(
                id,
                json!({
                    "usage": {
                        "tier": "power",
                        "observedAtMs": 1_798_000_000_000_u64,
                        "window": {"usedPercent": 42, "resetsAtMs": 1_798_010_000_000_u64,
                            "windowDurationMins": 300},
                        "weekly": {"usedPercent": 7, "resetsAtMs": 1_798_500_000_000_u64},
                    },
                    "tierName": "Power",
                    "subscriptionActive": true,
                }),
            ),
            other => write(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("unknown method {other}")}})),
        }
    }

    fn opened(&mut self, id: &Value, params: &Value) {
        if let Some(model) = params["modelId"].as_str() {
            self.model = model.into();
        }
        answer(
            id,
            json!({
                "session": {
                    "sessionId": self.session,
                    "status": "idle",
                    "turnCount": 0,
                    "workspaceRoot": params["workspaceRoot"],
                    "providerId": "meta",
                    "modelId": self.model,
                    "approvalMode": {"mode": "promptUnmatched", "source": "startup",
                        "lastCommandId": null},
                    "forkedFrom": null,
                    "activeTurnId": null,
                },
                "viewCursor": "0",
            }),
        );
    }

    /// An added account has a model of its own, so a test can tell the lists
    /// apart.
    fn models(&self) -> Value {
        let mut models = vec![
            json!({"modelId": "muse-spark-1.3", "displayLabel": "Muse Spark 1.3",
                "isDefault": true, "isActive": true, "contextLimit": 200_000,
                "variants": ["low", "medium", "high"]}),
            json!({"modelId": "muse-ember-1.1", "displayLabel": "Muse Ember 1.1",
                "isDefault": false, "isActive": false, "contextLimit": 1_000_000}),
        ];
        if login()["user_email"].is_string() {
            models.push(json!({"modelId": "muse-account-model", "isDefault": false}));
        }
        json!(models)
    }

    fn item(&mut self) -> String {
        self.items += 1;
        format!("item-{}-{}", std::process::id(), self.items)
    }

    /// One whole item: opened, then completed with `end` on top.
    fn whole(&mut self, mut row: Value, end: Value) {
        row["itemId"] = json!(self.item());
        row["turnId"] = json!(self.turn);
        row["status"] = json!("inProgress");
        self.tell("item/started", json!({"item": row}));
        row["status"] = json!("completed");
        for (key, value) in end.as_object().into_iter().flatten() {
            row[key] = value.clone();
        }
        self.tell("item/completed", json!({"item": row}));
    }

    fn turn_start(&mut self, id: &Value, params: &Value) {
        let said = params["input"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|part| match part["type"].as_str() {
                Some("text") => part["text"].as_str().unwrap_or_default().to_string(),
                Some("skill") => format!(
                    "[skill {} {}]",
                    part["selector"].as_str().unwrap_or_default(),
                    part["arguments"].as_str().unwrap_or_default()
                ),
                Some("image") => {
                    format!("[picture {}]", part["mediaType"].as_str().unwrap_or("?"))
                }
                _ => "[unknown part]".to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        self.heard.push(said);
        if let Some(turn) = &self.turn {
            answer(
                id,
                json!({"commandId": params["commandId"], "status": "accepted", "turnId": turn,
                    "startedNewTurn": false, "disposition": "steered"}),
            );
            return;
        }
        self.turns += 1;
        let turn = format!("turn-{}-{}", std::process::id(), self.turns);
        self.turn = Some(turn.clone());
        answer(
            id,
            json!({"commandId": params["commandId"], "status": "accepted", "turnId": turn,
                "startedNewTurn": true, "disposition": "started"}),
        );
        self.tell(
            "turn/started",
            json!({"turnId": turn, "commandId": params["commandId"]}),
        );
        self.work();
    }

    fn work(&mut self) {
        match self.scenario.as_str() {
            "tools" => {
                self.tools();
                self.reply();
            }
            "hold" => {
                let item = self.item();
                let row = json!({"itemId": item, "kind": "toolCall", "turnId": self.turn,
                    "status": "inProgress", "tool": "bash", "callId": "call-hold",
                    "args": "{\"command\":\"make wait\"}"});
                self.tell("item/started", json!({"item": row}));
                self.tell(
                    "item/delta",
                    json!({"itemId": item, "field": "output", "delta": "still waiting\n"}),
                );
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    crate::wait_for_release();
                    let _ = tx.send(Said::Released);
                });
            }
            "approve" => self.approval(0, 1),
            "approve-parts" => self.approval(0, 2),
            "question" => self.question(),
            "signed-out" => self.end(
                "failed",
                json!({"kind": "authRequired", "message": "no usable credential"}),
            ),
            "unknown-ask" => {
                for _ in 0..2 {
                    self.ask("admission/request", json!({"admissionId": "a-1"}));
                }
                self.reply();
            }
            _ => {
                self.whole(
                    json!({"kind": "reasoning"}),
                    json!({"text": "Thinking it over"}),
                );
                self.reply();
            }
        }
    }

    fn released(&mut self) {
        if self.turn.is_some() {
            self.reply();
        }
    }

    fn tools(&mut self) {
        self.whole(
            json!({"kind": "toolCall", "tool": "bash", "callId": "call-1",
                "args": "{\"command\":\"ls\"}"}),
            json!({"visibleOutput": "notes.md\n"}),
        );
        self.whole(
            json!({"kind": "toolCall", "tool": "edit_file", "callId": "call-2",
                "args": "{\"path\":\"notes.md\",\"old_string\":\"a\",\"new_string\":\"b\"}"}),
            json!({"visibleOutput": "Edited notes.md"}),
        );
        self.whole(
            json!({"kind": "subagent", "objective": "Read the docs", "role": "explorer"}),
            json!({"result": {"summary": "The docs are fine"}}),
        );
    }

    /// Says back all it heard, in two pieces, and ends the turn.
    fn reply(&mut self) {
        let text = format!("You said: {}", self.heard.join(" | "));
        let item = self.item();
        let mut row = json!({"itemId": item, "kind": "agentMessage", "turnId": self.turn,
            "status": "inProgress"});
        self.tell("item/started", json!({"item": row}));
        let (first, rest) = text.split_at("You said: ".len());
        for piece in [first, rest] {
            self.tell(
                "item/delta",
                json!({"itemId": item, "field": "text", "delta": piece}),
            );
        }
        row["status"] = json!("completed");
        row["text"] = json!(text);
        self.tell("item/completed", json!({"item": row}));
        self.tell(
            "session/contextUsage",
            json!({"usedTokens": 1200, "windowTokens": 200_000}),
        );
        self.end("completed", Value::Null);
    }

    fn end(&mut self, terminal: &str, error: Value) {
        self.heard.clear();
        let Some(turn) = self.turn.take() else { return };
        self.tell(
            "turn/completed",
            json!({"turnId": turn, "terminal": terminal, "error": error}),
        );
    }

    fn approval(&mut self, part: u64, parts: u64) {
        let command = if parts > 1 {
            "npm ci && npm test"
        } else {
            "npm ci"
        };
        let args = json!({"command": command}).to_string();
        let item = match &self.asked {
            Some(Asked::Approval { item, .. }) => item.clone(),
            _ => {
                let item = self.item();
                let row = json!({"itemId": item, "kind": "toolCall", "turnId": self.turn,
                    "status": "inProgress", "tool": "bash", "callId": "call-1", "args": args});
                self.tell("item/started", json!({"item": row}));
                item
            }
        };
        let stages = [
            json!({"argv": ["npm", "ci"]}),
            json!({"argv": ["npm", "test"]}),
        ];
        let stages = stages.into_iter().take(parts as usize).collect::<Vec<_>>();
        let mut params = json!({
            "approvalId": "approval-1",
            "turnId": self.turn,
            "itemId": item,
            "toolCallId": "call-1",
            "toolName": "bash",
            "rawArgs": args,
            "subject": {"kind": "shell", "toolName": "bash", "command": command,
                "stages": stages},
            "currentRequirementId": {"approvalId": "approval-1", "sourceIndex": part},
            "availableChoices": [
                {"choiceId": "allow_once", "label": "Allow once", "decision": "approved",
                    "scope": "once"},
                {"choiceId": "allow_session", "label": "Allow for this session",
                    "decision": "approvedForSession", "scope": "session", "rulePreview": "npm"},
                {"choiceId": "abort", "label": "Reject", "decision": "abort", "scope": "once"},
            ],
        });
        self.asked = Some(Asked::Approval { item, part, parts });
        if part > 0 {
            params["change"] = json!({"kind": "stageResolved"});
            self.tell("approval/updated", params.clone());
        } else {
            self.tell("approval/requested", params.clone());
        }
        self.ask("approval/request", params);
    }

    fn decided(&mut self, id: &Value, params: &Value) {
        let Some(Asked::Approval { item, part, parts }) = &self.asked else {
            refuse(id, "no such approval", json!({"kind": "approvalNotFound"}));
            return;
        };
        let (item, part, parts) = (item.clone(), *part, *parts);
        // An answer names the part it was shown for.
        if params["requirementId"]["sourceIndex"] != part {
            refuse(
                id,
                "that part is settled",
                json!({"kind": "approvalAlreadyResolved"}),
            );
            return;
        }
        let yes = params["choiceId"] != "abort";
        let more = yes && part + 1 < parts;
        answer(
            id,
            json!({"status": "accepted", "approvalId": "approval-1", "terminal": !more}),
        );
        if more {
            self.approval(part + 1, parts);
            return;
        }
        self.asked = None;
        self.tell(
            "approval/resolved",
            json!({"approvalId": "approval-1",
                "decision": if yes { "approved" } else { "abort" }}),
        );
        let mut row = json!({"itemId": item, "kind": "toolCall", "turnId": self.turn,
            "tool": "bash", "callId": "call-1", "args": "{\"command\":\"npm ci\"}"});
        row["status"] = json!(if yes { "completed" } else { "rejected" });
        row["visibleOutput"] = json!(if yes { "added 12 packages" } else { "" });
        self.tell("item/completed", json!({"item": row}));
        self.reply();
    }

    fn question(&mut self) {
        let item = self.item();
        let params = json!({
            "userInputId": "input-1",
            "turnId": self.turn,
            "itemId": item,
            "toolName": "request_user_input",
            "questions": [
                {"id": "db", "header": "Database", "question": "Which database?",
                    "selection": {"mode": "single"},
                    "options": [{"label": "Postgres", "description": "The usual"},
                        {"label": "SQLite", "description": "One file"}]},
                {"id": "extras", "header": "Extras", "question": "What else?",
                    "selection": {"mode": "multiple"},
                    "options": [{"label": "Cache"}, {"label": "Search"}, {"label": "Queue"}]},
            ],
        });
        self.asked = Some(Asked::Question);
        self.ask("userInput/request", params);
    }

    fn told(&mut self, id: &Value, method: &str, params: &Value) {
        let Some(Asked::Question) = self.asked.take() else {
            refuse(id, "no such question", json!({"kind": "userInputNotFound"}));
            return;
        };
        answer(id, json!({"status": "accepted"}));
        self.tell("userInput/settled", json!({"userInputId": "input-1"}));
        self.heard.push(if method == "userInput/cancel" {
            "no answer".into()
        } else {
            params["answers"].to_string()
        });
        self.reply();
    }

    /// `FIXTURE_MUSE_GRANT` names the file with which a test plays the
    /// browser: once it is there, the login is granted to who it names.
    fn login_start(&mut self, id: &Value, params: &Value) {
        if params["type"] == "apiKey" {
            if params["apiKey"] == BAD_KEY {
                refuse(
                    id,
                    "the key was not accepted",
                    json!({"kind": "invalidParams"}),
                );
                return;
            }
            save_login(&json!({"mechanism": "api_key", "obtained_via": "paste",
                "api_key": params["apiKey"]}));
            answer(id, json!({"status": "completed"}));
            return;
        }
        answer(
            id,
            json!({"verificationUrl": LOGIN_PAGE, "userCode": LOGIN_CODE}),
        );
        let Some(grant) = std::env::var_os("FIXTURE_MUSE_GRANT").map(PathBuf::from) else {
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            loop {
                if let Ok(who) = std::fs::read_to_string(&grant) {
                    if !who.trim().is_empty() {
                        let _ = tx.send(Said::Granted(who.trim().to_string()));
                        return;
                    }
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        });
    }

    fn granted(&mut self, who: &str) {
        save_login(&json!({"mechanism": "oauth", "obtained_via": "device_code",
            "access_token": "made-up", "refresh_token": "made-up", "user_email": who,
            "user_full_name": "Someone"}));
        self.tell("account/loginCompleted", json!({"outcome": "granted"}));
    }
}

fn account() -> Value {
    if std::env::var_os("META_API_KEY").is_some() {
        return json!({"state": "envKey", "credentialRequired": true});
    }
    let login = login();
    match login["mechanism"].as_str() {
        Some("oauth") => json!({"state": "accountLogin", "credentialRequired": true,
            "label": login["user_email"]}),
        Some(_) => json!({"state": "apiKey", "credentialRequired": true}),
        None => json!({"state": "loggedOut", "credentialRequired": true}),
    }
}
