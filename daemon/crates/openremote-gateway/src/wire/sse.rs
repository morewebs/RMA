use serde_json::Value;

use super::WireError;

const MAX_EVENT: usize = 64 * 1024 * 1024;

/// One server-sent event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

impl SseEvent {
    pub fn data(data: impl Into<String>) -> Self {
        Self {
            event: None,
            data: data.into(),
        }
    }

    /// An event whose name is the `type` inside it, as Messages and Responses do.
    pub(super) fn typed(value: &Value) -> Self {
        Self {
            event: value["type"].as_str().map(str::to_owned),
            data: value.to_string(),
        }
    }

    pub fn is_done(&self) -> bool {
        self.data.trim() == "[DONE]"
    }

    /// The event's JSON object. A `type` given only as the event name is filled
    /// in.
    pub fn json(&self) -> Option<Value> {
        let mut value: Value = serde_json::from_str(&self.data).ok()?;
        let object = value.as_object_mut()?;
        if let (None, Some(name)) = (object.get("type"), &self.event) {
            object.insert("type".into(), Value::String(name.clone()));
        }
        Some(value)
    }

    /// The bytes to write to the App.
    pub fn encode(&self) -> String {
        let mut out = String::with_capacity(self.data.len() + 48);
        if let Some(name) = &self.event {
            out.push_str("event: ");
            out.push_str(name);
            out.push('\n');
        }
        for line in self.data.split('\n') {
            out.push_str("data: ");
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
        out
    }
}

/// Splits a response body into events. It works on bytes, because a read can
/// end inside a character or between a carriage return and its newline.
#[derive(Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    data: Option<Vec<u8>>,
    name: Option<String>,
    carriage_return: bool,
}

impl SseDecoder {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, WireError> {
        let mut events = Vec::new();
        for &byte in chunk {
            if self.carriage_return && byte == b'\n' {
                self.carriage_return = false;
                continue;
            }
            self.carriage_return = byte == b'\r';
            if byte == b'\r' || byte == b'\n' {
                events.extend(self.end_line());
                continue;
            }
            if self.line.len() + self.data.as_ref().map_or(0, Vec::len) >= MAX_EVENT {
                return Err(WireError::upstream(
                    "The model server sent an event that is too large.",
                ));
            }
            self.line.push(byte);
        }
        Ok(events)
    }

    /// The last event, for a server that closes without the blank line after
    /// it. One that was cut short is dropped.
    pub fn finish(&mut self) -> Option<SseEvent> {
        self.end_line()
            .or_else(|| self.end_event())
            .filter(|event| event.is_done() || event.json().is_some())
    }

    fn end_line(&mut self) -> Option<SseEvent> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return self.end_event();
        }
        let (field, value) = match line.iter().position(|b| *b == b':') {
            Some(at) => (&line[..at], &line[at + 1..]),
            None => (&line[..], &[][..]),
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match field {
            b"data" => match &mut self.data {
                Some(data) => {
                    data.push(b'\n');
                    data.extend_from_slice(value);
                }
                None => self.data = Some(value.to_vec()),
            },
            b"event" => self.name = Some(String::from_utf8_lossy(value).into_owned()),
            _ => {}
        }
        None
    }

    fn end_event(&mut self) -> Option<SseEvent> {
        let event = self.name.take();
        let data = self.data.take()?;
        Some(SseEvent {
            event,
            data: String::from_utf8_lossy(&data).into_owned(),
        })
    }
}
