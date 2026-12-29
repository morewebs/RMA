//! What of a chat's events goes with it: what was said, thought and done, each
//! at its own time. Costs, requests, the queue and what the App said about
//! itself belong to the conversation that stays behind.

use std::collections::{BTreeMap, BTreeSet};

use openremote_core::{ChatMessage, Event, EventPayload, ImageRef, MediaRef, MessageRole, Shown};

pub(super) type Dated = (Option<i64>, EventPayload);

/// Whether an event of this kind may come with a chat.
pub(super) fn travels(payload: &EventPayload) -> bool {
    matches!(
        payload,
        EventPayload::TurnStarted { .. }
            | EventPayload::TurnCompleted { .. }
            | EventPayload::MessageAdded { .. }
            | EventPayload::ReasoningAdded { .. }
            | EventPayload::ToolStarted { .. }
            | EventPayload::ToolResult { .. }
            | EventPayload::NoteAdded { .. }
    )
}

/// The pieces an App streams, for a turn it never gave the whole of.
#[derive(Default)]
struct Pieces {
    text: String,
    at: Option<i64>,
}

impl Pieces {
    fn add(&mut self, at: Option<i64>, more: &str) {
        self.at = self.at.or(at);
        self.text.push_str(more);
    }

    fn take(&mut self) -> Option<(Option<i64>, String)> {
        let Self { text, at } = std::mem::take(self);
        (!text.trim().is_empty()).then_some((at, text))
    }
}

/// The events to send, in order.
pub(super) fn of(events: Vec<Event>) -> Vec<Dated> {
    let mut said = BTreeSet::new();
    let mut thought = BTreeSet::new();
    for event in &events {
        match &event.payload {
            EventPayload::MessageAdded { message } if message.role == MessageRole::Assistant => {
                said.insert(message.turn);
            }
            EventPayload::ReasoningAdded { turn, .. } => {
                thought.insert(*turn);
            }
            _ => {}
        }
    }
    let mut out: Vec<Dated> = Vec::new();
    let mut words = Pieces::default();
    let mut thoughts = Pieces::default();
    let mut open = 0;
    for event in events {
        let at = event.at;
        match event.payload {
            EventPayload::MessageDelta { turn, text } => {
                if !said.contains(&turn) {
                    open = turn;
                    words.add(at, &text);
                }
            }
            EventPayload::ReasoningDelta { turn, text } => {
                if !thought.contains(&turn) {
                    open = turn;
                    thoughts.add(at, &text);
                }
            }
            payload if travels(&payload) => {
                settle(&mut out, open, &mut thoughts, &mut words);
                out.push((at, without_artifacts(payload)));
            }
            _ => {}
        }
    }
    settle(&mut out, open, &mut thoughts, &mut words);
    out
}

fn settle(out: &mut Vec<Dated>, turn: u64, thoughts: &mut Pieces, words: &mut Pieces) {
    if let Some((at, text)) = thoughts.take() {
        out.push((at, EventPayload::ReasoningAdded { turn, text }));
    }
    if let Some((at, text)) = words.take() {
        let message = ChatMessage {
            id: format!("moved-{}", out.len()),
            turn,
            role: MessageRole::Assistant,
            text,
            origin: None,
            by: None,
            images: Vec::new(),
            media: Vec::new(),
        };
        out.push((at, EventPayload::MessageAdded { message }));
    }
}

/// An artifact is kept by the computer it was made on.
fn without_artifacts(mut payload: EventPayload) -> EventPayload {
    if let EventPayload::ToolResult { shown, .. } = &mut payload {
        shown.retain(|shown| !matches!(shown, Shown::Artifact { .. }));
    }
    payload
}

/// The pictures and media these events name, each once, with their types.
pub(super) fn blobs(events: &[Dated]) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    let mut image = |image: &ImageRef| {
        all.insert(image.blob.clone(), image.mime.clone());
    };
    let mut media: Vec<&MediaRef> = Vec::new();
    for (_, payload) in events {
        match payload {
            EventPayload::MessageAdded { message } => {
                message.images.iter().for_each(&mut image);
                media.extend(&message.media);
            }
            EventPayload::ToolResult { images, shown, .. } => {
                images.iter().for_each(&mut image);
                media.extend(shown.iter().filter_map(|shown| match shown {
                    Shown::Media { media } => Some(media),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    all.extend(media.into_iter().map(|m| (m.blob.clone(), m.mime.clone())));
    all
}
