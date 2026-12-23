//! An App that speaks Messages, on a server that speaks Responses.
//!
//! For a ChatGPT plan, pass the translated body through [`super::plan::prepare`]
//! as well. The answer comes back through this module's [`Stream`] alone.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::messages_in::{self, Choice, Step};
use super::messages_out::MessagesWriter;
use super::usage::Tokens;
use super::{ModelLimits, Part, Reply, SseEvent, Translated, Translator, UpstreamError, WireError};

pub fn request(body: Value, model: &ModelLimits) -> Result<Translated, WireError> {
    let request = messages_in::read(&body)?;
    let mut instructions = Vec::new();
    let mut input = Vec::new();
    for step in request.steps {
        match step {
            Step::System(text) if input.is_empty() => instructions.push(text),
            Step::System(text) => input.push(json!({"role":"developer","content":text})),
            Step::User(parts) => {
                input.push(json!({"role":"user","content":render(parts, model)}));
            }
            // Plain text: an output_text part would need a stored message's ID.
            Step::Assistant(text) => {
                if !text.is_empty() {
                    input.push(json!({"role":"assistant","content":text}));
                }
            }
            Step::Call {
                id,
                name,
                arguments,
            } => input.push(json!({"type":"function_call","call_id":id,"name":name,
                "arguments":arguments})),
            Step::Result { id, parts } => {
                let parts = render(parts, model);
                let words: Option<Vec<_>> = parts.iter().map(|p| p["text"].as_str()).collect();
                let output = match words {
                    Some(words) => json!(words.join("\n")),
                    None => json!(parts),
                };
                input.push(json!({"type":"function_call_output","call_id":id,"output":output}));
            }
        }
    }
    let mut out = json!({
        "model": model.model(&body)?,
        "input": input,
        "stream": true,
        "store": false,
    });
    if !instructions.is_empty() {
        out["instructions"] = json!(instructions.join("\n\n"));
    }
    if !request.tools.is_empty() {
        out["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({"type":"function","name":tool.name,"description":tool.description,
                    "parameters":tool.schema,"strict":false})
            })
            .collect();
        match request.choice {
            None => {}
            Some(Choice::Auto) => out["tool_choice"] = json!("auto"),
            Some(Choice::None) => out["tool_choice"] = json!("none"),
            Some(Choice::Required) => out["tool_choice"] = json!("required"),
            Some(Choice::Tool(name)) => {
                out["tool_choice"] = json!({"type":"function","name":name});
            }
        }
        if request.one_call_at_a_time {
            out["parallel_tool_calls"] = json!(false);
        }
    }
    if let (Some(effort), false) = (request.effort, model.reasoning == Some(false)) {
        out["reasoning"] = json!({"effort":effort});
    }
    if let Some(schema) = request.schema {
        out["text"] = json!({"format":{"type":"json_schema","name":"result","schema":schema}});
    }
    // Responses has no stop sequences. Dropping one would change the answer.
    if super::is_set(&body["stop_sequences"]) {
        return Err(WireError::invalid(
            "This model source does not support stop sequences.",
        ));
    }
    if let Some(limit) = model.output(request.max_tokens, &out) {
        // OpenAI refuses a lower ceiling than this.
        out["max_output_tokens"] = json!(limit.max(16));
    }
    Ok(Translated {
        body: out,
        reply: Reply::new(&body, request.names),
    })
}

fn render(parts: Vec<Part>, model: &ModelLimits) -> Vec<Value> {
    parts
        .into_iter()
        .map(|part| match part.for_model(model) {
            Part::Text(text) => json!({"type":"input_text","text":text}),
            Part::Image(url) => json!({"type":"input_image","image_url":url}),
            Part::Pdf { name, data } => {
                json!({"type":"input_file","filename":name,"file_data":data})
            }
        })
        .collect()
}

/// The server's refusal, as the status and body for the App.
pub fn error(status: u16, body: &[u8]) -> (u16, Value) {
    let error = UpstreamError::parse(status, body);
    (error.status, error.messages())
}

