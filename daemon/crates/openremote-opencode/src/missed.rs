//! What happened while nobody listened.
//!
//! OpenCode's event stream starts at the moment it is opened. A connection
//! that breaks loses whatever happens until the next one: an answer, the end
//! of the turn, a request for permission. The chat then waits for ever. So
//! every new connection starts by reading the session itself, and telling
//! what no event has told.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use openremote_harness::DriverEvent;
use serde_json::{Value, json};

use crate::listen::Wire;
use crate::reader::EventReader;

/// What the open turn has shown so far, so that nothing shows twice: an event
/// can be in the session that was read back and still arrive by itself.
#[derive(Default)]
pub(crate) struct Told {
    turn: u64,
    told: HashMap<String, usize>,
    /// Told from the session, with the event perhaps still to come.
    read_back: HashMap<String, usize>,
    /// The chat's own requests that wait for an answer.
    open: HashSet<String>,
}

impl Told {
    fn at(&mut self, turn: u64) {
        if self.turn != turn {
            *self = Self {
                turn,
                ..Self::default()
            };
        }
    }

    /// Note an event that arrived. False when it was told already.
    pub(crate) fn heard(&mut self, turn: u64, kind: &str, properties: &Value) -> bool {
        self.at(turn);
        if let Some(id) = closed(kind, properties) {
            self.open.remove(id);
        }
        let Some(key) = key(kind, properties) else {
            return true;
        };
        if let Some(count) = self.read_back.get_mut(&key).filter(|count| **count > 0) {
            *count -= 1;
            return false;
        }
        if let Some(id) = key.strip_prefix("ask:") {
            self.open.insert(id.to_string());
        }
        *self.told.entry(key).or_default() += 1;
        true
    }
}

/// What makes an event the same as something in the session. `None` for one
/// that cannot be told apart, or need not be.
fn key(kind: &str, properties: &Value) -> Option<String> {
    let text = |name: &str| properties.get(name).and_then(Value::as_str);
    match kind {
        "session.text.ended" => Some(format!(
            "text:{}:{}",
            text("assistantMessageID")?,
            text("text")?
        )),
        "session.tool.called" => {
            text("assistantMessageID")?;
            Some(format!("call:{}", text("id")?))
        }
        "session.tool.success" | "session.tool.failed" => {
            text("assistantMessageID")?;
            Some(format!("done:{}", text("id")?))
        }
        "permission.asked" => Some(format!("ask:{}", text("id")?)),
        "form.created" => {
            let id = properties.pointer("/form/id").and_then(Value::as_str)?;
            Some(format!("ask:{id}"))
        }
        _ => None,
    }
}

fn closed<'a>(kind: &str, properties: &'a Value) -> Option<&'a str> {
    let name = match kind {
        "permission.replied" => "requestID",
        "form.replied" | "form.cancelled" => "id",
        _ => return None,
    };
    properties.get(name).and_then(Value::as_str)
}

fn list(answer: &Value) -> Option<&Vec<Value>> {
    answer.get("data").and_then(Value::as_array)
}

fn word<'a>(value: &'a Value, path: &str) -> Option<&'a str> {
    value.pointer(path).and_then(Value::as_str)
}

impl EventReader {
    /// Tell what happened since the last connection. OpenCode 1 lists its
    /// messages in another shape and is left alone.
    pub(crate) async fn catch_up(&mut self) -> Vec<DriverEvent> {
        if self.wire != Wire::V2 {
            return Vec::new();
        }
        let mut events = Vec::new();
        if self.turn_open.load(Ordering::SeqCst) {
            events.extend(self.missed_in_the_turn().await);
        }
        events.extend(self.missed_requests().await);
        events
    }

    pub(crate) async fn asked(&self, path: &str) -> Option<Value> {
        match self.client.get(&self.wire.path(path)).await {
            Ok(answer) => Some(answer),
            Err(e) => {
                eprintln!("opencode: could not read {path} back: {e}");
                None
            }
        }
    }

