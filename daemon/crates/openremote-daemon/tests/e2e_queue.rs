//! The chat's queue: a message sent while a turn is working waits in the
//! daemon and runs as its own turn when that one ends - it never reaches
//! the harness early. An interrupt holds the queue until the user resumes
//! it; Steer takes a message out of the queue and puts it into the
//! running turn now (or, on a harness that runs one process per prompt,
//! interrupts the turn and runs the message next).

mod common;

use common::*;
use serde_json::{Value, json};

async fn session(daemon: &TestDaemon, harness: &str, ws: &tempfile::TempDir) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": format!("q-create-{harness}"), "harness": harness, "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    created.body["id"].as_str().expect("session id").to_string()
}

async fn post(daemon: &TestDaemon, path: &str, body: Value) -> Reply {
    let reply = call(daemon, "POST", path, Some(body)).await;
    assert!(reply.status < 300, "{path}: {} {}", reply.status, reply.raw);
    reply
}

fn user_texts(events: &[(u64, Value)]) -> Vec<String> {
    events
        .iter()
        .filter(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "user")
        .map(|(_, e)| e["message"]["text"].as_str().unwrap_or("").to_string())
        .collect()
}

fn replies(events: &[(u64, Value)]) -> Vec<String> {
    events
        .iter()
        .filter(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "assistant")
        .map(|(_, e)| e["message"]["text"].as_str().unwrap_or("").to_string())
        .collect()
}

fn queue_len(session: &Value) -> usize {
    session["queue"].as_array().map(|q| q.len()).unwrap_or(0)
}

/// Let the held turn end. These tests need a turn that is still running
/// while they queue, look and interrupt, so the fixture holds it open
/// until this file appears: the turn lasts exactly as long as the test
/// needs, and a busy machine cannot end it first.
fn release(ws: &tempfile::TempDir) {
    std::fs::write(ws.path().join("fixture-release"), b"go").expect("release the held turn");
}

#[tokio::test]
async fn a_queued_message_waits_for_the_turn_then_runs_as_its_own() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    // `hold`: the turn stays open until this test releases it, so the
    // queue fills and is read on the test's own schedule.
    let ws = workspace(Some("hold"));
    let id = session(&daemon, "claude", &ws).await;
    let path = format!("/sessions/{id}/events");

    post(
        &daemon,
        &format!("/sessions/{id}/prompts"),
        json!({"request_id": "q1-p", "text": "first"}),
    )
    .await;
    until_kinds(&daemon, &path, &["tool.started"]).await;
    post(
        &daemon,
        &format!("/sessions/{id}/queue"),
        json!({"request_id": "q1-a", "text": "second"}),
    )
    .await;
    let third = post(
        &daemon,
        &format!("/sessions/{id}/queue"),
        json!({"request_id": "q1-b", "text": "third"}),
    )
    .await;

    // Both wait in the daemon; the harness has seen only the first.
    let now = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;
    assert_eq!(queue_len(&now), 2, "{now}");
    let so_far = until_count(&daemon, &path, "queue.changed", 2).await;
    assert_eq!(user_texts(&so_far), vec!["first"], "{}", dump(&so_far));

    // Removing one leaves the other to run.
    let third_id = third.body["result"]["queue"][1]["id"]
        .as_str()
        .expect("queued id")
        .to_string();
    post(
        &daemon,
        &format!("/sessions/{id}/queue/{third_id}/remove"),
        json!({"request_id": "q1-r"}),
    )
    .await;

    // The turn has been open all along; now let it end, and the one
    // message left in the queue runs as its own turn.
    release(&ws);

    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(
        user_texts(&events),
        vec!["first", "second"],
        "{}",
        dump(&events)
    );
    assert_eq!(
        replies(&events),
        vec!["done: first", "done: second"],
        "{}",
        dump(&events)
    );
    // The queued message opened its own turn after the first one ended.
    let kinds: Vec<String> = events.iter().map(|(_, e)| kind(e)).collect();
    let first_end = kinds
        .iter()
        .position(|k| k == "turn.completed")
        .expect("first end");
    let second_start = kinds
        .iter()
        .rposition(|k| k == "turn.started")
        .expect("second start");
    assert!(second_start > first_end, "{}", dump(&events));
    let after = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;
    assert_eq!(queue_len(&after), 0, "{after}");
}

