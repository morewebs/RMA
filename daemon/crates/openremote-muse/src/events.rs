//! Muse's notifications as events of the chat.
//!
//! Muse tells of a conversation as items (a reply, a thought, a tool call)
//! that open, grow and complete, inside turns that it opens and closes
//! itself. An item can complete without ever having opened, and a kind this
//! build does not know still says in plain words what it was.

use std::collections::HashMap;

use openremote_core::TurnOutcome;
use openremote_harness::DriverEvent;
use openremote_harness::tasks::{TaskOutcome, TaskReport, TaskStart, keep_tail};
use serde_json::{Value, json};

use crate::asks::Asks;

pub(crate) const SIGN_IN: &str =
    "Muse Code is signed out. Sign in again under Settings > Apps, then send the message again";

/// What Muse has said of the chat so far.
#[derive(Default)]
pub(crate) struct Chat {
    /// The chat's own conversation. Until it is known nothing else runs.
    pub session: Option<String>,
    /// The turn that runs now.
    pub turn: Option<String>,
    /// A message of ours is on its way, so the next turn is its own.
    pub awaiting: bool,
    /// A `/compact` of ours is under way, which may need no turn.
    pub compacting: bool,
    pub goal: Option<Goal>,
    pub(crate) items: HashMap<String, Item>,
    pub(crate) asks: Asks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Goal {
    pub objective: String,
    pub status: String,
}

/// An item that has opened and not completed.
pub(crate) enum Item {
    Reply,
    /// The field of the last piece: a summary comes in numbered parts.
    Thought(String),
    Command {
        written: String,
        left: bool,
    },
    Call,
}

/// Items that are not part of the conversation: what the person sent, Muse's
/// own bookkeeping, and the ones whose content another item carries.
const QUIET: [&str; 14] = [
    "userMessage",
    "userShell",
    "hookRun",
    "reminderChild",
    "sideChat",
    "damagedRange",
    "scheduledFire",
    "backgroundTerminalCompletion",
    "overdueNotice",
    "earlierHistory",
    "peerMessage",
    "subagentInput",
    "subagentResult",
    "bodyCompletion",
];

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|words| !words.trim().is_empty())
}

impl Chat {
    /// One notification, or one of Muse's requests.
    pub(crate) fn said(&mut self, method: &str, params: &Value) -> Vec<DriverEvent> {
        // An approval of a subagent names the chat as well. Everything of
        // another conversation is not the chat's.
        let theirs = text(params, "sessionId").zip(self.session.as_deref());
        if theirs.is_some_and(|(theirs, own)| theirs != own) {
            return Vec::new();
        }
        match method {
            "turn/started" => self.turn_started(params),
            "turn/completed" => self.turn_completed(params),
            "turn/retryScheduled" | "turn/modelRetryScheduled" => vec![DriverEvent::Retrying {
                reason: retry_reason(params),
                wait_ms: params["retryDelayMs"].as_u64(),
            }],
            "item/started" => self.opened(&params["item"]),
            "item/updated" => self.updated(&params["item"]),
            "item/delta" => self.grew(params),
            "item/completed" => self.completed(&params["item"]),
            "session/contextUsage" => params["usedTokens"]
                .as_u64()
                .map(|used| DriverEvent::ContextUsed {
                    used,
                    window: params["windowTokens"].as_u64(),
                })
                .into_iter()
                .collect(),
            "session/modelChanged" => text(params, "modelId")
                .map(|model| DriverEvent::ModelReported {
                    model: model.to_string(),
                })
                .into_iter()
                .collect(),
            "session/goalChanged" => {
                self.goal = text(&params["goal"], "objective").map(|objective| Goal {
                    objective: objective.to_string(),
                    status: text(&params["goal"], "status").unwrap_or("").to_string(),
                });
                Vec::new()
            }
            _ => self.asks.said(method, params),
        }
    }

    fn turn_started(&mut self, params: &Value) -> Vec<DriverEvent> {
        let turn = text(params, "turnId").map(String::from);
        let ours = self.awaiting || self.compacting || (turn.is_some() && self.turn == turn);
        self.awaiting = false;
        self.turn = turn;
        // Muse goes on by itself: for a goal, or once something it left in
        // the background has ended.
        if ours {
            Vec::new()
        } else {
            vec![DriverEvent::WentOn]
        }
    }

