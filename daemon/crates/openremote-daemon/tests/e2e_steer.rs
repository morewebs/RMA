//! A message sent while a claude turn is still working. The real CLI
//! folds it into the running turn and answers both at once (one reply,
//! one result), so the chat's record must keep that turn whole: every
//! turn that starts also completes, and a tool's result lands on the
//! turn its start was filed under - or the console shows a turn that
//! never ends and a tool card that never resolves.

mod common;

use common::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn turn_of(event: &Value) -> String {
    match &event["turn"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => event["message"]["turn"].to_string(),
    }
}

#[tokio::test]
async fn a_message_sent_mid_turn_keeps_the_turn_whole() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("steer"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "st-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    let path = format!("/sessions/{id}/events");

    let first = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "st-p1", "text": "first"})),
    )
    .await;
    assert!(first.status < 300, "raw: {}", first.raw);
    // Mid-flight: the turn's tool has started and nothing has finished.
    until_kinds(&daemon, &path, &["tool.started"]).await;

    let second = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "st-p2", "text": "second"})),
    )
    .await;
    assert!(second.status < 300, "raw: {}", second.raw);
    until_status(&daemon, &id, &["idle"]).await;
    let events = until_kinds(
        &daemon,
        &path,
        &["turn.completed", "session.status_changed"],
    )
    .await;

    let turns = |k: &str| -> BTreeSet<String> {
        events
            .iter()
            .filter(|(_, e)| kind(e) == k)
            .map(|(_, e)| turn_of(e))
            .collect()
    };
    let started = turns("turn.started");
    let completed = turns("turn.completed");
    assert!(
        started.is_subset(&completed),
        "a turn was left open - started {started:?}, completed {completed:?}\n{}",
        dump(&events)
    );

    let tool_start = events
        .iter()
        .find(|(_, e)| kind(e) == "tool.started")
        .map(|(_, e)| turn_of(e));
    let tool_result = events
        .iter()
        .find(|(_, e)| kind(e) == "tool.result")
        .map(|(_, e)| turn_of(e));
    assert_eq!(
        tool_start,
        tool_result,
        "the tool's result landed on another turn than its start\n{}",
        dump(&events)
    );

    // Both messages are in the record, and the one reply answers both.
    let users = events
        .iter()
        .filter(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "user")
        .count();
    assert_eq!(users, 2, "{}", dump(&events));
    let reply = events
        .iter()
        .rev()
        .find(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "assistant")
        .map(|(_, e)| e["message"]["text"].as_str().unwrap_or("").to_string());
    assert_eq!(
        reply.as_deref(),
        Some("done: first + second"),
        "{}",
        dump(&events)
    );
}

/// The other thing the real CLI does with a message sent mid-turn: when
/// it cannot fold the message into the run in progress, it finishes that
/// run with a result of its own and only then takes the message up, as a
/// second run with a second result. The chat's turn covers both: closed
/// at the first result, the second run's work would belong to no turn.
#[tokio::test]
async fn a_message_claude_takes_up_after_the_run_stays_in_the_same_turn() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    // `hold` works until it is released and reads its next message only after
    // the result: a message sent meanwhile waits behind the run.
    let ws = workspace(Some("hold"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "sq-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    let path = format!("/sessions/{id}/events");

    let first = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "sq-p1", "text": "first"})),
    )
    .await;
    assert!(first.status < 300, "raw: {}", first.raw);
    until_kinds(&daemon, &path, &["tool.started"]).await;
    let second = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "sq-p2", "text": "second"})),
    )
    .await;
    assert!(second.status < 300, "raw: {}", second.raw);
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();

    // Both runs answer, then the chat settles.
    let replies = |events: &[(u64, Value)]| -> Vec<String> {
        events
            .iter()
            .filter(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "assistant")
            .map(|(_, e)| e["message"]["text"].as_str().unwrap_or("").to_string())
            .collect()
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    let events = loop {
        let history = call(&daemon, "GET", &format!("/sessions/{id}/history"), None).await;
        let seen: Vec<(u64, Value)> = history.body["events"]
            .as_array()
            .unwrap_or_else(|| panic!("no events in {}", history.raw))
            .iter()
            .map(|e| (e["seq"].as_u64().unwrap_or(0), e.clone()))
            .collect();
        let settled = seen
            .last()
            .is_some_and(|(_, e)| kind(e) == "session.status_changed" && e["status"] == "idle");
        if replies(&seen).iter().any(|r| r == "done: second") && settled {
            break seen;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the second run never finished:\n{}",
            dump(&seen)
        );
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    };
    assert_eq!(
        replies(&events),
        ["done: first", "done: second"],
        "{}",
        dump(&events)
    );

    // One turn, started once and completed once, after everything in it.
    let of = |k: &str| -> Vec<(u64, String)> {
        events
            .iter()
            .filter(|(_, e)| kind(e) == k)
            .map(|(seq, e)| (*seq, turn_of(e)))
            .collect()
    };
    let started = of("turn.started");
    let completed = of("turn.completed");
    assert_eq!(started.len(), 1, "{}", dump(&events));
    assert_eq!(
        completed.len(),
        1,
        "the first result closed the turn\n{}",
        dump(&events)
    );
    assert_eq!(started[0].1, completed[0].1);
    let last_work = events
        .iter()
        .filter(|(_, e)| {
            matches!(
                kind(e).as_str(),
                "tool.started" | "tool.result" | "message.added"
            )
        })
        .map(|(seq, _)| *seq)
        .max()
        .expect("the turn did something");
    assert!(
        completed[0].0 > last_work,
        "work ran after the turn was closed\n{}",
        dump(&events)
    );
    // Every tool call and message is filed under that one turn.
    for (_, event) in events.iter().filter(|(_, e)| {
        matches!(
            kind(e).as_str(),
            "tool.started" | "tool.result" | "message.added"
        )
    }) {
        assert_eq!(turn_of(event), started[0].1, "{}", dump(&events));
    }
}

