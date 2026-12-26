//! A chat's running tasks e2e: what the App reports is what
//! `/sessions/{id}/tasks` lists, one is stopped alone, a failure stays, and
//! all of it goes with the App's process.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

async fn tasks(daemon: &TestDaemon, id: &str, query: &str) -> Vec<Value> {
    let path = format!("/sessions/{id}/tasks{query}");
    let read = call(daemon, "GET", &path, None).await;
    assert_eq!(read.status, 200, "{}", read.raw);
    read.body["tasks"].as_array().expect("a list").clone()
}

fn states(tasks: &[Value]) -> Vec<(&str, &str)> {
    tasks
        .iter()
        .map(|task| {
            (
                task["id"].as_str().unwrap(),
                task["state"].as_str().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_chats_tasks_are_listed_stopped_and_forgotten() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("tasks"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "t-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_status(&daemon, &id, &["idle"]).await;
    assert!(tasks(&daemon, &id, "").await.is_empty());

    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "t-p", "text": "start both"})),
    )
    .await;
    assert!(sent.status < 300, "{}", sent.raw);
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;

    // The agent that worked beside them is no task.
    let listed = tasks(&daemon, &id, "?output=true").await;
    assert_eq!(states(&listed), [("b1", "running"), ("b2", "running")]);
    assert_eq!(listed[0]["title"], "Start the dev server");
    assert_eq!(listed[0]["command"], "run b1");
    assert_eq!(listed[0]["output"], "b1 is ready");
    assert_eq!(listed[0]["can_stop"], true);

    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/tasks/b1/stop"),
        Some(json!({})),
    )
    .await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    let mut listed = Vec::new();
    for _ in 0..100 {
        listed = tasks(&daemon, &id, "").await;
        if listed.len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(states(&listed), [("b2", "running")]);

    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    for _ in 0..100 {
        listed = tasks(&daemon, &id, "").await;
        if states(&listed) == [("b2", "failed")] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(states(&listed), [("b2", "failed")]);
    assert_eq!(listed[0]["can_stop"], false);

    let ended = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "t-stop"})),
    )
    .await;
    assert!(ended.status < 300, "{}", ended.raw);
    until_status(&daemon, &id, &["stopped"]).await;
    assert!(tasks(&daemon, &id, "").await.is_empty());
}

#[tokio::test]
async fn a_chat_that_is_not_there_has_no_tasks_to_read() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let bad = call(&daemon, "GET", "/sessions/nope/tasks", None).await;
    assert_eq!(bad.status, 400, "{}", bad.raw);
}
