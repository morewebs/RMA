//! Chats on a model connection: the App reaches the server through RMA, the
//! server's key stays with RMA, and a chat never moves to another source on
//! its own.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, Uri};
use axum::response::IntoResponse;
use common::*;
use serde_json::{Value, json};

const KEY: &str = "fixture-server-key";

/// The model of every message that arrived with the key.
type Asked = Arc<Mutex<Vec<String>>>;

/// A server that speaks Chat Completions and nothing else.
async fn chat_server() -> (String, Asked) {
    let asked = Asked::default();
    let log = Arc::clone(&asked);
    let app = axum::Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: String| {
        let log = Arc::clone(&log);
        async move {
            let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
            if sent != Some(&format!("Bearer {KEY}")) {
                return (axum::http::StatusCode::UNAUTHORIZED, "no key").into_response();
            }
            if uri.path() == "/v1/models" {
                let list = json!({"object": "list", "data": [{"id": "coder"}, {"id": "writer"}]});
                return axum::Json(list).into_response();
            }
            if uri.path() != "/v1/chat/completions" {
                return (axum::http::StatusCode::NOT_FOUND, "404 page not found").into_response();
            }
            let body: Value = serde_json::from_str(&body).unwrap_or_default();
            let model = body["model"].as_str().unwrap_or_default().to_string();
            log.lock().unwrap().push(model.clone());
            let message = if body["tools"].is_array() {
                json!({"role": "assistant", "content": null, "tool_calls": [
                    {"id": "c", "type": "function", "function":
                        {"name": "rma_check", "arguments": "{\"word\":\"ready\"}"}}]})
            } else {
                json!({"role": "assistant", "content": format!("{model} is ready")})
            };
            let reason = if body["tools"].is_array() {
                "tool_calls"
            } else {
                "stop"
            };
            axum::Json(
                json!({"id": "x", "object": "chat.completion", "model": model,
                "choices": [{"index": 0, "finish_reason": reason, "message": message}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}),
            )
            .into_response()
        }
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address").to_string();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (address, asked)
}

/// Connects the server under the name Office and gives its id.
async fn connect(daemon: &TestDaemon, address: &str) -> String {
    let body = json!({"address": address, "key": KEY});
    let started = call(daemon, "POST", "/connections/checks", Some(body)).await;
    assert_eq!(started.status, 200, "{}", started.raw);
    let check = started.body["check_id"].as_str().expect("id").to_string();
    for _ in 0..300 {
        let answer = call(daemon, "GET", &format!("/connections/checks/{check}"), None).await;
        if answer.body["done"] == true {
            let body = json!({"request_id": "save", "check_id": check, "name": "Office"});
            let saved = call(daemon, "POST", "/connections", Some(body)).await;
            assert_eq!(saved.status, 200, "{}", saved.raw);
            return saved.body["id"].as_str().expect("id").to_string();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the check never finished");
}

async fn start(daemon: &TestDaemon, app: &str, folder: &std::path::Path, source: &str) -> Reply {
    let body = json!({"request_id": format!("start-{app}-{}", folder.display()),
        "harness": app, "workspace": folder, "endpoint_id": source});
    call(daemon, "POST", "/sessions", Some(body)).await
}

/// Posts to the chat, with the action's name as the request's.
async fn act(daemon: &TestDaemon, id: &str, action: &str, request: &str, body: Value) -> Reply {
    let mut body = body;
    body["request_id"] = json!(request);
    call(
        daemon,
        "POST",
        &format!("/sessions/{id}/{action}"),
        Some(body),
    )
    .await
}

/// Runs one turn to its end and gives the chat's events.
async fn turn(daemon: &TestDaemon, id: &str, request: &str, nth: usize) -> String {
    let sent = act(daemon, id, "prompts", request, json!({"text": "hello"})).await;
    assert!(sent.status < 300, "{}", sent.raw);
    let path = format!("/sessions/{id}/events");
    for _ in 0..200 {
        let mut events = Vec::new();
        // The stream stays open: what came in this while is all there is.
        let reading = sse_collect_inner(daemon, &path, usize::MAX, &mut events);
        let _ = tokio::time::timeout(Duration::from_millis(400), reading).await;
        let ended = events.iter().filter(|(_, p)| kind(p) == "turn.completed");
        if ended.count() >= nth {
            until_status(daemon, id, &["idle"]).await;
            return events.iter().map(|(_, p)| p.to_string()).collect();
        }
    }
    panic!("turn {nth} never ended");
}

/// Where the App was last pointed: address, key and model.
fn pointed(folder: &std::path::Path) -> (String, String, String) {
    let seen = std::fs::read_to_string(folder.join("fixture-model")).expect("a turn ran");
    let mut parts = seen.lines().last().expect("a line").split(' ');
    let mut next = || parts.next().unwrap_or_default().to_string();
    (next(), next(), next())
}

/// The gateway's status for a request with this token.
async fn knock(base: &str, token: &str) -> u16 {
    let address = base.strip_prefix("http://").expect("loopback").to_string();
    let request = format!(
        "GET /v1/models HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {token}\r\n\
         connection: close\r\n\r\n"
    );
    let raw = tokio::task::spawn_blocking(move || {
        use std::io::{Read as _, Write as _};
        let mut stream = std::net::TcpStream::connect(address).expect("the gateway listens");
        stream.write_all(request.as_bytes()).expect("sent");
        let mut raw = String::new();
        stream.read_to_string(&mut raw).expect("answered");
        raw
    })
    .await
    .expect("knock");
    raw.split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .expect("status")
}

#[tokio::test]
async fn a_chat_runs_on_its_server_and_its_app_never_holds_the_key() {
    let (address, asked) = chat_server().await;
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let source = connect(&daemon, &address).await;
    asked.lock().unwrap().clear();
    let folder = workspace(Some("model"));
    let made = start(&daemon, "claude", folder.path(), &source).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    assert_eq!(made.body["endpoint_id"], json!(source));
    assert_eq!(made.body["model"], "coder");
    let id = made.body["id"].as_str().expect("id").to_string();

    let events = turn(&daemon, &id, "t1", 1).await;
    assert!(events.contains("coder is ready"), "{events}");
    assert_eq!(*asked.lock().unwrap(), ["coder"]);
    let (base, token, model) = pointed(folder.path());
    assert!(base.starts_with("http://127.0.0.1:"), "{base}");
    assert_eq!(model, "coder");
    assert!(!token.is_empty());
    let argv = std::fs::read_to_string(folder.path().join("fixture-claude-argv")).expect("argv");
    assert!(token != KEY && !argv.contains(&token) && !argv.contains(KEY));
    assert!(!events.contains(KEY) && !events.contains(&token));
    // The App's own name for its model does not replace the chat's.
    let chat = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(chat.body["model"], "coder", "{}", chat.raw);

    // The token ends with the process.
    assert_eq!(knock(&base, &token).await, 200);
    let stopped = act(&daemon, &id, "stop", "s1", json!({})).await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    let mut status = 200;
    for _ in 0..50 {
        status = knock(&base, &token).await;
        if status != 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, 403);
}

#[tokio::test]
async fn another_model_restarts_an_idle_chat_and_keeps_its_conversation() {
    let (address, asked) = chat_server().await;
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let source = connect(&daemon, &address).await;
    let folder = workspace(Some("model"));
    let made = start(&daemon, "claude", folder.path(), &source).await;
    let id = made.body["id"].as_str().expect("id").to_string();
    turn(&daemon, &id, "t1", 1).await;
    let before = pointed(folder.path());

    let choice = json!({"endpoint_id": source, "model": "writer"});
    let moved = act(&daemon, &id, "endpoint", "m1", choice).await;
    assert_eq!(moved.status, 200, "{}", moved.raw);
    assert_eq!(moved.body["model"], "writer");
    let events = turn(&daemon, &id, "t2", 2).await;
    assert!(events.contains("writer is ready"), "{events}");
    assert_eq!(asked.lock().unwrap().last().unwrap(), "writer");
    let after = pointed(folder.path());
    assert_eq!(after.2, "writer");
    assert_ne!(before.1, after.1, "a new process has a new token");
    assert_eq!(knock(&before.0, &before.1).await, 403);
    let argv = std::fs::read_to_string(folder.path().join("fixture-claude-argv")).expect("argv");
    assert!(argv.lines().last().unwrap().contains("--resume="), "{argv}");
}

#[tokio::test]
async fn a_busy_chat_keeps_its_source() {
    let (address, _) = chat_server().await;
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let source = connect(&daemon, &address).await;
    let folder = workspace(Some("hold"));
    let made = start(&daemon, "claude", folder.path(), &source).await;
    let id = made.body["id"].as_str().expect("id").to_string();
    act(&daemon, &id, "prompts", "t1", json!({"text": "hello"})).await;
    until_status(&daemon, &id, &["working"]).await;
    for choice in [
        json!({"endpoint_id": source, "model": "writer"}),
        json!({"endpoint_id": "app"}),
    ] {
        let request = format!("busy-{choice}");
        let refused = act(&daemon, &id, "endpoint", &request, choice).await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
        assert!(refused.raw.contains("stop it"), "{}", refused.raw);
    }
    std::fs::write(folder.path().join("fixture-release"), "").expect("release");
    let chat = until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(chat["endpoint_id"], json!(source));
    assert_eq!(chat["model"], "coder");
}

#[tokio::test]
async fn a_source_turned_off_or_removed_stops_its_chats_by_name() {
    let (address, asked) = chat_server().await;
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let source = connect(&daemon, &address).await;
    let folder = workspace(Some("model"));
    let made = start(&daemon, "claude", folder.path(), &source).await;
    let id = made.body["id"].as_str().expect("id").to_string();
    turn(&daemon, &id, "t1", 1).await;
    asked.lock().unwrap().clear();

    let path = format!("/connections/{source}");
    let off = json!({"request_id": "off", "enabled": false});
    let changed = call(&daemon, "PATCH", &path, Some(off)).await;
    assert_eq!(changed.status, 200, "{}", changed.raw);
    let refused = act(&daemon, &id, "prompts", "t2", json!({"text": "hello"})).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(refused.raw.contains("Office"), "{}", refused.raw);
    let other = workspace(Some("model"));
    let refused = start(&daemon, "claude", other.path(), &source).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(refused.raw.contains("Office"), "{}", refused.raw);

    act(&daemon, &id, "stop", "s1", json!({})).await;
    let gone = call(&daemon, "DELETE", &format!("{path}?request_id=gone"), None).await;
    assert_eq!(gone.status, 200, "{}", gone.raw);
    let refused = act(&daemon, &id, "resume", "r1", json!({})).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(refused.raw.contains("was removed"), "{}", refused.raw);
    assert!(
        asked.lock().unwrap().is_empty(),
        "nothing reached the server"
    );
}

#[tokio::test]
async fn codex_starts_on_a_server_and_grok_says_it_cannot() {
    let (address, _) = chat_server().await;
    let daemon = start_daemon(&[("codex", fixture_agent()), ("grok", fixture_agent())]).await;
    let source = connect(&daemon, &address).await;
    let folder = workspace(None);
    let made = start(&daemon, "codex", folder.path(), &source).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    assert_eq!(made.body["model"], "coder");
    let refused = start(&daemon, "grok", folder.path(), &source).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
}
