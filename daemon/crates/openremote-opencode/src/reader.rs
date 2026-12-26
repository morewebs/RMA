//! Reads one chat's events off the OpenCode bus.
//!
//! The bus carries every session of the serve process: the chat's own and
//! those of the subagents it starts. The chat's own events become its turn.
//! From a subagent only what it asks the user comes through, because its turn
//! waits for the answer; its text, usage and turn end stay out.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use openremote_harness::DriverEvent;
use serde_json::Value;

use crate::background::{Background, is_end};
use crate::driver::{
    event_session, map_events, map_wire_events, payload, remember_tool, with_remembered_tool,
};
use crate::http::HttpClient;
use crate::listen::Wire;
use crate::missed::Told;
use crate::shells::Shells;

/// How far up a session's parents are followed. Subagents nest a few deep.
const MAX_DEPTH: usize = 16;

pub(crate) struct EventReader {
    pub(crate) wire: Wire,
    pub(crate) session_id: String,
    pub(crate) client: HttpClient,
    pub(crate) turn_open: Arc<AtomicBool>,
    pub(crate) usage: Arc<Mutex<TurnUsage>>,
    tool_names: Mutex<HashMap<String, String>>,
    /// The subagents' sessions, and what each still waits to be answered.
    pub(crate) subagents: HashMap<String, HashSet<String>>,
    pub(crate) told: Told,
    pub(crate) background: Arc<Mutex<Background>>,
    /// The chat's own commands that run.
    pub(crate) shells: Arc<Mutex<Shells>>,
}

impl EventReader {
    pub(crate) fn new(
        wire: Wire,
        session_id: String,
        client: HttpClient,
        turn_open: Arc<AtomicBool>,
        usage: Arc<Mutex<TurnUsage>>,
    ) -> Self {
        Self {
            wire,
            session_id,
            client,
            turn_open,
            usage,
            tool_names: Mutex::default(),
            subagents: HashMap::new(),
            told: Told::default(),
            background: Arc::default(),
            shells: Arc::default(),
        }
    }

    pub(crate) async fn read(&mut self, event: Value) -> Vec<DriverEvent> {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        // The first word on a new connection. What happened between two
        // connections is in no stream.
        if kind == "server.connected" {
            let mut events = self.missed_shells().await;
            events.extend(self.catch_up().await);
            return events;
        }
        let Some(properties) = payload(&event) else {
            return Vec::new();
        };
        if kind.starts_with("shell.") {
            return self.note_shells(&event, properties).into_iter().collect();
        }
        if kind == "session.created" {
            self.note_subagent(properties);
            return Vec::new();
        }
        let Some(session) = event_session(properties) else {
            return Vec::new();
        };
        if session != self.session_id {
            let session = session.to_string();
            let mut events = self.read_other(kind, &session, &event).await;
            events.extend(self.background_ended(kind, &session).await);
            return events;
        }
        let (turn, started) = {
            let usage = self.usage.lock().expect("turn usage");
            (usage.turns, usage.started)
        };
        // The end of a turn that was read back already, when the next one has
        // begun since.
        if kind.starts_with("session.execution.")
            && event
                .get("created")
                .and_then(Value::as_i64)
                .is_some_and(|created| created < started)
        {
            return Vec::new();
        }
        if !self.told.heard(turn, kind, properties) {
            return Vec::new();
        }
        if self.wire != Wire::V2 {
            return self.own(event);
        }
        self.note_background(kind, properties).await;
        let ends = is_end(kind);
        let mut events: Vec<DriverEvent> =
            self.note_shells(&event, properties).into_iter().collect();
        events.extend(self.own(event));
        if ends {
            events.extend(self.check_background().await);
        }
        events
    }

    /// An event of the chat's own session, as the driver tells it.
    pub(crate) fn own(&mut self, event: Value) -> Vec<DriverEvent> {
        remember_tool(&self.tool_names, &event);
        let event = with_remembered_tool(&self.tool_names, event);
        let mapped = map_wire_events(self.wire, &event, &self.session_id);
        let step = payload(&event).and_then(step_id);
        self.usage
            .lock()
            .expect("turn usage")
            .add(step, mapped)
            .into_iter()
            .filter_map(|ev| self.background.lock().expect("background").boundary(ev))
            .filter(|ev| {
                !matches!(ev, DriverEvent::TurnCompleted { .. })
                    || self.turn_open.swap(false, Ordering::SeqCst)
            })
            .collect()
    }

