//! The fixture's Codex app-server: JSON-lines RPC exactly as the
//! openremote-codex driver expects it - `initialize`/`initialized`,
//! `thread/start`|`thread/resume`, `turn/start` with text items,
//! `turn/interrupt`, paginated `model/list`, and approvals as
//! server→client `commandExecution/requestApproval` requests answered
//! with `{id, result: {decision}}`.
//!
//! Scenarios (via `FIXTURE_AGENT_SCENARIO` / `fixture-scenario`):
//! `plain` completes without tools; `approve` asks before a
//! `commandExecution` and reflects the decision (`cancel` interrupts the
//! turn, `decline` continues it with a denied result); `subagent` ends its
//! turn while a subagent on a thread of its own still waits for an approval;
//! `boot-crash`
//! dies on stdin EOF before answering `initialize` - the broken-install
//! shape whose exit status is available in the first second (harness
//! audit F13); `slow-start` answers `thread/start` late, the shape of a
//! start that outlasts its caller's patience; `hold-start` writes
//! `fixture-start-held` and answers `thread/start` only once the test
//! creates `fixture-release`; `noisy-start` writes a
//! flood of log lines to stderr before it answers `thread/start`, as a
//! Codex running with verbose logging does.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

const TITLE_THREAD: &str = "thread-of-a-title";
const THREAD_ID: &str = "thread-fixture-1";
/// The server's own request id for approvals, pinned deliberately in
/// the range the old host call ids occupied: 3 was the first
/// turn/start's id under the old numbering (initialize 1, thread/start
/// 2, turn/start 3), so an approval answer carrying this id is exactly
/// the collision the real app-server could produce against the old
/// driver.
const APPROVAL_REQUEST_ID: u64 = 3;
/// The subagent's own thread, and the turn it runs there.
const CHILD_THREAD: &str = "thread-child";
const CHILD_TURN: &str = "child-turn-1";

pub fn main_codex() {
    let mut server = CodexFixture::from_env();
    server.run();
}

/// The test writes a credential fixture after receiving the public
/// challenge, playing the role of the provider's browser flow.
pub fn login_fixture(argv: &[String]) {
    if argv.iter().any(|arg| arg == "--help") {
        // A Codex that cannot answer, for as long as this file is there.
        if std::env::var_os("FIXTURE_CODEX_HELP_FAILS")
            .is_some_and(|file| std::path::Path::new(&file).exists())
        {
            std::process::exit(1);
        }
        println!("Usage: codex login\n    --device-auth");
        return;
    }
    if argv.iter().any(|arg| arg == "status") {
        println!("Not logged in");
        return;
    }
    let home = if argv
        .iter()
        .any(|arg| arg == "forced_login_method=\"chatgpt\"")
    {
        managed_home()
    } else {
        std::path::PathBuf::from(std::env::var_os("CODEX_HOME").expect("fixture Codex home"))
    };
    let auth = home.join("auth.json");
    if argv.iter().any(|arg| arg == "--device-auth") {
        println!(" https://auth.openai.com/codex/device");
        println!("2. Enter this one-time code");
        println!(" FIXT-URE8");
        std::io::stdout().flush().unwrap();
    } else {
        // The real one opens a browser, which is not RMA's to do.
        panic!("browser sign-in must go through the app-server");
    }
    assert!(wait_for_auth(&auth), "fixture auth was not written");
}

fn wait_for_auth(auth: &std::path::Path) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if auth.is_file() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    false
}

/// The app-server's browser sign-in: it answers with the page and keeps
/// serving, then says how the sign-in ended.
fn serve_browser_login() {
    let auth = std::path::PathBuf::from(std::env::var_os("CODEX_HOME").expect("Codex home"))
        .join("auth.json");
    std::thread::spawn(move || {
        let success = wait_for_auth(&auth);
        write_frame(&json!({
            "method": "account/login/completed",
            "params": {"loginId": "fixture-login", "success": success, "error": null}
        }));
    });
}

fn write_frame(value: &Value) {
    let mut stdout = std::io::stdout().lock();
    serde_json::to_writer(&mut stdout, value).ok();
    stdout.write_all(b"\n").ok();
    stdout.flush().ok();
}

