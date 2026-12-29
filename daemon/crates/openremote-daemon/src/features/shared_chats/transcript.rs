//! What of a chat its team may read.
//!
//! Every line a teammate gets is built here, field by field, from a chat's
//! own events: the messages, the pictures in them and the names of the steps
//! taken. What is not named here stays on this computer: what a step was given
//! and what it answered, files, folders, reasoning, questions, errors, costs.
//! Nothing is ever copied from an event and then cleaned, so an event or a
//! field a later version adds is private until someone adds it here. A
//! message's own text is the one exception: see [`words`].
//!
//! The people a chat is handed to read all of it, because they answer for its
//! owner: see [`Transcript::whole`]. That one is built field by field too.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use openremote_bots::UNTRUSTED_PAYLOAD_TAG;
use openremote_core::model::Origin;
use openremote_core::{Event, EventPayload, ImageRef, MessageRole};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

/// About how much one answer holds. The gateway passes on 256 KB.
const PAGE_BYTES: usize = 150 * 1024;
/// The longest message that still fits in an answer of its own.
const MESSAGE_BYTES: usize = 120 * 1024;
/// The longest input or output of a step, and the longest request.
const STEP_BYTES: usize = 40 * 1024;
const STEP_CUT_OFF: &str = "\n\nThe rest is too long to show here.";
const CUT_OFF: &str = "\n\nThe rest of this message is too long to show here.";
const NOT_SHARED: &str = "This message was written automatically. Its text is not shared.";
/// How a message starts that RMA wrote: work one bot hands to another, its
/// result, and what a service sent.
const AUTOMATIC: [&str; 3] = [
    "[Handoff from @",
    "[Inbound ",
    "Result of the work you handed to @",
];
const DOCUMENT_START: &str =
    "The following is reference content supplied by the user.\n<document-content>\n";
const DOCUMENT_END: &str = "\n</document-content>";
/// The Apps that name a step after the tool it uses. The others say in words
/// what it does, with the command or the file in them.
const NAMES_STEPS: [&str; 7] = ["agy", "claude", "codex", "grok", "muse", "opencode", "pi"];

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

/// Where a chat's log is, and how far it goes.
pub(super) struct Log {
    pub(super) file: PathBuf,
    pub(super) head: u64,
    pub(super) rewinds: u64,
}

/// The part of a chat that is shared, as far as its log was read.
pub(super) struct Transcript {
    /// This reading of the log. What a teammate has of another one is not to
    /// be continued: the chat was rewound since.
    id: String,
    /// The chat's rewinds when this reading began. None: it has not.
    rewinds: Option<u64>,
    /// Where in the file the next line starts, and the next event's number.
    at: u64,
    next: u64,
    /// The App the chat runs names its steps, rather than describing them.
    names_steps: bool,
    lines: Vec<Line>,
    /// Where the reply being streamed has its first piece in `lines`.
    open: Option<usize>,
    /// The steps still running: the App's id for one, and the one shown.
    calls: HashMap<String, String>,
    pictures: HashSet<String>,
    /// For the people the chat is handed to.
    whole: bool,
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

impl Default for Transcript {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            rewinds: None,
            at: 0,
            next: 0,
            names_steps: false,
            lines: Vec::new(),
            open: None,
            calls: HashMap::new(),
            pictures: HashSet::new(),
            whole: false,
        }
    }
}

impl Transcript {
    /// The transcript with what the steps were given and answered, the
    /// requests and their answers, notes and errors. What an answer can't
    /// carry is cut, and says so.
    pub(super) fn whole() -> Self {
        Self {
            whole: true,
            ..Self::default()
        }
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// Brings this to where the chat is now. `log` is asked before and after,
    /// so that a chat rewound meanwhile is read again from its start.
    pub(super) fn follow(&mut self, log: impl Fn() -> Log) -> io::Result<()> {
        for _ in 0..3 {
            let Log {
                file,
                head,
                rewinds,
            } = log();
            if self.rewinds != Some(rewinds) {
                *self = Self {
                    rewinds: Some(rewinds),
                    whole: self.whole,
                    ..Self::default()
                };
            }
            if self.next < head {
                self.read(&file, head)?;
            }
            if log().rewinds == rewinds {
                return Ok(());
            }
        }
        Err(io::Error::other("the chat keeps changing"))
    }

    /// Reads the lines that are new, up to `head`: what is past it is still
    /// being written.
    fn read(&mut self, file: &Path, head: u64) -> io::Result<()> {
        let mut file = match File::open(file) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        file.seek(SeekFrom::Start(self.at))?;
        let mut file = BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let size = file.read_until(b'\n', &mut line)?;
            if line.last() != Some(&b'\n') {
                return Ok(());
            }
            let raw = String::from_utf8_lossy(&line);
            if let Ok(Head { seq, .. }) = serde_json::from_str(&raw) {
                if seq >= head {
                    return Ok(());
                }
                self.take(seq, &raw);
            }
            self.at += size as u64;
        }
    }

