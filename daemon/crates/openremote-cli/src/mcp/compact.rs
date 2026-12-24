//! What `rma-mcp` answers with, kept small: rows without the fields a client
//! never picks by, a wait's reply without the events it was read from, and a
//! result that is too long shortened by whole rows, so it stays valid JSON
//! and says what is missing.

use serde_json::{Map, Value, json};

use crate::client::TurnWaitResult;
use crate::events::event_kind;
use crate::format::format_bounded_json;

/// The most of a reply a wait hands back, in characters. The chat itself
/// holds the rest.
const REPLY_CHARS: usize = 32_000;

/// Room kept for the note that says what a shortened result left out.
const NOTE_BYTES: usize = 512;

fn pick(row: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for key in keys {
        match row.get(*key) {
            None | Some(Value::Null) => {}
            Some(value) => {
                out.insert((*key).to_string(), value.clone());
            }
        }
    }
    Value::Object(out)
}

/// A chat as a list shows it. `executor` is the device a synced chat runs on.
pub fn chat_row(chat: &Value) -> Value {
    pick(
        chat,
        &[
            "id",
            "title",
            "harness",
            "status",
            "executor",
            "workspace",
            "model",
            "updated_at",
        ],
    )
}

/// A chat as a read of its messages opens with it.
pub fn chat_head(chat: &Value) -> Value {
    pick(chat, &["id", "title", "harness", "status", "last_error"])
}

/// Take the long text out of a list of issues.
pub fn without_bodies(value: &mut Value) {
    match value {
        Value::Array(rows) => rows.iter_mut().for_each(|row| {
            if let Some(row) = row.as_object_mut() {
                row.remove("body");
            }
        }),
        Value::Object(fields) => fields.values_mut().for_each(without_bodies),
        _ => {}
    }
}

/// A team command's answer carries its text once: as `output`, unless the
/// tool answered with more than that one block.
pub fn without_echo(value: &mut Value) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    let same = {
        let blocks = fields
            .get("raw")
            .and_then(|raw| raw.get("content"))
            .and_then(Value::as_array);
        match (blocks.map(Vec::as_slice), fields.get("output")) {
            (Some([only]), Some(output)) => only.get("text") == Some(output),
            _ => false,
        }
    };
    if same {
        fields.remove("raw");
    }
}

/// How a wait ended and what was said, without the events it was read from
/// unless they are asked for.
pub fn wait(turn: &TurnWaitResult, include_events: bool) -> Value {
    let mut out = turn.to_json();
    if !include_events {
        if let Some(fields) = out.as_object_mut() {
            fields.remove("events");
        }
    }
    let mut notes = Vec::new();
    let total = turn.reply.chars().count();
    if total > REPLY_CHARS {
        let start: String = turn.reply.chars().take(REPLY_CHARS).collect();
        out["reply"] = json!(start);
        notes.push(format!(
            "The reply is shortened: {} characters are left out.",
            total - REPLY_CHARS
        ));
    }
    let began = turn
        .events
        .iter()
        .rfind(|event| event_kind(event) == "turn.started")
        .or(turn.events.first())
        .and_then(|event| event.get("seq"))
        .and_then(Value::as_u64);
    if let Some(began) = began {
        notes.push(format!(
            "rma_read_chat with from_seq {began} has this turn in full."
        ));
    }
    if !notes.is_empty() {
        out["note"] = json!(notes.join(" "));
    }
    out
}

/// Fit a read of a chat into `max` bytes by leaving out whole entries of
/// `key`: the oldest of a read from the end, the last of a read `onward`.
pub fn fit_history(value: &mut Value, key: &str, onward: bool, max: usize) {
    let size = value.to_string().len();
    let Some(rows) = value.get_mut(key).and_then(Value::as_array_mut) else {
        return;
    };
    let mut over = (size + NOTE_BYTES).saturating_sub(max);
    if size <= max || rows.is_empty() {
        return;
    }
    let seq = |row: &Value| row.get("seq").and_then(Value::as_u64);
    let mut left_out = Vec::new();
    while over > 0 && rows.len() > 1 {
        let row = if onward {
            rows.pop().unwrap_or_default()
        } else {
            rows.remove(0)
        };
        over = over.saturating_sub(row.to_string().len() + 1);
        left_out.push(seq(&row));
    }
    let count = left_out.len();
    if count == 0 {
        return;
    }
    if onward {
        if let Some(Some(next)) = left_out.last() {
            value["next_seq"] = json!(next);
        }
        value["note"] = json!(format!(
            "{count} more did not fit. Read on with from_seq set to next_seq."
        ));
    } else {
        let first = left_out.first().copied().flatten().unwrap_or(0);
        value["note"] = json!(format!(
            "{count} older ones did not fit. from_seq {first} reads them."
        ));
    }
}

