//! Apps started before the first message: a new chat takes the one that is
//! up instead of starting its own, and a stopped chat's comes up while its
//! user writes.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

async fn daemon() -> TestDaemon {
    start_daemon(&[
        ("claude", fixture_agent()),
        ("codex", fixture_agent()),
        ("opencode", fixture_agent()),
        ("pi", fixture_agent()),
    ])
    .await
}

fn counted_workspace() -> tempfile::TempDir {
    let ws = workspace(Some("plain"));
    std::fs::write(ws.path().join("fixture-starts"), "").expect("the count");
    ws
}

fn starts(ws: &tempfile::TempDir) -> usize {
    std::fs::read_to_string(ws.path().join("fixture-starts"))
        .expect("the count")
        .lines()
        .count()
}

async fn until_starts(ws: &tempfile::TempDir, wanted: usize) {
    for _ in 0..300 {
        if starts(ws) >= wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} Apps started, not {wanted}", starts(ws));
}

fn chat(app: &str, ws: &tempfile::TempDir, request: &str) -> Value {
    json!({"request_id": request, "harness": app, "workspace": ws.path()})
}

async fn early(daemon: &TestDaemon, body: Value) {
    let asked = call(daemon, "POST", "/sessions/early", Some(body)).await;
    assert_eq!(asked.status, 200, "raw: {}", asked.raw);
    assert_eq!(asked.body["started"], true, "raw: {}", asked.raw);
}

async fn create(daemon: &TestDaemon, body: Value) -> String {
    let made = call(daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(made.status, 201, "raw: {}", made.raw);
    made.body["id"].as_str().expect("id").to_string()
}

async fn say(daemon: &TestDaemon, id: &str, request: &str, answers: usize) {
    let sent = call(
        daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": request, "text": "hello"})),
    )
    .await;
    assert!(sent.status < 300, "raw: {}", sent.raw);
    let events = format!("/sessions/{id}/events");
    until_count(daemon, &events, "turn.completed", answers).await;
}

async fn a_new_chat_takes_it(app: &str) {
    let (daemon, ws) = (daemon().await, counted_workspace());
    early(&daemon, chat(app, &ws, "e1")).await;
    // The same choice asked for again keeps the one there is.
    early(&daemon, chat(app, &ws, "e2")).await;
    until_starts(&ws, 1).await;
    let listed = call(&daemon, "GET", "/sessions", None).await;
    assert!(
        !listed.raw.contains("\"harness\""),
        "no chat is there yet: {}",
        listed.raw
    );
    let id = create(&daemon, chat(app, &ws, "c1")).await;
    say(&daemon, &id, "p1", 1).await;
    assert_eq!(starts(&ws), 1, "{app} was started once");
    let listed = call(&daemon, "GET", "/sessions", None).await;
    assert!(listed.raw.contains(&id), "raw: {}", listed.raw);
}

#[tokio::test]
async fn a_new_claude_chat_takes_the_app_started_early() {
    a_new_chat_takes_it("claude").await;
}

#[tokio::test]
async fn a_new_codex_chat_takes_the_app_started_early() {
    a_new_chat_takes_it("codex").await;
}

#[tokio::test]
async fn a_new_opencode_chat_takes_the_app_started_early() {
    a_new_chat_takes_it("opencode").await;
}

#[tokio::test]
async fn a_new_pi_chat_takes_the_app_started_early() {
    a_new_chat_takes_it("pi").await;
}

#[tokio::test]
async fn a_chat_with_other_settings_starts_its_own_app() {
    let (daemon, ws) = (daemon().await, counted_workspace());
    early(&daemon, chat("claude", &ws, "e1")).await;
    until_starts(&ws, 1).await;
    let mut other = chat("claude", &ws, "c1");
    other["model"] = json!("another-model");
    let id = create(&daemon, other).await;
    say(&daemon, &id, "p1", 1).await;
    assert_eq!(starts(&ws), 2);
}

#[tokio::test]
async fn an_app_that_starts_for_each_message_is_not_started_early() {
    let (daemon, ws) = (daemon().await, counted_workspace());
    let asked = call(
        &daemon,
        "POST",
        "/sessions/early",
        Some(chat("grok", &ws, "e1")),
    )
    .await;
    assert_eq!(asked.body["started"], false, "raw: {}", asked.raw);
    assert_eq!(starts(&ws), 0);
}

#[tokio::test]
async fn a_message_joins_the_app_that_is_waking_up() {
    let (daemon, ws) = (daemon().await, counted_workspace());
    let id = create(&daemon, chat("claude", &ws, "c1")).await;
    say(&daemon, &id, "p1", 1).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "s1"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    let (wake, resume) = (
        format!("/sessions/{id}/wake"),
        format!("/sessions/{id}/resume"),
    );
    let (woken, resumed) = tokio::join!(call(&daemon, "POST", &wake, Some(json!({}))), async {
        // The wake is first, as the first letter is before Send.
        tokio::time::sleep(Duration::from_millis(20)).await;
        call(&daemon, "POST", &resume, Some(json!({"request_id": "r1"}))).await
    });
    assert_eq!(woken.status, 200, "raw: {}", woken.raw);
    // Late enough, it finds the App up, which the console takes for a yes.
    assert!(
        resumed.status == 200 || resumed.raw.contains("already running"),
        "raw: {}",
        resumed.raw
    );
    // Its answer says the App is up, and so has been counted.
    say(&daemon, &id, "p2", 2).await;
    assert_eq!(starts(&ws), 2, "one App for the wake and the message");
}