    /// Whether `blob` is a picture in one of the messages shown.
    pub(super) fn shows(&self, blob: &str) -> bool {
        self.pictures.contains(blob)
    }

    pub(super) fn has_after(&self, from: u64) -> bool {
        self.lines.last().is_some_and(|line| line.seq >= from)
    }

    /// Takes in one line of the log. Lines come in order; one that was read
    /// already changes nothing.
    fn take(&mut self, seq: u64, raw: &str) {
        if seq < self.next {
            return;
        }
        self.next = seq + 1;
        // An event this version does not know is not shown.
        let Ok(event) = serde_json::from_str::<Event>(raw) else {
            return;
        };
        let shown = if self.whole {
            self.all_of(&event)
        } else {
            self.shown(&event)
        };
        let Some(mut shown) = shown else {
            return;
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
    }

    fn shown(&mut self, event: &Event) -> Option<Value> {
        let seq = event.seq;
        Some(match &event.payload {
            EventPayload::SessionCreated { session } | EventPayload::SessionUpdated { session } => {
                self.names_steps = NAMES_STEPS.contains(&session.harness.as_str());
                return None;
            }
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
                if message.role == MessageRole::Assistant {
                    self.settle();
                }
                let automatic = message.origin.is_some()
                    || (message.role == MessageRole::User && is_automatic(&message.text));
                if automatic {
                    // Another agent's words, or what came in from outside. The
                    // person did not write them and may not know what they hold.
                    let who = if message.origin.is_some() {
                        "another agent"
                    } else {
                        "an automation"
                    };
                    return Some(json!({"type": "message.added", "message": {
                        "id": format!("m{seq}"), "turn": message.turn, "role": message.role, "text": NOT_SHARED,
                        "origin": {
                            "kind": "agent", "title": who, "chat": "",
                            "report": message.origin.as_ref().is_some_and(|origin| origin.report),
                        },
                    }}));
                }
                let mut said = json!({
                    "id": format!("m{seq}"),
                    "turn": message.turn,
                    "role": message.role,
                    "text": cut(&words(&message.text)),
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
                json!({"type": "tool.started", "turn": turn, "name": self.step(name), "call_id": id, "input": {}})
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
                    "type": "tool.result", "turn": turn, "name": self.step(name), "call_id": id,
                    "is_error": is_error, "output": "",
                })
            }
            _ => return None,
        })
    }

