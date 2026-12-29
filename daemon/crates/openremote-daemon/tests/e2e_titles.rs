//! What a chat is called: the title its App writes after the first message, a
//! new one on request, and the name a person typed over either.

mod common;

use std::path::Path;

use common::*;
use serde_json::{Value, json};

const ASK: &str = "please find out why the login page rejects refresh tokens";
const TITLE: &str = "Titled by the fixture";

async fn chat(daemon: &TestDaemon, harness: &str, folder: &Path) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "t-create", "harness": harness, "workspace": folder})),
    )
    .await;
    created.body["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no chat: {}", created.raw))
        .to_string()
}

async fn say(daemon: &TestDaemon, id: &str, request: &str, text: &str) {
    let path = format!("/sessions/{id}/prompts");
    let body = json!({"request_id": request, "text": text});
    let sent = call(daemon, "POST", &path, Some(body)).await;
    assert!(sent.status < 300, "{}", sent.raw);
}

async fn regenerate(daemon: &TestDaemon, id: &str, request: &str) -> Reply {
    let path = format!("/sessions/{id}/title/generate");
    call(daemon, "POST", &path, Some(json!({"request_id": request}))).await
}

async fn until_titled(daemon: &TestDaemon, id: &str, title: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..200 {
        last = call(daemon, "GET", &format!("/sessions/{id}"), None)
            .await
            .body;
        if last["title"] == title {
            return last;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("never called {title:?}: {last}");
}

fn renamed_in_the_app(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("fixture-renamed")).unwrap_or_default()
}

#[tokio::test]
async fn claude_names_the_chat_and_names_it_again_when_asked() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("titles"));
    let id = chat(&daemon, "claude", ws.path()).await;
    say(&daemon, &id, "t-1", ASK).await;
    let named = until_titled(&daemon, &id, TITLE).await;
    assert_eq!(named["title_source"], "app");
    assert_eq!(renamed_in_the_app(ws.path()), "", "Claude Code saved it");

    until_status(&daemon, &id, &["idle"]).await;
    let again = regenerate(&daemon, &id, "t-again").await;
    assert_eq!(again.status, 200, "{}", again.raw);
    assert_eq!(again.body["result"]["title"], "Titled again");
    for _ in 0..50 {
        if !renamed_in_the_app(ws.path()).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(renamed_in_the_app(ws.path()).trim(), "Titled again");
}

#[tokio::test]
async fn a_typed_name_stays_until_a_new_title_is_asked_for() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("titles"));
    let id = chat(&daemon, "claude", ws.path()).await;
    let none = regenerate(&daemon, &id, "t-none").await;
    assert_eq!(none.status, 409, "nothing was said yet: {}", none.raw);
    let path = format!("/sessions/{id}/title");
    let typed = json!({"request_id": "t-name", "title": "Mine"});
    let typed = call(&daemon, "POST", &path, Some(typed)).await;
    assert_eq!(typed.status, 200, "{}", typed.raw);
    say(&daemon, &id, "t-1", ASK).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    let kept = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(kept["title"], "Mine");
    assert_eq!(kept["title_source"], "user");

    // The App is started for it, and the chat has no new message.
    let stop = json!({"request_id": "t-stop"});
    call(&daemon, "POST", &format!("/sessions/{id}/stop"), Some(stop)).await;
    until_status(&daemon, &id, &["stopped"]).await;
    let again = regenerate(&daemon, &id, "t-again").await;
    assert_eq!(again.status, 200, "{}", again.raw);
    assert_eq!(again.body["result"]["title"], "Titled again");
    assert_eq!(again.body["result"]["next_turn"], kept["next_turn"]);
}

#[tokio::test]
async fn codex_writes_a_title_beside_the_chat_and_none_of_it_shows() {
    let daemon = start_daemon(&[("codex", fixture_agent())]).await;
    let ws = workspace(Some("titles"));
    let id = chat(&daemon, "codex", ws.path()).await;
    say(&daemon, &id, "t-1", ASK).await;
    until_titled(&daemon, &id, TITLE).await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    let turns = events
        .iter()
        .filter(|(_, event)| kind(event) == "turn.completed")
        .count();
    assert_eq!(turns, 1, "{}", dump(&events));
    let shown = events
        .iter()
        .filter(|(_, event)| kind(event) == "message.added")
        .any(|(_, event)| event["message"]["text"].to_string().contains("Titled by"));
    assert!(!shown, "{}", dump(&events));
    for _ in 0..50 {
        if !renamed_in_the_app(ws.path()).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(renamed_in_the_app(ws.path()).trim(), TITLE);
}

#[tokio::test]
async fn pi_writes_a_title_in_a_run_of_its_own() {
    let daemon = start_daemon(&[("pi", fixture_agent())]).await;
    let ws = workspace(Some("titles"));
    let id = chat(&daemon, "pi", ws.path()).await;
    say(&daemon, &id, "t-1", ASK).await;
    until_titled(&daemon, &id, TITLE).await;
}

#[tokio::test]
async fn a_title_that_comes_after_the_reply_is_asked_for_once() {
    let daemon = start_daemon(&[("pi", fixture_agent())]).await;
    let ws = workspace(Some("titles"));
    let held = ws.path().join("fixture-title-held");
    std::fs::write(&held, "").expect("hold the title");
    let id = chat(&daemon, "pi", ws.path()).await;
    say(&daemon, &id, "t-1", ASK).await;
    until_status(&daemon, &id, &["idle"]).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    std::fs::remove_file(&held).expect("let the title go");
    until_titled(&daemon, &id, TITLE).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let runs = std::fs::read_to_string(ws.path().join("fixture-title-runs")).expect("the runs");
    assert_eq!(runs.lines().count(), 1, "{runs}");
}

#[tokio::test]
async fn an_app_that_writes_no_titles_says_so_and_the_name_stays() {
    let daemon = start_daemon(&[("grok", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let id = chat(&daemon, "grok", ws.path()).await;
    say(&daemon, &id, "t-1", "fix the login").await;
    let refused = regenerate(&daemon, &id, "t-again").await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(
        refused.raw.contains("cannot write a title"),
        "{}",
        refused.raw
    );
    until_titled(&daemon, &id, "fix the login").await;
}
