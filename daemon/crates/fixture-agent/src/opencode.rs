//! The fixture's OpenCode serve mode: a real HTTP server speaking the
//! REST + SSE surface the openremote-opencode driver expects - basic
//! auth (`opencode:<OPENCODE_SERVER_PASSWORD>`), `POST /api/session`,
//! `POST …/prompt`, `POST …/interrupt`, permission/question replies,
//! and `GET /api/event` (the SSE bus every event broadcasts to).
//!
//! Scenarios: `plain` completes a turn; `ask` requests a permission
//! (`permission.v2.asked`) and reflects the reply (once/always → run,
//! reject → denied); `subagent` ends its turn while a session it started
//! still waits for a permission (`subagent-lost` has settled it without a
//! word, and answers 404), and `subagent-form` for a form; `question` asks a structured question; `drop`
//! closes every event connection cleanly from mid-turn onward;
//! `reconnect-once` finishes the turn on the next connection; `missed-v2`
//! finishes it between two connections, so only its list of messages tells
//! (`missed-ask-v2` asks for a permission there); `waits-v2` reports the
//! tries of a model that does not answer; `limit-v2` says that a plan is used
//! up and waits an hour, until it is told to continue (`limit-stays-v2` then
//! says it again); `background-v2` starts a subagent
//! that reports after the agent's own run is over; `gone` has
//! none of the sessions it is asked about; `no-start` says on stdout why it
//! cannot start, and ends.

use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

pub fn main_opencode() {
    let scenario = std::env::var("FIXTURE_AGENT_SCENARIO")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("fixture-scenario")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "plain".to_string());
    if scenario == "no-start" {
        println!("Error: Unexpected error, the database is locked");
        std::process::exit(1);
    }
    let server = Arc::new(Server {
        scenario,
        subscribers: Mutex::new(Vec::new()),
        event_stream: Mutex::new(EventStreamFault::None),
        pending: Mutex::new(None),
        model: Mutex::new(Value::Null),
        messages: Mutex::new(Vec::new()),
        asks: Mutex::new(Vec::new()),
        active: Mutex::new(Vec::new()),
    });
    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("fixture-opencode: bind failed: {e}");
            return;
        }
    };
    let port = listener.local_addr().expect("local addr").port();
    if is_v2_scenario(&server.scenario) {
        println!("server listening on http://127.0.0.1:{port}");
    } else {
        println!("opencode server listening on http://127.0.0.1:{port}");
    }
    let _ = std::io::stdout().flush();
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = server.handle(stream);
        });
    }
}

/// What rides a subscriber pipe: one bus event.
struct Server {
    scenario: String,
    /// SSE subscriber pipes (sync senders → their writer threads).
    subscribers: Mutex<Vec<Sender<Value>>>,
    /// After a forced EOF, either finish on the next subscriber or keep closing.
    event_stream: Mutex<EventStreamFault>,
    /// A parked turn waiting for its reply: (request kind, answer sender).
    pending: Mutex<Option<(String, Sender<String>)>>,
    model: Mutex<Value>,
    /// What the session's lists answer, the newest message first.
    messages: Mutex<Vec<Value>>,
    asks: Mutex<Vec<Value>>,
    active: Mutex<Vec<String>>,
}

enum EventStreamFault {
    None,
    Reconnect { session: String, text: String },
    Drop,
}

impl Server {
    fn is_v2(&self) -> bool {
        is_v2_scenario(&self.scenario)
    }