async fn background_chat() -> (TestDaemon, tempfile::TempDir, String) {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("background-claude"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "bg-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    (daemon, ws, id)
}

async fn say(daemon: &TestDaemon, id: &str, request: &str, text: &str) {
    let sent = call(
        daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": request, "text": text})),
    )
    .await;
    assert!(sent.status < 300, "raw: {}", sent.raw);
}

/// The kinds of the turns' boundaries and the agent's words, in order.
fn story(events: &[(u64, Value)]) -> Vec<String> {
    events
        .iter()
        .filter_map(|(_, event)| match kind(event).as_str() {
            "turn.started" => Some("started".to_string()),
            "turn.completed" => event["coarse"].as_str().map(String::from),
            _ if event["message"]["role"] == "assistant" => {
                event["message"]["text"].as_str().map(String::from)
            }
            _ => None,
        })
        .collect()
}

/// Claude Code ends its own run while a subagent works on in the background.
/// The chat called that the end, and the subagent's report came into a chat
/// that looked finished.
#[tokio::test]
async fn a_claude_chat_works_until_its_background_agent_has_reported() {
    let (daemon, ws, id) = background_chat().await;
    let path = format!("/sessions/{id}/events");
    say(&daemon, &id, "bg-1", "hand it on").await;
    std::fs::write(ws.path().join("fixture-release"), "").expect("release");
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    assert_eq!(
        story(&events),
        ["started", "Handed on.", "It is done.", "completed"],
        "{}",
        dump(&events)
    );
    until_status(&daemon, &id, &["idle"]).await;
}

/// Stopped while it only waits, Claude Code ends the subagent and sends no
/// result: the chat would say it was working for good.
#[tokio::test]
async fn stop_ends_a_claude_chat_that_waits_for_its_background_agent() {
    let (daemon, _ws, id) = background_chat().await;
    let path = format!("/sessions/{id}/events");
    say(&daemon, &id, "bg-2", "hand it on").await;
    // The user's words, then the agent's: its run's result is right behind.
    until_count(&daemon, &path, "message.added", 2).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/interrupt"),
        Some(json!({"request_id": "bg-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    assert_eq!(
        story(&events),
        ["started", "Handed on.", "interrupted"],
        "{}",
        dump(&events)
    );
    until_status(&daemon, &id, &["idle"]).await;
}

/// A command in the background may never end, so the turn does not wait for
/// it. What the agent says when it does end is a turn of its own.
#[tokio::test]
async fn a_claude_chat_that_goes_on_by_itself_shows_it_as_work() {
    let (daemon, ws, id) = background_chat().await;
    let path = format!("/sessions/{id}/events");
    say(&daemon, &id, "bg-3", "build").await;
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    std::fs::write(ws.path().join("fixture-release"), "").expect("release");
    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    assert_eq!(
        story(&events),
        [
            "started",
            "Handed on.",
            "completed",
            "started",
            "It is done.",
            "completed"
        ],
        "{}",
        dump(&events)
    );
    until_status(&daemon, &id, &["idle"]).await;
}
