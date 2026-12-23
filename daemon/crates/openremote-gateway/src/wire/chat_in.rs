//! Reads a Chat Completions stream. Text is passed on as it arrives. Tool calls
//! are held until the server says the turn is over, so a stream that breaks off
//! never leaves the App with part of one.

use std::collections::HashSet;

use serde_json::Value;

use super::usage::Tokens;
use super::{SseEvent, UpstreamError, new_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    Done,
    Length,
    Filtered,
}

#[derive(Debug, Default)]
pub(super) struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
    index: Option<u64>,
}

pub(super) enum Piece {
    Text(String),
    End {
        calls: Vec<Call>,
        stop: Stop,
        usage: Option<Tokens>,
    },
    Failed(UpstreamError),
}

#[derive(Default)]
pub(super) struct ChatReader {
    calls: Vec<Call>,
    stop: Option<Stop>,
    usage: Option<Tokens>,
    ended: bool,
}

impl ChatReader {
    pub fn push(&mut self, event: &SseEvent) -> Vec<Piece> {
        if self.ended || event.data.trim().is_empty() {
            return Vec::new();
        }
        if event.is_done() {
            self.stop.get_or_insert(Stop::Done);
            return self.finish();
        }
        let Some(chunk) = event.json() else {
            return self.fail(UpstreamError::unreadable());
        };
        self.chunk(&chunk)
    }

    pub fn finish(&mut self) -> Vec<Piece> {
        if self.ended {
            return Vec::new();
        }
        let Some(stop) = self.stop else {
            return self.fail(UpstreamError::cut_off());
        };
        let mut calls = Vec::new();
        let mut ids = HashSet::new();
        for mut call in std::mem::take(&mut self.calls) {
            if call.arguments.trim().is_empty() && stop == Stop::Done {
                call.arguments = "{}".to_owned();
            }
            let whole = serde_json::from_str::<Value>(&call.arguments)
                .is_ok_and(|arguments| arguments.is_object());
            if !whole || call.name.is_empty() {
                if stop == Stop::Done {
                    return self.fail(UpstreamError::bad_call());
                }
                // The reply ran out of room, or was stopped, inside this call.
                continue;
            }
            // Messages only takes these characters, and the App pairs its
            // answer by this ID.
            let usable = !call.id.is_empty()
                && call
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !usable || ids.contains(&call.id) {
                call.id = new_id("call_");
            }
            ids.insert(call.id.clone());
            calls.push(call);
        }
        self.ended = true;
        vec![Piece::End {
            calls,
            stop,
            usage: self.usage,
        }]
    }

    pub fn whole(&mut self, body: &Value) -> Vec<Piece> {
        let mut pieces = self.chunk(body);
        // One whole body is complete even when the server gives no reason.
        if body["choices"][0]["message"].is_object() {
            self.stop.get_or_insert(Stop::Done);
        }
        pieces.extend(self.finish());
        pieces
    }

    fn fail(&mut self, error: UpstreamError) -> Vec<Piece> {
        self.ended = true;
        vec![Piece::Failed(error)]
    }

    fn chunk(&mut self, chunk: &Value) -> Vec<Piece> {
        let choice = &chunk["choices"][0];
        if !chunk["error"].is_null() || chunk["object"] == "error" || chunk["type"] == "error" {
            return self.fail(UpstreamError::event(chunk));
        }
        if !choice["error"].is_null() {
            return self.fail(UpstreamError::event(choice));
        }
        if let Some(usage) = Tokens::parse(&chunk["usage"]) {
            self.usage = Some(usage);
        }
        let delta = match &choice["delta"] {
            Value::Null => &choice["message"],
            delta => delta,
        };
        let mut pieces = Vec::new();
        for field in ["content", "refusal"] {
            let text = match &delta[field] {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
                _ => String::new(),
            };
            if !text.is_empty() {
                pieces.push(Piece::Text(text));
            }
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            self.call(call);
        }
        match choice["finish_reason"].as_str() {
            None | Some("") => {}
            Some("length") => self.stop = Some(Stop::Length),
            Some("content_filter") => self.stop = Some(Stop::Filtered),
            Some("error") => pieces.extend(self.fail(UpstreamError::cut_off())),
            // The older form, one unnumbered call, that servers dropped in 2023.
            Some("function_call") => pieces.extend(self.fail(UpstreamError::unreadable())),
            Some(_) => self.stop = Some(Stop::Done),
        }
        pieces
    }

    fn call(&mut self, delta: &Value) {
        let index = delta["index"].as_u64();
        let id = delta["id"].as_str().unwrap_or_default();
        let name = delta["function"]["name"].as_str().unwrap_or_default();
        let found = match index {
            Some(_) => self.calls.iter().rposition(|call| call.index == index),
            None if id.is_empty() => self.calls.len().checked_sub(1),
            None => self.calls.iter().rposition(|call| call.id == id),
        };
        // Some servers number every parallel call 0 and tell them apart by ID.
        let found = found.filter(|at| {
            let known = &self.calls[*at];
            name.is_empty() || id.is_empty() || known.id.is_empty() || known.id == id
        });
        let at = found.unwrap_or_else(|| {
            self.calls.push(Call {
                index,
                ..Call::default()
            });
            self.calls.len() - 1
        });
        let call = &mut self.calls[at];
        if call.id.is_empty() {
            call.id = id.to_owned();
        }
        if call.name.is_empty() {
            call.name = name.to_owned();
        }
        match &delta["function"]["arguments"] {
            Value::String(text) => call.arguments.push_str(text),
            Value::Null => {}
            whole => call.arguments = whole.to_string(),
        }
    }
}
