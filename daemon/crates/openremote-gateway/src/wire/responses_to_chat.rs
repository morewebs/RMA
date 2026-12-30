//! An App that speaks Responses, on a server that speaks Chat Completions.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::chat_in::{Call, ChatReader, Piece, Stop};
use super::chat_out::{self, ChatHistory};
use super::usage::Tokens;
use super::{
    ModelLimits, Part, Reply, SseEvent, ToolKind, ToolNames, Translated, Translator, UpstreamError,
    WireError, agents, new_id,
};

pub fn request(mut body: Value, model: &ModelLimits) -> Result<Translated, WireError> {
    refuse_stored_state(&body)?;
    agents::open_request(&mut body);
    let mut names = ToolNames::default();
    let mut tools = Vec::new();
    add_tools(&mut tools, &mut names, None, &body["tools"])?;

    let mut history = ChatHistory::default();
    if let Some(text) = body["instructions"].as_str().filter(|t| !t.is_empty()) {
        history.system(text.to_owned());
    }
    match &body["input"] {
        Value::String(text) => history.user(vec![Part::Text(text.clone())], model),
        Value::Array(items) => {
            for item in items {
                if item["type"] == "additional_tools" {
                    add_tools(&mut tools, &mut names, None, &item["tools"])?;
                }
            }
            for item in items {
                add_item(&mut history, &mut names, item, model)?;
            }
        }
        _ => return Err(WireError::invalid("The request has no input.")),
    }

    let messages = history.finish();
    if messages.is_empty() {
        return Err(WireError::invalid("The request has no input."));
    }
    let mut out = chat_out::body(model.model(&body)?, messages);
    if !tools.is_empty() {
        out["tools"] = json!(tools);
        if let Some(choice) = tool_choice(&body["tool_choice"], &mut names)? {
            out["tool_choice"] = choice;
        }
        if body["parallel_tool_calls"] == false {
            out["parallel_tool_calls"] = json!(false);
        }
    }
    if let (Some(effort), Some(true)) = (body["reasoning"]["effort"].as_str(), model.reasoning) {
        out["reasoning_effort"] = json!(effort);
    }
    let format = &body["text"]["format"];
    match format["type"].as_str() {
        None | Some("text") => {}
        Some("json_object") => out["response_format"] = json!({"type":"json_object"}),
        Some("json_schema") => {
            let mut schema = json!({
                "name": format["name"].as_str().unwrap_or("result"),
                "schema": format["schema"],
            });
            for field in ["strict", "description"] {
                if !format[field].is_null() {
                    schema[field] = format[field].clone();
                }
            }
            out["response_format"] = json!({"type":"json_schema","json_schema":schema});
        }
        Some(_) => return Err(WireError::invalid("The answer format is not supported.")),
    }
    for field in ["temperature", "top_p"] {
        if !body[field].is_null() {
            out[field] = body[field].clone();
        }
    }
    if let Some(limit) = model.output(body["max_output_tokens"].as_u64(), &out) {
        out["max_tokens"] = json!(limit);
    }
    Ok(Translated {
        body: out,
        reply: Reply::new(&body, names),
    })
}

/// These name a conversation kept on OpenAI's servers, which no other server
/// has. Ignoring one would answer without the conversation.
pub(super) fn refuse_stored_state(body: &Value) -> Result<(), WireError> {
    for field in [
        "previous_response_id",
        "conversation",
        "prompt",
        "background",
    ] {
        if super::is_set(&body[field]) {
            return Err(WireError::invalid(format!(
                "This model source does not support {field}."
            )));
        }
    }
    Ok(())
}

fn add_tools(
    out: &mut Vec<Value>,
    names: &mut ToolNames,
    namespace: Option<&str>,
    tools: &Value,
) -> Result<(), WireError> {
    for tool in tools.as_array().into_iter().flatten() {
        let kind = tool["type"].as_str().unwrap_or("unknown");
        let name = tool["name"].as_str().unwrap_or(kind);
        let description = tool["description"].as_str().unwrap_or_default();
        match kind {
            "function" => {
                let sent = names.add(namespace, name, ToolKind::Function);
                let none = json!({"type":"object","properties":{}});
                let schema = match &tool["parameters"] {
                    Value::Null => &none,
                    schema => schema,
                };
                out.push(chat_out::tool(&sent, description, schema));
            }
            "custom" => {
                let sent = names.add(namespace, name, ToolKind::Custom);
                let mut description = description.to_owned();
                if let Some(grammar) = tool["format"]["definition"].as_str() {
                    description.push_str("\n\nThe input must follow this grammar:\n");
                    description.push_str(grammar);
                }
                let schema = json!({"type":"object",
                    "properties":{"input":{"type":"string","description":"The tool's whole input"}},
                    "required":["input"]});
                out.push(chat_out::tool(&sent, &description, &schema));
            }
            "namespace" if namespace.is_none() => {
                add_tools(out, names, Some(name), &tool["tools"])?;
            }
            _ => return Err(WireError::tool(name, kind)),
        }
    }
    Ok(())
}