#[tokio::test]
async fn stop_runs_pending_steers_once_and_keeps_the_queue_paused() {
    let daemon = start_daemon(&[("codex", fixture_agent())]).await;
    let ws = workspace(Some("stop-steers"));
    let id = session(&daemon, "codex", &ws).await;
    let path = format!("/sessions/{id}/events");
    for (route, text) in [
        ("prompts", "original"),
        ("queue", "later"),
        ("steer", "change direction"),
        ("steer", "keep tests"),
        ("interrupt", "stop"),
    ] {
        post(
            &daemon,
            &format!("/sessions/{id}/{route}"),
            json!({"request_id": text, "text": text}),
        )
        .await;
    }
    let events = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        until_count(&daemon, &path, "turn.completed", 2),
    )
    .await
    .expect("pending steers did not run after Stop");
    assert_eq!(
        user_texts(&events),
        ["original", "change direction", "keep tests"]
    );
    let answers = replies(&events);
    assert_eq!(answers.len(), 1);
    assert!(
        answers[0].starts_with("done: change direction\n\nkeep tests on "),
        "{answers:?}"
    );
    let held = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(held["queue_paused"], true);
    assert_eq!(queue_len(&held), 1);
    assert_eq!(held["queue"][0]["text"], "later");

    post(
        &daemon,
        &format!("/sessions/{id}/prompts"),
        json!({"request_id": "manual", "text": "another message"}),
    )
    .await;
    let later = until_count(&daemon, &path, "turn.completed", 3).await;
    assert_eq!(replies(&later).len(), 2);
    let held = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(held["queue_paused"], true);
    assert_eq!(held["queue"][0]["text"], "later");
}

/// An App can take a while to start. What is queued meanwhile runs once it is
/// up: no turn ends then to send it on.
#[tokio::test]
async fn a_message_queued_while_the_app_starts_runs_once_it_is_up() {
    let daemon = start_daemon(&[("codex", fixture_agent())]).await;
    let ws = workspace(Some("hold-start"));
    let create = session(&daemon, "codex", &ws);
    let queue = async {
        let held = ws.path().join("fixture-start-held");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !held.is_file() {
            assert!(std::time::Instant::now() < deadline, "no start was held");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let listed = call(&daemon, "GET", "/sessions", None).await.body;
        let id = listed
            .as_array()
            .or_else(|| listed["sessions"].as_array())
            .and_then(|chats| chats.first())
            .and_then(|chat| chat["id"].as_str())
            .unwrap_or_else(|| panic!("no chat listed: {listed}"))
            .to_string();
        let queued = post(
            &daemon,
            &format!("/sessions/{id}/queue"),
            json!({"request_id": "q-start", "text": "are you up"}),
        )
        .await;
        release(&ws);
        queued
    };
    let (id, queued) = tokio::join!(create, queue);
    let chat = &queued.body["result"];
    assert_eq!(queue_len(chat), 1, "{}", queued.raw);
    assert_ne!(chat["queue_paused"], true, "{}", queued.raw);
    let path = format!("/sessions/{id}/events");
    let events = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        until_count(&daemon, &path, "turn.completed", 1),
    )
    .await
    .expect("the queued message never ran");
    assert_eq!(user_texts(&events), ["are you up"]);
}

#[tokio::test]
async fn an_interrupt_holds_the_queue_until_resume() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    // The turn is held open, so the interrupt lands inside it however
    // slow the machine is. What the test asserts is the queue's state
    // after the interrupt, which the hold makes deterministic.
    let ws = workspace(Some("hold"));
    let id = session(&daemon, "claude", &ws).await;
    let path = format!("/sessions/{id}/events");

    post(
        &daemon,
        &format!("/sessions/{id}/prompts"),
        json!({"request_id": "q2-p", "text": "first"}),
    )
    .await;
    until_kinds(&daemon, &path, &["tool.started"]).await;
    post(
        &daemon,
        &format!("/sessions/{id}/queue"),
        json!({"request_id": "q2-a", "text": "second"}),
    )
    .await;
    post(
        &daemon,
        &format!("/sessions/{id}/interrupt"),
        json!({"request_id": "q2-i"}),
    )
    .await;
    // The interrupt has landed inside the turn (the turn could not have
    // ended on its own); let the harness finish so the boundary arrives.
    release(&ws);
    until_count(&daemon, &path, "turn.completed", 1).await;
    let held = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(held["queue_paused"], true, "{held}");
    assert_eq!(queue_len(&held), 1, "{held}");

    // Held: the turn's end did not fire it - it is still in the queue
    // (checked above, after the turn ended), and nothing new was sent.

    post(
        &daemon,
        &format!("/sessions/{id}/queue/resume"),
        json!({"request_id": "q2-r"}),
    )
    .await;
    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    assert_eq!(
        user_texts(&events),
        vec!["first", "second"],
        "{}",
        dump(&events)
    );
    let after = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(queue_len(&after), 0, "{after}");
    assert!(
        after.get("queue_paused").is_none() || after["queue_paused"] == false,
        "{after}"
    );
}