/// Any result as text of at most `max` bytes. One that is too long loses
/// the events beside a wait's reply first, then whole rows from the end of
/// its longest list.
pub fn fitted(value: &Value, max: usize) -> String {
    let raw = value.to_string();
    if raw.len() <= max {
        return raw;
    }
    let mut value = value.clone();
    drop_wait_events(&mut value);
    if let Value::Array(rows) = value {
        value = json!({ "items": rows });
    }
    let over = (value.to_string().len() + NOTE_BYTES).saturating_sub(max);
    if over > 0 {
        let Some((path, rows)) = longest_list(&mut value, String::new()) else {
            return format_bounded_json(&value, max);
        };
        let total = rows.len();
        let mut cut = 0;
        // The first row stays: one too long for the answer is cut as text.
        while cut < over && rows.len() > 1 {
            cut += rows.pop().map_or(0, |row| row.to_string().len() + 1);
        }
        let left_out = total - rows.len();
        if left_out > 0 {
            value["left_out"] = json!({
                "list": path,
                "rows": left_out,
                "of": total,
                "hint": "Ask for less: a filter, a smaller limit, or one item by its id.",
            });
        }
    }
    format_bounded_json(&value, max)
}

/// The events a waited turn was read from, where its reply says the same.
fn drop_wait_events(value: &mut Value) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    if fields.contains_key("reply") && fields.contains_key("event_count") {
        if fields.remove("events").is_some() {
            fields.insert(
                "events_left_out".into(),
                json!("They did not fit. rma_read_chat has them with raw=true."),
            );
        }
        return;
    }
    if let Some(wait) = fields.get_mut("wait") {
        drop_wait_events(wait);
    }
}