    fn turn_completed(&mut self, params: &Value) -> Vec<DriverEvent> {
        let current = self.turn.as_deref();
        let this = text(params, "turnId");
        if current != this && !(current.is_none() && self.awaiting) {
            return Vec::new();
        }
        self.turn = None;
        self.awaiting = false;
        self.compacting = false;
        let mut told = Vec::new();
        for (id, item) in &mut self.items {
            if let Item::Command { left, .. } = item {
                *left = true;
                told.push(DriverEvent::Task(TaskReport::Left { id: id.clone() }));
            }
        }
        let terminal = text(params, "terminal").unwrap_or("failed");
        let error = &params["error"];
        let failed = !matches!(terminal, "completed" | "cancelled");
        let signed_out = failed && error["kind"] == "authRequired";
        let message = failed.then(|| {
            if signed_out {
                return SIGN_IN.to_string();
            }
            text(error, "message")
                .or_else(|| text(params, "reason"))
                .unwrap_or("Muse Code ended this turn and gave no reason")
                .to_string()
        });
        told.push(DriverEvent::TurnCompleted {
            subtype: terminal.to_string(),
            coarse: match terminal {
                "completed" => TurnOutcome::Completed,
                "cancelled" => TurnOutcome::Interrupted,
                _ => TurnOutcome::Failed,
            },
            is_error: failed,
            error_message: message,
        });
        if signed_out {
            told.push(DriverEvent::SignedOut);
        }
        told
    }

    fn opened(&mut self, item: &Value) -> Vec<DriverEvent> {
        let Some(id) = text(item, "itemId").map(String::from) else {
            return Vec::new();
        };
        if self.items.contains_key(&id) {
            return Vec::new();
        }
        let (kind, told) = match text(item, "kind").unwrap_or_default() {
            "agentMessage" => (Item::Reply, Vec::new()),
            "reasoning" => (Item::Thought(String::new()), Vec::new()),
            "subagent" => (Item::Call, vec![started(&id, "subagent", errand(item))]),
            "toolCall" => {
                let input = arguments(item);
                let mut told = Vec::new();
                let kind = if is_shell(item) {
                    told.push(DriverEvent::Task(TaskReport::Started(TaskStart {
                        id: id.clone(),
                        call_id: Some(id.clone()),
                        title: text(item, "bashTitle")
                            .or_else(|| text(&input, "description"))
                            .map(String::from),
                        command: text(&input, "command").map(String::from),
                        started: None,
                        background: false,
                        can_stop: true,
                    })));
                    Item::Command {
                        written: String::new(),
                        left: false,
                    }
                } else {
                    Item::Call
                };
                told.insert(0, started(&id, tool(item), input));
                (kind, told)
            }
            _ => return Vec::new(),
        };
        self.items.insert(id, kind);
        told
    }

    /// Only one change matters before the end: the agent stopped waiting for
    /// a command.
    fn updated(&mut self, item: &Value) -> Vec<DriverEvent> {
        let mut told = self.opened(item);
        if item["background"] == true {
            let id = text(item, "itemId").unwrap_or_default();
            if let Some(Item::Command { left, .. }) = self.items.get_mut(id) {
                if !std::mem::replace(left, true) {
                    told.push(DriverEvent::Task(TaskReport::Left { id: id.into() }));
                }
            }
        }
        told
    }