    /// An event of a session that is not the chat's own.
    pub(crate) async fn read_other(
        &mut self,
        kind: &str,
        session: &str,
        event: &Value,
    ) -> Vec<DriverEvent> {
        // Its execution is over, however it ended: OpenCode drops what was
        // still asked without a word.
        if kind.starts_with("session.execution.") && kind != "session.execution.started"
            || kind == "session.deleted"
        {
            return self
                .subagents
                .get_mut(session)
                .map(std::mem::take)
                .unwrap_or_default()
                .into_iter()
                .map(|harness_ref| DriverEvent::DecisionClosed { harness_ref })
                .collect();
        }
        let asks = matches!(
            kind,
            "permission.asked" | "permission.v2.asked" | "question.v2.asked" | "form.created"
        );
        if asks && !self.is_subagent(session).await {
            return Vec::new();
        }
        let Some(open) = self.subagents.get_mut(session) else {
            return Vec::new();
        };
        map_events(event, session)
            .into_iter()
            .filter_map(|mut ev| match &mut ev {
                DriverEvent::ApprovalRequested { approval } => {
                    // Read back already, and now told by its own event.
                    if !open.insert(approval.harness_ref.clone()) {
                        return None;
                    }
                    // It can still be waiting when the chat's own turn ends.
                    approval.request["openremote_from_subagent"] = Value::Bool(true);
                    Some(ev)
                }
                DriverEvent::DecisionClosed { harness_ref } => {
                    open.remove(harness_ref).then_some(ev)
                }
                // The chat waits for the subagent, and so for this.
                DriverEvent::Retrying { .. } => Some(ev),
                _ => None,
            })
            .collect()
    }

    /// A session started under the chat's own, or under one of its subagents.
    fn note_subagent(&mut self, properties: &Value) {
        let text = |at: [&str; 2]| {
            at.iter()
                .find_map(|path| properties.pointer(path))
                .and_then(Value::as_str)
        };
        let (Some(id), Some(parent)) = (
            text(["/sessionID", "/info/id"]),
            text(["/parentID", "/info/parentID"]),
        ) else {
            return;
        };
        if parent == self.session_id || self.subagents.contains_key(parent) {
            self.subagents.entry(id.to_string()).or_default();
        }
    }

    /// Whether a session works for this chat. One whose start was not heard
    /// (an agent can go on with a subagent of before a restart, and events
    /// are missed while the stream is redialled) is asked for its parents.
    pub(crate) async fn is_subagent(&mut self, session: &str) -> bool {
        let mut line = Vec::new();
        let mut at = session.to_string();
        while at != self.session_id && !self.subagents.contains_key(&at) {
            if line.len() == MAX_DEPTH {
                return false;
            }
            let path = self.wire.path(&format!("/session/{at}"));
            let info = match self.client.get(&path).await {
                Ok(info) => info,
                Err(e) => {
                    eprintln!("opencode did not say whose session {at} is: {e}");
                    return false;
                }
            };
            let parent = info
                .pointer("/data/parentID")
                .or_else(|| info.get("parentID"))
                .and_then(Value::as_str);
            let Some(parent) = parent else {
                return false;
            };
            line.push(std::mem::replace(&mut at, parent.to_string()));
        }
        for id in line {
            self.subagents.entry(id).or_default();
        }
        true
    }
}

/// Which model step a usage report belongs to: OpenCode's id for the
/// assistant message the step wrote.
fn step_id(properties: &Value) -> Option<String> {
    ["/assistantMessageID", "/info/id", "/part/messageID"]
        .iter()
        .find_map(|path| properties.pointer(path))
        .and_then(Value::as_str)
        .map(String::from)
}

