//! Writes an Anthropic Messages event stream.

use serde_json::{Value, json};

use super::usage::Tokens;
use super::{SseEvent, UpstreamError, new_id};

/// Keeps a quiet connection open. Claude Code gives up on a stream that sends
/// nothing for a while, and OpenAI's formats have no event for that.
pub fn ping() -> SseEvent {
    SseEvent::typed(&json!({"type":"ping"}))
}

pub(super) struct MessagesWriter {
    model: String,
    started: bool,
    text_open: bool,
    index: usize,
    called: bool,
    ended: bool,
    out: Vec<SseEvent>,
}

impl MessagesWriter {
    pub fn new(model: String) -> Self {
        Self {
            model,
            started: false,
            text_open: false,
            index: 0,
            called: false,
            ended: false,
            out: Vec::new(),
        }
    }

    pub fn take(&mut self) -> Vec<SseEvent> {
        std::mem::take(&mut self.out)
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.emit(json!({"type":"message_start","message":{
            "id":new_id("msg_"),"type":"message","role":"assistant","model":self.model,
            "content":[],"stop_reason":null,"stop_sequence":null,
            "usage":{"input_tokens":0,"output_tokens":0}}}));
    }

    pub fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.start();
        if !self.text_open {
            self.text_open = true;
            self.emit(json!({"type":"content_block_start","index":self.index,
                "content_block":{"type":"text","text":""}}));
        }
        self.emit(json!({"type":"content_block_delta","index":self.index,
            "delta":{"type":"text_delta","text":text}}));
    }

    /// `arguments` is a whole JSON object.
    pub fn call(&mut self, id: &str, name: &str, arguments: &str) {
        self.start();
        self.close_text();
        self.called = true;
        self.emit(json!({"type":"content_block_start","index":self.index,
            "content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}));
        self.emit(json!({"type":"content_block_delta","index":self.index,
            "delta":{"type":"input_json_delta","partial_json":arguments}}));
        self.emit(json!({"type":"content_block_stop","index":self.index}));
        self.index += 1;
    }

    /// `early` is the stop reason of a reply that ended before the model was
    /// done.
    pub fn end(&mut self, early: Option<&str>, usage: Option<Tokens>) {
        self.start();
        self.close_text();
        let done = if self.called { "tool_use" } else { "end_turn" };
        let usage = usage.unwrap_or_default().messages();
        self.emit(json!({"type":"message_delta",
            "delta":{"stop_reason":early.unwrap_or(done),"stop_sequence":null},"usage":usage}));
        self.emit(json!({"type":"message_stop"}));
        self.ended = true;
    }

    pub fn fail(&mut self, error: &UpstreamError) {
        self.emit(error.messages());
        self.ended = true;
    }

    fn close_text(&mut self) {
        if self.text_open {
            self.text_open = false;
            self.emit(json!({"type":"content_block_stop","index":self.index}));
            self.index += 1;
        }
    }

    fn emit(&mut self, value: Value) {
        self.out.push(SseEvent::typed(&value));
    }
}