    /// An event for who the chat is handed to.
    fn all_of(&mut self, event: &Event) -> Option<Value> {
        let seq = event.seq;
        Some(match &event.payload {
            EventPayload::MessageAdded { message } => {
                if message.role == MessageRole::Assistant {
                    self.settle();
                }
                let mut said = json!({
                    "id": format!("m{seq}"), "turn": message.turn, "role": message.role,
                    "text": cut(&message.text), "by": message.by,
                    "origin": message.origin.as_ref().map(shown_origin),
                });
                self.put_pictures(&mut said, &message.images);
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
                json!({"type": "message.added", "message": said})
            }
            EventPayload::ToolStarted {
                turn,
                name,
                input,
                call_id,
                parent_call_id,
            } => json!({
                "type": "tool.started", "turn": turn, "name": name, "input": fit(input, STEP_BYTES),
                "call_id": call_id, "parent_call_id": parent_call_id,
            }),
            EventPayload::ToolResult {
                turn,
                name,
                output,
                is_error,
                images,
                call_id,
                parent_call_id,
                ..
            } => {
                let mut result = json!({
                    "type": "tool.result", "turn": turn, "name": name, "output": fit(output, STEP_BYTES),
                    "is_error": is_error, "call_id": call_id, "parent_call_id": parent_call_id,
                });
                self.put_pictures(&mut result, images);
                result
            }
            EventPayload::DecisionRequested { decision } => json!({
                "type": "decision.requested", "decision": {
                    "id": decision.id, "turn": decision.turn, "kind": decision.kind,
                    "state": decision.state, "tool_name": decision.tool_name,
                    "harness_request": fit(&decision.harness_request, STEP_BYTES),
                    "options": decision.options, "created_at": decision.created_at,
                }
            }),
            EventPayload::DecisionResponded {
                decision_id,
                choice,
                reply,
                by,
            } => json!({
                "type": "decision.responded", "decision_id": decision_id, "choice": choice,
                "reply": fit(&json!(reply), STEP_BYTES), "by": by,
            }),
            EventPayload::DecisionRetired { decision_id, by } => json!({
                "type": "decision.retired", "decision_id": decision_id, "by": by,
            }),
            EventPayload::SessionStatusChanged { status, reason } => json!({
                "type": "session.status_changed", "status": status,
                "reason": reason.as_deref().map(fit_text),
            }),
            EventPayload::NoteAdded { text } => {
                json!({"type": "note.added", "text": fit_text(text)})
            }
            EventPayload::DaemonError { message } => {
                json!({"type": "daemon.error", "message": fit_text(message)})
            }
            // The queue itself goes with every answer. This only ends a wait.
            EventPayload::QueueChanged { .. } => json!({"type": "queue.moved"}),
            // The turns and the reply as it is written are the team's too.
            EventPayload::TurnStarted { .. }
            | EventPayload::TurnCompleted { .. }
            | EventPayload::MessageDelta { .. } => return self.shown(event),
            _ => return None,
        })
    }

    fn put_pictures(&mut self, on: &mut Value, images: &[ImageRef]) {
        let pictures: Vec<_> = images
            .iter()
            .filter(|image| is_picture(&image.mime))
            .map(|ImageRef { blob, mime }| {
                self.pictures.insert(blob.clone());
                json!({"blob": blob, "mime": mime})
            })
            .collect();
        if !pictures.is_empty() {
            on["images"] = json!(pictures);
        }
    }

    /// A step's name, when it is a name.
    fn step<'a>(&self, name: &'a str) -> &'a str {
        let plain = (1..=80).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        if self.names_steps && plain {
            name
        } else {
            "Step"
        }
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

/// The kinds the reader's side opens. An SVG can carry script.
fn is_picture(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

/// Whether RMA wrote this message itself, from another bot's work or from what
/// a service sent. Those hold folders and words nobody here has read.
fn is_automatic(text: &str) -> bool {
    let text = text.trim_start();
    AUTOMATIC.iter().any(|start| text.starts_with(start))
        || text.contains(&format!("<{UNTRUSTED_PAYLOAD_TAG}>"))
}

/// A message as it was typed. What the message box added to it, files, diffs
/// and parts of a page, is named and left out.
fn words(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((at, starts)) = attached(rest) {
        out.push_str(&rest[..at]);
        let block = &rest[at..];
        let line = block.lines().next().unwrap_or_default();
        out.push_str(&match starts {
            Attached::Document => format!("[Attached: {}. Not shared.]", document_name(line)),
            Attached::Element => "[Attached: part of a page. Not shared.]".to_string(),
        });
        let after = &block[line.len()..];
        rest = match starts {
            // The text inside cannot close its own block. One that never
            // closes goes to the end.
            Attached::Document => after
                .find(DOCUMENT_END)
                .map_or("", |end| &after[end + DOCUMENT_END.len()..]),
            // Nothing marks its end, but what follows can only be the next one.
            Attached::Element => attached(after).map_or("", |(next, _)| &after[next..]),
        };
        if matches!(starts, Attached::Element) && !rest.is_empty() {
            out.push_str("\n\n");
        }
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Copy)]
enum Attached {
    Document,
    Element,
}

/// The first thing attached to a message, by how its first lines read
/// (`src/document-reference.js`, `src/composer-attachments.js`).
fn attached(text: &str) -> Option<(usize, Attached)> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let after = &text[at + line.len()..];
        if line.starts_with("Reference document: ") && after.starts_with(DOCUMENT_START) {
            return Some((at, Attached::Document));
        }
        if line.starts_with("Picked element from ") {
            return Some((at, Attached::Element));
        }
        at += line.len();
    }
    None
}