    fn handle(&self, mut stream: TcpStream) -> std::io::Result<()> {
        let prefix = if self.is_v2() { "/api" } else { "" };
        loop {
            let request = match read_request(&mut stream)? {
                Some(r) => r,
                None => return Ok(()),
            };
            let (method, path, body) = request;
            let Some(stripped) = path.strip_prefix(prefix) else {
                respond_json(
                    &mut stream,
                    404,
                    json!({"error": format!("wrong wire prefix for {path}")}),
                )?;
                continue;
            };
            match (method.as_str(), stripped) {
                ("POST", "/session") => {
                    if let Ok(cfg) = std::env::var("OPENCODE_CONFIG_CONTENT") {
                        let _ = std::fs::write("fixture-opencode-config", cfg);
                    }
                    let id = body
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("ses_fixture_1")
                        .to_string();
                    if let Some(model) = body.get("model") {
                        *self.model.lock().unwrap() = model.clone();
                    }
                    let payload = if self.is_v2() {
                        json!({"data": {"id": id}})
                    } else {
                        json!({"id": id})
                    };
                    respond_json(&mut stream, 200, payload)?;
                }
                ("POST", p) if p.ends_with("/model") && self.is_v2() => {
                    *self.model.lock().unwrap() = body["model"].clone();
                    respond_json(&mut stream, 200, json!({}))?;
                }
                ("POST", p) if p.starts_with("/session/") && p.ends_with("/prompt") => {
                    let session = session_of(p);
                    let text = if self.is_v2() {
                        if matches!(self.scenario.as_str(), "images-v2" | "retry-v2") {
                            std::fs::write("fixture-opencode-input", body.to_string())?;
                            let model = self.model.lock().unwrap().clone();
                            // Only the exact provider/model pair can deliver pictures.
                            // Unpinned chats still exercise the ordinary attachment wire.
                            if !model.is_null()
                                && body.get("files").is_some()
                                && model != json!({"providerID": "fixture", "id": "vendor/vision"})
                            {
                                respond_json(
                                    &mut stream,
                                    400,
                                    json!({"message": "model cannot accept this image"}),
                                )?;
                                continue;
                            }
                            if !model.is_null() {
                                self.broadcast(json!({
                                    "id": evt(), "type": "session.step.started",
                                    "data": {"sessionID": session, "model": model}
                                }));
                            }
                        }
                        body.get("text")
                    } else {
                        body.pointer("/prompt/text")
                    }
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                    respond_json(
                        &mut stream,
                        200,
                        json!({"data": {"id": "msg_fixture", "sessionID": session, "delivery": "queue"}}),
                    )?;
                    self.run_turn(&session, &text);
                }
                ("POST", p) if p.starts_with("/session/") && p.ends_with("/interrupt") => {
                    let session = session_of(p);
                    crate::record("fixture-opencode-replies", p);
                    respond_json(&mut stream, 200, json!({}))?;
                    if self.scenario == "background-v2" || self.scenario.starts_with("limit") {
                        self.stop_run(&session);
                    } else if self.is_v2() {
                        self.broadcast(json!({
                            "id": evt(), "type": "session.execution.interrupted",
                            "data": {"sessionID": session}
                        }));
                    } else {
                        self.broadcast(json!({
                            "id": evt(), "type": "session.next.step.ended",
                            "properties": {"sessionID": session, "finish": "aborted"}
                        }));
                    }
                    // Wake any parked turn: the abort already ended it.
                    self.resolve_pending("permission", "interrupted".into());
                    self.resolve_pending("question", "interrupted".into());
                    self.resolve_pending("form", "interrupted".into());
                }
                ("POST", p)
                    if p.starts_with("/session/")
                        && p.contains("/permission/")
                        && p.ends_with("/reply") =>
                {
                    if self.scenario == "subagent-lost" {
                        let gone = json!({"name": "NotFoundError"});
                        respond_json(&mut stream, 404, gone)?;
                        continue;
                    }
                    let key = if self.is_v2() { "decision" } else { "reply" };
                    let choice = body
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("reject")
                        .to_string();
                    crate::record("fixture-opencode-replies", &format!("{p} {choice}"));
                    respond_json(&mut stream, 200, json!({}))?;
                    self.resolve_pending("permission", choice);
                }
                ("POST", p)
                    if p.starts_with("/session/")
                        && p.contains("/question/")
                        && p.ends_with("/reply") =>
                {
                    let choice = body
                        .pointer("/answers/0/0")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    respond_json(&mut stream, 200, json!({}))?;
                    self.resolve_pending("question", choice);
                }
                ("POST", p) if p.contains("/form/") && p.ends_with("/reply") => {
                    respond_json(&mut stream, 200, json!({}))?;
                    self.resolve_pending("form", body["answer"].to_string());
                }
                ("GET", p) if p.starts_with("/session/") && self.scenario.starts_with("gone") => {
                    let gone = json!({"name": "NotFoundError"});
                    respond_json(&mut stream, 404, gone)?;
                }
                // An added account has a database of its own.
                ("GET", "/model" | "/api/model") if std::env::var_os("OPENCODE_DB").is_some() => {
                    let models = json!({"data": [
                        {"id": "opencode-account-model", "providerID": "openai", "enabled": true},
                        {"id": "free-model", "providerID": "opencode", "enabled": true}
                    ]});
                    respond_json(&mut stream, 200, models)?;
                }
                ("GET", "/session/active") if self.is_v2() => {
                    let active: serde_json::Map<_, _> = (self.active.lock().unwrap().iter())
                        .map(|id| (id.clone(), json!({"type": "running"})))
                        .collect();
                    respond_json(&mut stream, 200, json!({"data": active}))?;
                }
                ("GET", p) if self.is_v2() && p.contains("/message?") => {
                    let messages = self.messages.lock().unwrap().clone();
                    respond_json(&mut stream, 200, json!({"data": messages}))?;
                }
                ("GET", p) if self.is_v2() && p.ends_with("/permission") => {
                    let asks = self.asks.lock().unwrap().clone();
                    respond_json(&mut stream, 200, json!({"data": asks}))?;
                }
                ("GET", "/event") => {
                    let (tx, rx) = channel::<Value>();
                    // What a real server sends a new subscriber first, then
                    // that its model catalog has loaded (this one's is empty
                    // and loaded at start). The catalog probe waits on that
                    // second event before it reads the list.
                    let _ = tx.send(json!({"type": "server.connected", "data": {}}));
                    let _ = tx.send(json!({"type": "model.updated", "data": {}}));
                    {
                        let mut fault = self.event_stream.lock().unwrap();
                        if !matches!(*fault, EventStreamFault::Drop) {
                            self.subscribers.lock().unwrap().push(tx);
                            if let EventStreamFault::Reconnect { session, text } =
                                std::mem::replace(&mut *fault, EventStreamFault::None)
                            {
                                self.finish(&session, &text, true);
                            }
                        } else {
                            drop(tx);
                        }
                    }
                    stream_sse(stream, rx);
                    return Ok(());
                }
                (m, p) => {
                    eprintln!("fixture-opencode: {m} {p} not handled");
                    respond_json(&mut stream, 200, json!({}))?;
                }
            }
        }
    }

