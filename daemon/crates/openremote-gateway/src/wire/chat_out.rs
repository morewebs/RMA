//! Writes a Chat Completions conversation. That format is stricter than the
//! other two: every tool call must be answered right after it, tool answers
//! hold only text, and many local models accept one system message, at the top.

use serde_json::{Value, json};

use super::{ModelLimits, Part};

#[derive(Default)]
pub(super) struct ChatHistory {
    system: Vec<String>,
    messages: Vec<Value>,
    /// Calls without an answer yet.
    waiting: Vec<String>,
    /// What the user added while calls were waiting.
    held: Vec<Value>,
}

impl ChatHistory {
    pub fn system(&mut self, text: String) {
        if self.messages.is_empty() {
            self.system.push(text);
        } else {
            self.add_user(vec![text_part(&format!(
                "<system-reminder>\n{text}\n</system-reminder>"
            ))]);
        }
    }

    pub fn user(&mut self, parts: Vec<Part>, model: &ModelLimits) {
        let parts = parts.into_iter().map(|p| render(p, model)).collect();
        self.add_user(parts);
    }

    pub fn assistant(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.last_is("assistant") {
            self.settle();
            self.messages
                .push(json!({"role":"assistant","content":null}));
        }
        if let Some(message) = self.messages.last_mut() {
            message["content"] = match message["content"].as_str() {
                Some(earlier) => json!(format!("{earlier}{text}")),
                None => json!(text),
            };
        }
    }

    pub fn call(&mut self, id: String, name: &str, arguments: &str) {
        let call =
            json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments}});
        // A call recorded between the answers to its neighbours was still made
        // in the same turn as they were.
        let open = !self.waiting.is_empty() || self.last_is("assistant");
        if !open {
            self.settle();
            self.messages
                .push(json!({"role":"assistant","content":null}));
        }
        let turn = self
            .messages
            .iter_mut()
            .rev()
            .find(|message| message["role"] == "assistant");
        if let Some(turn) = turn {
            match turn["tool_calls"].as_array_mut() {
                Some(calls) => calls.push(call),
                None => turn["tool_calls"] = json!([call]),
            }
        }
        self.waiting.push(id);
    }

    pub fn result(&mut self, id: &str, parts: Vec<Part>, model: &ModelLimits) {
        let mut text = Vec::new();
        let mut attached = Vec::new();
        for part in parts {
            let part = render(part, model);
            match part["text"].as_str() {
                Some(words) => text.push(words.to_owned()),
                None => attached.push(part),
            }
        }
        if !attached.is_empty() {
            text.push("[The image is in the next message]".to_owned());
        }
        let text = text.join("\n");
        match self.waiting.iter().position(|waiting| waiting == id) {
            Some(at) => {
                self.waiting.remove(at);
                self.messages
                    .push(json!({"role":"tool","tool_call_id":id,"content":text}));
            }
            None => self.held.push(text_part(&format!(
                "Result of an earlier tool call:\n{text}"
            ))),
        }
        if !attached.is_empty() {
            self.held.push(text_part("Image from the tool result:"));
            self.held.append(&mut attached);
        }
        if self.waiting.is_empty() {
            self.release();
        }
    }

    pub fn finish(mut self) -> Vec<Value> {
        self.settle();
        if !self.system.is_empty() {
            let system = json!({"role":"system","content":self.system.join("\n\n")});
            self.messages.insert(0, system);
        }
        for message in &mut self.messages {
            // Plain text where possible: not every server reads content parts.
            let words = message["content"].as_array().and_then(|parts| {
                parts
                    .iter()
                    .map(|part| part["text"].as_str())
                    .collect::<Option<Vec<_>>>()
            });
            if let Some(words) = words {
                message["content"] = json!(words.join("\n\n"));
            }
        }
        self.messages
    }

    fn last_is(&self, role: &str) -> bool {
        self.messages.last().is_some_and(|m| m["role"] == role)
    }

    fn add_user(&mut self, mut parts: Vec<Value>) {
        self.held.append(&mut parts);
        if self.waiting.is_empty() {
            self.release();
        }
    }

    /// Answers calls that were interrupted, then adds what was held back.
    fn settle(&mut self) {
        for id in std::mem::take(&mut self.waiting) {
            self.messages.push(json!({"role":"tool","tool_call_id":id,
                "content":"No result was recorded for this call."}));
        }
        self.release();
    }

    fn release(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let mut parts = std::mem::take(&mut self.held);
        if !self.last_is("user") {
            self.messages.push(json!({"role":"user","content":[]}));
        }
        let content = self
            .messages
            .last_mut()
            .and_then(|message| message["content"].as_array_mut());
        if let Some(content) = content {
            content.append(&mut parts);
        }
    }
}

fn text_part(text: &str) -> Value {
    json!({"type":"text","text":text})
}

fn render(part: Part, model: &ModelLimits) -> Value {
    match part.for_model(model) {
        Part::Text(text) => text_part(&text),
        Part::Image(url) => json!({"type":"image_url","image_url":{"url":url}}),
        // Few servers with this format read files, and one that does not would
        // refuse every later turn of the chat.
        Part::Pdf { name, .. } => render(
            Part::note(&format!(
                "the PDF {name}, because this server only takes text and images"
            )),
            model,
        ),
    }
}

/// The fields every translated Chat Completions request starts with.
pub(super) fn body(model: &str, messages: Vec<Value>) -> Value {
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    })
}

pub(super) fn tool(name: &str, description: &str, schema: &Value) -> Value {
    json!({"type":"function","function":{
        "name":name,"description":description,"parameters":schema}})
}

pub(super) fn one_tool(name: &str) -> Value {
    json!({"type":"function","function":{"name":name}})
}