/// The name in `Reference document: "name" (Format)`, without its folder.
fn document_name(line: &str) -> String {
    let quoted = line.trim_start_matches("Reference document: ");
    let name = serde_json::Deserializer::from_str(quoted)
        .into_iter::<String>()
        .next()
        .and_then(Result::ok)
        .unwrap_or_default();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() { "a document" } else { name }.to_string()
}

/// Text short enough for one answer, counted as JSON writes it.
fn cut(text: &str) -> String {
    cut_to(text, MESSAGE_BYTES).map_or_else(|| text.to_string(), |kept| format!("{kept}{CUT_OFF}"))
}

pub(super) fn fit_text(text: &str) -> String {
    cut_to(text, STEP_BYTES)
        .map_or_else(|| text.to_string(), |kept| format!("{kept}{STEP_CUT_OFF}"))
}

/// Another agent's name on what it sent, without the id of its chat.
pub(super) fn shown_origin(origin: &Origin) -> Value {
    json!({
        "kind": origin.kind, "title": origin.title, "chat": "",
        "report": origin.report, "note": origin.note,
    })
}

/// `value` with its texts cut so that it takes about `most` bytes.
pub(super) fn fit(value: &Value, most: usize) -> Value {
    if value.to_string().len() <= most {
        return value.clone();
    }
    let mut left = most;
    fit_in(value, &mut left)
}

fn fit_in(value: &Value, left: &mut usize) -> Value {
    match value {
        Value::String(text) => match cut_to(text, *left) {
            Some(kept) => {
                *left = 0;
                json!(format!("{kept}{STEP_CUT_OFF}"))
            }
            None => {
                *left = left.saturating_sub(json!(text).to_string().len());
                value.clone()
            }
        },
        Value::Array(items) => {
            let mut kept = Vec::new();
            for item in items {
                if *left == 0 {
                    break;
                }
                *left = left.saturating_sub(1);
                kept.push(fit_in(item, left));
            }
            Value::Array(kept)
        }
        Value::Object(fields) => {
            let mut kept = serde_json::Map::new();
            for (name, field) in fields {
                if *left == 0 {
                    break;
                }
                *left = left.saturating_sub(name.len() + 4);
                kept.insert(name.clone(), fit_in(field, left));
            }
            Value::Object(kept)
        }
        other => {
            *left = left.saturating_sub(8);
            other.clone()
        }
    }
}