    fn run_turn(&self, session: &str, text: &str) {
        self.broadcast(json!({
            "id": evt(), "type": "session.next.text.delta",
            "properties": {"sessionID": session, "delta": "work"}
        }));
        match self.scenario.as_str() {
            "retry-v2" => {
                self.broadcast(json!({
                    "id": evt(), "type": "session.step.failed",
                    "data": {"sessionID": session, "error": {"message": "ECONNRESET"}}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.text.ended",
                    "properties": {"sessionID": session, "text": "Recovered after retry"}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.execution.succeeded",
                    "data": {"sessionID": session}
                }));
            }
            "images-v2" => self.broadcast(json!({
                "id": evt(), "type": "session.execution.succeeded",
                "data": {"sessionID": session}
            })),
            "subagent" | "subagent-lost" => {
                let child = "ses_child_1";
                self.broadcast(json!({
                    "id": evt(), "type": "session.created",
                    "properties": {"info": {"id": child, "parentID": session}}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "permission.v2.asked",
                    "properties": {
                        "id": "per_child_1", "sessionID": child,
                        "action": "bash", "resources": ["echo child"]
                    }
                }));
                self.finish(session, text, true);
                if self.scenario == "subagent-lost" {
                    return;
                }
                if let Some(choice) = self.wait_for_reply("permission") {
                    self.broadcast(json!({
                        "id": evt(), "type": "permission.replied",
                        "properties": {"sessionID": child, "requestID": "per_child_1", "reply": choice}
                    }));
                }
            }
            "subagent-form" if text.starts_with("hand it on") => {
                let child = "ses_child_1";
                self.broadcast(json!({
                    "id": evt(), "type": "session.created",
                    "properties": {"info": {"id": child, "parentID": session}}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "form.created",
                    "data": {"form": {"id": "form_child", "sessionID": child, "title": "Pick", "fields": [
                        {"key": "db", "type": "string", "title": "Which?", "required": true,
                            "options": [{"value": "a", "label": "A"}]}
                    ]}}
                }));
                // Its own turn is over, or goes on until the next message.
                if text == "hand it on" {
                    self.finish(session, text, true);
                }
            }
            "ask" => {
                self.broadcast(json!({
                    "id": evt(), "type": "permission.v2.asked",
                    "properties": {
                        "id": "per_fixture_1", "sessionID": session,
                        "action": "bash", "resources": ["echo fixture"]
                    }
                }));
                let choice = self
                    .wait_for_reply("permission")
                    .unwrap_or_else(|| "reject".into());
                if choice == "interrupted" {
                    // The abort broadcast already ended the turn.
                    return;
                }
                let allowed = choice == "once" || choice == "always";
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.tool.called",
                    "properties": {"sessionID": session, "callID": "call_1", "tool": "bash", "input": {"command": "echo fixture"}}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": if allowed { "session.next.tool.success" } else { "session.next.tool.failed" },
                    "properties": {"sessionID": session, "callID": "call_1", "tool": "bash",
                        "result": if allowed { "fixture output" } else { "user rejected" }}
                }));
                self.finish(session, text, allowed);
            }
            "question" => {
                self.broadcast(json!({
                    "id": evt(), "type": "question.v2.asked",
                    "properties": {
                        "id": "que_fixture_1", "sessionID": session,
                        "questions": [{"question": "Which database?", "header": "Database",
                            "options": [{"label": "Postgres"}, {"label": "SQLite"}]}]
                    }
                }));
                let answer = self.wait_for_reply("question").unwrap_or_default();
                if answer == "interrupted" {
                    return;
                }
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.text.ended",
                    "properties": {"sessionID": session, "text": format!("done: {text} → {answer}")}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.step.ended",
                    "properties": {"sessionID": session, "finish": "stop"}
                }));
            }
            "question-form" if text == "ask about the deployment" => {
                let (tx, rx) = channel::<String>();
                *self.pending.lock().unwrap() = Some(("form".into(), tx));
                self.broadcast(json!({
                    "id": evt(), "type": "form.created",
                    "data": {"form": {"id": "form_fixture", "sessionID": session, "title": "Questions", "fields": [
                        {"key": "hosting", "type": "string", "title": "Where should this run?", "required": true,
                            "options": [{"value": "managed", "label": "Managed hosting"}]},
                        {"key": "features", "type": "multiselect", "title": "What should it include?", "required": true,
                            "options": [{"value": "backup", "label": "Daily backups"}, {"value": "export", "label": "Export"}]}
                    ]}}
                }));
                let answer = rx
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .unwrap_or_default();
                if answer == "interrupted" {
                    return;
                }
                self.finish(session, &answer, true);
            }
            "question-form" | "subagent-form" => self.finish(session, text, true),
            // A provider failure: step.failed ends the turn on its own -
            // no step.ended follows (the real CLI's shape, observed live).
            "fail" => {
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.step.failed",
                    "properties": {"sessionID": session,
                        "error": {"type": "unknown", "message": "Provider request failed with HTTP 403"}}
                }));
            }
            "stats-v2" => {
                self.broadcast(json!({
                    "id": evt(), "type": "session.text.ended",
                    "data": {"sessionID": session, "text": format!("done: {text}")}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.step.ended",
                    "data": {
                        "sessionID": session,
                        "finish": "stop",
                        "tokens": {
                            "input": 900,
                            "output": 120,
                            "reasoning": 40,
                            "cache": {"read": 300, "write": 50}
                        },
                        "contextWindow": 128000,
                        "cost": 0.025
                    }
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.execution.succeeded",
                    "data": {"sessionID": session}
                }));
            }
            "ask-v2" => {
                self.broadcast(json!({
                    "id": evt(), "type": "permission.asked",
                    "data": {
                        "id": "per_v2_1", "sessionID": session,
                        "action": "bash", "resources": ["echo v2"]
                    }
                }));
                let choice = self
                    .wait_for_reply("permission")
                    .unwrap_or_else(|| "reject".into());
                if choice == "interrupted" {
                    return;
                }
                let allowed = choice == "once" || choice == "always";
                self.broadcast(json!({
                    "id": evt(), "type": "session.text.ended",
                    "data": {"sessionID": session, "text": format!("v2:{choice}:{text}")}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.step.ended",
                    "data": {"sessionID": session, "finish": if allowed { "stop" } else { "error" }}
                }));
                self.broadcast(json!({
                    "id": evt(),
                    "type": if allowed { "session.execution.succeeded" } else { "session.execution.failed" },
                    "data": {"sessionID": session}
                }));
            }
            "waits-v2" => {
                for attempt in 1..4 {
                    self.broadcast(json!({
                        "id": evt(), "type": "session.retry.scheduled",
                        "data": {"sessionID": session, "assistantMessageID": "msg_1",
                            "attempt": attempt, "at": now_ms() + 2000,
                            "error": {"type": "rate", "message": format!("Rate limited, try {attempt}")}}
                    }));
                }
                self.broadcast(json!({
                    "id": evt(), "type": "session.execution.succeeded",
                    "data": {"sessionID": session}
                }));
            }
            "limit-v2" | "limit-stays-v2" => {
                crate::record("fixture-prompts", text);
                self.set_active(session, true);
                if self.scenario == "limit-v2" && text.contains("continue") {
                    self.broadcast(json!({
                        "id": evt(), "type": "session.text.ended",
                        "data": {"sessionID": session, "assistantMessageID": "msg_a",
                            "text": "Going on."}
                    }));
                    self.end_run(session, "succeeded");
                    return;
                }
                // Until it is stopped.
                self.broadcast(json!({
                    "id": evt(), "type": "session.retry.scheduled",
                    "data": {"sessionID": session, "assistantMessageID": "msg_1",
                        "attempt": 1, "at": now_ms() + 3_600_000,
                        "error": {"type": "rate", "message": "OpenCode Go weekly usage limit reached."}}
                }));
            }
            "background-v2" => {
                self.set_active(session, true);
                self.broadcast(json!({
                    "id": evt(), "type": "session.created",
                    "data": {"sessionID": CHILD, "parentID": session}
                }));
                self.set_active(CHILD, true);
                self.broadcast(json!({
                    "id": evt(), "type": "session.tool.success",
                    "data": {"sessionID": session, "assistantMessageID": "msg_a", "id": "call_1",
                        "content": [{"type": "text", "text": "It works in the background."}],
                        "metadata": {"sessionID": CHILD, "status": "running"}}
                }));
                self.end_run(session, "succeeded");
                if text == "wait for it" {
                    // Until it is stopped.
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1500));
                self.end_run(CHILD, "succeeded");
                self.report(session);
                std::thread::sleep(std::time::Duration::from_millis(600));
                self.broadcast(json!({
                    "id": evt(), "type": "session.text.ended",
                    "data": {"sessionID": session, "assistantMessageID": "msg_b",
                        "text": "The subagent is done."}
                }));
                self.end_run(session, "succeeded");
            }
            "missed-v2" | "missed-ask-v2" => {
                let said = |ordinal: u64, text: &str| {
                    json!({"id": evt(), "type": "session.text.ended", "data": {"sessionID": session,
                        "assistantMessageID": "msg_a", "ordinal": ordinal, "text": text}})
                };
                self.broadcast(said(0, "Looking."));
                std::thread::sleep(std::time::Duration::from_millis(300));
                let created = now_ms();
                if self.scenario == "missed-ask-v2" {
                    *self.asks.lock().unwrap() = vec![json!({"id": "per_missed",
                        "sessionID": session, "action": "bash", "resources": ["echo missed"]})];
                    self.close_streams();
                    let choice = self.wait_for_reply("permission").unwrap_or_default();
                    self.asks.lock().unwrap().clear();
                    self.broadcast(said(1, &format!("{choice}: {text}")));
                    self.broadcast(json!({
                        "id": evt(), "type": "session.execution.succeeded",
                        "data": {"sessionID": session}
                    }));
                    return;
                }
                *self.messages.lock().unwrap() = vec![
                    json!({"id": "msg_i", "type": "idle", "outcome": "succeeded",
                        "time": {"created": created}}),
                    json!({"id": "msg_a", "type": "assistant", "finish": "stop",
                    "time": {"created": created, "completed": created},
                    "content": [
                        {"type": "text", "text": "Looking."},
                        {"type": "tool", "id": "call_1", "name": "bash", "state": {
                            "status": "completed", "input": {"command": "ls"},
                            "content": [{"type": "text", "text": "a.txt"}]}},
                        {"type": "text", "text": format!("done: {text}")}
                    ]}),
                ];
                self.close_streams();
            }
            "drop" | "reconnect-once" => {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let mut fault = self.event_stream.lock().unwrap();
                *fault = if self.scenario == "reconnect-once" {
                    EventStreamFault::Reconnect {
                        session: session.to_owned(),
                        text: text.to_owned(),
                    }
                } else {
                    EventStreamFault::Drop
                };
                self.close_streams();
            }
            _ => {
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.text.ended",
                    "properties": {"sessionID": session, "text": format!("done: {text}")}
                }));
                self.broadcast(json!({
                    "id": evt(), "type": "session.next.step.ended",
                    "properties": {"sessionID": session, "finish": "stop"}
                }));
            }
        }
    }

    fn set_active(&self, session: &str, active: bool) {
        let mut sessions = self.active.lock().unwrap();
        sessions.retain(|id| id != session);
        if active {
            sessions.push(session.to_string());
        }
    }

    fn end_run(&self, session: &str, how: &str) {
        self.set_active(session, false);
        self.broadcast(json!({
            "id": evt(), "type": format!("session.execution.{how}"),
            "data": {"sessionID": session}
        }));
    }

    /// The subagent's report goes in and starts the agent again.
    fn report(&self, session: &str) {
        self.set_active(session, true);
        self.broadcast(json!({
            "id": evt(), "type": "session.inbox.enqueued",
            "data": {"sessionID": session, "item": {"type": "synthetic", "payload":
                {"metadata": {"source": "subagent", "childID": CHILD}}}}
        }));
        self.broadcast(json!({
            "id": evt(), "type": "session.execution.started", "data": {"sessionID": session}
        }));
    }

    /// Only a session at work can be stopped. A stopped subagent reports too.
    fn stop_run(&self, session: &str) {
        if !self.active.lock().unwrap().iter().any(|id| id == session) {
            return;
        }
        self.end_run(session, "interrupted");
        if session == CHILD {
            self.report("ses_fixture_1");
        }
    }

    fn finish(&self, session: &str, text: &str, allowed: bool) {
        let note = if allowed {
            format!("done: {text}")
        } else {
            format!("rejected: {text}")
        };
        if self.scenario == "question-form" {
            self.broadcast(json!({
                "id": evt(), "type": "session.text.ended",
                "data": {"sessionID": session, "text": note}
            }));
            self.broadcast(json!({
                "id": evt(), "type": "session.execution.succeeded",
                "data": {"sessionID": session}
            }));
            return;
        }
        self.broadcast(json!({
            "id": evt(), "type": "session.next.text.ended",
            "properties": {"sessionID": session, "text": note}
        }));
        self.broadcast(json!({
            "id": evt(), "type": "session.next.step.ended",
            "properties": {"sessionID": session, "finish": if allowed { "stop" } else { "error" }}
        }));
    }

    fn wait_for_reply(&self, kind: &str) -> Option<String> {
        let (tx, rx) = channel::<String>();
        *self.pending.lock().unwrap() = Some((kind.to_string(), tx));
        // The reply POST resolves the matching kind; 30s is plenty for a
        // test and never hangs forever.
        match rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(answer) => Some(answer),
            Err(_) => {
                *self.pending.lock().unwrap() = None;
                None
            }
        }
    }

    fn resolve_pending(&self, kind: &str, choice: String) {
        if let Some((pending_kind, _)) = self.pending.lock().unwrap().as_ref() {
            if pending_kind != kind {
                return;
            }
        }
        if let Some((_, tx)) = self.pending.lock().unwrap().take() {
            let _ = tx.send(choice);
        }
    }

    /// Close every subscriber stream cleanly: the dropped senders end
    /// their writer loops, the sockets close, and the client sees a
    /// real EOF on the event stream (the fixture's `drop` knob).
    fn close_streams(&self) {
        self.subscribers.lock().unwrap().clear();
    }

    fn broadcast(&self, event: Value) {
        let mut subscribers = self.subscribers.lock().unwrap();
        subscribers.retain(|tx| tx.send(event.clone()).is_ok());
    }
}

