//! Chats nobody uses: their App ends, and their next message starts it again
//! on the same conversation.

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

async fn daemon() -> TestDaemon {
    let agent = fixture_agent().to_string_lossy().into_owned();
    spawn_daemon_process(&[
        ("OPENREMOTE_IDLE_SLEEP_MS", "1500".to_string()),
        ("OPENREMOTE_CLAUDE_PATH", agent),
    ])
    .await
}

async fn chat(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    let body = json!({"request_id": "c1", "harness": "claude", "workspace": ws.path()});
    let made = call(daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(made.status, 201, "raw: {}", made.raw);
    made.body["id"].as_str().expect("id").to_string()
}

async fn say(daemon: &TestDaemon, id: &str, request: &str) {
    let path = format!("/sessions/{id}/prompts");
    let body = json!({"request_id": request, "text": "hello"});
    let sent = call(daemon, "POST", &path, Some(body)).await;
    assert!(sent.status < 300, "raw: {}", sent.raw);
}

async fn status(daemon: &TestDaemon, id: &str) -> String {
    let chat = call(daemon, "GET", &format!("/sessions/{id}"), None).await;
    let session = chat.body.get("session").unwrap_or(&chat.body);
    session["status"].as_str().unwrap_or_default().to_string()
}

async fn until_status(daemon: &TestDaemon, id: &str, wanted: &str) {
    for _ in 0..400 {
        if status(daemon, id).await == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the chat is {}, not {wanted}", status(daemon, id).await);
}

#[tokio::test]
async fn a_chat_nobody_uses_sleeps_and_its_next_message_wakes_it() {
    let (daemon, ws) = (daemon().await, workspace(Some("plain")));
    let id = chat(&daemon, &ws).await;
    say(&daemon, &id, "p1").await;
    let events = format!("/sessions/{id}/events");
    until_count(&daemon, &events, "turn.completed", 1).await;
    until_status(&daemon, &id, "stopped").await;

    // Whoever writes need not know that it slept.
    say(&daemon, &id, "p2").await;
    until_count(&daemon, &events, "turn.completed", 2).await;

    // The same for one that is put in the queue.
    until_status(&daemon, &id, "stopped").await;
    let path = format!("/sessions/{id}/queue");
    let body = json!({"request_id": "q1", "text": "hello again"});
    let sent = call(&daemon, "POST", &path, Some(body)).await;
    assert!(sent.status < 300, "raw: {}", sent.raw);
    until_count(&daemon, &events, "turn.completed", 3).await;
}

#[tokio::test]
async fn a_chat_that_waits_for_an_answer_stays_awake() {
    let (daemon, ws) = (daemon().await, workspace(Some("approve")));
    let id = chat(&daemon, &ws).await;
    say(&daemon, &id, "p1").await;
    until_status(&daemon, &id, "waiting").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(status(&daemon, &id).await, "waiting");
}
