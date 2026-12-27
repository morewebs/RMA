//! A chat stopped by its App's plan limit: what it says, and how it goes on.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A server that answers every request with one status and keeps what it got.
struct Hook {
    url: String,
    got: Arc<Mutex<Vec<String>>>,
}

async fn hook(status: u16) -> Hook {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&got);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut raw = Vec::new();
            let mut part = [0u8; 4096];
            while !complete(&raw) {
                match stream.read(&mut part).await {
                    Ok(n) if n > 0 => raw.extend_from_slice(&part[..n]),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            kept.lock().unwrap().push(text);
            let answer = format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\n\r\n");
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    Hook {
        url: format!("http://localhost:{port}/limit?key=SECRET"),
        got,
    }
}

fn complete(raw: &[u8]) -> bool {
    let text = String::from_utf8_lossy(raw);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    body.len() >= length
}

async fn chat(daemon: &TestDaemon, app: &str, ws: &tempfile::TempDir) -> String {
    let body = json!({"request_id": "c1", "harness": app, "workspace": ws.path()});
    let made = call(daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(made.status, 201, "raw: {}", made.raw);
    let id = made.body["id"].as_str().expect("id").to_string();
    until_status(daemon, &id, &["idle"]).await;
    id
}

async fn post(daemon: &TestDaemon, path: &str, body: Value) -> Reply {
    let reply = call(daemon, "POST", path, Some(body)).await;
    assert!(reply.status < 300, "{path}: {}", reply.raw);
    reply
}

async fn say(daemon: &TestDaemon, id: &str, request: &str, text: &str) {
    let path = format!("/sessions/{id}/prompts");
    post(daemon, &path, json!({"request_id": request, "text": text})).await;
}

async fn rule(daemon: &TestDaemon, url: &str, wait: u32) -> Value {
    let body = json!({
        "request_id": "r1", "harness": "opencode", "method": "POST", "url": url,
        "headers": [{"name": "X-Key", "value": "hidden-value"}],
        "body": "{\"limit\": true}", "wait_seconds": wait,
    });
    post(daemon, "/limits/rules", body).await.body["result"].clone()
}

async fn rules(daemon: &TestDaemon) -> Value {
    call(daemon, "GET", "/limits/rules", None).await.body
}

/// Polls the chat until `ready` says so.
async fn until(daemon: &TestDaemon, id: &str, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..400 {
        last = call(daemon, "GET", &format!("/sessions/{id}"), None)
            .await
            .body;
        if ready(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the chat never {what}: {last}");
}

async fn until_run(daemon: &TestDaemon, state: &str) -> Value {
    for _ in 0..300 {
        let run = rules(daemon).await["rules"][0]["runs"][0].clone();
        if run["state"] == state {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no run is {state}: {}", rules(daemon).await);
}

fn prompts(ws: &tempfile::TempDir) -> Vec<String> {
    let file = std::fs::read_to_string(ws.path().join("fixture-prompts")).unwrap_or_default();
    file.lines().map(String::from).collect()
}

fn continues(ws: &tempfile::TempDir) -> usize {
    let all = prompts(ws);
    all.iter().filter(|line| line.trim() == "continue").count()
}

#[tokio::test]
async fn a_rule_sends_its_request_waits_and_goes_on_in_the_same_chat() {
    let (daemon, ws, hook) = (
        start_daemon(&[]).await,
        workspace(Some("limit-v2")),
        hook(204).await,
    );
    let made = rule(&daemon, &hook.url, 2).await;
    assert_eq!(made["headers"], json!(["X-Key"]));
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;

    // OpenCode would wait an hour. The chat says so, and when it goes on.
    let waiting = until(&daemon, &id, "waited", |s| !s["limit"]["next"].is_null()).await;
    assert_eq!(waiting["limit"]["harness"], "opencode");
    assert!(waiting["limit"]["reset"].is_i64(), "{waiting}");
    assert_eq!(continues(&ws), 0, "not before the wait is over");

    let done = until(&daemon, &id, "went on", |s| {
        s["status"] == "idle" && s["limit"].is_null()
    })
    .await;
    assert_eq!(done["harness"], "opencode");
    assert_eq!(continues(&ws), 1, "{:?}", prompts(&ws));
    until_run(&daemon, "continued").await;

    let got = hook.got.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("POST /limit?key=SECRET HTTP/1.1"));
    assert!(got[0].to_lowercase().contains("x-key: hidden-value"));
    assert!(got[0].ends_with("{\"limit\": true}"));

    // The header's value and the address's key are told to nobody.
    assert!(!rules(&daemon).await.to_string().contains("hidden-value"));
    let events = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        2,
    )
    .await;
    let told = dump(&events);
    assert!(!told.contains("SECRET") && !told.contains("hidden-value"));
}

#[tokio::test]
async fn a_request_that_fails_leaves_the_chat_and_says_why() {
    let (daemon, ws, hook) = (
        start_daemon(&[]).await,
        workspace(Some("limit-v2")),
        hook(500).await,
    );
    rule(&daemon, &hook.url, 0).await;
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    let run = until_run(&daemon, "failed").await;
    assert_eq!(run["status"], 500);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(continues(&ws), 0);
    let left = until(&daemon, &id, "kept its limit", |s| !s["limit"].is_null()).await;
    assert!(left["limit"]["next"].is_null());
}

#[tokio::test]
async fn a_rule_gives_up_after_three_tries_without_a_reply() {
    let (daemon, ws, hook) = (
        start_daemon(&[]).await,
        workspace(Some("limit-stays-v2")),
        hook(200).await,
    );
    rule(&daemon, &hook.url, 0).await;
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    for _ in 0..300 {
        if continues(&ws) >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(continues(&ws), 3, "{:?}", prompts(&ws));
    assert_eq!(hook.got.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn whoever_stops_the_chat_during_the_wait_comes_first() {
    let (daemon, ws, hook) = (
        start_daemon(&[]).await,
        workspace(Some("limit-v2")),
        hook(200).await,
    );
    rule(&daemon, &hook.url, 3).await;
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    until(&daemon, &id, "waited", |s| !s["limit"]["next"].is_null()).await;
    let path = format!("/sessions/{id}/interrupt");
    post(&daemon, &path, json!({"request_id": "stop"})).await;
    until_run(&daemon, "dropped").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(continues(&ws), 0);
}

#[tokio::test]
async fn a_rule_turned_off_during_the_wait_does_nothing_more() {
    let (daemon, ws, hook) = (
        start_daemon(&[]).await,
        workspace(Some("limit-v2")),
        hook(200).await,
    );
    let made = rule(&daemon, &hook.url, 3).await;
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    until(&daemon, &id, "waited", |s| !s["limit"]["next"].is_null()).await;
    let path = format!("/limits/rules/{}/enabled", made["id"].as_str().unwrap());
    post(
        &daemon,
        &path,
        json!({"request_id": "off", "enabled": false}),
    )
    .await;
    until_run(&daemon, "dropped").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(continues(&ws), 0);
}

#[tokio::test]
async fn a_kept_header_never_goes_to_another_address() {
    let (daemon, first, other) = (start_daemon(&[]).await, hook(200).await, hook(200).await);
    let made = rule(&daemon, &first.url, 0).await;
    let body = |request: &str, url: &str| {
        json!({
            "request_id": request, "id": made["id"], "harness": "opencode", "method": "POST",
            "url": url, "headers": [{"name": "X-Key"}], "wait_seconds": 0,
        })
    };
    let test = "/limits/rules/test";
    let same = post(&daemon, test, body("t1", &first.url)).await;
    assert_eq!(same.body["result"], json!({"ok": true, "status": 200}));
    assert!(first.got.lock().unwrap()[0].contains("hidden-value"));
    let moved = call(&daemon, "POST", test, Some(body("t2", &other.url))).await;
    assert_eq!(moved.status, 400, "{}", moved.raw);
    assert!(other.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_chat_goes_on_once_at_the_reset_also_after_a_restart() {
    let (daemon, ws) = (start_daemon(&[]).await, workspace(Some("limit")));
    let id = chat(&daemon, "claude", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    let limited = until(&daemon, &id, "hit its limit", |s| !s["limit"].is_null()).await;
    assert!(limited["limit"]["reset"].is_i64(), "{limited}");
    let path = format!("/sessions/{id}/limit");
    post(
        &daemon,
        &path,
        json!({"request_id": "l1", "action": "later"}),
    )
    .await;

    // As when the computer restarts: nobody stopped the chat.
    daemon.app().supervisor.shutdown_all().await;
    let again = start_again(&daemon).await;
    let before = call(&again, "GET", &format!("/sessions/{id}"), None).await;
    assert!(!before.body["limit"]["next"].is_null(), "{}", before.raw);
    until(&again, &id, "went on", |s| {
        s["limit"].is_null() && s["status"] == "idle"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let events = until_count(
        &again,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        2,
    )
    .await;
    let sent = |(_, p): &&(u64, Value)| p["message"]["text"] == "continue";
    assert_eq!(events.iter().filter(sent).count(), 1, "{}", dump(&events));
}

#[tokio::test]
async fn a_limited_chat_goes_on_in_another_app_with_one_press() {
    let (daemon, ws) = (start_daemon(&[]).await, workspace(Some("limit-v2")));
    let id = chat(&daemon, "opencode", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    until(&daemon, &id, "hit its limit", |s| !s["limit"].is_null()).await;
    let path = format!("/sessions/{id}/limit");
    let shown = call(&daemon, "GET", &path, None).await;
    let apps = shown.body["apps"].as_array().cloned().unwrap_or_default();
    assert!(
        apps.iter().any(|app| app["id"] == "claude"),
        "{}",
        shown.raw
    );
    assert!(apps.iter().all(|app| app["id"] != "opencode"));
    let switch = json!({"request_id": "s1", "action": "switch", "app": "claude"});
    post(&daemon, &path, switch).await;
    let moved = until(&daemon, &id, "went on", |s| s["status"] == "idle").await;
    assert_eq!(moved["harness"], "claude");
    assert!(moved["limit"].is_null());
}

#[tokio::test]
async fn a_chosen_switch_moves_a_chat_once_and_never_back() {
    let (daemon, ws) = (start_daemon(&[]).await, workspace(Some("limit")));
    // Both ways: two used-up Apps must not hand the chat to and fro. Claude's
    // stand-in says that it is used up unless it is told to continue, so the
    // first message to it after the move is answered.
    for (from, to) in [("claude", "codex"), ("codex", "claude")] {
        let body = json!({"request_id": format!("sw-{from}"), "to": to});
        let set = call(
            &daemon,
            "PUT",
            &format!("/limits/switches/{from}"),
            Some(body),
        )
        .await;
        assert_eq!(set.status, 200, "{}", set.raw);
    }
    let id = chat(&daemon, "claude", &ws).await;
    say(&daemon, &id, "p1", "build it").await;
    let moved = until(&daemon, &id, "moved", |s| s["harness"] == "codex").await;
    assert!(moved["limit"].is_null());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let stayed = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(stayed.body["harness"], "codex");
}