const CHILD: &str = "ses_child_1";

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

fn evt() -> String {
    format!("evt_{}", std::process::id())
}

fn is_v2_scenario(scenario: &str) -> bool {
    matches!(
        scenario,
        "images-v2"
            | "stats-v2"
            | "ask-v2"
            | "retry-v2"
            | "question-form"
            | "waits-v2"
            | "missed-v2"
            | "missed-ask-v2"
            | "background-v2"
            | "limit-v2"
            | "limit-stays-v2"
    )
}

fn session_of(path: &str) -> String {
    path.trim_start_matches("/api")
        .trim_start_matches("/session/")
        .split('/')
        .next()
        .unwrap_or("ses_fixture_1")
        .to_string()
}

/// Read one HTTP request: (method, path, body). Enforces the fixture's
/// basic auth against the password the driver generated.
fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<(String, String, Value)>> {
    let mut reader = std::io::BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(None);
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    let mut authorized = false;
    let expected = format!(
        "Basic {}",
        b64(format!("opencode:{}", env_password()).as_bytes())
    );
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            break;
        }
        let line = header.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(len) = line
            .to_ascii_lowercase()
            .strip_prefix("content-length:")
            .and_then(|v| v.trim().parse().ok())
        {
            content_length = len;
        }
        if let Some(auth) = line.strip_prefix("Authorization:") {
            authorized = auth.trim() == expected;
        }
    }
    if !authorized {
        respond(stream, 401, "")?;
        return Ok(Some((method, path, Value::Null)));
    }
    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body_bytes)?;
    }
    let body = serde_json::from_slice::<Value>(&body_bytes).unwrap_or(Value::Null);
    Ok(Some((method, path, body)))
}

fn env_password() -> String {
    std::env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_else(|_| "fixture".into())
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn respond_json(stream: &mut TcpStream, status: u16, body: Value) -> std::io::Result<()> {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn stream_sse(mut stream: TcpStream, rx: Receiver<Value>) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.flush();
    while let Ok(event) = rx.recv() {
        if write!(stream, "data: {event}\n\n").is_err() {
            return;
        }
        if stream.flush().is_err() {
            return;
        }
    }
}

fn b64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
