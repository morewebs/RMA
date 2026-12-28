//! Reading a chat's events as the daemon stores and streams them.
//!
//! An event is one flat JSON object: `seq`, `session_id` and the payload's
//! own fields sit beside a dot-named `type` (`message.added`,
//! `turn.completed`). A streamed assistant message arrives as
//! `message.delta` pieces followed by one `message.added` holding the whole
//! text; a turn that is cut short leaves only the pieces.

use serde_json::{Value, json};

use crate::format::truncate_chars;

/// Longest one-line summary of a tool's input or output.
const SUMMARY_CHARS: usize = 200;

/// The event's own name (`message.delta`), or `""` when it has none.
pub fn event_kind(event: &Value) -> &str {
    event.get("type").and_then(Value::as_str).unwrap_or("")
}

fn text_at<'a>(event: &'a Value, pointer: &str) -> &'a str {
    event.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// A JSON value on one bounded line: a string as it is, anything else as
/// compact JSON.
fn one_line(value: &Value) -> String {
    let text = match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&flat, SUMMARY_CHARS)
}

/// How a `turn.completed` event says the turn ended: `completed`,
/// `interrupted` or `failed`. The daemon's `coarse` field says it for every
/// App; `outcome` is the App's own word and differs between Apps.
pub fn turn_ending(event: &Value) -> &str {
    match event.get("coarse").and_then(Value::as_str) {
        Some(coarse) => coarse,
        None if text_at(event, "/outcome") == "success" => "completed",
        None => "failed",
    }
}