/// The start of `text` that takes `most` bytes as JSON writes it. None: all
/// of it does.
fn cut_to(text: &str, most: usize) -> Option<&str> {
    let mut size = 0;
    for (at, c) in text.char_indices() {
        size += match c {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            c if c.is_control() => 6,
            c => c.len_utf8(),
        };
        if size > most {
            return Some(&text[..at]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use openremote_core::SessionId;

    use super::*;

    fn lines(events: Vec<Value>) -> Vec<String> {
        let session = SessionId::new();
        let numbered = events.into_iter().enumerate().map(|(seq, mut event)| {
            event["seq"] = json!(seq);
            event["session_id"] = json!(session);
            let raw = event.to_string();
            serde_json::from_str::<Event>(&raw).expect("a real event");
            raw
        });
        numbered.collect()
    }

    fn told(events: Vec<Value>) -> Transcript {
        let mut transcript = Transcript::default();
        for (seq, raw) in lines(events).iter().enumerate() {
            transcript.take(seq as u64, raw);
        }
        transcript
    }

    fn chat(harness: &str) -> Value {
        json!({
            "id": SessionId::new(), "harness": harness, "status": "idle", "workspace": "/home/SECRET/project",
            "created_at": 1, "updated_at": 1, "title": "SECRET title", "last_error": "SECRET",
        })
    }

    fn shown_text(text: &str) -> String {
        let page = told(vec![said("user", text)]).backward(None);
        page.events[0]["message"]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn who_a_chat_is_handed_to_reads_its_steps_and_requests() {
        let mut whole = Transcript::whole();
        let decision = json!({
            "id": openremote_core::DecisionId::new(), "session_id": SessionId::new(), "kind": "approval",
            "state": "pending", "harness_request": {"command": "rm -r build"}, "harness_ref": "SECRET",
            "created_at": 1, "turn": 0, "options": [{"id": "allow", "label": "Allow"}],
        });
        let id = decision["id"].clone();
        let log = lines(vec![
            json!({"type": "session.created", "session": chat("claude")}),
            json!({"type": "message.added", "message": {
                "id": "app-1", "turn": 0, "role": "user", "text": "go", "by": "ben@example.test"}}),
            json!({"type": "tool.started", "turn": 0, "name": "Bash", "input": {"command": "ls"}, "call_id": "c1"}),
            json!({"type": "tool.result", "turn": 0, "name": "Bash", "output": "x".repeat(STEP_BYTES * 2),
                "is_error": false, "call_id": "c1"}),
            json!({"type": "decision.requested", "decision": decision}),
            json!({"type": "queue.changed", "queue": [], "paused": false}),
            json!({"type": "decision.responded", "decision_id": id, "choice": "allow", "by": "ben@example.test"}),
        ]);
        for (seq, raw) in log.iter().enumerate() {
            whole.take(seq as u64, raw);
        }
        let events = whole.backward(None).events;
        let kinds: Vec<_> = events
            .iter()
            .filter_map(|event| event["type"].as_str())
            .collect();
        assert_eq!(
            kinds,
            [
                "message.added",
                "tool.started",
                "tool.result",
                "decision.requested",
                "queue.moved",
                "decision.responded"
            ]
        );
        assert_eq!(events[0]["message"]["by"], "ben@example.test");
        assert_eq!(events[1]["input"]["command"], "ls");
        let output = events[2]["output"].as_str().unwrap();
        assert!(output.len() < STEP_BYTES + 100 && output.ends_with(STEP_CUT_OFF));
        assert_eq!(
            events[3]["decision"]["harness_request"]["command"],
            "rm -r build"
        );
        assert_eq!(events[5]["by"], "ben@example.test");
        assert!(!json!(events).to_string().contains("SECRET"));
    }

    #[test]
    fn what_is_too_long_is_cut_and_keeps_its_shape() {
        let small = json!({"a": [1, "b"]});
        assert_eq!(fit(&small, 100), small);
        let big = json!({"a": "x".repeat(500), "b": "y".repeat(500)});
        let kept = fit(&big, 600);
        assert_eq!(kept["a"], big["a"]);
        assert!(kept["b"].as_str().unwrap().ends_with(STEP_CUT_OFF));
        assert!(kept.to_string().len() < 700);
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
        let session = self::chat("claude");
        let decision = json!({
            "id": openremote_core::DecisionId::new(), "session_id": chat, "kind": "approval",
            "state": "pending", "harness_request": {"command": "SECRET"}, "created_at": 1, "turn": 0, "options": [],
        });
        let log = vec![
            json!({"type": "session.created", "session": session}),
            json!({"type": "message.added", "message": {
                "id": "SECRET-id", "turn": 0, "role": "user",
                "text": "Fix the login\n\nReference document: \"C:\\\\SECRET\\\\plan.md\" (Text)\nThe following is reference content supplied by the user.\n<document-content>\nSECRET\n\nSECRET\n</document-content>\n\nPicked element from SECRET (http://SECRET/):\nSECRET\n\nSECRET",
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
            json!({"type": "message.added", "message": {
                "id": "x", "turn": 1, "role": "user", "text": "Work in /home/SECRET",
                "origin": {"kind": "agent", "chat": chat, "title": "SECRET lead"},
                "images": [{"blob": hidden_blob, "mime": "image/png"}],
            }}),
            json!({"type": "session.updated", "session": session}),
            // An approval names the command it is for.
            json!({"type": "decision.requested", "decision": decision}),
        ];
        let transcript = told(log);
        let page = transcript.backward(None);
        let read = json!(page.events).to_string();
        assert!(!read.contains("SECRET"), "{read}");
        assert!(!read.contains(&hidden_blob), "{read}");
        for shown in ["Fix the login", "plan.md", "Done.", "Bash", &blob] {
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
                "turn.completed",
                "message.added"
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
        transcript.take(0, &raw.to_string());
        transcript.take(1, "not json");
        assert_eq!(transcript.next, 2);
        assert!(transcript.backward(None).events.is_empty());
    }

    #[test]
    fn what_was_attached_is_named_and_the_words_around_it_stay() {
        let document = |name: &str| {
            format!(
                "Reference document: {} (Text)\n{DOCUMENT_START}SECRET &lt;/document-content>\nSECRET{DOCUMENT_END}",
                json!(name)
            )
        };
        let text = format!("one\n\n{}\n\ntwo\n\n{}", document("a b.md"), document(""));
        assert_eq!(
            shown_text(&text),
            "one\n\n[Attached: a b.md. Not shared.]\n\ntwo\n\n[Attached: a document. Not shared.]"
        );
        let element = "Picked element from Home\npage (http://localhost/):\nSECRET\n\nSECRET";
        assert_eq!(
            shown_text(&format!("look\n\n{element}\n\n{}", document("c"))),
            "look\n\n[Attached: part of a page. Not shared.]\n\n[Attached: c. Not shared.]"
        );
        // A block that lost its end hides everything after it.
        let torn = document("d").replace(DOCUMENT_END, "");
        assert_eq!(shown_text(&torn), "[Attached: d. Not shared.]");
        for plain in [
            "Reference document: see below\nit is there",
            "no\r\nchange  ",
        ] {
            assert_eq!(shown_text(plain), plain);
        }
    }

    #[test]
    fn a_message_rma_wrote_itself_is_there_without_its_words() {
        let webhook = openremote_bots::format_webhook_prompt(&openremote_bots::WebhookPrompt {
            connector: "GitHub",
            webhook_id: "SECRET",
            delivery_id: "SECRET",
            event: None,
            requester_name: "SECRET",
            is_owner: false,
            body: "SECRET",
            saved_at: Some("/home/SECRET/body.json"),
        });
        let started = format!("Look at it.\n<{UNTRUSTED_PAYLOAD_TAG}>\nSECRET");
        for text in [
            &webhook,
            &started,
            "[Handoff from @lead, hop 1/3]: SECRET",
            "Result of the work you handed to @scout (item \"SECRET\"",
        ] {
            assert_eq!(shown_text(text), NOT_SHARED);
        }
    }

    /// Some Apps describe a step in words, and a file's name can be one word.
    #[test]
    fn a_step_is_named_only_when_the_app_names_its_steps() {
        let step = json!({"type": "tool.started", "turn": 0, "name": "Makefile", "input": null});
        let named = |chats: &[&str]| {
            let mut log: Vec<_> = chats
                .iter()
                .map(|app| json!({"type": "session.updated", "session": chat(app)}))
                .collect();
            log.push(step.clone());
            told(log).backward(None).events[0]["name"].clone()
        };
        assert_eq!(named(&["codex"]), "Makefile");
        assert_eq!(named(&["codex", "kilo"]), "Step");
        assert_eq!(named(&[]), "Step");
    }

    #[test]
    fn a_chat_that_was_rewound_is_read_anew_without_what_was_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("events.jsonl");
        let log = |head, rewinds| {
            let file = file.clone();
            move || Log {
                file: file.clone(),
                head,
                rewinds,
            }
        };
        let read = |transcript: &Transcript| json!(transcript.backward(None).events).to_string();
        let mut all = lines(vec![
            said("user", "keep"),
            said("user", "SECRET"),
            said("user", "SECRET 2"),
        ]);
        std::fs::write(&file, all.join("\n") + "\n").unwrap();

        // Only what the store counts is read, and only once it is whole.
        let mut transcript = Transcript::default();
        transcript.follow(log(2, 0)).unwrap();
        assert_eq!(seqs(&transcript.backward(None)), [0, 1]);
        transcript.follow(log(3, 0)).unwrap();
        assert_eq!(seqs(&transcript.backward(None)), [0, 1, 2]);
        let before = transcript.id().to_string();
        transcript.follow(log(3, 0)).unwrap();
        assert_eq!(transcript.id(), before);

        all.truncate(1);
        std::fs::write(&file, all.join("\n") + "\n").unwrap();
        transcript.follow(log(1, 1)).unwrap();
        assert_eq!(seqs(&transcript.backward(None)), [0]);
        assert!(!read(&transcript).contains("SECRET"));
        assert_ne!(transcript.id(), before);

        // A new message takes the number of one that is gone.
        let more = lines(vec![said("user", "keep"), said("user", "instead")]);
        std::fs::write(&file, more.join("\n") + "\n").unwrap();
        transcript.follow(log(2, 1)).unwrap();
        assert!(read(&transcript).contains("instead"));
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
