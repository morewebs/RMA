//! What of a chat its team may read.
//!
//! Every line a teammate gets is built here, field by field, from a chat's
//! own events: the messages, the pictures in them and the names of the steps
//! taken. What is not named here stays on this computer: what a step was given
//! and what it answered, files, folders, reasoning, questions, errors, costs.
//! Nothing is ever copied from an event and then cleaned, so an event or a
//! field a later version adds is private until someone adds it here.

use std::collections::{HashMap, HashSet};

use openremote_core::{Event, EventPayload, ImageRef};
use serde::Deserialize;
use serde_json::{Value, json};

/// About how much one answer holds. The gateway passes on 256 KB.
const PAGE_BYTES: usize = 150 * 1024;
/// The longest message that still fits in an answer of its own.
const MESSAGE_BYTES: usize = 120 * 1024;
const CUT_OFF: &str = "\n\nThe rest of this message is too long to show here.";

#[derive(Deserialize)]
pub(super) struct Head {
    pub(super) seq: u64,
    pub(super) session_id: openremote_core::SessionId,
}

struct Line {
    seq: u64,
    size: usize,
    event: Value,
}

/// The part of a chat that is shared, as far as its log was read.
#[derive(Default)]
pub(super) struct Transcript {
    /// The next event of the log to read.
    next: u64,
    lines: Vec<Line>,
    /// Where the reply being streamed has its first piece in `lines`.
    open: Option<usize>,
    /// The steps still running: the App's id for one, and the one shown.
    calls: HashMap<String, String>,
    pictures: HashSet<String>,
}

/// Some of the transcript, oldest first.
pub(super) struct Page {
    pub(super) events: Vec<Value>,
    /// The seq to ask `before` for what is older. None: nothing is.
    pub(super) before: Option<u64>,
    /// Where the read after this one starts.
    pub(super) next: u64,
    /// The read after this one has something already.
    pub(super) more: bool,
}

impl Transcript {
    pub(super) fn next(&self) -> u64 {
        self.next
    }

    /// The log was read up to here, whatever of it could be understood.
    pub(super) fn read_to(&mut self, next: u64) {
        self.next = self.next.max(next);
    }

    /// Whether `blob` is a picture in one of the messages shown.
    pub(super) fn shows(&self, blob: &str) -> bool {
        self.pictures.contains(blob)
    }

    pub(super) fn has_after(&self, from: u64) -> bool {
        self.lines.last().is_some_and(|line| line.seq >= from)
    }

    /// Takes in one line of the log. Lines come in order; one that was read
    /// already changes nothing. True when the team can see something new.
    pub(super) fn take(&mut self, seq: u64, raw: &str) -> bool {
        if seq < self.next {
            return false;
        }
        self.next = seq + 1;
        // An event this version does not know is not shown.
        let Ok(event) = serde_json::from_str::<Event>(raw) else {
            return false;
        };
        let Some(mut shown) = self.shown(&event) else {
            return false;
        };
        shown["seq"] = json!(seq);
        if let Some(at) = event.at {
            shown["at"] = json!(at);
        }
        self.lines.push(Line {
            seq,
            size: shown.to_string().len(),
            event: shown,
        });
        true
    }