    async fn missed_in_the_turn(&mut self) -> Vec<DriverEvent> {
        let own = self.session_id.clone();
        let (turn, started) = {
            let usage = self.usage.lock().expect("turn usage");
            (usage.turns, usage.started)
        };
        let path = format!("/session/{own}/message?limit=100&order=desc");
        let Some(answer) = self.asked(&path).await else {
            // A turn that only waits for subagents can still be over, and
            // nothing else would look again.
            return self.check_background().await.into_iter().collect();
        };
        // The turn's own, oldest first. The clock is this machine's.
        let messages: Vec<&Value> = list(&answer)
            .into_iter()
            .flatten()
            .take_while(|message| {
                message
                    .pointer("/time/created")
                    .and_then(Value::as_f64)
                    .is_some_and(|created| created >= started as f64)
            })
            .collect();
        let end = self.how_it_ended(&own, &messages).await;
        let mut found: Vec<(&str, Value)> = Vec::new();
        for message in messages.iter().rev() {
            if word(message, "/type") == Some("assistant") {
                found.extend(steps_of(&own, message));
            }
        }
        found.extend(end);

        self.told.at(turn);
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut events = Vec::new();
        for (kind, data) in found {
            if let Some(key) = key(kind, &data) {
                let nth = seen.entry(key.clone()).or_default();
                *nth += 1;
                if self.told.told.get(&key).is_some_and(|told| told >= nth) {
                    continue;
                }
                *self.told.told.entry(key.clone()).or_default() += 1;
                *self.told.read_back.entry(key).or_default() += 1;
            }
            self.note_background(kind, &data).await;
            events.extend(self.own(json!({"type": kind, "data": data})));
        }
        events.extend(self.check_background().await);
        events
    }

    /// The end of the turn as an event, when it is over. A session at work
    /// goes on, whatever its last message is.
    async fn how_it_ended(&self, own: &str, messages: &[&Value]) -> Option<(&'static str, Value)> {
        let last = messages.first()?;
        let outcome = match word(last, "/type")? {
            "idle" => word(last, "/outcome")?,
            // Before OpenCode wrote down that it went idle.
            "assistant" => match word(last, "/finish")? {
                "tool-calls" => return None,
                "stop" => "succeeded",
                _ => "failed",
            },
            _ => return None,
        };
        let active = self.asked("/session/active").await?;
        if active.get("data")?.as_object()?.contains_key(own) {
            return None;
        }
        let kind = match outcome {
            "succeeded" => "session.execution.succeeded",
            "interrupted" => "session.execution.interrupted",
            _ => "session.execution.failed",
        };
        let mut data = json!({"sessionID": own});
        if let Some(error) = last.get("error") {
            data["error"] = error.clone();
        }
        Some((kind, data))
    }

    /// Requests that came or went meanwhile, the subagents' too.
    async fn missed_requests(&mut self) -> Vec<DriverEvent> {
        let own = self.session_id.clone();
        let turn = self.usage.lock().expect("turn usage").turns;
        self.told.at(turn);
        let mut waiting: Vec<(&str, Value)> = Vec::new();
        let mut own_waiting = Some(HashSet::new());
        for (kind, name) in [("permission.asked", "permission"), ("form.created", "form")] {
            let answer = self.asked(&format!("/session/{own}/{name}")).await;
            match answer.as_ref().and_then(list) {
                Some(asks) => {
                    if let Some(ids) = &mut own_waiting {
                        ids.extend(asks.iter().filter_map(|a| word(a, "/id").map(String::from)));
                    }
                    waiting.extend(asks.iter().map(|ask| (kind, ask.clone())));
                }
                None => own_waiting = None,
            }
            let everywhere = match name {
                "permission" => "/permission/request",
                _ => "/form",
            };
            let answer = self.asked(everywhere).await;
            let asks = answer.as_ref().and_then(list).into_iter().flatten();
            waiting.extend(
                asks.filter(|ask| word(ask, "/sessionID") != Some(&own))
                    .map(|ask| (kind, ask.clone())),
            );
        }
        let mut events = Vec::new();
        // Answered or dropped while nobody listened.
        if let Some(waits) = own_waiting {
            let gone: Vec<String> = self.told.open.difference(&waits).cloned().collect();
            for harness_ref in gone {
                self.told.open.remove(&harness_ref);
                events.push(DriverEvent::DecisionClosed { harness_ref });
            }
        }
        for (kind, ask) in waiting {
            let (Some(id), Some(session)) = (word(&ask, "/id"), word(&ask, "/sessionID")) else {
                continue;
            };
            let (id, session) = (id.to_string(), session.to_string());
            let data = match kind {
                "form.created" => json!({"form": ask}),
                _ => ask,
            };
            let event = json!({"type": kind, "data": data});
            if session != own {
                let known = |reader: &Self| {
                    let open = reader.subagents.get(&session);
                    open.is_some_and(|open| open.contains(&id))
                };
                if !known(self) {
                    events.extend(self.read_other(kind, &session, &event).await);
                }
            } else if self.told.open.insert(id.clone()) {
                let key = format!("ask:{id}");
                *self.told.told.entry(key.clone()).or_default() += 1;
                *self.told.read_back.entry(key).or_default() += 1;
                events.extend(self.own(event));
            }
        }
        events
    }
}

