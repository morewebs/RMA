//! An App that speaks Messages, on a server that speaks Chat Completions.

use serde_json::{Value, json};

use super::chat_in::{ChatReader, Piece, Stop};
use super::chat_out::{self, ChatHistory};
use super::messages_in::{self, Choice, Step};
use super::messages_out::MessagesWriter;
use super::{ModelLimits, Reply, SseEvent, Translated, Translator, UpstreamError, WireError};

pub fn request(body: Value, model: &ModelLimits) -> Result<Translated, WireError> {
    let request = messages_in::read(&body)?;
    let mut history = ChatHistory::default();
    for step in request.steps {
        match step {
            Step::System(text) => history.system(text),
            Step::User(parts) => history.user(parts, model),
            Step::Assistant(text) => history.assistant(&text),
            Step::Call {
                id,
                name,
                arguments,
            } => history.call(id, &name, &arguments),
            Step::Result { id, parts } => history.result(&id, parts, model),
        }
    }
    let mut out = chat_out::body(model.model(&body)?, history.finish());
    if !request.tools.is_empty() {
        out["tools"] = request
            .tools
            .iter()
            .map(|tool| chat_out::tool(&tool.name, tool.description, tool.schema))
            .collect();
        match request.choice {
            None => {}
            Some(Choice::Auto) => out["tool_choice"] = json!("auto"),
            Some(Choice::None) => out["tool_choice"] = json!("none"),
            Some(Choice::Required) => out["tool_choice"] = json!("required"),
            Some(Choice::Tool(name)) => out["tool_choice"] = chat_out::one_tool(&name),
        }
        if request.one_call_at_a_time {
            out["parallel_tool_calls"] = json!(false);
        }
    }
    if let (Some(effort), Some(true)) = (request.effort, model.reasoning) {
        out["reasoning_effort"] = json!(effort);
    }
    if let Some(schema) = request.schema {
        out["response_format"] =
            json!({"type":"json_schema","json_schema":{"name":"result","schema":schema}});
    }
    for (from, to) in [
        ("temperature", "temperature"),
        ("top_p", "top_p"),
        ("stop_sequences", "stop"),
    ] {
        if super::is_set(&body[from]) {
            out[to] = body[from].clone();
        }
    }
    if let Some(limit) = model.output(request.max_tokens, &out) {
        out["max_tokens"] = json!(limit);
    }
    Ok(Translated {
        body: out,
        reply: Reply::new(&body, request.names),
    })
}

/// The server's refusal, as the status and body for the App.
pub fn error(status: u16, body: &[u8]) -> (u16, Value) {
    let error = UpstreamError::parse(status, body);
    (error.status, error.messages())
}

pub struct Stream {
    reader: ChatReader,
    writer: MessagesWriter,
    reply: Reply,
}

impl Stream {
    pub fn new(reply: Reply) -> Self {
        Self {
            reader: ChatReader::default(),
            writer: MessagesWriter::new(reply.model.clone()),
            reply,
        }
    }

    fn write(&mut self, pieces: Vec<Piece>) -> Vec<SseEvent> {
        for piece in pieces {
            match piece {
                Piece::Text(text) => self.writer.text(&text),
                Piece::Failed(error) => self.writer.fail(&error),
                Piece::End { calls, stop, usage } => {
                    for call in calls {
                        let name = self.reply.names.original(&call.name).name;
                        self.writer.call(&call.id, &name, &call.arguments);
                    }
                    let early = match stop {
                        Stop::Done => None,
                        Stop::Length => Some("max_tokens"),
                        Stop::Filtered => Some("refusal"),
                    };
                    self.writer.end(early, usage);
                }
            }
        }
        self.writer.take()
    }
}

impl Translator for Stream {
    fn push(&mut self, event: SseEvent) -> Vec<SseEvent> {
        let pieces = self.reader.push(&event);
        self.write(pieces)
    }

    fn finish(&mut self) -> Vec<SseEvent> {
        let pieces = self.reader.finish();
        self.write(pieces)
    }

    fn whole(&mut self, body: Value) -> Vec<SseEvent> {
        let pieces = self.reader.whole(&body);
        self.write(pieces)
    }
}