fn managed_home() -> std::path::PathBuf {
    let home = std::env::var_os("CODEX_HOME").expect("managed Codex home");
    assert_eq!(std::env::var_os("CODEX_SQLITE_HOME").as_ref(), Some(&home));
    assert!(std::env::var_os("OPENAI_API_KEY").is_none());
    std::path::PathBuf::from(home)
}

fn record_managed_call(method: &str) {
    if std::env::var_os("FIXTURE_CODEX_DEVICE_AUTH").is_some()
        && std::env::args().any(|arg| arg == "forced_login_method=\"chatgpt\"")
    {
        crate::record(managed_home().join("fixture-managed-calls"), method);
    }
}

struct CodexFixture {
    scenario: String,
    turn_count: u64,
    thread_id: Option<String>,
    active_turn: Option<String>,
    /// The model the host last applied through thread/settings/update -
    /// echoed into turn answers so e2e can see it land.
    applied_model: Option<String>,
    planning: bool,
    /// A turn parked on the host's approval answer.
    pending_approval: Option<PendingTurn>,
}

struct PendingTurn {
    turn: String,
    item_id: String,
    prompt: String,
}

impl CodexFixture {
    fn from_env() -> Self {
        let scenario = std::env::var("FIXTURE_AGENT_SCENARIO")
            .ok()
            .or_else(|| {
                std::fs::read_to_string("fixture-scenario")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "plain".to_string());
        Self {
            scenario,
            turn_count: 0,
            thread_id: None,
            active_turn: None,
            applied_model: None,
            planning: false,
            pending_approval: None,
        }
    }

    fn run(&mut self) {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let line = match line {
                Ok(l) => l.trim_end_matches('\r').to_string(),
                Err(_) => break,
            };
            if line.trim().is_empty() {
                continue;
            }
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                eprintln!("fixture-codex: unparsable stdin line: {line}");
                continue;
            };
            if self.handle_frame(frame) {
                break;
            }
        }
    }

    /// Returns true when the process should exit.
    fn handle_frame(&mut self, frame: Value) -> bool {
        // The boot-crash knob: a CLI broken at boot never answers the
        // handshake. EOF on the first frame is the observed shape of a
        // missing DLL / expired auth crash - exit now, with the reason
        // on stderr, so the driver's death race has the first-second
        // truth to fail on.
        if self.scenario == "boot-crash" {
            eprintln!("fixture-codex: crashed at boot: the install is broken");
            return true;
        }
        // A response to one of our server requests (the approval answer).
        if frame.get("id").is_some()
            && frame.get("method").is_none()
            && frame.get("result").is_some()
        {
            self.resolve_approval(&frame);
            return false;
        }
        let Some(method) = frame.get("method").and_then(Value::as_str) else {
            eprintln!("fixture-codex: ignored frame without method: {frame}");
            return false;
        };
        let id = frame.get("id").and_then(Value::as_u64);
        let params = frame.get("params").cloned().unwrap_or(Value::Null);
        match (method, id) {
            ("initialize", Some(id)) => self.respond(
                id,
                json!({
                    "serverInfo": {"name": "fixture-codex", "version": "0.148.0"},
                    "capabilities": {}
                }),
            ),
            ("initialized", _) => {}
            ("account/login/start", Some(id)) => {
                assert_eq!(params["type"], "chatgpt");
                self.respond(
                    id,
                    json!({
                        "type": "chatgpt",
                        "loginId": "fixture-login",
                        "authUrl": "https://auth.openai.com/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=fixture"
                    }),
                );
                serve_browser_login();
            }
            // A title is written on a thread of its own, beside the chat's.
            ("thread/start", Some(id))
                if params["ephemeral"] == true
                    && params["baseInstructions"]
                        .as_str()
                        .is_some_and(|told| told.starts_with("You name conversations")) =>
            {
                self.respond(id, json!({"thread": {"id": TITLE_THREAD}}));
            }
            ("turn/start", Some(id)) if params["threadId"] == TITLE_THREAD => {
                let title = match self.scenario.as_str() {
                    "titles" => "\"Titled by the fixture.\"",
                    _ => "",
                };
                self.respond(id, json!({"turn": {"id": "title-turn"}}));
                let item = json!({"type": "agentMessage", "id": "title", "text": title});
                for (method, params) in [
                    ("turn/started", json!({"turn": {"id": "title-turn"}})),
                    ("item/completed", json!({"item": item})),
                    (
                        "turn/completed",
                        json!({"turn": {"id": "title-turn", "status": "completed"}}),
                    ),
                ] {
                    let mut params = params;
                    params["threadId"] = json!(TITLE_THREAD);
                    self.notify(method, params);
                }
            }
            ("thread/unsubscribe", Some(id)) if params["threadId"] == TITLE_THREAD => {
                self.respond(id, json!({}));
            }
            ("thread/name/set", Some(id)) => {
                let name = params["name"].as_str().unwrap_or_default().to_string();
                crate::record("fixture-renamed", &name);
                self.respond(id, json!({}));
                self.notify(
                    "thread/name/updated",
                    json!({"threadId": params["threadId"], "threadName": name}),
                );
            }
            ("thread/start", Some(id)) => {
                if self.scenario == "slow-start" {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                }
                if self.scenario == "hold-start" {
                    // Say the start is under way, then answer only when the
                    // test lets go.
                    let _ = std::fs::write("fixture-start-held", "");
                    crate::wait_for_release();
                }
                if self.scenario == "noisy-start" {
                    // Far more than any pipe or queue holds: a host that
                    // stops reading stderr stalls this process right here.
                    let mut err = std::io::stderr().lock();
                    for n in 0..20_000 {
                        let _ = writeln!(
                            err,
                            "\u{1b}[2m2026-01-01T00:00:00Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m fixture_codex: loading step {n} of the start"
                        );
                    }
                    let _ = err.flush();
                }
                record_managed_call("thread/start");
                crate::record(
                    "fixture-codex-starts",
                    &format!("thread/start effort={}", start_effort(&params)),
                );
                self.thread_id = Some(THREAD_ID.to_string());
                self.notify(
                    "thread/status/changed",
                    json!({
                        "threadId": THREAD_ID,
                        "status": {"type": "active", "activeFlags": []}
                    }),
                );
                let model = params
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("gpt-5.1-codex");
                let approval = params
                    .get("approvalPolicy")
                    .and_then(Value::as_str)
                    .unwrap_or("on-request");
                self.respond(
                    id,
                    json!({
                        "thread": {"id": THREAD_ID, "path": "/fixture/thread-1"},
                        "model": model,
                        "modelProvider": params.get("modelProvider").cloned()
                            .unwrap_or_else(|| json!("openai")),
                        "approvalPolicy": approval
                    }),
                );
            }
            ("thread/resume", Some(id)) => {
                record_managed_call("thread/resume");
                crate::record(
                    "fixture-codex-starts",
                    &format!("thread/resume effort={}", start_effort(&params)),
                );
                let resumed = params
                    .get("threadId")
                    .and_then(Value::as_str)
                    .unwrap_or(THREAD_ID);
                self.thread_id = Some(resumed.to_string());
                // This scenario resumes a thread whose last turn was in Plan.
                self.planning = self.scenario == "plan";
                self.notify(
                    "thread/status/changed",
                    json!({
                        "threadId": resumed,
                        "status": {"type": "active", "activeFlags": []}
                    }),
                );
                let model = params
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("gpt-5.1-codex");
                let approval = params
                    .get("approvalPolicy")
                    .and_then(Value::as_str)
                    .unwrap_or("on-request");
                self.respond(
                    id,
                    json!({
                        "thread": {"id": resumed, "path": "/fixture/thread-1"},
                        "collaborationMode": {
                            "mode": if self.planning { "plan" } else { "default" },
                            "settings": {"model": model}
                        },
                        "model": model,
                        "modelProvider": params.get("modelProvider").cloned()
                            .unwrap_or_else(|| json!("openai")),
                        "approvalPolicy": approval
                    }),
                );
            }
            ("turn/start", Some(id)) => {
                // What the driver handed the turn, item by item: the text,
                // and the skill and mention items it added.
                crate::record(
                    "fixture-codex-input",
                    &params
                        .get("input")
                        .cloned()
                        .unwrap_or(Value::Null)
                        .to_string(),
                );
                self.turn_count += 1;
                let turn = format!("turn-fixture-{}", self.turn_count);
                self.active_turn = Some(turn.clone());
                self.respond(id, json!({"turn": {"id": turn.clone()}}));
                // Hold the first turn between the start response and notification.
                if self.scenario == "early-stop" && self.turn_count == 1 {
                    return false;
                }
                self.notify(
                    "turn/started",
                    json!({
                        "threadId": self.thread(),
                        "turn": {"id": turn}
                    }),
                );
                let prompt = params
                    .pointer("/input/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if self.scenario == "stop-steers" && self.turn_count == 1 {
                    return false;
                }
                if self.planning {
                    self.notify(
                        "item/plan/delta",
                        json!({"threadId": self.thread(), "turnId": turn, "itemId": "p",
                               "delta": "Draft"}),
                    );
                    self.notify(
                        "item/completed",
                        json!({"threadId": self.thread(), "turnId": turn,
                               "item": {"type": "plan", "id": "p", "text": "Proposed fix"}}),
                    );
                    self.finish_turn(&turn, "completed");
                } else if self.scenario == "approve" {
                    self.ask_approval(&self.active_turn.clone().unwrap(), &prompt);
                } else if self.scenario == "async-question" {
                    self.notify(
                        "item/completed",
                        json!({
                            "threadId": self.thread(), "turnId": turn,
                            "item": {"type": "agentMessage", "id": "async-item",
                                "delivery": "async", "phase": "final_answer",
                                "text": "Which scope?\n · Local\n · Remote\nName it",
                                "questions": [
                                    {"title": "Which scope?", "options": ["Local", "Remote"]},
                                    {"title": "Name it", "options": null}
                                ]}
                        }),
                    );
                } else if self.scenario == "question-closed" {
                    self.out(json!({
                        "id": APPROVAL_REQUEST_ID,
                        "method": "item/tool/requestUserInput",
                        "params": {
                            "threadId": self.thread(), "turnId": turn, "itemId": "question-item",
                            "isBlocking": !prompt.contains("optional"),
                            "questions": [{"id":"scope","question":"Which scope?", "options":[{"label":"Local"}]}]
                        }
                    }));
                    self.notify(
                        "serverRequest/resolved",
                        json!({
                            "threadId": self.thread(), "requestId": APPROVAL_REQUEST_ID
                        }),
                    );
                    self.finish_plain_turn(&prompt);
                } else if self.scenario == "subagent" {
                    self.start_subagent(&turn);
                    self.finish_plain_turn(&prompt);
                    if std::path::Path::new("fixture-release").is_file() {
                        return false;
                    }
                    // Asked with the parent's turn already over.
                    self.child_asks();
                } else if self.scenario == "mcp-tool" {
                    self.mcp_tool_call();
                    self.finish_plain_turn(&prompt);
                } else {
                    self.finish_plain_turn(&prompt);
                }
            }
            // `/compact` through the app-server: compaction runs as a turn
            // of its own, and the file says it was asked for.
            ("thread/compact/start", Some(id)) => {
                crate::record("fixture-codex-calls", "thread/compact/start");
                self.turn_count += 1;
                let turn = format!("turn-fixture-{}", self.turn_count);
                self.respond(id, json!({}));
                self.notify(
                    "turn/started",
                    json!({"threadId": self.thread(), "turn": {"id": turn.clone()}}),
                );
                for method in ["item/started", "item/completed"] {
                    self.notify(
                        method,
                        json!({"threadId": self.thread(), "turnId": turn.clone(),
                               "item": {"type": "contextCompaction", "id": "compaction-1"}}),
                    );
                }
                self.notify(
                    "turn/completed",
                    json!({"threadId": self.thread(), "turn": {"id": turn, "status": "completed"}}),
                );
            }
            ("turn/steer", Some(id)) => {
                if self.scenario == "async-question" {
                    assert_eq!(params["threadId"], self.thread());
                    assert_eq!(params["expectedTurnId"], "turn-fixture-1");
                    assert_eq!(
                        params["input"][0]["text"],
                        "Answer to \"Which scope?\": Local\nAnswer to \"Name it\": My project"
                    );
                }
                self.respond(id, json!({"steered": true}));
                if self.scenario == "async-question" {
                    self.finish_plain_turn("received the answer");
                }
            }
            ("turn/interrupt", Some(id)) => {
                if self.scenario == "early-stop" {
                    assert_eq!(params["turnId"], "turn-fixture-1");
                }
                self.respond(id, json!({}));
                if let Some(turn) = self.active_turn.clone() {
                    self.finish_turn(&turn, "interrupted");
                }
                self.pending_approval = None;
            }
            ("model/list", Some(id)) => {
                let cursor = params.get("cursor").and_then(Value::as_str);
                match cursor {
                    None | Some("") => self.respond(
                        id,
                        json!({
                            "data": [
                                {"model": "gpt-5.1-codex", "supportedReasoningEfforts": [
                                    {"reasoningEffort": "low"},
                                    {"reasoningEffort": "medium"},
                                    {"reasoningEffort": "high"}
                                ]},
                                {"model": "gpt-5.1", "supportedReasoningEfforts": [
                                    {"reasoningEffort": "low"},
                                    {"reasoningEffort": "high"}
                                ]}
                            ],
                            "nextCursor": "page-2"
                        }),
                    ),
                    Some("page-2") => self.respond(
                        id,
                        json!({
                            "data": [
                                {"model": "o4-mini", "supportedReasoningEfforts": [
                                    {"reasoningEffort": "medium"}
                                ]}
                            ],
                            "nextCursor": null
                        }),
                    ),
                    Some(other) => {
                        self.respond(id, json!({"data": [], "nextCursor": null}));
                        eprintln!("fixture-codex: unknown model cursor {other}");
                    }
                }
            }
            ("thread/settings/update", Some(id)) => {
                if let Some(mode) = params.pointer("/collaborationMode/mode") {
                    self.planning = mode == "plan";
                }
                // The host's live settings change: record the model and
                // echo it back - the real app-server answers the thread's
                // settings and notifies; the e2e asserts the call carried
                // the right words.
                if let Some(model) = params.get("model").and_then(Value::as_str) {
                    self.applied_model = Some(model.to_string());
                }
                let model = self.applied_model.as_deref().unwrap_or("gpt-5.1-codex");
                self.notify(
                    "thread/settings/updated",
                    json!({"threadId": self.thread(), "model": model}),
                );
                self.respond(id, json!({"model": model}));
            }
            // One skill, as the real app-server lists a folder's skills.
            ("skills/list", Some(id)) => {
                let cwd = std::env::current_dir().unwrap_or_default();
                let path = cwd.join("skills").join("fixture-skill").join("SKILL.md");
                self.respond(
                    id,
                    json!({"data": [{"cwd": cwd.to_string_lossy(), "errors": [], "skills": [{
                        "name": "fixture-skill",
                        "description": "A fixture skill",
                        "enabled": true,
                        "path": path.to_string_lossy(),
                        "scope": "repo"
                    }]}]}),
                );
            }
            (method, Some(id)) => {
                eprintln!("fixture-codex: unknown call {method}");
                self.respond(id, json!({}));
            }
            (method, None) => eprintln!("fixture-codex: unknown notification {method}"),
        }
        false
    }

    fn resolve_approval(&mut self, frame: &Value) {
        let id = frame.get("id").and_then(Value::as_u64).unwrap_or(0);
        let decision = frame
            .pointer("/result/decision")
            .and_then(Value::as_str)
            .unwrap_or("decline");
        if self.scenario == "subagent" {
            self.end_subagent(decision);
            return;
        }
        if id != APPROVAL_REQUEST_ID {
            eprintln!("fixture-codex: response to unknown request {id}");
            return;
        }
        let Some(pending) = self.pending_approval.take() else {
            return;
        };
        let allowed = decision == "accept" || decision == "acceptForSession";
        if allowed {
            // The live output of the running command, as the real app-server
            // streams it before the item completes.
            self.notify(
                "item/commandExecution/outputDelta",
                json!({
                    "threadId": self.thread(),
                    "turnId": pending.turn,
                    "itemId": pending.item_id,
                    "delta": "fixture output"
                }),
            );
        }
        self.notify(
            "item/completed",
            json!({
                "threadId": self.thread(),
                "turnId": pending.turn,
                "itemId": pending.item_id,
                "item": {
                    "type": "commandExecution",
                    "id": pending.item_id,
                    "command": "echo fixture",
                    "aggregatedOutput": if allowed { "fixture output" } else { "user declined" },
                    "exitCode": if allowed { 0 } else { 1 }
                }
            }),
        );
        if decision == "cancel" {
            // The schema: cancel denies AND interrupts the turn.
            self.finish_turn(&pending.turn, "interrupted");
            return;
        }
        let item_id = format!("msg-done-{}", self.turn_count);
        let text = if allowed {
            format!("ran the command for: {}", pending.prompt)
        } else {
            format!("the command was declined for: {}", pending.prompt)
        };
        self.notify(
            "item/completed",
            json!({
                "threadId": self.thread(),
                "turnId": pending.turn,
                "itemId": item_id,
                "item": {"type": "agentMessage", "id": item_id, "text": text}
            }),
        );
        self.finish_turn(&pending.turn, "completed");
    }

    fn finish_turn(&mut self, turn: &str, status: &str) {
        self.notify(
            "turn/completed",
            json!({
                "threadId": self.thread(),
                "turn": {"id": turn, "status": status}
            }),
        );
        self.notify(
            "thread/status/changed",
            json!({
                "threadId": self.thread(),
                "status": {"type": "idle"}
            }),
        );
        self.active_turn = None;
    }

    /// Emit the `commandExecution` approval request (a server→client
    /// request carrying the pinned id) and park the turn on the answer.
    fn ask_approval(&mut self, turn: &str, prompt: &str) {
        let item_id = format!("item-{}", self.turn_count);
        self.notify(
            "item/started",
            json!({
                "threadId": self.thread(),
                "turnId": turn,
                "itemId": item_id,
                "item": {"type": "commandExecution", "id": item_id, "command": "echo fixture"}
            }),
        );
        self.out(json!({
            "id": APPROVAL_REQUEST_ID,
            "method": "commandExecution/requestApproval",
            "params": {
                "itemId": item_id,
                "threadId": self.thread(),
                "turnId": turn,
                "command": "echo fixture",
                "cwd": ".",
                "reason": "fixture needs approval",
                "startedAtMs": 1
            }
        }));
        self.pending_approval = Some(PendingTurn {
            turn: turn.to_string(),
            item_id,
            prompt: prompt.to_string(),
        });
    }

    /// A subagent at work on its own thread, as the app-server reports it on
    /// the one connection: the call that started it, then its turn, a command,
    /// its words, its own token count and the end of that first turn.
    fn start_subagent(&mut self, turn: &str) {
        let started = json!({"type": "subAgentActivity", "id": "call-1", "kind": "started",
                             "agentThreadId": CHILD_THREAD, "agentPath": "/root/a"});
        for method in ["item/started", "item/completed"] {
            self.notify(
                method,
                json!({"threadId": self.thread(), "turnId": turn, "item": started}),
            );
        }
        self.notify(
            "turn/started",
            json!({"threadId": CHILD_THREAD, "turn": {"id": CHILD_TURN}}),
        );
        for (method, output) in [
            ("item/started", Value::Null),
            ("item/completed", json!("child output")),
        ] {
            self.notify(
                method,
                json!({"threadId": CHILD_THREAD, "turnId": CHILD_TURN, "item": {
                    "type": "commandExecution", "id": "child-item-1",
                    "command": "echo child", "aggregatedOutput": output, "exitCode": 0}}),
            );
        }
        self.notify(
            "item/completed",
            json!({"threadId": CHILD_THREAD, "turnId": CHILD_TURN,
                   "item": {"type": "agentMessage", "id": "child-msg", "text": "child words"}}),
        );
        self.notify(
            "thread/tokenUsage/updated",
            json!({"threadId": CHILD_THREAD, "turnId": CHILD_TURN, "tokenUsage": {
                "total": {"totalTokens": 999}, "last": {"totalTokens": 999},
                "modelContextWindow": 200000}}),
        );
        self.end_child_turn("completed");
    }

    fn child_asks(&mut self) {
        self.out(json!({
            "id": APPROVAL_REQUEST_ID,
            "method": "item/commandExecution/requestApproval",
            "params": {"itemId": "child-item-2", "threadId": CHILD_THREAD, "turnId": CHILD_TURN,
                       "command": "echo child again", "startedAtMs": 1}
        }));
    }

    fn end_subagent(&mut self, decision: &str) {
        crate::record("fixture-codex-calls", &format!("child {decision}"));
        self.notify(
            "item/completed",
            json!({"threadId": self.thread(), "item": {
                "type": "subAgentActivity", "id": "child-end", "kind": "completed",
                "agentThreadId": CHILD_THREAD, "agentPath": "/root/a"}}),
        );
        self.notify(
            "serverRequest/resolved",
            json!({"threadId": CHILD_THREAD, "requestId": APPROVAL_REQUEST_ID}),
        );
        self.end_child_turn("completed");
    }

    fn end_child_turn(&self, status: &str) {
        self.notify(
            "turn/completed",
            json!({"threadId": CHILD_THREAD, "turn": {"id": CHILD_TURN, "status": status}}),
        );
    }

    /// One call to an MCP server's tool, as the app-server reports it: an
    /// `mcpToolCall` item started with its arguments, then completed with
    /// MCP content - words and a screenshot (a PNG by its signature).
    fn mcp_tool_call(&mut self) {
        let turn = self.active_turn.clone().unwrap_or_default();
        let id = format!("mcp-{}", self.turn_count);
        let call = json!({"type": "mcpToolCall", "id": id, "server": "openremote",
                          "tool": "browser_screenshot", "arguments": {"tab": 1}});
        self.notify(
            "item/started",
            json!({"threadId": self.thread(), "turnId": turn, "item": call}),
        );
        let mut done = call;
        done["status"] = json!("completed");
        done["result"] = json!({"content": [
            {"type": "text", "text": "captured"},
            {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgpzY3JlZW5zaG90"}
        ]});
        self.notify(
            "item/completed",
            json!({"threadId": self.thread(), "turnId": turn, "item": done}),
        );
    }

    /// The plain turn: agent message, the thread's own context numbers,
    /// and (for the compact scenario) the compaction marker.
    fn finish_plain_turn(&mut self, prompt: &str) {
        let turn = self.active_turn.clone().unwrap_or_default();
        let item_id = format!("msg-{}", self.turn_count);
        let model = self.applied_model.as_deref().unwrap_or("gpt-5.1-codex");
        self.notify(
            "item/completed",
            json!({
                "threadId": self.thread(),
                "turnId": turn,
                "itemId": item_id,
                "item": {"type": "agentMessage", "id": item_id,
                         "text": format!("done: {prompt} on {model}")}
            }),
        );
        // The thread's own context numbers. `last` is the newest request,
        // so what the context holds; `total` counts every request the thread
        // ever made, and is soon past the window.
        self.notify(
            "thread/tokenUsage/updated",
            json!({
                "threadId": self.thread(),
                "turnId": turn,
                "tokenUsage": {
                    "total": {"totalTokens": 1250000, "inputTokens": 1249750,
                              "cachedInputTokens": 200, "cacheWriteInputTokens": 50,
                              "outputTokens": 250, "reasoningOutputTokens": 0},
                    "last": {"totalTokens": 300, "inputTokens": 250,
                             "cachedInputTokens": 0, "cacheWriteInputTokens": 0,
                             "outputTokens": 50, "reasoningOutputTokens": 0},
                    "modelContextWindow": 200000
                }
            }),
        );
        // The compact scenario: the conversation outgrew
        // its window first.
        if self.scenario == "compact" {
            self.notify(
                "thread/compacted",
                json!({"threadId": self.thread(), "turnId": turn}),
            );
        }
        self.finish_turn(&turn, "completed");
    }

    fn thread(&self) -> &str {
        self.thread_id.as_deref().unwrap_or(THREAD_ID)
    }

    fn respond(&mut self, id: u64, result: Value) {
        self.out(json!({"id": id, "result": result}));
    }

    fn notify(&self, method: &str, params: Value) {
        self.out(json!({"method": method, "params": params}));
    }

    fn out(&self, value: Value) {
        let mut stdout = std::io::stdout().lock();
        serde_json::to_writer(&mut stdout, &value).ok();
        stdout.write_all(b"\n").ok();
        stdout.flush().ok();
    }
}

/// The effort a thread start or resume set through its config overrides
/// (`model_reasoning_effort`, Codex's own config.toml key), or `-`.
fn start_effort(params: &Value) -> String {
    params
        .get("config")
        .and_then(|c| c.get("model_reasoning_effort"))
        .and_then(Value::as_str)
        .unwrap_or("-")
        .to_string()
}