    fn shown(&mut self, event: &Event) -> Option<Value> {
        let seq = event.seq;
        Some(match &event.payload {
            EventPayload::TurnStarted { turn } => {
                self.open = None;
                json!({"type": "turn.started", "turn": turn})
            }
            EventPayload::TurnCompleted { turn, coarse, .. } => {
                self.open = None;
                self.calls.clear();
                json!({"type": "turn.completed", "turn": turn, "coarse": coarse})
            }
            EventPayload::MessageDelta { turn, text } => {
                self.open.get_or_insert(self.lines.len());
                json!({"type": "message.delta", "turn": turn, "text": cut(text)})
            }
            EventPayload::MessageAdded { message } => {
                if message.role == openremote_core::MessageRole::Assistant {
                    self.settle();
                }
                let mut said = json!({
                    "id": format!("m{seq}"),
                    "turn": message.turn,
                    "role": message.role,
                    "text": cut(&message.text),
                });
                let pictures: Vec<_> = message
                    .images
                    .iter()
                    .filter(|image| is_picture(&image.mime))
                    .map(|ImageRef { blob, mime }| {
                        self.pictures.insert(blob.clone());
                        json!({"blob": blob, "mime": mime})
                    })
                    .collect();
                if !pictures.is_empty() {
                    said["images"] = json!(pictures);
                }
                // A picture a reply names in its words. Its name and address
                // stand in the text already.
                let named: Vec<_> = message
                    .media
                    .iter()
                    .filter(|media| is_picture(&media.mime))
                    .map(|media| {
                        self.pictures.insert(media.blob.clone());
                        json!({
                            "blob": media.blob, "mime": media.mime, "name": media.name,
                            "size": media.size, "source": media.source,
                        })
                    })
                    .collect();
                if !named.is_empty() {
                    said["media"] = json!(named);
                }
                // Another agent's words are not the person's. Which chat they
                // came from stays here.
                if let Some(origin) = &message.origin {
                    said["origin"] = json!({
                        "kind": "agent", "title": "another agent", "chat": "", "report": origin.report,
                    });
                }
                json!({"type": "message.added", "message": said})
            }
            EventPayload::ToolStarted {
                turn,
                name,
                call_id,
                ..
            } => {
                let id = format!("s{seq}");
                if let Some(call) = call_id {
                    self.calls.insert(call.clone(), id.clone());
                }
                json!({"type": "tool.started", "turn": turn, "name": step(name), "call_id": id, "input": {}})
            }
            EventPayload::ToolResult {
                turn,
                name,
                is_error,
                call_id,
                ..
            } => {
                let id = call_id.as_ref().and_then(|call| self.calls.remove(call));
                json!({
                    "type": "tool.result", "turn": turn, "name": step(name), "call_id": id,
                    "is_error": is_error, "output": "",
                })
            }
            _ => return None,
        })
    }

    /// The whole reply is here: the pieces it was streamed in go.
    fn settle(&mut self) {
        let Some(open) = self.open.take() else {
            return;
        };
        let streamed = self.lines.split_off(open);
        self.lines.extend(
            streamed
                .into_iter()
                .filter(|line| line.event["type"] != "message.delta"),
        );
    }

    /// The first lines from `from` on.
    pub(super) fn forward(&self, from: u64) -> Page {
        let start = self.lines.partition_point(|line| line.seq < from);
        let mut end = start;
        let mut size = 0;
        while let Some(line) = self.lines.get(end) {
            size += line.size;
            if end > start && size > PAGE_BYTES {
                break;
            }
            end += 1;
        }
        self.page(start, end)
    }

    /// The last lines before `before`, or of all.
    pub(super) fn backward(&self, before: Option<u64>) -> Page {
        let end = before.map_or(self.lines.len(), |before| {
            self.lines.partition_point(|line| line.seq < before)
        });
        let mut start = end;
        let mut size = 0;
        while start > 0 {
            size += self.lines[start - 1].size;
            if start < end && size > PAGE_BYTES {
                break;
            }
            start -= 1;
        }
        self.page(start, end)
    }

    fn page(&self, start: usize, end: usize) -> Page {
        let mut events: Vec<Value> = Vec::new();
        for line in &self.lines[start..end] {
            // Pieces of one reply that follow each other are one piece.
            if let Some(last) = events.last_mut() {
                let joins = line.event["type"] == "message.delta"
                    && last["type"] == "message.delta"
                    && last["turn"] == line.event["turn"];
                if let (true, Some(piece), Some(Value::String(text))) =
                    (joins, line.event["text"].as_str(), last.get_mut("text"))
                {
                    text.push_str(piece);
                    continue;
                }
            }
            events.push(line.event.clone());
        }
        let following = self.lines.get(end).map(|line| line.seq);
        Page {
            events,
            before: (start > 0).then(|| self.lines[start].seq),
            next: following.unwrap_or(self.next),
            more: following.is_some(),
        }
    }
}