#[tokio::test]
async fn steering_a_queued_message_puts_it_into_the_running_claude_turn() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    // The fixture folds a mid-turn message into its open turn, like the
    // real CLI, and answers both at once.
    let ws = workspace(Some("steer"));
    let id = session(&daemon, "claude", &ws).await;
    let path = format!("/sessions/{id}/events");

    post(
        &daemon,
        &format!("/sessions/{id}/prompts"),
        json!({"request_id": "q3-p", "text": "first"}),
    )
    .await;
    until_kinds(&daemon, &path, &["tool.started"]).await;
    let queued = post(
        &daemon,
        &format!("/sessions/{id}/queue"),
        json!({"request_id": "q3-a", "text": "second"}),
    )
    .await;
    let item = queued.body["result"]["queue"][0]["id"]
        .as_str()
        .expect("queued id")
        .to_string();
    post(
        &daemon,
        &format!("/sessions/{id}/queue/{item}/steer"),
        json!({"request_id": "q3-s"}),
    )
    .await;

    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(
        user_texts(&events),
        vec!["first", "second"],
        "{}",
        dump(&events)
    );
    assert_eq!(
        replies(&events),
        vec!["done: first + second"],
        "{}",
        dump(&events)
    );
    // One turn: the steered message joined it.
    let started = events
        .iter()
        .filter(|(_, e)| kind(e) == "turn.started")
        .count();
    assert_eq!(started, 1, "{}", dump(&events));
    let after = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;
    assert_eq!(queue_len(&after), 0, "{after}");
}

#[tokio::test]
async fn steer_on_a_one_process_per_prompt_harness_interrupts_and_runs_next() {
    let daemon = start_daemon(&[("grok", fixture_agent())]).await;
    // Held: the steer has to land inside a turn that is still running,
    // and on this harness it kills that turn's process.
    let ws = workspace(Some("hold"));
    let id = session(&daemon, "grok", &ws).await;
    let path = format!("/sessions/{id}/events");

    post(
        &daemon,
        &format!("/sessions/{id}/prompts"),
        json!({"request_id": "q4-p", "text": "first"}),
    )
    .await;
    until_status(&daemon, &id, &["working"]).await;
    post(
        &daemon,
        &format!("/sessions/{id}/steer"),
        json!({"request_id": "q4-s", "text": "second"}),
    )
    .await;
    // The first turn was cut short by the steer; the message runs next,
    // and its process needs the same release the first one never got.
    release(&ws);

    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(
        user_texts(&events),
        vec!["first", "second"],
        "{}",
        dump(&events)
    );
    // The first turn was cut short for the steer; only the second answered.
    assert_eq!(replies(&events), vec!["done: second"], "{}", dump(&events));
    let after = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;
    assert!(
        after.get("queue_paused").is_none() || after["queue_paused"] == false,
        "{after}"
    );
}

/// Quitting RMA ends every App. A chat that was at rest is only stopped, and
/// one that was cut off says so in words the user understands.
#[tokio::test]
async fn a_quit_fails_only_the_chat_it_cuts_off() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let resting_ws = workspace(None);
    let resting = session(&daemon, "claude", &resting_ws).await;
    until_status(&daemon, &resting, &["idle"]).await;
    let busy_ws = workspace(Some("hold"));
    let created = post(
        &daemon,
        "/sessions",
        json!({"request_id": "q-busy", "harness": "claude", "workspace": busy_ws.path()}),
    )
    .await;
    let busy = created.body["id"].as_str().expect("session id").to_string();
    post(
        &daemon,
        &format!("/sessions/{busy}/prompts"),
        json!({"request_id": "q-busy-p", "text": "first"}),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{busy}/events"),
        &["tool.started"],
    )
    .await;

    daemon.app().supervisor.shutdown_all().await;

    let after = |id: String| {
        let daemon = &daemon;
        async move {
            call(daemon, "GET", &format!("/sessions/{id}"), None)
                .await
                .body
        }
    };
    let resting = after(resting).await;
    assert_eq!(resting["status"], "stopped", "{resting}");
    assert!(resting["last_error"].is_null(), "{resting}");
    let busy = after(busy).await;
    assert_eq!(busy["status"], "failed", "{busy}");
    let why = busy["last_error"].as_str().unwrap_or_default();
    assert!(why.starts_with("RMA was closed while"), "{busy}");
}
