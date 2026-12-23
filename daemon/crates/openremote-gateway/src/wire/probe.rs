//! Two very small requests that show whether a model works in a format: one for
//! a reply, one for a tool call. They ask for a stream, as Apps do.
//!
//! For a ChatGPT plan, pass a Responses probe's body through
//! [`super::plan::prepare`]. The answer is read the same way.

use serde_json::{Value, json};

use super::{
    Format, Reply, SseDecoder, Translator, UpstreamError, collect, messages_to_chat,
    messages_to_responses,
};

const TOOL: &str = "rma_check";
const ASK_REPLY: &str = "Reply with the single word: ready";
const ASK_TOOL: &str =
    "Call the rma_check tool with word set to ready. Do not write anything else.";
/// Room for a model that thinks first.
const ROOM: u64 = 1024;

/// The path to join to the server's address, without a leading slash, and the body to post there.
#[derive(Clone, Debug)]
pub struct ProbeRequest {
    pub path: &'static str,
    pub body: Value,
}

/// What the model answered.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeAnswer {
    pub text: String,
    /// Tool names and their arguments.
    pub calls: Vec<(String, Value)>,
    /// The model used up its room, for example by thinking.
    pub ran_out: bool,
}

impl ProbeAnswer {
    pub fn replied(&self) -> bool {
        !self.text.trim().is_empty() || !self.calls.is_empty() || self.ran_out
    }

    /// Whether it made the call that [`tool`] asks for. The word itself is not
    /// checked: a small model that spells it differently can still use tools.
    pub fn used_tool(&self) -> bool {
        self.calls
            .iter()
            .any(|(name, arguments)| name == TOOL && arguments["word"].is_string())
    }
}

impl Format {
    pub fn path(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Responses => "responses",
            Self::Chat => "chat/completions",
        }
    }
}

/// Asks for one word.
pub fn reply(format: Format, model: &str) -> ProbeRequest {
    let message = json!([{"role":"user","content":ASK_REPLY}]);
    request(format, model, message, None)
}

/// Asks for one tool call. The model is told to make it but not forced, because
/// many servers do not support forcing.
pub fn tool(format: Format, model: &str) -> ProbeRequest {
    let message = json!([{"role":"user","content":ASK_TOOL}]);
    let schema = json!({"type":"object","properties":{"word":{"type":"string"}},
        "required":["word"]});
    let about = "Checks that tools work.";
    let tool = match format {
        Format::Messages => json!({"name":TOOL,"description":about,"input_schema":schema}),
        Format::Responses => json!({"type":"function","name":TOOL,"description":about,
            "parameters":schema,"strict":false}),
        Format::Chat => json!({"type":"function","function":{
            "name":TOOL,"description":about,"parameters":schema}}),
    };
    request(format, model, message, Some(tool))
}

fn request(format: Format, model: &str, messages: Value, tool: Option<Value>) -> ProbeRequest {
    let mut body = match format {
        Format::Messages => json!({"messages":messages,"max_tokens":ROOM}),
        Format::Responses => json!({"input":messages,"max_output_tokens":ROOM,"store":false}),
        // No ceiling: servers disagree on what the field is called.
        Format::Chat => json!({"messages":messages}),
    };
    body["model"] = json!(model);
    body["stream"] = json!(true);
    if let Some(tool) = tool {
        body["tools"] = json!([tool]);
    }
    ProbeRequest {
        path: format.path(),
        body,
    }
}

/// Reads the server's whole answer to either probe, streamed or not. An answer
/// in another format is an error, so a server that replies to every path is not
/// taken to speak all three.
pub fn read(format: Format, status: u16, body: &[u8]) -> Result<ProbeAnswer, UpstreamError> {
    if !(200..300).contains(&status) {
        return Err(UpstreamError::parse(status, body));
    }
    let message = match serde_json::from_slice::<Value>(body) {
        Ok(whole) => read_whole(format, whole)?,
        Err(_) => read_stream(format, body)?,
    };
    let blocks = message["content"].as_array().map_or(&[][..], Vec::as_slice);
    Ok(ProbeAnswer {
        text: blocks.iter().filter_map(|b| b["text"].as_str()).collect(),
        calls: blocks
            .iter()
            .filter(|block| block["type"] == "tool_use")
            .map(|block| {
                let name = block["name"].as_str().unwrap_or_default();
                (name.to_owned(), block["input"].clone())
            })
            .collect(),
        ran_out: message["stop_reason"] == "max_tokens",
    })
}

fn translator(format: Format) -> Option<Box<dyn Translator>> {
    match format {
        Format::Messages => None,
        Format::Responses => Some(Box::new(messages_to_responses::Stream::new(
            Reply::default(),
        ))),
        Format::Chat => Some(Box::new(messages_to_chat::Stream::new(Reply::default()))),
    }
}

fn read_whole(format: Format, body: Value) -> Result<Value, UpstreamError> {
    let expected = match format {
        Format::Messages => "content",
        Format::Responses => "output",
        Format::Chat => "choices",
    };
    if !body[expected].is_array() {
        // Some servers answer 200 with an error inside.
        return Err(if body["error"].is_null() {
            UpstreamError::unreadable()
        } else {
            UpstreamError::event(&body)
        });
    }
    match translator(format) {
        None => Ok(body),
        Some(mut stream) => collect::read_messages(&stream.whole(body)),
    }
}

fn read_stream(format: Format, body: &[u8]) -> Result<Value, UpstreamError> {
    let mut decoder = SseDecoder::default();
    let mut events = decoder.push(body).map_err(|error| error.as_upstream())?;
    events.extend(decoder.finish());
    if events.is_empty() {
        return Err(UpstreamError::unreadable());
    }
    let Some(mut stream) = translator(format) else {
        return collect::read_messages(&events);
    };
    let mut out = Vec::new();
    for event in events {
        out.extend(stream.push(event));
    }
    out.extend(stream.finish());
    collect::read_messages(&out)
}