/// The list that takes the most room, and where it is.
fn longest_list(value: &mut Value, path: String) -> Option<(String, &mut Vec<Value>)> {
    let fields = value.as_object_mut()?;
    let (key, field) = fields
        .iter_mut()
        .filter(|(_, field)| field.is_array() || field.is_object())
        .max_by_key(|(_, field)| field.to_string().len())?;
    let path = if path.is_empty() {
        key.clone()
    } else {
        format!("{path}.{key}")
    };
    match field {
        Value::Array(rows) => Some((path, rows)),
        nested => longest_list(nested, path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(reply: String, events: Vec<Value>) -> TurnWaitResult {
        TurnWaitResult {
            session_id: "s".into(),
            status: "idle".into(),
            settled: true,
            timed_out: false,
            reply,
            last_seq: Some(9),
            events,
            pending_decisions: vec![json!({"id": "d1"})],
            outcome: Some("success".into()),
            coarse: Some("completed".into()),
            failed: false,
            interrupted: false,
            error: None,
            errors: Vec::new(),
        }
    }

    #[test]
    fn a_wait_gives_the_reply_and_where_the_turn_is_not_its_events() {
        let events = vec![
            json!({"seq": 4, "type": "message.added"}),
            json!({"seq": 5, "type": "turn.started"}),
            json!({"seq": 6, "type": "message.delta", "text": "Done"}),
        ];
        let short = wait(&turn("Done".into(), events.clone()), false);
        assert!(short.get("events").is_none(), "{short}");
        assert_eq!(short["event_count"], 3);
        assert_eq!(short["reply"], "Done");
        assert_eq!(short["last_seq"], 9);
        assert_eq!(short["pending_decisions"][0]["id"], "d1");
        assert!(short["note"].as_str().unwrap().contains("from_seq 5"));
        let full = wait(&turn("Done".into(), events.clone()), true);
        assert_eq!(full["events"], json!(events));
        let long = wait(&turn("é".repeat(REPLY_CHARS + 7), events), false);
        assert_eq!(long["reply"].as_str().unwrap().chars().count(), REPLY_CHARS);
        assert!(long["note"].as_str().unwrap().contains("7 characters"));
    }

    #[test]
    fn a_long_turns_events_go_before_its_reply_does() {
        let events = vec![json!({"seq": 1, "text": "x".repeat(200)}); 100];
        let answer = json!({"sent": true, "wait": wait(&turn("Done".into(), events), true)});
        let text = fitted(&answer, 4_096);
        assert!(text.len() <= 4_096);
        let read: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(read["wait"]["reply"], "Done");
        assert_eq!(read["wait"]["settled"], true);
        assert!(read["wait"]["events_left_out"].is_string());
    }

    #[test]
    fn a_list_that_does_not_fit_loses_whole_rows_and_says_how_many() {
        let rows: Vec<Value> = (0..200)
            .map(|n| json!({"id": n, "title": "a chat"}))
            .collect();
        for value in [json!({"chats": rows, "total": 200}), json!(rows)] {
            let text = fitted(&value, 4_096);
            assert!(text.len() <= 4_096);
            let read: Value = serde_json::from_str(&text).unwrap();
            let key = read["left_out"]["list"].as_str().unwrap();
            let shown = read[key].as_array().unwrap().len() as u64;
            assert!(shown > 20, "{shown}");
            assert_eq!(read["left_out"]["rows"].as_u64().unwrap() + shown, 200);
        }
        let one = fitted(&json!({"messages": [{"text": "z".repeat(9_000)}]}), 4_096);
        assert!(one.contains("zzz") && one.contains("\"truncated\":true"));
        let small = json!([1, 2]);
        assert_eq!(fitted(&small, 4_096), "[1,2]");
    }

    #[test]
    fn a_long_read_leaves_out_the_far_end_and_says_how_to_reach_it() {
        let messages: Vec<Value> = (0..100)
            .map(|n| json!({"seq": n * 3, "text": "y".repeat(90)}))
            .collect();
        let mut newest = json!({"messages": messages, "next_seq": 300});
        let mut onward = newest.clone();
        fit_history(&mut newest, "messages", false, 4_096);
        assert!(newest.to_string().len() <= 4_096);
        let kept = newest["messages"].as_array().unwrap();
        assert_eq!(kept.last().unwrap()["seq"], 297);
        assert_eq!(newest["next_seq"], 300);
        assert!(newest["note"].as_str().unwrap().contains("from_seq 0 "));
        fit_history(&mut onward, "messages", true, 4_096);
        let kept = onward["messages"].as_array().unwrap();
        assert_eq!(kept[0]["seq"], 0);
        let last = kept.last().unwrap()["seq"].as_u64().unwrap();
        assert_eq!(onward["next_seq"], last + 3);
        let mut fits = json!({"messages": [{"seq": 1}]});
        fit_history(&mut fits, "messages", false, 4_096);
        assert_eq!(fits, json!({"messages": [{"seq": 1}]}));
    }

    #[test]
    fn a_teams_text_is_carried_once_unless_there_is_more() {
        let block = json!({"type": "text", "text": "all of it"});
        let mut once = json!({"ok": true, "output": "all of it", "raw": {"content": [block]}});
        without_echo(&mut once);
        assert_eq!(once, json!({"ok": true, "output": "all of it"}));
        let mut more =
            json!({"ok": true, "output": "all of it", "raw": {"content": [block, block]}});
        without_echo(&mut more);
        assert!(more.get("raw").is_some());
    }

    #[test]
    fn rows_keep_what_a_client_picks_by() {
        let chat = json!({
            "id": "a", "title": "T", "harness": "codex", "status": "idle",
            "model": null, "updated_at": 5, "queue": [], "approved_tools": ["x"],
        });
        let mut row =
            json!({"id": "a", "title": "T", "harness": "codex", "status": "idle", "updated_at": 5});
        assert_eq!(chat_row(&chat), row);
        // Two synced chats of one name are told apart by their device.
        let mut synced = chat.clone();
        synced["executor"] = json!("d1");
        row["executor"] = json!("d1");
        assert_eq!(chat_row(&synced), row);
        let mut issues = json!({"issues": [{"number": 1, "body": "long"}]});
        without_bodies(&mut issues);
        assert_eq!(issues, json!({"issues": [{"number": 1}]}));
    }
}