fn tool_choice(choice: &Value, names: &mut ToolNames) -> Result<Option<Value>, WireError> {
    if choice.is_null() {
        return Ok(None);
    }
    if let Some(word) = choice.as_str() {
        return Ok(Some(json!(word)));
    }
    let kind = match choice["type"].as_str() {
        Some("function") => ToolKind::Function,
        Some("custom") => ToolKind::Custom,
        _ => return Err(WireError::invalid("The tool choice is not supported.")),
    };
    let sent = names.add(
        choice["namespace"].as_str(),
        required(choice, "name")?,
        kind,
    );
    Ok(Some(chat_out::one_tool(&sent)))
}

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a str, WireError> {
    value[field]
        .as_str()
        .ok_or_else(|| WireError::invalid(format!("An input item is missing its {field}.")))
}

fn add_item(
    history: &mut ChatHistory,
    names: &mut ToolNames,
    item: &Value,
    model: &ModelLimits,
) -> Result<(), WireError> {
    let kind = item["type"].as_str().unwrap_or("message");
    match kind {
        "message" => {
            let parts = content(&item["content"])?;
            match item["role"].as_str() {
                Some("system" | "developer") => {
                    let text = words(parts);
                    if !text.is_empty() {
                        history.system(text);
                    }
                }
                Some("user") => history.user(parts, model),
                Some("assistant") => history.assistant(&words(parts)),
                _ => return Err(WireError::invalid("A message has an unknown role.")),
            }
        }
        "function_call" | "custom_tool_call" => {
            let custom = kind == "custom_tool_call";
            let tool = if custom {
                ToolKind::Custom
            } else {
                ToolKind::Function
            };
            let name = names.add(item["namespace"].as_str(), required(item, "name")?, tool);
            let arguments = if custom {
                json!({"input": required(item, "input")?}).to_string()
            } else {
                match required(item, "arguments")? {
                    "" => "{}".to_owned(),
                    arguments => arguments.to_owned(),
                }
            };
            history.call(required(item, "call_id")?.to_owned(), &name, &arguments);
        }
        "function_call_output" | "custom_tool_call_output" => {
            let parts = content(&item["output"])?;
            history.result(required(item, "call_id")?, parts, model);
        }
        // Reasoning is written for the model that made it, and the tools were
        // already read.
        "reasoning" | "additional_tools" => {}
        "item_reference" => {
            return Err(WireError::invalid(
                "This model source does not support stored items.",
            ));
        }
        other => history.user(vec![Part::note(&format!("a {other} item"))], model),
    }
    Ok(())
}