/// What the open turn has cost so far. OpenCode reports each model step by
/// itself, and may repeat one, while a turn's cost and thinking are told as
/// the whole turn's, each report taking the place of the last.
#[derive(Default)]
pub(crate) struct TurnUsage {
    /// Each step's thinking tokens and cost, by its id when it has one.
    steps: Vec<(Option<String>, Spent)>,
    /// The steps of the turn before, which can still be repeated late.
    settled: HashSet<String>,
    /// When the turn began, and how many there were.
    pub(crate) started: i64,
    pub(crate) turns: u64,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Spent {
    thinking: u64,
    cost_usd: f64,
}

impl TurnUsage {
    /// The next report starts a new turn.
    pub(crate) fn next_turn(&mut self) {
        self.settled = std::mem::take(&mut self.steps)
            .into_iter()
            .filter_map(|(id, _)| id)
            .collect();
        self.started = openremote_core::now_ms();
        self.turns += 1;
    }

    fn total(&self) -> Spent {
        self.steps
            .iter()
            .fold(Spent::default(), |sum, (_, step)| Spent {
                thinking: sum.thinking.saturating_add(step.thinking),
                cost_usd: sum.cost_usd + step.cost_usd,
            })
    }

    /// Put the turn's sums in the place of one step's own figures.
    fn add(&mut self, step: Option<String>, mut events: Vec<DriverEvent>) -> Vec<DriverEvent> {
        let mut spent = Spent::default();
        for event in &events {
            match event {
                DriverEvent::ThinkingTokens { tokens } => spent.thinking = *tokens,
                DriverEvent::TurnCost { cost_usd } => spent.cost_usd = *cost_usd,
                _ => {}
            }
        }
        if spent == Spent::default() {
            return events;
        }
        if step.as_ref().is_some_and(|id| self.settled.contains(id)) {
            events.retain(|event| {
                !matches!(
                    event,
                    DriverEvent::ThinkingTokens { .. } | DriverEvent::TurnCost { .. }
                )
            });
            return events;
        }
        // Two events can tell of one step, and only one of them name it. The
        // same figures without a name on one side are the same step.
        let known = self
            .steps
            .iter()
            .position(|(id, _)| step.is_some() && *id == step)
            .or_else(|| {
                self.steps
                    .iter()
                    .position(|(id, counted)| (step.is_none() || id.is_none()) && *counted == spent)
            });
        match known.map(|at| &mut self.steps[at]) {
            // A later report of a step can leave out what an earlier one had.
            Some((id, counted)) => {
                *id = id.take().or(step);
                counted.thinking = counted.thinking.max(spent.thinking);
                counted.cost_usd = counted.cost_usd.max(spent.cost_usd);
            }
            None => self.steps.push((step, spent)),
        }
        let total = self.total();
        for event in &mut events {
            match event {
                DriverEvent::ThinkingTokens { tokens } => *tokens = total.thinking,
                DriverEvent::TurnCost { cost_usd } => *cost_usd = total.cost_usd,
                _ => {}
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use openremote_core::TurnOutcome;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn reader(wire: Wire, port: u16) -> EventReader {
        EventReader::new(
            wire,
            "ses_1".into(),
            HttpClient::new(port, "pw"),
            Arc::new(AtomicBool::new(true)),
            Arc::default(),
        )
    }

    fn event(kind: &str, data: Value) -> Value {
        json!({"type": kind, "data": data})
    }

    fn started(id: &str, parent: &str) -> Value {
        event(
            "session.created",
            json!({"sessionID": id, "parentID": parent}),
        )
    }

    fn asked(id: &str, session: &str) -> Value {
        event(
            "permission.asked",
            json!({"id": id, "sessionID": session, "action": "shell", "resources": ["ls"]}),
        )
    }

    fn step(id: &str, reasoning: u64, cost: f64) -> Value {
        event(
            "session.step.ended",
            json!({"sessionID": "ses_1", "assistantMessageID": id, "finish": "tool-calls",
                   "cost": cost, "tokens": {"input": 100, "reasoning": reasoning}}),
        )
    }

    /// The refs that opened and closed, in order.
    fn decisions(events: &[DriverEvent]) -> Vec<String> {
        events
            .iter()
            .map(|event| match event {
                DriverEvent::ApprovalRequested { approval } => {
                    format!(
                        "{} for {}",
                        approval.harness_ref, approval.request["sessionID"]
                    )
                }
                DriverEvent::DecisionClosed { harness_ref } => format!("{harness_ref} closed"),
                other => panic!("a subagent's {other:?} came through"),
            })
            .collect()
    }

    #[tokio::test]
    async fn a_subagents_questions_come_through_and_nothing_else_does() {
        let mut reader = reader(Wire::V2, 1);
        for (id, parent) in [("ses_2", "ses_1"), ("ses_3", "ses_2"), ("ses_9", "ses_8")] {
            assert!(reader.read(started(id, parent)).await.is_empty());
        }
        assert_eq!(
            decisions(&reader.read(asked("per_1", "ses_2")).await),
            [r#"per_1 for "ses_2""#]
        );
        // A subagent of a subagent works for the chat too.
        let form = event(
            "form.created",
            json!({"form": {"id": "frm_1", "sessionID": "ses_3", "title": "Pick", "fields": [
                {"key": "db", "type": "string", "options": [{"value": "a", "label": "A"}]}
            ]}}),
        );
        assert_eq!(
            decisions(&reader.read(form).await),
            [r#"frm_1 for "ses_3""#]
        );
        for own in [
            event(
                "session.text.delta",
                json!({"sessionID": "ses_2", "delta": "hi"}),
            ),
            event(
                "session.text.ended",
                json!({"sessionID": "ses_2", "text": "hi"}),
            ),
            event(
                "session.step.ended",
                json!({"sessionID": "ses_2", "finish": "stop", "cost": 1.0,
                       "tokens": {"input": 5, "reasoning": 5}}),
            ),
            event("session.compaction.ended", json!({"sessionID": "ses_2"})),
        ] {
            assert!(reader.read(own.clone()).await.is_empty(), "{own}");
        }
        // Answered elsewhere, and told once.
        let replied = event(
            "permission.replied",
            json!({"sessionID": "ses_2", "requestID": "per_1", "reply": "always"}),
        );
        assert_eq!(
            decisions(&reader.read(replied.clone()).await),
            ["per_1 closed"]
        );
        assert!(reader.read(replied).await.is_empty());
        // A subagent that ends leaves nothing to answer, and the chat's own
        // turn stays open.
        let ended = event(
            "session.execution.interrupted",
            json!({"sessionID": "ses_3"}),
        );
        assert_eq!(decisions(&reader.read(ended).await), ["frm_1 closed"]);
        assert!(reader.turn_open.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn an_older_opencode_names_a_subagent_in_its_info() {
        let mut reader = reader(Wire::V1, 1);
        reader
            .read(json!({"type": "session.created", "properties":
                {"info": {"id": "ses_2", "parentID": "ses_1"}}}))
            .await;
        let question = json!({"type": "question.v2.asked", "properties": {
            "id": "que_1", "sessionID": "ses_2",
            "questions": [{"question": "Which?", "options": [{"label": "A"}]}]}});
        assert_eq!(
            decisions(&reader.read(question).await),
            [r#"que_1 for "ses_2""#]
        );
    }

    #[tokio::test]
    async fn a_subagent_whose_start_was_missed_is_found_by_its_parents() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked_for = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&asked_for);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = [0u8; 1024];
                let read = stream.read(&mut head).await.unwrap();
                let head = String::from_utf8_lossy(&head[..read]).into_owned();
                let path = head.split(' ').nth(1).unwrap().to_string();
                let body = match path.as_str() {
                    "/api/session/ses_5" => json!({"data": {"id": "ses_5", "parentID": "ses_4"}}),
                    "/api/session/ses_4" => json!({"data": {"id": "ses_4", "parentID": "ses_1"}}),
                    _ => json!({"data": {"id": "other"}}),
                }
                .to_string();
                heard.lock().unwrap().push(path);
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        let mut reader = reader(Wire::V2, port);
        let found = reader.read(asked("per_1", "ses_5")).await;
        assert!(
            matches!(&found[..], [DriverEvent::ApprovalRequested { approval }]
            if approval.request["openremote_from_subagent"] == true)
        );
        assert_eq!(reader.read(asked("per_2", "ses_4")).await.len(), 1);
        assert_eq!(asked_for.lock().unwrap().len(), 2, "each is asked for once");
        assert!(reader.read(asked("per_3", "ses_7")).await.is_empty());
        // Only a question is worth the lookup.
        let before = asked_for.lock().unwrap().len();
        reader
            .read(event(
                "session.text.delta",
                json!({"sessionID": "ses_6", "delta": "x"}),
            ))
            .await;
        assert_eq!(asked_for.lock().unwrap().len(), before);
    }

    /// The last thinking count and cost told.
    fn told(events: &[DriverEvent]) -> (Option<u64>, Option<f64>) {
        let mut told = (None, None);
        for event in events {
            match event {
                DriverEvent::ThinkingTokens { tokens } => told.0 = Some(*tokens),
                DriverEvent::TurnCost { cost_usd } => told.1 = Some(*cost_usd),
                _ => {}
            }
        }
        told
    }

    #[tokio::test]
    async fn a_turns_cost_and_thinking_are_the_sum_of_its_steps_each_counted_once() {
        let mut reader = reader(Wire::V2, 1);
        assert_eq!(
            told(&reader.read(step("msg_1", 10, 0.25)).await),
            (Some(10), Some(0.25))
        );
        assert_eq!(
            told(&reader.read(step("msg_2", 5, 0.5)).await),
            (Some(15), Some(0.75))
        );
        // The same step again, by the same event and by another.
        assert_eq!(
            told(&reader.read(step("msg_2", 5, 0.5)).await),
            (Some(15), Some(0.75))
        );
        let message = event(
            "message.updated",
            json!({"info": {"id": "msg_2", "sessionID": "ses_1", "cost": 0.5,
                            "tokens": {"input": 100, "reasoning": 5}}}),
        );
        assert_eq!(told(&reader.read(message).await), (Some(15), Some(0.75)));
        // The sums come ahead of the end of the turn.
        let failed = event(
            "session.execution.failed",
            json!({"sessionID": "ses_1", "error": {"message": "no"}}),
        );
        assert!(matches!(
            reader.read(failed).await.as_slice(),
            [DriverEvent::TurnCompleted {
                coarse: TurnOutcome::Failed,
                ..
            }]
        ));
        reader.usage.lock().unwrap().next_turn();
        // A late repeat of the last turn's step is not the new turn's.
        let late = reader.read(step("msg_2", 5, 0.5)).await;
        assert_eq!(told(&late), (None, None));
        assert!(matches!(
            late.as_slice(),
            [DriverEvent::ContextUsed { used: 100, .. }]
        ));
        assert_eq!(
            told(&reader.read(step("msg_3", 1, 0.125)).await),
            (Some(1), Some(0.125))
        );
    }

    #[tokio::test]
    async fn a_step_without_an_id_is_counted_once_too() {
        let mut reader = reader(Wire::V1, 1);
        let ended = |cost: f64| {
            json!({"type": "session.next.step.ended", "properties":
                {"sessionID": "ses_1", "finish": "toolUse", "cost": cost}})
        };
        let part = json!({"type": "message.part.updated", "properties": {"part":
            {"sessionID": "ses_1", "messageID": "msg_1", "type": "step-finish", "cost": 0.25}}});
        assert_eq!(told(&reader.read(part).await).1, Some(0.25));
        assert_eq!(told(&reader.read(ended(0.25)).await).1, Some(0.25));
        assert_eq!(told(&reader.read(ended(0.5)).await).1, Some(0.75));
        // And told the other way round: the report that names the step last.
        let message = json!({"type": "message.updated", "properties": {"info":
            {"id": "msg_2", "sessionID": "ses_1", "cost": 0.5}}});
        assert_eq!(told(&reader.read(message).await).1, Some(0.75));
        // It has a name from here on, so a later figure of it is not a new step.
        let grown = json!({"type": "message.updated", "properties": {"info":
            {"id": "msg_2", "sessionID": "ses_1", "cost": 0.625}}});
        assert_eq!(told(&reader.read(grown).await).1, Some(0.875));
    }
}