pub struct Stream {
    writer: MessagesWriter,
    reply: Reply,
    /// Items whose text already went out piece by piece.
    texts: HashSet<u64>,
    calls: HashSet<String>,
    incomplete_call: bool,
}

impl Stream {
    pub fn new(reply: Reply) -> Self {
        Self {
            writer: MessagesWriter::new(reply.model.clone()),
            reply,
            texts: HashSet::new(),
            calls: HashSet::new(),
            incomplete_call: false,
        }
    }

    fn event(&mut self, event: &Value) {
        let index = event["output_index"].as_u64().unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "response.created" => self.writer.start(),
            "response.output_text.delta" | "response.refusal.delta" => {
                if let Some(text) = event["delta"].as_str() {
                    self.texts.insert(index);
                    self.writer.text(text);
                }
            }
            "response.output_item.done" => self.item(&event["item"], index),
            "response.completed" => self.end(&event["response"], None),
            "response.incomplete" => {
                let reason = match event["response"]["incomplete_details"]["reason"].as_str() {
                    Some("content_filter") => "refusal",
                    _ => "max_tokens",
                };
                self.end(&event["response"], Some(reason));
            }
            "response.failed" | "error" => self.writer.fail(&UpstreamError::event(event)),
            "response.cancelled" => self.writer.fail(&UpstreamError::cut_off()),
            // An error object without a type, as some proxies send.
            _ if event["error"].is_object() => self.writer.fail(&UpstreamError::event(event)),
            _ => {}
        }
    }

    fn item(&mut self, item: &Value, index: u64) {
        match item["type"].as_str() {
            Some("message") if self.texts.insert(index) => {
                for part in item["content"].as_array().into_iter().flatten() {
                    let text = part["text"].as_str().or_else(|| part["refusal"].as_str());
                    self.writer.text(text.unwrap_or_default());
                }
            }
            Some("function_call") => {
                let id = item["call_id"].as_str().unwrap_or_default();
                let name = item["name"].as_str().unwrap_or_default();
                let arguments = match item["arguments"].as_str().unwrap_or_default() {
                    "" if item["status"] != "incomplete" => "{}",
                    arguments => arguments,
                };
                let whole = serde_json::from_str::<Value>(arguments).is_ok_and(|a| a.is_object());
                if id.is_empty() || name.is_empty() || !whole {
                    self.incomplete_call = true;
                } else if self.calls.insert(id.to_owned()) {
                    let name = self.reply.names.original(name).name;
                    self.writer.call(id, &name, arguments);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, response: &Value, early: Option<&str>) {
        // Servers that skip the item events still list the items here.
        // Their positions need not match the events' numbers, so text that
        // already went out is told by there being any.
        let spoken = !self.texts.is_empty();
        for (index, item) in (0..).zip(response["output"].as_array().into_iter().flatten()) {
            if !(spoken && item["type"] == "message") {
                self.item(item, index);
            }
        }
        if self.incomplete_call && early.is_none() {
            self.writer.fail(&UpstreamError::bad_call());
        } else {
            self.writer.end(early, Tokens::parse(&response["usage"]));
        }
    }
}

impl Translator for Stream {
    fn push(&mut self, event: SseEvent) -> Vec<SseEvent> {
        if self.writer.ended() || event.is_done() || event.data.trim().is_empty() {
            return Vec::new();
        }
        match event.json() {
            Some(event) => self.event(&event),
            None => self.writer.fail(&UpstreamError::unreadable()),
        }
        self.writer.take()
    }

    fn finish(&mut self) -> Vec<SseEvent> {
        if !self.writer.ended() {
            self.writer.fail(&UpstreamError::cut_off());
        }
        self.writer.take()
    }

    fn whole(&mut self, body: Value) -> Vec<SseEvent> {
        if !self.writer.ended() {
            self.event(&whole_event(body));
        }
        self.finish()
    }
}

/// The last event of the stream that this whole response would have been.
pub(super) fn whole_event(body: Value) -> Value {
    let kind = match body["status"].as_str() {
        Some("incomplete") => "response.incomplete",
        Some("completed") => "response.completed",
        None if body["output"].is_array() => "response.completed",
        _ => "response.failed",
    };
    json!({"type":kind,"response":body})
}