fn words(parts: Vec<Part>) -> String {
    parts
        .into_iter()
        .filter_map(|part| match part {
            Part::Text(text) => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn content(content: &Value) -> Result<Vec<Part>, WireError> {
    if let Some(text) = content.as_str() {
        return Ok(vec![Part::Text(text.to_owned())]);
    }
    let parts = content
        .as_array()
        .ok_or_else(|| WireError::invalid("An input item has no readable content."))?;
    parts
        .iter()
        .map(|part| {
            Ok(match part["type"].as_str().unwrap_or("unknown") {
                "input_text" | "output_text" | "text" => {
                    Part::Text(required(part, "text")?.to_owned())
                }
                "refusal" => Part::Text(required(part, "refusal")?.to_owned()),
                "input_image" => match part["image_url"].as_str() {
                    Some(url) => Part::Image(url.to_owned()),
                    None => Part::note("an image stored on OpenAI's servers"),
                },
                "input_file" => match part["file_data"].as_str() {
                    Some(data) => Part::pdf(part["filename"].as_str(), data.to_owned()),
                    None => Part::note("a file that was not included"),
                },
                other => Part::note(&format!("an {other} part")),
            })
        })
        .collect()
}

/// The server's refusal, as the status and body for the App.
pub fn error(status: u16, body: &[u8]) -> (u16, Value) {
    let error = UpstreamError::parse(status, body);
    (error.status, error.responses())
}

pub struct Stream {
    reader: ChatReader,
    reply: Reply,
    id: String,
    created: u64,
    sequence: u64,
    started: bool,
    /// The message being written: its ID and the text so far.
    message: Option<(String, String)>,
    output: Vec<Value>,
    out: Vec<SseEvent>,
}

impl Stream {
    pub fn new(reply: Reply) -> Self {
        Self {
            reader: ChatReader::default(),
            reply,
            id: new_id("resp_"),
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |now| now.as_secs()),
            sequence: 0,
            started: false,
            message: None,
            output: Vec::new(),
            out: Vec::new(),
        }
    }

    fn emit(&mut self, mut value: Value) {
        value["sequence_number"] = json!(self.sequence);
        self.sequence += 1;
        self.out.push(SseEvent::typed(&value));
    }

    fn response(&self, status: &str, usage: Option<Tokens>) -> Value {
        json!({
            "id": self.id,
            "object": "response",
            "created_at": self.created,
            "status": status,
            "model": self.reply.model,
            "output": self.output,
            "error": null,
            "incomplete_details": null,
            "usage": usage.map(Tokens::responses),
        })
    }

    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        for kind in ["response.created", "response.in_progress"] {
            let response = self.response("in_progress", None);
            self.emit(json!({"type":kind,"response":response}));
        }
    }

    fn text(&mut self, text: &str) {
        self.start();
        let index = self.output.len();
        if self.message.is_none() {
            let id = new_id("msg_");
            self.emit(json!({"type":"response.output_item.added","output_index":index,
                "item":{"type":"message","id":id,"role":"assistant","status":"in_progress","content":[]}}));
            self.emit(json!({"type":"response.content_part.added","item_id":id,
                "output_index":index,"content_index":0,
                "part":{"type":"output_text","text":"","annotations":[]}}));
            self.message = Some((id, String::new()));
        }
        if let Some((id, so_far)) = &mut self.message {
            so_far.push_str(text);
            let id = id.clone();
            self.emit(json!({"type":"response.output_text.delta","item_id":id,
                "output_index":index,"content_index":0,"delta":text}));
        }
    }

    fn close_text(&mut self) {
        let Some((id, text)) = self.message.take() else {
            return;
        };
        let index = self.output.len();
        let part = json!({"type":"output_text","text":text,"annotations":[]});
        self.emit(json!({"type":"response.output_text.done","item_id":id,
            "output_index":index,"content_index":0,"text":text}));
        self.emit(json!({"type":"response.content_part.done","item_id":id,
            "output_index":index,"content_index":0,"part":part}));
        self.done(
            json!({"type":"message","id":id,"role":"assistant","status":"completed",
            "content":[part]}),
        );
    }

    fn done(&mut self, item: Value) {
        self.emit(json!({"type":"response.output_item.done",
            "output_index":self.output.len(),"item":item}));
        self.output.push(item);
    }

    /// False when a free-text tool was called without its text.
    fn call(&mut self, call: &Call) -> bool {
        let tool = self.reply.names.original(&call.name);
        let (field, prefix, kind, events, value) = match tool.kind {
            ToolKind::Function => (
                "arguments",
                "fc_",
                "function_call",
                "response.function_call_arguments",
                call.arguments.clone(),
            ),
            ToolKind::Custom => {
                let input = serde_json::from_str::<Value>(&call.arguments)
                    .ok()
                    .and_then(|a| a["input"].as_str().map(str::to_owned));
                let Some(input) = input else {
                    return false;
                };
                (
                    "input",
                    "ctc_",
                    "custom_tool_call",
                    "response.custom_tool_call_input",
                    input,
                )
            }
        };
        let id = new_id(prefix);
        let index = self.output.len();
        let mut item = json!({"type":kind,"id":id,"call_id":call.id,"name":tool.name,
            "status":"in_progress"});
        if let Some(space) = tool.namespace {
            item["namespace"] = json!(space);
        }
        agents::open_call(&mut item);
        item[field] = json!("");
        self.emit(json!({"type":"response.output_item.added","output_index":index,"item":item}));
        self.emit(json!({"type":format!("{events}.delta"),"item_id":id,
            "output_index":index,"delta":value}));
        let mut done = json!({"type":format!("{events}.done"),"item_id":id,"output_index":index});
        done[field] = json!(value);
        self.emit(done);
        item[field] = json!(value);
        item["status"] = json!("completed");
        self.done(item);
        true
    }

    fn fail(&mut self, error: &UpstreamError) {
        self.start();
        let mut response = self.response("failed", None);
        response["error"] = json!({"code":error.code,"message":error.message});
        self.emit(json!({"type":"response.failed","response":response}));
    }

    fn end(&mut self, calls: &[Call], stop: Stop, usage: Option<Tokens>) {
        self.start();
        self.close_text();
        for call in calls {
            if !self.call(call) && stop == Stop::Done {
                return self.fail(&UpstreamError::bad_call());
            }
        }
        let reason = match stop {
            Stop::Done => {
                let response = self.response("completed", usage);
                return self.emit(json!({"type":"response.completed","response":response}));
            }
            Stop::Length => "max_output_tokens",
            Stop::Filtered => "content_filter",
        };
        let mut response = self.response("incomplete", usage);
        response["incomplete_details"] = json!({"reason":reason});
        self.emit(json!({"type":"response.incomplete","response":response}));
    }

    fn write(&mut self, pieces: Vec<Piece>) -> Vec<SseEvent> {
        for piece in pieces {
            match piece {
                Piece::Text(text) => self.text(&text),
                Piece::Failed(error) => self.fail(&error),
                Piece::End { calls, stop, usage } => self.end(&calls, stop, usage),
            }
        }
        std::mem::take(&mut self.out)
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