    fn grew(&mut self, params: &Value) -> Vec<DriverEvent> {
        let field = text(params, "field").unwrap_or("text");
        let Some(more) = params["delta"].as_str().filter(|more| !more.is_empty()) else {
            return Vec::new();
        };
        let id = text(params, "itemId").unwrap_or_default();
        match self.items.get_mut(id) {
            Some(Item::Reply) if field == "text" => vec![DriverEvent::TextDelta {
                text: more.to_string(),
            }],
            Some(Item::Thought(last)) => {
                let part = !last.is_empty() && last != field;
                *last = field.to_string();
                vec![DriverEvent::ReasoningDelta {
                    text: format!("{}{more}", if part { "\n\n" } else { "" }),
                }]
            }
            Some(Item::Command { written, .. }) if field == "output" => {
                keep_tail(written, more);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn completed(&mut self, item: &Value) -> Vec<DriverEvent> {
        let kind = text(item, "kind").unwrap_or_default();
        let id = text(item, "itemId").unwrap_or_default().to_string();
        match kind {
            "agentMessage" => {
                self.items.remove(&id);
                text(item, "text")
                    .map(|text| DriverEvent::AssistantText { text: text.into() })
                    .into_iter()
                    .collect()
            }
            "reasoning" => {
                self.items.remove(&id);
                thought(item)
                    .map(|text| DriverEvent::ReasoningText { text })
                    .into_iter()
                    .collect()
            }
            "toolCall" | "subagent" => {
                let mut told = self.opened(item);
                let open = self.items.remove(&id);
                told.push(finished(&id, kind, item));
                if let Some(Item::Command { written, .. }) = open {
                    told.push(DriverEvent::Task(TaskReport::Tail {
                        id: id.clone(),
                        text: text(item, "visibleOutput").map_or(written, String::from),
                    }));
                    told.push(DriverEvent::Task(TaskReport::Ended {
                        id,
                        outcome: match text(item, "status") {
                            Some("completed") => TaskOutcome::Completed,
                            Some("cancelled" | "rejected") => TaskOutcome::Stopped,
                            _ => TaskOutcome::Failed,
                        },
                    }));
                }
                told
            }
            "compaction" => self.compacted(item),
            "systemNotice" => {
                let loud = matches!(text(item, "noticeSeverity"), Some("warning" | "error"));
                text(item, "fallbackText")
                    .or_else(|| text(item, "text"))
                    .filter(|_| loud)
                    .map(|message| DriverEvent::Problem {
                        message: message.into(),
                    })
                    .into_iter()
                    .collect()
            }
            kind if QUIET.contains(&kind) => Vec::new(),
            // A search, a workflow, or a kind from a newer Muse.
            kind => {
                let Some(words) = text(item, "fallbackText") else {
                    return Vec::new();
                };
                let name = if kind == "webSearch" {
                    "web_search"
                } else {
                    kind
                };
                vec![
                    started(&id, name, json!({"description": words})),
                    finished(&id, name, item),
                ]
            }
        }
    }

    fn compacted(&mut self, item: &Value) -> Vec<DriverEvent> {
        let outcome = text(item, "outcome").or_else(|| text(item, "status"));
        let done = matches!(outcome, Some("compacted" | "completed"));
        let mut told = Vec::new();
        if done {
            told.push(DriverEvent::Compacted);
        }
        // Asked for between turns, it ends nothing that Muse would report.
        if std::mem::take(&mut self.compacting) && self.turn.is_none() {
            let failed = !done && outcome != Some("noop");
            told.push(DriverEvent::TurnCompleted {
                subtype: outcome.unwrap_or("failed").to_string(),
                coarse: match outcome {
                    Some("cancelled") => TurnOutcome::Interrupted,
                    _ if failed => TurnOutcome::Failed,
                    _ => TurnOutcome::Completed,
                },
                is_error: failed && outcome != Some("cancelled"),
                error_message: failed.then(|| {
                    let why = text(item, "reason").unwrap_or("no reason given");
                    format!("Muse Code could not compact this chat: {why}")
                }),
            });
        }
        told
    }

    /// The end of what a running command wrote.
    pub(crate) fn written(&self, id: &str) -> Option<String> {
        match self.items.get(id)? {
            Item::Command { written, .. } => Some(written.clone()),
            _ => None,
        }
    }

    pub(crate) fn runs(&self, id: &str) -> bool {
        self.items.contains_key(id)
    }
}

fn tool(item: &Value) -> &str {
    text(item, "tool").unwrap_or("tool")
}

fn is_shell(item: &Value) -> bool {
    matches!(tool(item), "bash" | "powershell" | "shell")
}

/// The arguments as the model wrote them, which are nearly always JSON.
pub(crate) fn arguments(item: &Value) -> Value {
    parsed(item["args"].as_str().unwrap_or_default())
}

pub(crate) fn parsed(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) if value.is_object() => value,
        _ if raw.trim().is_empty() => json!({}),
        _ => json!({"arguments": raw}),
    }
}

fn errand(item: &Value) -> Value {
    let mut input = json!({
        "description": text(item, "objective").or_else(|| text(item, "fallbackText")),
    });
    for key in ["role", "agentPath"] {
        if let Some(value) = text(item, key) {
            input[key] = json!(value);
        }
    }
    input
}

fn thought(item: &Value) -> Option<String> {
    let whole = text(item, "text").map(String::from).or_else(|| {
        let parts: Vec<&str> = item["summary"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        Some(parts.join("\n\n"))
    })?;
    (!whole.trim().is_empty()).then_some(whole)
}

fn started(id: &str, name: &str, input: Value) -> DriverEvent {
    DriverEvent::ToolStarted {
        tool_use_id: id.to_string(),
        name: name.to_string(),
        input,
        parent_call_id: None,
    }
}

fn finished(id: &str, kind: &str, item: &Value) -> DriverEvent {
    let name = if kind == "toolCall" { tool(item) } else { kind };
    let mut said = text(item, "visibleOutput")
        .or_else(|| text(&item["result"], "text"))
        .or_else(|| text(&item["result"], "summary"))
        .unwrap_or_default()
        .to_string();
    if let Some(why) = text(item, "failureReason").filter(|why| !said.contains(why)) {
        if !said.is_empty() {
            said.push('\n');
        }
        said.push_str(why);
    }
    DriverEvent::ToolResult {
        tool_use_id: id.to_string(),
        name: name.to_string(),
        text: said,
        is_error: text(item, "status") != Some("completed"),
        images: Vec::new(),
        parent_call_id: None,
    }
}

fn retry_reason(params: &Value) -> String {
    if let Some(reason) = text(params, "reason") {
        return reason.to_string();
    }
    match params["httpStatus"].as_u64() {
        Some(429) => "too many requests".into(),
        Some(status) => format!("the model answered with an error (HTTP {status})"),
        None => "no connection to the model".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> Chat {
        Chat {
            session: Some("s".into()),
            ..Chat::default()
        }
    }

    fn item(chat: &mut Chat, method: &str, item: Value) -> Vec<DriverEvent> {
        chat.said(method, &json!({"sessionId": "s", "item": item}))
    }

    fn delta(chat: &mut Chat, id: &str, field: &str, more: &str) -> Vec<DriverEvent> {
        chat.said(
            "item/delta",
            &json!({"sessionId": "s", "itemId": id, "field": field, "delta": more}),
        )
    }

    #[test]
    fn a_reply_and_a_thought_stream_and_then_stand_whole() {
        let mut chat = chat();
        let open = json!({"itemId": "r", "kind": "reasoning", "status": "inProgress", "text": ""});
        assert!(item(&mut chat, "item/started", open).is_empty());
        assert!(matches!(
            delta(&mut chat, "r", "summary.0", "First").as_slice(),
            [DriverEvent::ReasoningDelta { text }] if text == "First"
        ));
        assert!(matches!(
            delta(&mut chat, "r", "summary.1", "Then").as_slice(),
            [DriverEvent::ReasoningDelta { text }] if text == "\n\nThen"
        ));
        let done = json!({"itemId": "r", "kind": "reasoning", "status": "completed",
            "summary": ["First", "Then"]});
        assert!(matches!(
            item(&mut chat, "item/completed", done).as_slice(),
            [DriverEvent::ReasoningText { text }] if text == "First\n\nThen"
        ));
        let open = json!({"itemId": "m", "kind": "agentMessage", "status": "inProgress",
            "text": "", "messagePhase": "finalAnswer"});
        item(&mut chat, "item/started", open);
        assert!(matches!(
            delta(&mut chat, "m", "text", "All 214").as_slice(),
            [DriverEvent::TextDelta { text }] if text == "All 214"
        ));
        let done = json!({"itemId": "m", "kind": "agentMessage", "status": "completed",
            "text": "All 214 tests pass"});
        assert!(matches!(
            item(&mut chat, "item/completed", done).as_slice(),
            [DriverEvent::AssistantText { text }] if text == "All 214 tests pass"
        ));
    }

    #[test]
    fn a_tool_call_opens_once_and_closes_with_its_output() {
        let mut chat = chat();
        let call = |status: &str| {
            json!({"itemId": "t", "kind": "toolCall", "status": status, "tool": "write_file",
                "callId": "call_1", "args": "{\"path\":\"Cargo.toml\"}",
                "visibleOutput": "Cargo.toml updated\n"})
        };
        assert!(matches!(
            item(&mut chat, "item/started", call("inProgress")).as_slice(),
            [DriverEvent::ToolStarted { tool_use_id, name, input, .. }]
                if tool_use_id == "t" && name == "write_file" && input["path"] == "Cargo.toml"
        ));
        assert!(matches!(
            item(&mut chat, "item/completed", call("completed")).as_slice(),
            [DriverEvent::ToolResult { text, is_error: false, .. }] if text == "Cargo.toml updated\n"
        ));
        // One that was over before Muse told of it gives both.
        let mut refused = call("rejected");
        refused["visibleOutput"] = json!("");
        refused["failureReason"] = json!("approval aborted");
        assert!(matches!(
            item(&mut chat, "item/completed", refused).as_slice(),
            [DriverEvent::ToolStarted { .. }, DriverEvent::ToolResult { text, is_error: true, .. }]
                if text == "approval aborted"
        ));
    }

    #[test]
    fn arguments_that_are_not_json_are_shown_as_written() {
        assert_eq!(parsed("{\"path\":"), json!({"arguments": "{\"path\":"}));
        assert_eq!(parsed(""), json!({}));
    }

    #[test]
    fn a_command_left_running_is_told_until_it_ends() {
        let mut chat = chat();
        chat.turn = Some("1".into());
        let call = |status: &str, background: bool| {
            json!({"itemId": "c", "kind": "toolCall", "status": status, "tool": "bash",
                "args": "{\"command\":\"npm run dev\",\"description\":\"Start the site\"}",
                "background": background})
        };
        let told = item(&mut chat, "item/started", call("inProgress", false));
        let [
            DriverEvent::ToolStarted { .. },
            DriverEvent::Task(TaskReport::Started(start)),
        ] = told.as_slice()
        else {
            panic!("{told:?}");
        };
        assert_eq!(start.command.as_deref(), Some("npm run dev"));
        assert_eq!(start.title.as_deref(), Some("Start the site"));
        assert!(delta(&mut chat, "c", "output", "ready\n").is_empty());
        assert_eq!(chat.written("c").as_deref(), Some("ready\n"));
        let left = item(&mut chat, "item/updated", call("inProgress", true));
        assert!(matches!(
            left.as_slice(),
            [DriverEvent::Task(TaskReport::Left { .. })]
        ));
        assert!(item(&mut chat, "item/updated", call("inProgress", true)).is_empty());
        assert!(matches!(
            item(&mut chat, "item/completed", call("cancelled", true)).as_slice(),
            [
                DriverEvent::ToolResult { is_error: true, .. },
                DriverEvent::Task(TaskReport::Tail { text, .. }),
                DriverEvent::Task(TaskReport::Ended { outcome: TaskOutcome::Stopped, .. })
            ] if text == "ready\n"
        ));
        assert!(!chat.runs("c"));
    }

    #[test]
    fn a_subagent_is_a_call_whose_answer_is_its_result() {
        let mut chat = chat();
        let agent = |status: &str| {
            json!({"itemId": "a", "kind": "subagent", "status": status, "role": "worker",
                "agentPath": ".agents/reader.md", "objective": "read the two candidate crates",
                "childSessionId": "other",
                "result": {"summary": "could not open the second crate"}})
        };
        assert!(matches!(
            item(&mut chat, "item/started", agent("inProgress")).as_slice(),
            [DriverEvent::ToolStarted { name, input, .. }]
                if name == "subagent" && input["description"] == "read the two candidate crates"
        ));
        assert!(item(&mut chat, "item/updated", agent("inProgress")).is_empty());
        assert!(matches!(
            item(&mut chat, "item/completed", agent("failed")).as_slice(),
            [DriverEvent::ToolResult { text, is_error: true, .. }]
                if text == "could not open the second crate"
        ));
    }

    #[test]
    fn a_kind_from_a_newer_muse_shows_in_its_own_words() {
        let mut chat = chat();
        let hologram = json!({"itemId": "h", "kind": "hologramPreview", "status": "completed",
            "fallbackText": "Rendered a hologram preview of the workspace"});
        assert!(matches!(
            item(&mut chat, "item/completed", hologram).as_slice(),
            [DriverEvent::ToolStarted { name, input, .. }, DriverEvent::ToolResult { .. }]
                if name == "hologramPreview"
                    && input["description"] == "Rendered a hologram preview of the workspace"
        ));
        let quiet = json!({"itemId": "u", "kind": "userMessage", "status": "completed",
            "text": "hello", "fallbackText": "hello"});
        assert!(item(&mut chat, "item/completed", quiet).is_empty());
    }

    fn ends(chat: &mut Chat, end: Value) -> DriverEvent {
        let mut params = json!({"sessionId": "s", "turnId": "1"});
        for (key, value) in end.as_object().unwrap() {
            params[key] = value.clone();
        }
        let signed_out = params["error"]["kind"] == "authRequired";
        let mut told = chat.said("turn/completed", &params);
        assert_eq!(told.len(), 1 + usize::from(signed_out), "{told:?}");
        assert_eq!(
            matches!(told.last(), Some(DriverEvent::SignedOut)),
            signed_out
        );
        told.remove(0)
    }

    #[test]
    fn a_turn_ends_the_way_muse_says() {
        let mut chat = chat();
        for (end, outcome, said) in [
            (
                json!({"terminal": "completed"}),
                TurnOutcome::Completed,
                None,
            ),
            (
                json!({"terminal": "cancelled", "reason": "cancelled during tool execution"}),
                TurnOutcome::Interrupted,
                None,
            ),
            (
                json!({"terminal": "failed", "error": {"kind": "modelError",
                    "message": "provider returned 503", "retryable": true}}),
                TurnOutcome::Failed,
                Some("provider returned 503"),
            ),
            (
                json!({"terminal": "failed", "error": {"kind": "authRequired",
                    "message": "401 from https://api.meta.ai", "retryable": false}}),
                TurnOutcome::Failed,
                Some(SIGN_IN),
            ),
        ] {
            chat.turn = Some("1".into());
            let DriverEvent::TurnCompleted {
                coarse,
                error_message,
                is_error,
                ..
            } = ends(&mut chat, end)
            else {
                panic!("not an end");
            };
            assert_eq!(coarse, outcome);
            assert_eq!(error_message.as_deref(), said);
            assert_eq!(is_error, said.is_some());
            assert_eq!(chat.turn, None);
        }
        // A turn that is not the one that runs ends nothing.
        chat.turn = Some("2".into());
        let other = json!({"sessionId": "s", "turnId": "1", "terminal": "completed"});
        assert!(chat.said("turn/completed", &other).is_empty());
    }

    #[test]
    fn a_turn_nobody_asked_for_is_told_as_muse_going_on() {
        let mut chat = chat();
        let starts = |turn: &str| json!({"sessionId": "s", "turnId": turn});
        chat.awaiting = true;
        assert!(chat.said("turn/started", &starts("1")).is_empty());
        assert!(!chat.awaiting);
        chat.said(
            "turn/completed",
            &json!({"sessionId": "s", "turnId": "1", "terminal": "completed"}),
        );
        assert!(matches!(
            chat.said("turn/started", &starts("2")).as_slice(),
            [DriverEvent::WentOn]
        ));
    }

    #[test]
    fn a_compaction_between_turns_ends_by_itself() {
        let mut chat = chat();
        let done = json!({"itemId": "k", "kind": "compaction", "status": "completed",
            "outcome": "compacted", "trigger": "manual"});
        chat.compacting = true;
        assert!(matches!(
            item(&mut chat, "item/completed", done.clone()).as_slice(),
            [
                DriverEvent::Compacted,
                DriverEvent::TurnCompleted {
                    coarse: TurnOutcome::Completed,
                    ..
                }
            ]
        ));
        // Muse's own, in the middle of a turn, ends nothing.
        chat.turn = Some("1".into());
        assert!(matches!(
            item(&mut chat, "item/completed", done).as_slice(),
            [DriverEvent::Compacted]
        ));
    }

    #[test]
    fn retries_context_and_models_are_told() {
        let mut chat = chat();
        let retry = json!({"sessionId": "s", "turnId": "1", "attempt": 1, "nextAttempt": 2,
            "maxAttempts": 3, "retryDelayMs": 2000, "reason": "provider stream disconnected"});
        assert!(matches!(
            chat.said("turn/retryScheduled", &retry).as_slice(),
            [DriverEvent::Retrying { reason, wait_ms: Some(2000) }]
                if reason == "provider stream disconnected"
        ));
        let used = json!({"sessionId": "s", "usedTokens": 1200, "windowTokens": 200000});
        assert!(matches!(
            chat.said("session/contextUsage", &used).as_slice(),
            [DriverEvent::ContextUsed {
                used: 1200,
                window: Some(200_000)
            }]
        ));
        let model = json!({"sessionId": "s", "modelId": "muse-spark-1.2"});
        assert!(matches!(
            chat.said("session/modelChanged", &model).as_slice(),
            [DriverEvent::ModelReported { model }] if model == "muse-spark-1.2"
        ));
    }

    #[test]
    fn another_conversation_on_the_line_is_not_the_chats() {
        let mut chat = chat();
        let foreign = json!({"sessionId": "child", "turnId": "9", "item": {
            "itemId": "m", "kind": "agentMessage", "status": "completed", "text": "hi"}});
        assert!(chat.said("item/completed", &foreign).is_empty());
        assert!(chat.said("turn/started", &foreign).is_empty());
    }
}