/// One message of the agent as the events that would have told it. Its last
/// part can still be growing, and is left to the stream then.
fn steps_of(own: &str, message: &Value) -> Vec<(&'static str, Value)> {
    let mut found = Vec::new();
    let Some(id) = word(message, "/id") else {
        return found;
    };
    let finish = word(message, "/finish");
    let over = finish.is_some() || message.pointer("/time/completed").is_some();
    let parts = message.get("content").and_then(Value::as_array);
    let parts = parts.map(Vec::as_slice).unwrap_or_default();
    for (at, part) in parts.iter().enumerate() {
        match word(part, "/type") {
            Some("text") if over || at + 1 < parts.len() => {
                let text = word(part, "/text").unwrap_or_default();
                if !text.is_empty() {
                    found.push((
                        "session.text.ended",
                        json!({"sessionID": own, "assistantMessageID": id, "text": text}),
                    ));
                }
            }
            Some("tool") => {
                let status = word(part, "/state/status").unwrap_or("streaming");
                if status == "streaming" {
                    continue;
                }
                let mut data = json!({"sessionID": own, "assistantMessageID": id,
                    "id": part["id"], "name": part["name"], "input": part["state"]["input"]});
                found.push(("session.tool.called", data.clone()));
                if let Some(content) = part.pointer("/state/content") {
                    data["content"] = content.clone();
                }
                if let Some(metadata) = part.pointer("/state/metadata") {
                    data["metadata"] = metadata.clone();
                }
                match status {
                    "completed" => found.push(("session.tool.success", data)),
                    "error" => {
                        data["error"] = part["state"]["error"].clone();
                        found.push(("session.tool.failed", data));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let (Some(finish), Some(tokens)) = (finish, message.get("tokens")) {
        found.push((
            "session.step.ended",
            json!({"sessionID": own, "assistantMessageID": id, "finish": finish,
                "tokens": tokens, "cost": message["cost"]}),
        ));
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    use openremote_core::TurnOutcome;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::http::HttpClient;

    pub(crate) type Answers = Arc<Mutex<HashMap<String, Value>>>;

    /// A server that answers each path with what `answers` holds for it, and
    /// 404 for the rest. The query is left out.
    pub(crate) async fn served() -> (EventReader, Answers) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let answers = Answers::default();
        let known = Arc::clone(&answers);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = [0u8; 1024];
                let read = stream.read(&mut head).await.unwrap();
                let head = String::from_utf8_lossy(&head[..read]).into_owned();
                let path = head.split([' ', '?']).nth(1).unwrap().to_string();
                let body = known.lock().unwrap().get(&path).cloned();
                let status = if body.is_some() { "200 OK" } else { "404 No" };
                let body = body.unwrap_or_else(|| json!({})).to_string();
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        let reader = EventReader::new(
            Wire::V2,
            "ses_1".into(),
            HttpClient::new(port, "pw"),
            Arc::new(AtomicBool::new(true)),
            Arc::default(),
        );
        reader.usage.lock().unwrap().next_turn();
        (reader, answers)
    }

    pub(crate) fn answer(answers: &Answers, path: &str, data: Value) {
        let mut answers = answers.lock().unwrap();
        answers.insert(format!("/api{path}"), json!({"data": data}));
    }

    pub(crate) fn event(kind: &str, data: Value) -> Value {
        json!({"type": kind, "data": data})
    }

    fn said(message: &str, text: &str) -> Value {
        event(
            "session.text.ended",
            json!({"sessionID": "ses_1", "assistantMessageID": message, "text": text}),
        )
    }

    fn message(id: &str, finish: Option<&str>, content: Value) -> Value {
        let now = openremote_core::now_ms() + 1;
        let mut message = json!({"id": id, "type": "assistant", "time": {"created": now},
            "content": content});
        if let Some(finish) = finish {
            message["finish"] = json!(finish);
        }
        message
    }

    pub(crate) async fn connect(reader: &mut EventReader) -> Vec<String> {
        let events = reader.read(event("server.connected", json!({}))).await;
        events.iter().map(short).collect()
    }

    pub(crate) fn short(event: &DriverEvent) -> String {
        match event {
            DriverEvent::ApprovalRequested { approval } => format!("asks {}", approval.harness_ref),
            DriverEvent::DecisionClosed { harness_ref } => format!("closed {harness_ref}"),
            DriverEvent::TurnCompleted { coarse, .. } => format!("{coarse:?}"),
            DriverEvent::ToolResult { text, .. } => format!("result {text}"),
            DriverEvent::AssistantText { text } => text.clone(),
            DriverEvent::ToolStarted { input, .. } => format!("runs {}", input["command"]),
            other => format!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn only_what_no_event_told_is_read_back_and_nothing_shows_twice() {
        let (mut reader, answers) = served().await;
        assert_eq!(reader.read(said("m1", "one")).await.len(), 1);
        let steps = json!([
            {"type": "text", "text": "one"},
            {"type": "tool", "id": "c1", "name": "shell", "state": {"status": "completed",
                "input": {"command": "ls"}, "content": [{"type": "text", "text": "a.txt"}]}},
            {"type": "text", "text": "two"},
        ]);
        answer(
            &answers,
            "/session/ses_1/message",
            json!([message("m1", Some("stop"), steps)]),
        );
        // At work still: its last message does not end the turn.
        answer(
            &answers,
            "/session/active",
            json!({"ses_1": {"type": "running"}}),
        );
        assert_eq!(
            connect(&mut reader).await,
            [r#"runs "ls""#, "result a.txt", "two"]
        );
        // The event of a text that was read back comes after all.
        assert!(reader.read(said("m1", "two")).await.is_empty());
        assert!(connect(&mut reader).await.is_empty());
        answer(&answers, "/session/active", json!({}));
        assert_eq!(connect(&mut reader).await, ["Completed"]);
        assert!(connect(&mut reader).await.is_empty());
    }

    #[tokio::test]
    async fn a_turn_ends_as_opencode_wrote_it_down() {
        for (outcome, coarse) in [
            ("succeeded", TurnOutcome::Completed),
            ("failed", TurnOutcome::Failed),
            ("interrupted", TurnOutcome::Interrupted),
        ] {
            let (mut reader, answers) = served().await;
            let now = openremote_core::now_ms() + 1;
            let mut idle = json!({"id": "i1", "type": "idle", "outcome": outcome,
                "time": {"created": now}});
            if outcome == "failed" {
                idle["error"] = json!({"type": "provider", "message": "no credit"});
            }
            answer(&answers, "/session/ses_1/message", json!([idle]));
            // Without word of what is at work, nothing is concluded.
            assert!(connect(&mut reader).await.is_empty());
            answer(&answers, "/session/active", json!({}));
            assert_eq!(connect(&mut reader).await, [format!("{coarse:?}")]);
        }
    }

    #[tokio::test]
    async fn the_turn_before_and_a_step_in_progress_end_nothing() {
        let (mut reader, answers) = served().await;
        answer(&answers, "/session/active", json!({}));
        let before = json!({"id": "i0", "type": "idle", "outcome": "succeeded",
            "time": {"created": 5}});
        answer(&answers, "/session/ses_1/message", json!([before]));
        assert!(connect(&mut reader).await.is_empty());
        let growing = json!([{"type": "text", "text": "one"}]);
        answer(
            &answers,
            "/session/ses_1/message",
            json!([message("m1", None, growing), before]),
        );
        assert!(connect(&mut reader).await.is_empty());
        assert!(reader.turn_open.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn requests_that_came_and_went_meanwhile_are_told() {
        let (mut reader, answers) = served().await;
        let ask = |id: &str, session: &str| {
            json!({"id": id, "sessionID": session,
            "action": "shell", "resources": ["ls"]})
        };
        assert_eq!(
            reader
                .read(event("permission.asked", ask("p1", "ses_1")))
                .await
                .len(),
            1
        );
        // Nothing could be read: p1 may still wait.
        assert!(connect(&mut reader).await.is_empty());
        answer(
            &answers,
            "/session/ses_2",
            json!({"id": "ses_2", "parentID": "ses_1"}),
        );
        answer(&answers, "/session/ses_9", json!({"id": "ses_9"}));
        answer(
            &answers,
            "/session/ses_1/permission",
            json!([ask("p2", "ses_1")]),
        );
        answer(&answers, "/session/ses_1/form", json!([]));
        answer(
            &answers,
            "/permission/request",
            json!([ask("p2", "ses_1"), ask("p3", "ses_2"), ask("p4", "ses_9")]),
        );
        assert_eq!(
            connect(&mut reader).await,
            ["closed p1", "asks p2", "asks p3"]
        );
        assert!(connect(&mut reader).await.is_empty());
        for late in [ask("p2", "ses_1"), ask("p3", "ses_2")] {
            assert!(
                reader
                    .read(event("permission.asked", late))
                    .await
                    .is_empty()
            );
        }
    }
}