fn is_picture(mime: &str) -> bool {
    mime.starts_with("image/")
}

/// A step's name, when it is a name. Some Apps put the command or the file
/// into it, and those stay here.
fn step(name: &str) -> &str {
    let plain = (1..=80).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if plain { name } else { "Step" }
}

/// Text short enough for one answer, counted as JSON writes it.
fn cut(text: &str) -> String {
    let mut size = 0;
    for (at, c) in text.char_indices() {
        size += match c {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            c if c.is_control() => 6,
            c => c.len_utf8(),
        };
        if size > MESSAGE_BYTES {
            return format!("{}{CUT_OFF}", &text[..at]);
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use openremote_core::SessionId;

    use super::*;

    fn told(events: Vec<Value>) -> Transcript {
        let session = SessionId::new();
        let mut transcript = Transcript::default();
        for (seq, mut event) in events.into_iter().enumerate() {
            event["seq"] = json!(seq);
            event["session_id"] = json!(session);
            let raw = event.to_string();
            serde_json::from_str::<Event>(&raw).expect("a real event");
            transcript.take(seq as u64, &raw);
        }
        transcript
    }

    fn piece(text: &str) -> Value {
        json!({"type": "message.delta", "turn": 0, "text": text})
    }

    fn said(role: &str, text: &str) -> Value {
        json!({"type": "message.added", "message": {"id": "app-1", "turn": 0, "role": role, "text": text}})
    }

    fn seqs(page: &Page) -> Vec<u64> {
        page.events
            .iter()
            .filter_map(|event| event["seq"].as_u64())
            .collect()
    }

    /// Everything a chat's log can hold, with a secret in each part that is
    /// not shared. None of them may be in what a teammate reads.
    #[test]
    fn a_shared_chat_leaks_no_path_no_command_no_output_and_no_file() {
        let blob = "a".repeat(64);
        let hidden_blob = "b".repeat(64);
        let chat = SessionId::new();
        let session = json!({
            "id": chat, "harness": "claude", "status": "idle", "workspace": "/home/SECRET/project",
            "created_at": 1, "updated_at": 1, "title": "SECRET title", "last_error": "SECRET",
        });
        let decision = json!({
            "id": openremote_core::DecisionId::new(), "session_id": chat, "kind": "approval",
            "state": "pending", "harness_request": {"command": "SECRET"}, "created_at": 1, "turn": 0, "options": [],
        });
        let log = vec![
            json!({"type": "session.created", "session": session}),
            json!({"type": "message.added", "message": {
                "id": "SECRET-id", "turn": 0, "role": "user", "text": "Fix the login",
                "origin": {"kind": "agent", "chat": chat, "title": "SECRET lead"},
                "images": [{"blob": blob, "mime": "image/png"}, {"blob": hidden_blob, "mime": "application/pdf"}],
            }}),
            json!({"type": "turn.started", "turn": 0}),
            json!({"type": "session.status_changed", "status": "working", "reason": "SECRET"}),
            json!({"type": "reasoning.delta", "turn": 0, "text": "SECRET"}),
            json!({"type": "reasoning.added", "turn": 0, "text": "SECRET"}),
            json!({"type": "tool.started", "turn": 0, "name": "Bash", "input": {"command": "cat /etc/SECRET"}, "call_id": "SECRET-1"}),
            json!({"type": "tool.result", "turn": 0, "name": "Bash", "output": "SECRET=1", "is_error": false, "call_id": "SECRET-1",
                "images": [{"blob": hidden_blob, "mime": "image/png"}],
                "shown": [{"type": "link", "url": "https://SECRET.example"}]}),
            json!({"type": "tool.started", "turn": 0, "name": "Read /home/SECRET/.env", "input": null}),
            json!({"type": "tool.result", "turn": 0, "name": "Read /home/SECRET/.env", "output": {"file": "SECRET"}, "is_error": true}),
            json!({"type": "context.used", "used": 10}),
            json!({"type": "usage.cost", "cost_usd": 1.5}),
            json!({"type": "note.added", "text": "SECRET"}),
            json!({"type": "daemon.error", "message": "SECRET"}),
            json!({"type": "queue.changed", "queue": [], "paused": false}),
            json!({"type": "prompt.suggested", "turn": 0, "text": "SECRET"}),
            json!({"type": "message.added", "message": {
                "id": "x", "turn": 0, "role": "assistant", "text": "Done.",
                "media": [{"blob": hidden_blob, "mime": "video/mp4", "name": "SECRET.mp4", "size": 3, "source": "SECRET.mp4"}],
            }}),
            json!({"type": "turn.completed", "turn": 0, "outcome": "SECRET", "coarse": "completed"}),
            json!({"type": "session.updated", "session": session}),
            // An approval names the command it is for.
            json!({"type": "decision.requested", "decision": decision}),
        ];
        let transcript = told(log);
        let page = transcript.backward(None);
        let read = json!(page.events).to_string();
        assert!(!read.contains("SECRET"), "{read}");
        assert!(!read.contains(&hidden_blob), "{read}");
        for shown in ["Fix the login", "Done.", "Bash", &blob] {
            assert!(read.contains(shown), "{shown} is missing: {read}");
        }
        assert!(transcript.shows(&blob));
        assert!(!transcript.shows(&hidden_blob));
        let kinds: Vec<_> = page
            .events
            .iter()
            .filter_map(|event| event["type"].as_str())
            .collect();
        assert_eq!(
            kinds,
            [
                "message.added",
                "turn.started",
                "tool.started",
                "tool.result",
                "tool.started",
                "tool.result",
                "message.added",
                "turn.completed"
            ]
        );
        assert_eq!(page.events[4]["name"], "Step");
        assert_eq!(page.events[2]["call_id"], page.events[3]["call_id"]);
    }

    #[test]
    fn an_event_this_version_does_not_know_is_not_shown() {
        let mut transcript = Transcript::default();
        let raw =
            json!({"seq": 0, "session_id": SessionId::new(), "type": "later.thing", "text": "x"});
        assert!(!transcript.take(0, &raw.to_string()));
        assert!(!transcript.take(1, "not json"));
        assert_eq!(transcript.next(), 2);
        assert!(transcript.backward(None).events.is_empty());
    }

    #[test]
    fn a_reply_comes_in_pieces_and_then_whole() {
        let mut log = vec![said("user", "hi"), piece("hel"), piece("lo")];
        let page = told(log.clone()).backward(None);
        assert_eq!(seqs(&page), [0, 1]);
        assert_eq!(page.events[1]["text"], "hello");
        assert_eq!((page.next, page.more, page.before), (3, false, None));

        log.push(said("assistant", "hello"));
        let transcript = told(log);
        assert_eq!(seqs(&transcript.backward(None)), [0, 3]);
        // Whoever read the first piece gets the whole reply next.
        assert_eq!(seqs(&transcript.forward(2)), [3]);
        assert!(transcript.has_after(3) && !transcript.has_after(4));
    }

    #[test]
    fn a_long_chat_is_read_in_parts_from_either_end() {
        let long = "x".repeat(60 * 1024);
        let transcript = told((0..7).map(|_| said("user", &long)).collect());
        let mut forward = Vec::new();
        let mut from = 0;
        loop {
            let page = transcript.forward(from);
            forward.extend(seqs(&page));
            from = page.next;
            if !page.more {
                break;
            }
        }
        assert_eq!(forward, (0..7).collect::<Vec<_>>());
        assert_eq!(from, 7);

        let mut backward = Vec::new();
        let mut before = None;
        loop {
            let page = transcript.backward(before);
            backward.splice(0..0, seqs(&page));
            before = page.before;
            if before.is_none() {
                break;
            }
        }
        assert_eq!(backward, forward);
    }

    #[test]
    fn a_message_longer_than_an_answer_is_cut_and_says_so() {
        let page = told(vec![said("user", &"\n".repeat(400 * 1024))]).backward(None);
        assert!(json!(page.events).to_string().len() < PAGE_BYTES);
        let text = page.events[0]["message"]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(text.ends_with(CUT_OFF));
    }
}