/// The ids of the choices a decision offers, in the App's own words.
pub fn decision_choices(decision: &Value) -> Vec<String> {
    decision
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| option.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// What a decision is about: the tool the App asked about, else its kind.
pub fn decision_subject(decision: &Value) -> &str {
    decision
        .get("tool_name")
        .or_else(|| decision.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("decision")
}

/// One line for a decision: its id, what it is about, and the choices an
/// answer may use.
pub fn describe_decision(decision: &Value) -> String {
    let id = text_at(decision, "/id");
    let subject = decision_subject(decision);
    let choices = decision_choices(decision);
    if choices.is_empty() {
        format!("{id}: {subject}")
    } else {
        format!("{id}: {subject} (choices: {})", choices.join(", "))
    }
}

/// An event as one printable line: a label and the text that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLine {
    pub label: String,
    pub text: String,
}

impl EventLine {
    /// `#<seq> [<label>] <text>`, as `chat read` and `chat tail` print it.
    pub fn render(&self, seq: Option<u64>) -> String {
        let seq = seq.map(|n| format!("#{n} ")).unwrap_or_default();
        if self.text.is_empty() {
            format!("{seq}[{}]", self.label)
        } else {
            format!("{seq}[{}] {}", self.label, self.text)
        }
    }
}

/// Describe one event for a person: a message under its role, anything else
/// under its own name with the facts that matter.
pub fn describe_event(event: &Value) -> EventLine {
    let kind = event_kind(event);
    let turn = event.get("turn").and_then(Value::as_u64).unwrap_or(0);
    let mut label = if kind.is_empty() { "event" } else { kind }.to_string();
    let text = match kind {
        "message.added" => {
            let role = text_at(event, "/message/role");
            if !role.is_empty() {
                label = role.to_string();
            }
            text_at(event, "/message/text").to_string()
        }
        "message.delta" | "reasoning.delta" | "reasoning.added" | "note.added" => {
            text_at(event, "/text").to_string()
        }
        "turn.started" => format!("turn {turn}"),
        "turn.completed" => {
            let outcome = text_at(event, "/outcome");
            if outcome.is_empty() {
                format!("turn {turn} {}", turn_ending(event))
            } else {
                format!("turn {turn} {} ({outcome})", turn_ending(event))
            }
        }
        "session.status_changed" => {
            let status = text_at(event, "/status");
            match text_at(event, "/reason") {
                "" => status.to_string(),
                reason => format!("{status} ({reason})"),
            }
        }
        "session.created" | "session.updated" => text_at(event, "/session/status").to_string(),
        "tool.started" => {
            let input = one_line(event.get("input").unwrap_or(&Value::Null));
            format!("{} {input}", text_at(event, "/name"))
                .trim_end()
                .to_string()
        }
        "tool.result" => {
            let failed = event.get("is_error").and_then(Value::as_bool) == Some(true);
            let output = one_line(event.get("output").unwrap_or(&Value::Null));
            format!(
                "{}{}: {output}",
                text_at(event, "/name"),
                if failed { " (error)" } else { "" }
            )
        }
        "decision.requested" => describe_decision(event.get("decision").unwrap_or(&Value::Null)),
        "decision.responded" => format!(
            "{}: {}",
            text_at(event, "/decision_id"),
            text_at(event, "/choice")
        ),
        "decision.retired" => text_at(event, "/decision_id").to_string(),
        "daemon.error" => text_at(event, "/message").to_string(),
        "prompt.suggested" => text_at(event, "/text").to_string(),
        "context.used" => {
            let used = event.get("used").and_then(Value::as_u64).unwrap_or(0);
            match event.get("window").and_then(Value::as_u64) {
                Some(window) => format!("{used} of {window}"),
                None => used.to_string(),
            }
        }
        "usage.cost" => event
            .get("cost_usd")
            .and_then(Value::as_f64)
            .map(|cost| format!("${cost}"))
            .unwrap_or_default(),
        "thinking.tokens" => event
            .get("tokens")
            .and_then(Value::as_u64)
            .map(|tokens| tokens.to_string())
            .unwrap_or_default(),
        "queue.changed" => {
            let queued = event
                .get("queue")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let paused = event.get("paused").and_then(Value::as_bool) == Some(true);
            format!("{queued} queued{}", if paused { ", paused" } else { "" })
        }
        _ => String::new(),
    };
    EventLine { label, text }
}

/// One entry of a condensed transcript: the JSON `chat read` returns for it
/// and the line a person reads.
#[derive(Clone, Debug)]
pub struct TranscriptEntry {
    pub data: Value,
    pub line: String,
}

/// The pieces of an assistant message that has not been closed yet.
#[derive(Default)]
struct Streaming {
    text: String,
    seq: Option<u64>,
    turn: Option<u64>,
}

impl Streaming {
    /// The pieces so far as a message of their own, when its final copy
    /// never came (an interrupted turn, or a turn still running).
    fn flush_into(&mut self, out: &mut Vec<TranscriptEntry>) {
        let text = std::mem::take(&mut self.text);
        let (seq, turn) = (self.seq.take(), self.turn.take());
        if text.is_empty() {
            return;
        }
        let line = EventLine {
            label: "assistant, partial".to_string(),
            text: text.clone(),
        }
        .render(seq);
        out.push(TranscriptEntry {
            data: json!({
                "role": "assistant",
                "seq": seq,
                "turn": turn,
                "text": text,
                "partial": true,
            }),
            line,
        });
    }
}

/// Condense a run of events into a readable transcript: each message once,
/// tool calls, how each turn ended, errors, notes and decisions. Streamed
/// pieces are folded into their message; counters and plain status changes
/// are left out.
pub fn condense_events(events: &[Value]) -> Vec<TranscriptEntry> {
    let mut out = Vec::new();
    let mut streaming = Streaming::default();

    for event in events {
        let seq = event.get("seq").and_then(Value::as_u64);
        let turn = event.get("turn").and_then(Value::as_u64);
        let kind = event_kind(event);
        let data = match kind {
            "message.delta" => {
                if streaming.seq.is_none() {
                    streaming.seq = seq;
                    streaming.turn = turn;
                }
                streaming.text.push_str(text_at(event, "/text"));
                continue;
            }
            "message.added" => {
                let role = text_at(event, "/message/role");
                if role == "assistant" {
                    // The whole text of the message the pieces built up.
                    streaming = Streaming::default();
                } else {
                    streaming.flush_into(&mut out);
                }
                let mut data = json!({
                    "role": role,
                    "seq": seq,
                    "turn": event.pointer("/message/turn").cloned().unwrap_or(Value::Null),
                    "text": text_at(event, "/message/text"),
                });
                if let Some(origin) = event.pointer("/message/origin") {
                    data["origin"] = origin.clone();
                }
                data
            }
            "turn.started" => {
                streaming.flush_into(&mut out);
                continue;
            }
            "turn.completed" => {
                streaming.flush_into(&mut out);
                json!({
                    "role": "turn",
                    "seq": seq,
                    "turn": turn,
                    "coarse": turn_ending(event),
                    "outcome": event.get("outcome").cloned().unwrap_or(Value::Null),
                })
            }
            "tool.started" => json!({
                "role": "tool",
                "event": kind,
                "seq": seq,
                "turn": turn,
                "name": text_at(event, "/name"),
                "input": one_line(event.get("input").unwrap_or(&Value::Null)),
            }),
            "tool.result" => json!({
                "role": "tool",
                "event": kind,
                "seq": seq,
                "turn": turn,
                "name": text_at(event, "/name"),
                "is_error": event.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                "output": one_line(event.get("output").unwrap_or(&Value::Null)),
            }),
            "daemon.error" => json!({
                "role": "error",
                "seq": seq,
                "text": text_at(event, "/message"),
            }),
            "note.added" => json!({
                "role": "note",
                "seq": seq,
                "text": text_at(event, "/text"),
            }),
            "decision.requested" => {
                let decision = event.get("decision").unwrap_or(&Value::Null);
                json!({
                    "role": "decision",
                    "event": kind,
                    "seq": seq,
                    "id": text_at(decision, "/id"),
                    "kind": text_at(decision, "/kind"),
                    "subject": decision_subject(decision),
                    "choices": decision_choices(decision),
                })
            }
            "decision.responded" => json!({
                "role": "decision",
                "event": kind,
                "seq": seq,
                "id": text_at(event, "/decision_id"),
                "choice": text_at(event, "/choice"),
            }),
            "session.status_changed" => {
                let status = text_at(event, "/status");
                let reason = event.get("reason").and_then(Value::as_str);
                // The ordinary working and idle changes say nothing a turn's
                // own events do not; a stop, a failure or a reason does.
                if reason.is_none() && !matches!(status, "failed" | "stopped") {
                    continue;
                }
                json!({
                    "role": "status",
                    "seq": seq,
                    "status": status,
                    "reason": reason,
                })
            }
            _ => continue,
        };
        out.push(TranscriptEntry {
            data,
            line: describe_event(event).render(seq),
        });
    }
    streaming.flush_into(&mut out);
    out
}

/// The assistant's reply across a run of events: each message once, with a
/// blank line between two messages and nothing added between the streamed
/// pieces of one.
pub fn assistant_text(events: &[Value]) -> String {
    condense_events(events)
        .iter()
        .filter(|entry| entry.data["role"] == "assistant")
        .filter_map(|entry| entry.data["text"].as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// How a turn ended, read from its events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnEnd {
    /// The App's own outcome word from `turn.completed` (`success`,
    /// `error`, `aborted`).
    pub outcome: Option<String>,
    /// `completed`, `interrupted` or `failed`; `None` while no turn ended.
    pub coarse: Option<String>,
    /// Every `daemon.error` message, in order.
    pub errors: Vec<String>,
    /// Why the chat itself failed, when a status change said so.
    pub failed_status_reason: Option<String>,
}

/// Read how a turn ended from the events of that turn. The error that
/// explains a failure may come before the turn's end or after it.
pub fn turn_end(events: &[Value]) -> TurnEnd {
    let mut end = TurnEnd::default();
    for event in events {
        match event_kind(event) {
            "turn.completed" => {
                end.coarse = Some(turn_ending(event).to_string());
                end.outcome = event
                    .get("outcome")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            "daemon.error" => {
                let message = text_at(event, "/message").trim();
                if !message.is_empty() {
                    end.errors.push(message.to_string());
                }
            }
            "session.status_changed" if text_at(event, "/status") == "failed" => {
                end.failed_status_reason = event
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            _ => {}
        }
    }
    end
}

/// The events of the newest turn in a run: from its `turn.started` on, or
/// the whole run when that start lies before it.
pub fn newest_turn(events: &[Value]) -> &[Value] {
    let start = events
        .iter()
        .rposition(|event| event_kind(event) == "turn.started")
        .unwrap_or(0);
    &events[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(seq: u64, text: &str) -> Value {
        json!({ "seq": seq, "type": "message.delta", "turn": 0, "text": text })
    }

    fn message(seq: u64, role: &str, text: &str) -> Value {
        json!({
            "seq": seq,
            "type": "message.added",
            "message": { "id": format!("m{seq}"), "turn": 0, "role": role, "text": text },
        })
    }

    #[test]
    fn a_streamed_message_is_one_message_and_two_messages_get_a_blank_line() {
        let events = [
            delta(1, "Still "),
            delta(2, "waiting."),
            message(3, "assistant", "Still waiting."),
            message(4, "assistant", "Not streamed."),
            delta(5, "Both "),
            delta(6, "done."),
            message(7, "assistant", "Both done."),
        ];
        assert_eq!(
            assistant_text(&events),
            "Still waiting.\n\nNot streamed.\n\nBoth done."
        );
    }

    #[test]
    fn pieces_with_no_final_message_are_kept_as_a_partial_message() {
        let events = [
            delta(1, "one, "),
            delta(2, "two"),
            json!({ "seq": 3, "type": "turn.completed", "turn": 0, "outcome": "aborted", "coarse": "interrupted" }),
        ];
        let entries = condense_events(&events);
        assert_eq!(entries[0].data["text"], "one, two");
        assert_eq!(entries[0].data["partial"], true);
        assert_eq!(entries[0].line, "#1 [assistant, partial] one, two");
        assert_eq!(entries[1].data["coarse"], "interrupted");
        assert_eq!(assistant_text(&events), "one, two");
    }

    #[test]
    fn a_turn_end_reads_its_error_from_either_side_of_the_turns_end() {
        let completed = json!({ "seq": 2, "type": "turn.completed", "turn": 0, "outcome": "error", "coarse": "failed" });
        let error = json!({ "seq": 9, "type": "daemon.error", "message": "Model unavailable" });
        for events in [
            vec![completed.clone(), error.clone()],
            vec![error, completed],
        ] {
            let end = turn_end(&events);
            assert_eq!(end.coarse.as_deref(), Some("failed"));
            assert_eq!(end.outcome.as_deref(), Some("error"));
            assert_eq!(end.errors, vec!["Model unavailable".to_string()]);
        }
    }

    #[test]
    fn a_turn_ending_trusts_coarse_over_the_apps_own_word() {
        // `outcome` is the App's own word and is not `success` for every
        // App's good turn.
        let done =
            json!({ "type": "turn.completed", "outcome": "end_turn", "coarse": "completed" });
        assert_eq!(turn_ending(&done), "completed");
        let bare = json!({ "type": "turn.completed", "outcome": "error" });
        assert_eq!(turn_ending(&bare), "failed");
    }

    #[test]
    fn the_newest_turn_starts_at_its_own_start() {
        let events = [
            json!({ "seq": 0, "type": "turn.started", "turn": 0 }),
            json!({ "seq": 1, "type": "daemon.error", "message": "old" }),
            json!({ "seq": 2, "type": "turn.started", "turn": 1 }),
            json!({ "seq": 3, "type": "turn.completed", "turn": 1, "outcome": "success", "coarse": "completed" }),
        ];
        let end = turn_end(newest_turn(&events));
        assert!(
            end.errors.is_empty(),
            "an earlier turn's error is not this turn's"
        );
        assert_eq!(end.coarse.as_deref(), Some("completed"));
    }

    #[test]
    fn events_are_described_by_their_own_fields() {
        let tool = json!({ "seq": 4, "type": "tool.started", "turn": 2, "name": "Bash", "input": { "command": "ls" } });
        assert_eq!(
            describe_event(&tool).render(Some(4)),
            "#4 [tool.started] Bash {\"command\":\"ls\"}"
        );
        let decision = json!({
            "type": "decision.requested",
            "decision": { "id": "d1", "kind": "approval", "tool_name": "edit",
                "options": [{ "id": "once", "label": "Once" }, { "id": "reject", "label": "Reject" }] },
        });
        assert_eq!(
            describe_event(&decision).render(None),
            "[decision.requested] d1: edit (choices: once, reject)"
        );
        assert_eq!(describe_event(&json!({})).render(None), "[event]");
    }
}
