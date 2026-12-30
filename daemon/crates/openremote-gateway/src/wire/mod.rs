//! Translators between the three formats model servers speak: Anthropic
//! Messages, OpenAI Responses and OpenAI Chat Completions.
//!
//! Each pair module has the same shape. `request` turns the App's request into
//! the server's and returns it with the [`Reply`] its answer needs. `Stream`
//! turns the server's events back, one at a time. `error` turns a refused
//! request's body into the App's error format.
//!
//! The upstream request always asks for a stream. For an App that asked for a
//! whole answer, see [`Reply::wants_stream`] and [`collect`].

mod agents;
mod chat_in;
mod chat_out;
pub mod collect;
mod error;
mod messages_in;
mod messages_out;
pub mod messages_to_chat;
pub mod messages_to_responses;
mod names;
pub mod plan;
pub mod probe;
pub mod responses_to_chat;
mod sse;
mod usage;

#[cfg(test)]
mod tests;

pub use error::{PLAN_LIMIT_MESSAGE, UpstreamError, WireError};
pub use messages_out::ping as messages_ping;
pub use names::{ToolKind, ToolName, ToolNames};
pub use sse::{SseDecoder, SseEvent};

use serde_json::Value;

/// The formats a chat model can be reached in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Messages,
    Responses,
    Chat,
}

/// What is known about the chosen model. Every `None` means unknown, and an
/// unknown never becomes a guess that could make the server refuse a request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelLimits {
    /// The model's name on the server. Empty keeps the name the App sent.
    pub id: String,
    pub context: Option<u64>,
    pub max_output: Option<u64>,
    /// `Some(false)` replaces images with a note the model can read.
    pub images: Option<bool>,
    /// Whether the model takes a reasoning effort. Chat Completions servers
    /// only get one on `Some(true)`, because several refuse the field.
    pub reasoning: Option<bool>,
}

impl ModelLimits {
    pub fn named(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    fn model<'a>(&'a self, asked: &'a Value) -> Result<&'a str, WireError> {
        if !self.id.is_empty() {
            return Ok(&self.id);
        }
        asked["model"]
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| WireError::invalid("The request names no model."))
    }

    /// The reply ceiling to send. Apps ask for far more than small models have,
    /// and some servers refuse a request whose prompt and ceiling together
    /// exceed the context, so a large ceiling is only sent when it can be fitted.
    fn output(&self, asked: Option<u64>, prompt: &Value) -> Option<u64> {
        const SAFE_UNKNOWN: u64 = 8192;
        const LEAST: u64 = 1024;
        let asked = asked?;
        if self.context.is_none() && self.max_output.is_none() {
            return (asked <= SAFE_UNKNOWN).then_some(asked);
        }
        let mut limit = asked.min(self.max_output.unwrap_or(u64::MAX));
        if let Some(context) = self.context {
            let room = context.saturating_sub(estimate_tokens(prompt));
            limit = limit.min(room.max(LEAST));
        }
        Some(limit)
    }
}

/// A translated request, and what is needed to read its answer.
#[derive(Clone, Debug)]
pub struct Translated {
    pub body: Value,
    pub reply: Reply,
}

/// Carried from a request to the [`Translator`] for its answer.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    /// The model name the App used, repeated back to it.
    pub model: String,
    /// False when the App asked for one whole answer.
    pub wants_stream: bool,
    pub names: ToolNames,
}

impl Reply {
    fn new(body: &Value, names: ToolNames) -> Self {
        Self {
            model: body["model"].as_str().unwrap_or_default().to_owned(),
            wants_stream: body["stream"] == true,
            names,
        }
    }
}

/// Turns the server's events into the App's. After an error or the end of the
/// answer it returns nothing more.
pub trait Translator: Send {
    fn push(&mut self, event: SseEvent) -> Vec<SseEvent>;

    /// The server closed the connection. If its answer had not ended, the App
    /// gets an error event, never the part of a tool call that arrived.
    fn finish(&mut self) -> Vec<SseEvent>;

    /// For a server that answered with one JSON body although a stream was
    /// asked for.
    fn whole(&mut self, body: Value) -> Vec<SseEvent>;
}

/// A rough, deliberately high count of the tokens in a request. Attached files
/// count as a fixed amount.
pub fn estimate_tokens(value: &Value) -> u64 {
    const ATTACHMENT: u64 = 1500;
    fn text(s: &str) -> u64 {
        if s.starts_with("data:") {
            ATTACHMENT
        } else {
            s.len() as u64 / 3 + 1
        }
    }
    match value {
        Value::String(s) => text(s),
        Value::Array(items) => items.iter().map(estimate_tokens).sum(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| match (key.as_str(), value) {
                ("data" | "file_data", Value::String(s)) if s.len() > 4096 => ATTACHMENT,
                _ => text(key) + estimate_tokens(value),
            })
            .sum(),
        _ => 1,
    }
}

/// One piece of content, whichever format it came from.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    /// An https or data address.
    Image(String),
    Pdf {
        name: String,
        /// A data address.
        data: String,
    },
}

impl Part {
    /// Stands in for content that cannot be passed on. Apps replay the whole
    /// conversation each turn, so refusing one old attachment would fail every
    /// later request. The model reads the note and can say so.
    fn note(what: &str) -> Self {
        Self::Text(note(what))
    }

    fn pdf(name: Option<&str>, data: String) -> Self {
        let mut name = name.unwrap_or("document").to_owned();
        if !name.to_ascii_lowercase().ends_with(".pdf") {
            name.push_str(".pdf");
        }
        Self::Pdf { name, data }
    }

    fn for_model(self, model: &ModelLimits) -> Self {
        match self {
            Self::Image(_) if model.images == Some(false) => {
                Self::note("an image, because this model cannot read images")
            }
            part => part,
        }
    }
}

fn note(what: &str) -> String {
    format!("[RMA could not pass on {what}]")
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

fn is_set(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}
