//! End-to-end integration tests for `rma-cli` and `rma-mcp` against a real
//! loopback Axum mock daemon (including SSE streaming, race-free send+wait,
//! live `mcp-port` rotation recovery, prefix/name resolution, `--read-only`,
//! and self-approval recursion protection).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::BufReader;

use openremote_cli::commands::{execute_command, parse_cli_args};
use openremote_cli::config::{ENV_DATA_DIR, ENV_RMA_CHAT_ID, PORT_FILE, TOKEN_FILE};
use openremote_cli::mcp::{McpArgs, serve_streams};
use openremote_cli::{CliConfig, DaemonClient, EnvLookup, ExecContext, OutputFormat, run_cli};

const TEST_TOKEN: &str = "test-secret-token";
const CHAT_1: &str = "1111aaaa-0000-0000-0000-000000000001";
const CHAT_2: &str = "2222bbbb-0000-0000-0000-000000000002";
const DECISION_1: &str = "dddd1111-0000-0000-0000-000000000001";
const DECISION_2: &str = "dddd2222-0000-0000-0000-000000000002";
const DEVICE_REMOTE: &str = "aaaa9999-0000-0000-0000-000000000009";

#[derive(Default)]
struct MockState {
    calls: Mutex<Vec<String>>,
    answered: Mutex<Vec<(String, Value)>>,
    prompts: Mutex<Vec<(String, Value)>>,
    created: Mutex<Vec<Value>>,
    /// What each team wait asked for and how long its caller holds it.
    team_waits: Mutex<Vec<(Value, Value)>>,
    /// How long starting a worker takes.
    spawn_takes: Mutex<Duration>,
    /// What the user answered an app; allowed everything it asks for when unset.
    app_answer: Mutex<Option<Value>>,
    /// The body of each `POST /mcp-apps/ask`.
    app_asks: Mutex<Vec<Value>>,
}

fn check_auth(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == format!("Bearer {TEST_TOKEN}"))
}

async fn start_mock_daemon() -> (u16, Arc<MockState>) {
    let state = Arc::new(MockState::default());

    let router = Router::new()
        .route("/healthz", get(|| async { Json(json!({ "ok": true })) }))
        .route(
            "/daemon/status",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "pid": 1234,
                        "mode": "serve",
                        "port": 12345,
                        "version": "0.4.0",
                        "browser_hosted": false,
                    })),
                )
            }),
        )
        .route(
            "/capabilities",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "daemon": "0.4.0",
                        "harnesses": [
                            { "id": "claude", "name": "Claude Code", "available": true, "enabled": true, "signed_in": true, "version": "2.1.0" },
                            {
                                "id": "codex", "name": "Codex", "available": true, "enabled": true, "signed_in": true, "version": "0.9.0",
                                "permission_modes": [{ "w": "manual", "l": "Manual" }, { "w": "accept_edits", "l": "Accept edits" }],
                                "default_permission": "accept_edits"
                            }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/diagnostics",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({ "daemon_version": "0.4.0", "counts": { "sessions": 2 } })),
                )
            }),
        )
        .route(
            "/openapi.json",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (StatusCode::OK, Json(json!({ "openapi": "3.1.0" })))
            }),
        )
        .route(
            "/cloud/devices",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "devices": [
                            { "id": "00000000-0000-0000-0000-000000000001", "name": "this-box", "kind": "machine", "platform": "windows", "online": true, "this_device": true },
                            { "id": DEVICE_REMOTE, "name": "build-server", "kind": "machine", "platform": "linux", "online": true, "this_device": false }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/devices/{id}/capabilities",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "daemon": "0.4.0-remote",
                        "device": id,
                        "harnesses": [{ "id": "codex", "name": "Codex", "available": true, "enabled": true }]
                    })),
                )
            }),
        )
        .route(
            "/devices/{id}/projects",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!([{ "id": "proj-remote", "folders": ["/srv/repo"] }])),
                )
            }),
        )
        .route(
            "/sessions/{id}/team/stop",
            post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                st.calls.lock().unwrap().push(format!("POST /sessions/{id}/team/stop"));
                (StatusCode::OK, Json(json!({ "stopped": 1 })))
            }),
        )
        .route(
            "/sessions/{id}/agents/call",
            post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Path(id): Path<String>, Json(body): Json<Value>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                let tool_name = body["name"].as_str().unwrap_or("");
                let action = body["arguments"]["action"].as_str().unwrap_or("");
                st.calls.lock().unwrap().push(format!("POST /sessions/{id}/agents/call {tool_name}:{action}"));
                if action == "wait" {
                    st.team_waits.lock().unwrap().push((
                        body["arguments"]["timeout_s"].clone(),
                        body["holds_s"].clone(),
                    ));
                }
                if action == "spawn" {
                    let takes = *st.spawn_takes.lock().unwrap();
                    tokio::time::sleep(takes).await;
                }
                let text = match (tool_name, action) {
                    ("agents_act", "spawn") => json!({
                        "agent": CHAT_2,
                        "title": "Worker",
                        "harness": body["arguments"]["harness"],
                        "workspace_mode": body["arguments"]["workspace"].as_str().unwrap_or("inherit"),
                    }).to_string(),
                    ("agents_query", "list") => format!("- {CHAT_2} \"Worker\" - Codex, idle, depth 1"),
                    ("agents_query", "diff") => "No changes".to_string(),
                    ("agents_act", "clean") => format!("Removed worktree for {CHAT_2}"),
                    _ => format!("ok:{tool_name}:{action}"),
                };
                (
                    StatusCode::OK,
                    Json(json!({ "content": [{ "type": "text", "text": text }] })),
                )
            }),
        )
        .route(
            "/machines",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!([{ "id": "mach-1", "name": "local", "status": "online" }])),
                )
            }),
        )
        .route(
            "/projects",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!([{ "id": "proj-1", "folders": ["/work/rma"] }])),
                )
            }),
        )
        .route(
            "/sessions",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!([
                        { "id": CHAT_1, "harness": "claude", "status": "waiting", "title": "Build CLI" },
                        {
                            "id": CHAT_2,
                            "harness": "codex",
                            "status": "idle",
                            "title": "Refactor Bots",
                            "model": "gpt-6.2-sol",
                            "effort": "high",
                            "workspace": "/data/worktrees/w-1",
                            "parent": {
                                "chat": CHAT_1,
                                "depth": 1,
                                "role": "worker",
                                "brief": "Refactor the bots module",
                                "spawned_at": 1,
                                "start_id": "k1",
                                "workspace_mode": "worktree",
                                "worktree_branch": "rma/w-1"
                            }
                        }
                    ])),
                )
            })
            .post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Json(body): Json<Value>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                st.calls.lock().unwrap().push(format!("POST /sessions {}", body["harness"]));
                st.created.lock().unwrap().push(body.clone());
                (
                    StatusCode::CREATED,
                    Json(json!({
                        "id": CHAT_2,
                        "harness": body["harness"],
                        "status": "idle",
                        "workspace": body.get("workspace").cloned().unwrap_or(Value::Null),
                    })),
                )
            }),
        )
        .route(
            "/sessions/{id}",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                let title = if id == CHAT_1 { "Build CLI" } else { "Refactor Bots" };
                let status = if id == CHAT_1 { "waiting" } else { "idle" };
                (
                    StatusCode::OK,
                    Json(json!({ "id": id, "harness": "claude", "status": status, "title": title })),
                )
            }),
        )
        .route(
            "/sessions/{id}/history",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "session": { "id": id, "harness": "claude", "status": "idle", "title": "Build CLI" },
                        "head": 7,
                        "events": [
                            { "seq": 0, "session_id": id, "type": "message.added", "message": { "id": "m0", "turn": 0, "role": "user", "text": "hi" } },
                            { "seq": 1, "session_id": id, "type": "turn.started", "turn": 0 },
                            { "seq": 2, "session_id": id, "type": "message.delta", "turn": 0, "text": "hello " },
                            { "seq": 3, "session_id": id, "type": "message.delta", "turn": 0, "text": "world" },
                            { "seq": 4, "session_id": id, "type": "message.added", "message": { "id": "m1", "turn": 0, "role": "assistant", "text": "hello world" } },
                            { "seq": 5, "session_id": id, "type": "turn.completed", "turn": 0, "outcome": "success", "coarse": "completed" },
                            { "seq": 6, "session_id": id, "type": "session.status_changed", "status": "idle" }
                        ],
                        "decisions": if id == CHAT_1 { json!([claude_decision()]) } else { json!([]) }
                    })),
                )
            }),
        )
        .route(
            "/sessions/{id}/events",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return Response::builder()
                        .status(StatusCode::UNAUTHORIZED)
                        .body(Body::from("unauthorized"))
                        .unwrap();
                }
                let sse = concat!(
                    "id: 7\ndata: {\"seq\":7,\"type\":\"turn.started\",\"turn\":1}\n\n",
                    "id: 8\ndata: {\"seq\":8,\"type\":\"message.delta\",\"turn\":1,\"text\":\"Done!\"}\n\n",
                    "id: 9\ndata: {\"seq\":9,\"type\":\"message.added\",\"message\":{\"id\":\"m2\",\"turn\":1,\"role\":\"assistant\",\"text\":\"Done!\"}}\n\n",
                    "id: 10\ndata: {\"seq\":10,\"type\":\"turn.completed\",\"turn\":1,\"outcome\":\"success\",\"coarse\":\"completed\"}\n\n",
                    "id: 11\ndata: {\"seq\":11,\"type\":\"session.status_changed\",\"status\":\"idle\"}\n\n"
                );
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(sse))
                    .unwrap()
            }),
        )
        .route(
            "/sessions/{id}/prompts",
            post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Path(id): Path<String>, Json(body): Json<Value>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                st.prompts.lock().unwrap().push((id, body));
                (StatusCode::OK, Json(json!({ "status": "completed", "result": { "delivered": true } })))
            }),
        )
        .route(
            "/sessions/{id}/stop",
            post(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (StatusCode::OK, Json(json!({ "id": id, "status": "stopped" })))
            }),
        )
        .route(
            "/sessions/{id}/decisions",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                let list = if id == CHAT_1 {
                    json!([claude_decision()])
                } else {
                    json!([opencode_decision()])
                };
                (StatusCode::OK, Json(list))
            }),
        )
        .route(
            "/decisions/{id}/answer",
            post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Path(id): Path<String>, Json(body): Json<Value>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                st.answered.lock().unwrap().push((id.clone(), body));
                (StatusCode::OK, Json(json!({ "id": id, "state": "answered" })))
            }),
        )
        .route(
            "/sessions/{id}/snapshots",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                let snapshots = if id == CHAT_1 {
                    json!([
                        {
                            "session_id": id,
                            "turn": 0,
                            "repo_root": "/work/rma",
                            "pre_turn_tree_sha": "aaaaaaaaaaaa1111111111111111111111111111",
                            "pre_turn_ref": "refs/openremote/snapshots/1111aaaa/0-pre",
                            "post_turn_tree_sha": "bbbbbbbbbbbb2222222222222222222222222222",
                            "post_turn_ref": "refs/openremote/snapshots/1111aaaa/0-post",
                            "created_at": 1,
                            "completed_at": 2,
                            "turn_start_seq": 1
                        },
                        {
                            "session_id": id,
                            "turn": 1,
                            "repo_root": "/work/rma",
                            "pre_turn_tree_sha": "cccccccccccc3333333333333333333333333333",
                            "created_at": 3
                        }
                    ])
                } else {
                    json!([])
                };
                (
                    StatusCode::OK,
                    Json(json!({ "session_id": id, "snapshots": snapshots })),
                )
            }),
        )
        .route(
            "/agents/settings",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "tools": true,
                        "max_depth": 2,
                        "harnesses": [],
                        "permissions": { "codex": "manual" }
                    })),
                )
            }),
        )
        .route(
            "/harnesses/{id}/models",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                let models = if id == "codex" {
                    json!([
                        { "model": "gpt-6.2-sol", "is_default": true, "reasoning_efforts": ["low", "high"] },
                        { "model": "gpt-6.2-mini", "is_default": false }
                    ])
                } else {
                    json!([])
                };
                (StatusCode::OK, Json(models))
            }),
        )
        .route(
            "/bots",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({ "bots": [{ "id": "bot-ops", "name": "Ops Bot", "harness_id": "claude", "handle": "ops" }] })),
                )
            }),
        )
        .route(
            "/skills",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({ "skills": [{ "id": "tdd", "scope": "global", "enabled": true }] })),
                )
            }),
        )
        .route(
            "/mcp-apps/ask",
            post(
                |State(state): State<Arc<MockState>>, Json(body): Json<Value>| async move {
                    state.app_asks.lock().unwrap().push(body.clone());
                    let answer = state.app_answer.lock().unwrap().clone();
                    Json(answer.unwrap_or_else(|| {
                        json!({
                            "name": body["name"],
                            "state": "allowed",
                            "granted": body["permissions"],
                        })
                    }))
                },
            ),
        )
        .with_state(Arc::clone(&state));

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (port, state)
}

/// A pending approval as Claude Code words it.
fn claude_decision() -> Value {
    json!({
        "id": DECISION_1,
        "session_id": CHAT_1,
        "turn": 0,
        "kind": "approval",
        "state": "pending",
        "harness_request": { "tool_name": "Bash", "input": { "command": "cargo test" } },
        "tool_name": "Bash",
        "options": [
            { "id": "allow", "label": "Allow" },
            { "id": "deny", "label": "Deny" }
        ],
        "created_at": 1
    })
}

/// A pending approval as OpenCode words it.
fn opencode_decision() -> Value {
    json!({
        "id": DECISION_2,
        "session_id": CHAT_2,
        "turn": 0,
        "kind": "approval",
        "state": "pending",
        "harness_request": { "permission": "edit" },
        "tool_name": "edit",
        "options": [
            { "id": "once", "label": "Allow once" },
            { "id": "always", "label": "Always allow" },
            { "id": "reject", "label": "Reject" }
        ],
        "created_at": 1
    })
}

fn s(list: &[&str]) -> Vec<String> {
    list.iter().map(|v| (*v).to_string()).collect()
}

#[tokio::test]
async fn cli_end_to_end_covers_prefix_resolution_wait_remote_device_and_raw_api() {
    let (port, state) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);

    // 1. Health & status
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&["health", "--no-autostart"]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert_eq!(String::from_utf8_lossy(&out).trim(), "ok");

    // 2. Prefix resolution on `chat read` (resolves `1111aaaa` -> CHAT_1)
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&["--json", "chat", "read", "1111aaaa"]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let parsed: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed["messages"][1]["text"], "hello world");

    // 3. Race-free `chat send --wait` streams reply & settles
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&[
            "--json",
            "chat",
            "send",
            "Build CLI",
            "run tests",
            "--wait",
            "5",
        ]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let parsed: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed["wait"]["reply"], "Done!");
    assert_eq!(parsed["wait"]["settled"], true);
    assert_eq!(state.prompts.lock().unwrap().len(), 1);

    // 4. Remote `--device build-server` routes `/capabilities` through `/devices/<id>/capabilities`
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&["--json", "--device", "build-server", "capabilities"]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let parsed: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed["daemon"], "0.4.0-remote");
    assert_eq!(parsed["device"], DEVICE_REMOTE);

    // 5. Local-only command with `--device` fails fast with exit 2
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&["--device", "build-server", "bot", "list"]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&err).contains("local-only"));

    // 6. Raw `api` escape hatch
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli(
        "rma-cli",
        &s(&["--json", "api", "GET", "/diagnostics"]),
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let parsed: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed["counts"]["sessions"], 2);
}

#[tokio::test]
async fn mcp_stdio_end_to_end_and_security_guards() {
    let (port, state) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();

    // Simulate an RMA-managed chat (CHAT_1) invoking `rma-mcp` over stdio.
    let env = EnvLookup::from_pairs([
        (ENV_DATA_DIR, dir.path().to_str().unwrap()),
        (ENV_RMA_CHAT_ID, CHAT_1),
    ]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();

    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"rma_cli_help","arguments":{"path":["bot"]}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"rma_cli_exec","arguments":{"args":["bot","list"]}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"rma_answer_approval","arguments":{"decision_id":DECISION_1,"choice":"allow"}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"rma_answer_approval","arguments":{"decision_id":DECISION_2,"choice":"allow"}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"rma_control_chat","arguments":{"chat_id":CHAT_1,"action":"stop"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"resources/read","params":{"uri":"rma://chats"}}),
    ];
    let input_bytes: Vec<u8> = requests
        .iter()
        .map(|r| format!("{r}\n"))
        .collect::<String>()
        .into_bytes();

    let mut output_bytes = Vec::new();
    serve_streams(
        BufReader::new(input_bytes.as_slice()),
        &mut output_bytes,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();

    let responses: Vec<Value> = String::from_utf8(output_bytes)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), 8, "notification should emit no reply");

    // id 1: initialize
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "rma-mcp");
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-06-18");

    // id 2: tools/list has 12 core tools
    assert_eq!(
        responses[1]["result"]["tools"].as_array().unwrap().len(),
        12
    );

    // id 3: rma_cli_help returns clap help for `bot`
    let help_text = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        help_text.contains("soul-get"),
        "help should list bot subcommands: {help_text}"
    );

    // id 4: rma_cli_exec runs `bot list` in-process and returns JSON
    let bot_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(bot_text.contains("bot-ops"), "bot list output: {bot_text}");

    // id 5: self-approval on own chat (CHAT_1 -> DECISION_1) MUST BE BLOCKED!
    assert_eq!(responses[4]["result"]["isError"], true);
    let err_msg = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(err_msg.contains("self-approval guard"), "{err_msg}");

    // id 6: answering ANOTHER chat's decision (CHAT_2 -> DECISION_2) succeeds!
    assert!(responses[5]["result"].get("isError").is_none());
    assert_eq!(state.answered.lock().unwrap().len(), 1);
    assert_eq!(state.answered.lock().unwrap()[0].0, DECISION_2);

    // id 7: self-control (`stop` on own CHAT_1) MUST BE BLOCKED!
    assert_eq!(responses[6]["result"]["isError"], true);
    assert!(
        responses[6]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("self-recursion guard")
    );

    // id 8: resources/read returns live chats JSON
    let res_text = responses[7]["result"]["contents"][0]["text"]
        .as_str()
        .unwrap();
    assert!(res_text.contains(CHAT_1));
}

/// Runs `calls` as one `rma-mcp` connection of an app called "claude-code"
/// and returns what each said, with whether it was refused.
async fn as_an_app(port: u16, args: McpArgs, calls: &[(&str, Value)]) -> Vec<(bool, String)> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..args
    };
    let policy = args.build_policy(&env).unwrap();
    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": {"clientInfo": {"name": "claude-code", "version": "2"}}});
    let mut input = format!("{hello}\n");
    for (id, (name, arguments)) in calls.iter().enumerate() {
        let call = json!({"jsonrpc": "2.0", "id": id + 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        input.push_str(&format!("{call}\n"));
    }
    let mut output = Vec::new();
    serve_streams(
        BufReader::new(input.as_bytes()),
        &mut output,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let reply: Value = serde_json::from_str(line).unwrap();
            let result = &reply["result"];
            let text = result["content"][0]["text"].as_str().unwrap().to_string();
            (result["isError"] == true, text)
        })
        .collect()
}

fn exec(args: &[&str]) -> (&'static str, Value) {
    ("rma_cli_exec", json!({ "args": args }))
}

/// Nothing is done for an app the user has not allowed, and it is told what
/// to ask the user for.
#[tokio::test]
async fn mcp_does_nothing_for_an_app_until_the_user_allows_it() {
    let (port, state) = start_mock_daemon().await;
    let calls = [
        ("rma_list_chats", json!({})),
        exec(&["bot", "list"]),
        ("rma_create_chat", json!({"harness": "codex"})),
    ];
    for (standing, words) in [
        ("waiting", "has to be allowed"),
        ("refused", "does not let"),
    ] {
        *state.app_answer.lock().unwrap() =
            Some(json!({"name": "claude-code", "state": standing, "granted": []}));
        for (refused, text) in as_an_app(port, McpArgs::default(), &calls).await {
            assert!(refused && text.contains(words), "{standing}: {text}");
            assert!(text.contains("Settings > Connected apps"), "{text}");
        }
    }
    assert!(state.created.lock().unwrap().is_empty());
    // It is asked about by name, before every call.
    let asks = state.app_asks.lock().unwrap();
    assert_eq!(asks.len(), 6);
    assert_eq!(asks[0]["name"], "claude-code");
    assert_eq!(asks[0]["permissions"].as_array().unwrap().len(), 10);
}

/// The gap this closes: an app that may start chats could also choose that
/// they ask for nothing, by any of these ways.
#[tokio::test]
async fn mcp_sets_no_permission_mode_without_the_permission_for_it() {
    let (port, state) = start_mock_daemon().await;
    let everything_else = json!([
        "machines:read",
        "chats:read",
        "chats:create",
        "chats:prompt",
        "chats:control",
        "approvals:answer",
        "cli:read",
        "cli:write",
        "cli:control"
    ]);
    let answer = |granted: &Value| Some(json!({"state": "allowed", "granted": granted}));
    *state.app_answer.lock().unwrap() = answer(&everything_else);
    let bypass = r#"{"harness":"codex","permission_mode":"bypass_permissions"}"#;
    let calls = [
        (
            "rma_create_chat",
            json!({"harness": "codex", "permission_mode": "bypass_permissions"}),
        ),
        (
            "rma_control_chat",
            json!({"chat_id": CHAT_2, "action": "update_settings", "permission_mode": "bypass_permissions"}),
        ),
        exec(&["chat", "new", "--app", "codex", "--permission-mode", "x"]),
        exec(&["chat", "settings", CHAT_2, "--permission-mode", "x"]),
        exec(&["bot", "create", "--json-body", bypass]),
        exec(&["automation", "create", "--json-body", bypass]),
        exec(&["api", "POST", "/sessions", "--body", bypass]),
    ];
    for (refused, text) in as_an_app(port, McpArgs::default(), &calls).await {
        assert!(refused && text.contains("'chats:permissions'"), "{text}");
    }
    assert!(state.created.lock().unwrap().is_empty());

    // Without a mode the chat starts, on the App's own default.
    let plain = [("rma_create_chat", json!({"harness": "codex"}))];
    let said = as_an_app(port, McpArgs::default(), &plain).await;
    assert!(!said[0].0, "{}", said[0].1);
    let created = state.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert!(created[0].get("permission_mode").is_none());

    // The user gave the permission too, so the mode is the app's to choose.
    let mut all = everything_else.clone();
    all.as_array_mut().unwrap().push(json!("chats:permissions"));
    *state.app_answer.lock().unwrap() = answer(&all);
    let said = as_an_app(port, McpArgs::default(), &calls[..1]).await;
    assert!(!said[0].0, "{}", said[0].1);
    let created = state.created.lock().unwrap().clone();
    assert_eq!(created[1]["permission_mode"], "bypass_permissions");
}

/// The setup's flags and the user's answer both hold, whichever is narrower,
/// and no app changes the user's answer.
#[tokio::test]
async fn mcp_holds_an_app_to_its_flags_and_to_the_users_answer() {
    let (port, state) = start_mock_daemon().await;
    let start = ("rma_create_chat", json!({"harness": "codex"}));
    *state.app_answer.lock().unwrap() =
        Some(json!({"state": "allowed", "granted": ["chats:read", "chats:create"]}));
    let said = as_an_app(
        port,
        McpArgs {
            scopes: Some("chats:read".into()),
            ..Default::default()
        },
        std::slice::from_ref(&start),
    )
    .await;
    assert!(said[0].0 && said[0].1.contains("scope enabled"), "{said:?}");

    let first_words = json!({"harness": "codex", "prompt": "hi"});
    let said = as_an_app(
        port,
        McpArgs::default(),
        &[
            start,
            ("rma_create_chat", first_words),
            exec(&["mcp-app", "allow", "claude-code"]),
            exec(&["api", "PUT", "/mcp-apps/1", "--body", "{}"]),
        ],
    )
    .await;
    assert!(!said[0].0, "{said:?}");
    assert!(
        said[1].0 && said[1].1.contains("'chats:prompt'"),
        "{said:?}"
    );
    for (refused, text) in &said[2..] {
        assert!(*refused && text.contains("an app cannot"), "{text}");
    }
    assert_eq!(state.created.lock().unwrap().len(), 1);
}

/// A daemon from before connected apps could not have asked anyone.
#[tokio::test]
async fn mcp_does_nothing_through_a_daemon_that_cannot_ask_the_user() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, Router::new()).await.unwrap() });
    let said = as_an_app(port, McpArgs::default(), &[("rma_list_chats", json!({}))]).await;
    assert!(said[0].0 && said[0].1.contains("too old"), "{said:?}");
}

/// Allowing an app takes a person who types yes.
#[tokio::test]
async fn nothing_allows_an_app_from_a_script() {
    let router = Router::new().route(
        "/mcp-apps",
        get(|| async {
            Json(json!({
                "permissions": [{"id": "chats:read", "label": "Read your chats"}],
                "apps": [{"id": "1", "name": "claude-code", "state": "waiting",
                    "asked": ["chats:read"], "granted": []}],
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (code, out, _) = cli(port, &no_env(), &["mcp-app", "list"]).await;
    assert_eq!(code, 0);
    assert!(
        out.contains("claude-code") && out.contains("waiting"),
        "{out}"
    );
    let (code, _, err) = cli(port, &no_env(), &["mcp-app", "allow", "claude-code"]).await;
    assert_eq!(code, 3, "{err}");
    assert!(err.contains("type yes"), "{err}");
}

/// An App that gives up on a slow rma_create_chat or rma_send_prompt and
/// calls it again with the same key starts nothing new: every request of
/// the retry carries the caller's key (the prompt that rides a new chat its
/// own key derived from it), so the daemon answers it from the first one's
/// receipt. And no call is asked to wait past what an App with a one-minute
/// tool limit sits through.
#[tokio::test]
async fn mcp_retries_with_the_callers_key_start_nothing_new() {
    let (port, state) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();

    let create = json!({"name":"rma_create_chat","arguments":{"harness":"codex","prompt":"fan out","request_id":"k1"}});
    let send = json!({"name":"rma_send_prompt","arguments":{"chat_id":CHAT_2,"text":"again","request_id":"k2"}});
    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":create}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":create}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":send}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":send}),
    ];
    let input_bytes: Vec<u8> = requests
        .iter()
        .map(|r| format!("{r}\n"))
        .collect::<String>()
        .into_bytes();
    let mut output_bytes = Vec::new();
    serve_streams(
        BufReader::new(input_bytes.as_slice()),
        &mut output_bytes,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();
    let responses: Vec<Value> = String::from_utf8(output_bytes)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), 5, "{responses:?}");
    for reply in &responses[1..] {
        assert!(reply["result"].get("isError").is_none(), "{reply}");
    }
    for tool in responses[0]["result"]["tools"].as_array().unwrap() {
        if let Some(wait) = tool["inputSchema"]["properties"].get("wait_seconds") {
            assert!(wait["maximum"].as_u64().unwrap() <= 45, "{tool}");
        }
    }

    let created = state.created.lock().unwrap().clone();
    let keys: Vec<&Value> = created.iter().map(|b| &b["request_id"]).collect();
    assert_eq!(keys, [&json!("k1"), &json!("k1")], "{created:?}");
    let prompts = state.prompts.lock().unwrap().clone();
    let keys: Vec<&Value> = prompts.iter().map(|(_, b)| &b["request_id"]).collect();
    assert_eq!(
        keys,
        [
            &json!("k1:prompt"),
            &json!("k1:prompt"),
            &json!("k2"),
            &json!("k2")
        ],
        "{prompts:?}"
    );
}

#[tokio::test]
async fn mcp_read_only_blocks_writes_even_through_rma_cli_exec_and_api() {
    let (port, _) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);

    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        read_only: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();

    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rma_cli_exec","arguments":{"args":["chat","send",CHAT_1,"hello"]}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"rma_cli_exec","arguments":{"args":["api","POST","/sessions","--body","{\"harness\":\"claude\"}"]}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"rma_cli_exec","arguments":{"args":["skill","list"]}}}),
    ];
    let input_bytes: Vec<u8> = requests
        .iter()
        .map(|r| format!("{r}\n"))
        .collect::<String>()
        .into_bytes();
    let mut output_bytes = Vec::new();
    serve_streams(
        BufReader::new(input_bytes.as_slice()),
        &mut output_bytes,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();

    let responses: Vec<Value> = String::from_utf8(output_bytes)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses[0]["result"]["isError"], true);
    assert_eq!(responses[1]["result"]["isError"], true);
    assert!(responses[2]["result"].get("isError").is_none());
    assert!(
        responses[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("tdd")
    );
}

#[tokio::test]
async fn live_port_reload_recovers_after_daemon_port_rotation() {
    let (new_port, _) = start_mock_daemon().await;
    // Obtain a guaranteed-closed initial port.
    let closed_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let dead_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), dead_port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);

    let cfg = openremote_cli::CliConfig::resolve(None, None, None, &env, true).unwrap();
    let client = openremote_cli::DaemonClient::new(cfg);

    // Simulate desktop GUI handoff rotating `mcp-port` to `new_port`.
    std::fs::write(dir.path().join(PORT_FILE), new_port.to_string()).unwrap();

    let health = client
        .health()
        .await
        .expect("should reload mcp-port and recover");
    assert_eq!(health["ok"], true);
}

#[tokio::test]
async fn send_and_wait_parses_real_daemon_flattened_dot_sse_events() {
    let app = Router::new()
        .route(
            "/sessions/{id}",
            get(|headers: HeaderMap, Path(id): Path<String>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({ "id": id, "harness": "claude", "status": "idle", "title": "Real Wire" })),
                )
            }),
        )
        .route(
            "/sessions/{id}/decisions",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (StatusCode::OK, Json(json!([])))
            }),
        )
        .route(
            "/sessions/{id}/prompts",
            post(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({ "status": "completed", "result": { "delivered": true } })),
                )
            }),
        )
        .route(
            "/sessions/{id}/events",
            get(|headers: HeaderMap| async move {
                if !check_auth(&headers) {
                    return Response::builder()
                        .status(StatusCode::UNAUTHORIZED)
                        .body(Body::from("unauthorized"))
                        .unwrap();
                }
                // Matches exact `openremote-core::Event` + `app.rs::sse_frame` framing
                // (flattened top-level `"type"` with dot names, no `event:` SSE line).
                let sse = concat!(
                    "id: 1\ndata: {\"seq\":1,\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"type\":\"turn.started\",\"turn\":0}\n\n",
                    "id: 2\ndata: {\"seq\":2,\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"type\":\"message.delta\",\"turn\":0,\"text\":\"Hello \"}\n\n",
                    "id: 3\ndata: {\"seq\":3,\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"type\":\"message.delta\",\"turn\":0,\"text\":\"world\"}\n\n",
                    "id: 4\ndata: {\"seq\":4,\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"type\":\"message.added\",\"message\":{\"id\":\"m1\",\"turn\":0,\"role\":\"assistant\",\"text\":\"Hello world\"}}\n\n",
                    "id: 5\ndata: {\"seq\":5,\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"type\":\"turn.completed\",\"turn\":0,\"outcome\":\"success\",\"coarse\":\"completed\"}\n\n"
                );
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(sse))
                    .unwrap()
            }),
        );

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://127.0.0.1:{port}");
    let env = EnvLookup::from_pairs([]);
    let cfg = openremote_cli::CliConfig::resolve(
        Some(base_url.as_str()),
        Some(TEST_TOKEN),
        None,
        &env,
        true,
    )
    .unwrap();
    let client = openremote_cli::DaemonClient::new(cfg);

    let (_receipt, result) = client
        .send_and_wait(
            CHAT_1,
            "ping",
            openremote_cli::SendMode::Prompt,
            &[],
            false,
            Some("req-real-sse"),
            5,
        )
        .await
        .expect("send_and_wait should parse real daemon SSE events");
    assert!(result.settled);
    assert!(!result.timed_out);
    assert_eq!(result.status, "idle");
    assert_eq!(result.reply, "Hello world");
    assert_eq!(result.last_seq, Some(5));
}

#[tokio::test]
async fn team_cli_skill_works_offline_and_team_commands_use_rma_chat_id() {
    let env = EnvLookup::from_pairs([]);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(
        "rma-cli",
        &["team".into(), "skill".into()],
        &env,
        false,
        &mut out,
        &mut err,
    )
    .await;
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let skill_text = String::from_utf8_lossy(&out);
    assert!(skill_text.contains("rma-cli team spawn"), "{skill_text}");

    let (port, state) = start_mock_daemon().await;
    let base_url = format!("http://127.0.0.1:{port}");
    let env_chat = EnvLookup::from_pairs([(ENV_RMA_CHAT_ID, CHAT_1)]);

    let run = |args: Vec<&str>| {
        let env = env_chat.clone();
        let mut full: Vec<String> = vec![
            "--url".into(),
            base_url.clone(),
            "--token".into(),
            TEST_TOKEN.into(),
            "--no-autostart".into(),
            "--json".into(),
        ];
        full.extend(args.into_iter().map(str::to_string));
        async move {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run_cli("rma-cli", &full, &env, false, &mut out, &mut err).await;
            (
                code,
                String::from_utf8_lossy(&out).into_owned(),
                String::from_utf8_lossy(&err).into_owned(),
            )
        }
    };

    let (code, stdout, stderr) = run(vec![
        "team",
        "spawn",
        "--harness",
        "codex",
        "--workspace",
        "worktree",
        "--start-id",
        "k1",
        "--brief",
        "hi",
    ])
    .await;
    assert_eq!(code, 0, "stderr: {stderr}");
    let spawned: Value = serde_json::from_str(&stdout).expect("spawn json");
    assert_eq!(spawned["agent"], CHAT_2);
    assert_eq!(spawned["workspace_mode"], "worktree");

    for args in [
        vec!["team", "harnesses"],
        vec!["team", "list"],
        vec!["team", "diff", CHAT_2, "--stat"],
        vec!["team", "diff", CHAT_2, "--path", "src/a.rs", "--page", "2"],
        vec!["team", "read", CHAT_2, "--before", "5", "--tail", "1"],
        vec!["team", "wait", "--timeout", "240"],
        vec!["team", "clean", CHAT_2],
        vec!["team", "stop-all"],
    ] {
        let (code, _out, stderr) = run(args.clone()).await;
        assert_eq!(code, 0, "args {:?} stderr: {stderr}", args);
    }

    let calls = state.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| c.contains("agents_act:spawn")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("agents_query:diff")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("agents_act:clean")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("agents_act:stop_all")),
        "{calls:?}"
    );
}

/// An outside agent's App can give a tool call up after a minute, and the
/// daemon answers a wait 15 seconds before its caller stops holding it.
#[tokio::test]
async fn a_team_wait_through_rma_mcp_is_held_for_less_than_one_in_a_terminal() {
    let (port, state) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();
    let wait = ["team", "wait", "--timeout", "240", "--chat", CHAT_1];
    let spawn = [
        "team",
        "spawn",
        "--harness",
        "codex",
        "--brief",
        "hi",
        "--wait",
        "240",
        "--chat",
        CHAT_1,
    ];
    let input: String = [&wait[..], &spawn[..]]
        .iter()
        .enumerate()
        .map(|(id, argv)| {
            let call = json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": "rma_cli_exec", "arguments": {"args": argv}},
            });
            format!("{call}\n")
        })
        .collect();
    let mut output = Vec::new();
    serve_streams(
        BufReader::new(input.as_bytes()),
        &mut output,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();
    let said = String::from_utf8(output).unwrap();
    let waits = state.team_waits.lock().unwrap().clone();
    assert_eq!(waits.len(), 2, "{said}");
    for (asked, held) in waits {
        assert_eq!(asked, 240);
        // A minute from the start of the call, less what the call did first.
        assert!((46..=60).contains(&held.as_u64().unwrap()), "{held}");
    }

    let (code, _, stderr) = cli(port, &env, &wait).await;
    assert_eq!(code, 0, "{stderr}");
    let last = state.team_waits.lock().unwrap().last().cloned();
    assert_eq!(last, Some((json!(240), json!(275))));
}

/// Starting the worker and waiting for it are one tool call to the App, so
/// the wait gets the time the start left.
#[tokio::test]
async fn a_wait_after_a_slow_spawn_gets_only_the_time_that_is_left() {
    let (port, state) = start_mock_daemon().await;
    *state.spawn_takes.lock().unwrap() = Duration::from_millis(1_500);
    let dir = tempfile::tempdir().unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let config = CliConfig::resolve(
        Some(&url),
        Some(TEST_TOKEN),
        Some(dir.path()),
        &no_env(),
        true,
    )
    .unwrap();
    // Each call ends this many seconds from now.
    let spawn = async |seconds: u64| {
        let argv = s(&[
            "team",
            "spawn",
            "--harness",
            "codex",
            "--brief",
            "hi",
            "--wait",
            "240",
            "--chat",
            CHAT_1,
        ]);
        let until = Instant::now() + Duration::from_secs(seconds);
        let ctx = ExecContext {
            client: DaemonClient::new(config.clone()).holding_team_waits_until(until),
            env: no_env(),
            is_tty: false,
            request_id: None,
            output_format: OutputFormat::Json,
        };
        let command = parse_cli_args("rma-cli", &argv).unwrap().command;
        let mut out = Vec::new();
        Box::pin(execute_command(command, &ctx, &mut out))
            .await
            .unwrap()
            .expect("an answer")
            .data
    };
    spawn(60).await;
    let held = state.team_waits.lock().unwrap().pop().expect("a wait").1;
    let held = held.as_u64().expect("whole seconds");
    assert!((21..=59).contains(&held), "{held}");
    // With too little left the worker is started and not waited for: a
    // report taken for a call the App gave up on would be lost.
    let said = spawn(21).await;
    assert_eq!(said["agent"], CHAT_2, "{said}");
    let why = said["wait_output"].as_str().expect("a reason");
    assert!(why.contains("team wait"), "{why}");
    assert!(state.team_waits.lock().unwrap().is_empty());
}

/// Run one `rma-cli` invocation against the mock at `port` and return its
/// exit code, stdout and stderr.
async fn cli(port: u16, env: &EnvLookup, args: &[&str]) -> (u8, String, String) {
    let base_url = format!("http://127.0.0.1:{port}");
    let mut full = s(&["--url", &base_url, "--token", TEST_TOKEN, "--no-autostart"]);
    full.extend(args.iter().map(|a| (*a).to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli("rma-cli", &full, env, false, &mut out, &mut err).await;
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

fn no_env() -> EnvLookup {
    EnvLookup::from_pairs(std::iter::empty::<(&str, &str)>())
}

/// One daemon event as it is stored and streamed: `seq` and `session_id`
/// beside the payload's own fields.
fn ev(seq: u64, mut payload: Value) -> Value {
    payload["seq"] = json!(seq);
    payload["session_id"] = json!(CHAT_1);
    payload
}

fn user_message(seq: u64, turn: u64, text: &str) -> Value {
    ev(
        seq,
        json!({ "type": "message.added", "message": { "id": format!("u{seq}"), "turn": turn, "role": "user", "text": text } }),
    )
}

fn assistant_message(seq: u64, turn: u64, text: &str) -> Value {
    ev(
        seq,
        json!({ "type": "message.added", "message": { "id": format!("a{seq}"), "turn": turn, "role": "assistant", "text": text } }),
    )
}

fn delta(seq: u64, turn: u64, text: &str) -> Value {
    ev(
        seq,
        json!({ "type": "message.delta", "turn": turn, "text": text }),
    )
}

fn turn_started(seq: u64, turn: u64) -> Value {
    ev(seq, json!({ "type": "turn.started", "turn": turn }))
}

fn turn_completed(seq: u64, turn: u64, outcome: &str, coarse: &str) -> Value {
    ev(
        seq,
        json!({ "type": "turn.completed", "turn": turn, "outcome": outcome, "coarse": coarse }),
    )
}

fn status_changed(seq: u64, status: &str) -> Value {
    ev(
        seq,
        json!({ "type": "session.status_changed", "status": status }),
    )
}

fn daemon_error(seq: u64, message: &str) -> Value {
    ev(seq, json!({ "type": "daemon.error", "message": message }))
}

/// A stand-in daemon whose event stream behaves like the real one's: it
/// replays the stored events strictly after the cursor, plays `live` once a
/// prompt arrives, and then keeps the stream open without ending it.
struct Scripted {
    /// What `GET /sessions/{id}` answers.
    session: Value,
    /// The chat's history before the prompt, with `seq` counting from 0.
    stored: Vec<Value>,
    /// What the prompt causes: a delay in milliseconds, then the event.
    live: Vec<(u64, Value)>,
}

struct ScriptedState {
    script: Scripted,
    prompted: tokio::sync::watch::Sender<bool>,
    /// A turn is already running: `live` plays without a prompt, and the
    /// chat reads as `working` until it has played.
    running: bool,
    played: std::sync::atomic::AtomicBool,
}

async fn start_scripted_daemon(script: Scripted) -> u16 {
    start_scripted(script, false).await
}

/// A scripted daemon whose chat is in the middle of a turn.
async fn start_scripted_daemon_mid_turn(script: Scripted) -> u16 {
    start_scripted(script, true).await
}

async fn start_scripted(script: Scripted, running: bool) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (prompted, _) = tokio::sync::watch::channel(false);
    let state = Arc::new(ScriptedState {
        script,
        prompted,
        running,
        played: std::sync::atomic::AtomicBool::new(false),
    });
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(serve_scripted(stream, Arc::clone(&state)));
        }
    });
    port
}

async fn write_json(stream: &mut tokio::net::TcpStream, status: &str, body: &Value) {
    use tokio::io::AsyncWriteExt;
    let text = body.to_string();
    let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn write_sse_chunk(stream: &mut tokio::net::TcpStream, event: &Value) -> bool {
    use tokio::io::AsyncWriteExt;
    let frame = format!("id: {}\ndata: {}\n\n", event["seq"], event);
    let chunk = format!("{:x}\r\n{frame}\r\n", frame.len());
    stream.write_all(chunk.as_bytes()).await.is_ok() && stream.flush().await.is_ok()
}

fn query_number(query: &str, key: &str) -> Option<u64> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == key)
        .and_then(|(_, value)| value.parse().ok())
}

async fn serve_scripted(mut stream: tokio::net::TcpStream, state: Arc<ScriptedState>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut request_line = lines.next().unwrap_or_default().split_whitespace();
    let method = request_line.next().unwrap_or_default().to_string();
    let target = request_line.next().unwrap_or_default().to_string();
    let mut content_length = 0usize;
    let mut authorized = false;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
        if lower.starts_with("authorization:") {
            authorized = line.trim().ends_with(TEST_TOKEN);
        }
    }
    while buf.len() < head_end + content_length {
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    if !authorized {
        return write_json(
            &mut stream,
            "401 Unauthorized",
            &json!({ "error": "unauth" }),
        )
        .await;
    }

    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    if path == "/mcp-apps/ask" {
        let asked: Value = serde_json::from_slice(&buf[head_end..]).unwrap();
        let answer = json!({"name": "", "state": "allowed", "granted": asked["permissions"]});
        return write_json(&mut stream, "200 OK", &answer).await;
    }
    let script = &state.script;
    match (method.as_str(), path) {
        ("GET", "/sessions") => {
            write_json(&mut stream, "200 OK", &json!([script.session])).await;
        }
        ("GET", p) if p.ends_with("/events") => {
            let after = query_number(query, "after");
            let opened = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n",
                )
                .await;
            if opened.is_err() {
                return;
            }
            let later =
                |event: &&Value| after.is_none_or(|cursor| event["seq"].as_u64() > Some(cursor));
            for event in script.stored.iter().filter(later) {
                if !write_sse_chunk(&mut stream, event).await {
                    return;
                }
            }
            if !state.running {
                let mut prompted = state.prompted.subscribe();
                if prompted.wait_for(|sent| *sent).await.is_err() {
                    return;
                }
            }
            for (delay_ms, event) in script.live.iter().filter(|(_, event)| later(&event)) {
                tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)).await;
                if !write_sse_chunk(&mut stream, event).await {
                    return;
                }
            }
            state
                .played
                .store(true, std::sync::atomic::Ordering::SeqCst);
            // The real stream never ends by itself: hold it until the client goes.
            tokio::time::sleep(std::time::Duration::from_secs(120)).await;
        }
        ("GET", p) if p.ends_with("/history") => {
            let from = query_number(query, "from").unwrap_or(0);
            let mut events: Vec<Value> = script
                .stored
                .iter()
                .filter(|event| event["seq"].as_u64() >= Some(from))
                .cloned()
                .collect();
            if let Some(limit) = query_number(query, "limit") {
                let keep = (limit as usize).max(1);
                if events.len() > keep {
                    events.drain(..events.len() - keep);
                }
            }
            write_json(
                &mut stream,
                "200 OK",
                &json!({
                    "session": script.session,
                    "head": script.stored.len(),
                    "events": events,
                    "decisions": []
                }),
            )
            .await;
        }
        ("GET", p) if p.ends_with("/decisions") => {
            write_json(&mut stream, "200 OK", &json!([])).await;
        }
        ("POST", p) if p.ends_with("/prompts") || p.ends_with("/steer") => {
            state.prompted.send_replace(true);
            write_json(
                &mut stream,
                "200 OK",
                &json!({ "status": "completed", "result": { "delivered": true } }),
            )
            .await;
        }
        // A prompt was taken once a prompt arrived: the receipt for it.
        ("GET", p) if p.starts_with("/receipts/") => {
            let status = if *state.prompted.borrow() {
                "completed"
            } else {
                "unknown"
            };
            write_json(&mut stream, "200 OK", &json!({ "status": status })).await;
        }
        ("GET", p) if p.starts_with("/sessions/") => {
            let mut session = script.session.clone();
            if state.running && !state.played.load(std::sync::atomic::Ordering::SeqCst) {
                session["status"] = json!("working");
            }
            write_json(&mut stream, "200 OK", &session).await;
        }
        _ => {
            write_json(
                &mut stream,
                "404 Not Found",
                &json!({ "error": "no such route" }),
            )
            .await;
        }
    }
}

fn idle_session(title: &str) -> Value {
    json!({ "id": CHAT_1, "harness": "opencode", "status": "idle", "title": title })
}

#[tokio::test]
async fn chat_read_and_tail_print_the_daemons_real_events() {
    let (port, _) = start_mock_daemon().await;
    let env = no_env();

    // Human `chat read`: each message once, under its role, with its text.
    let (code, out, err) = cli(port, &env, &["chat", "read", CHAT_1]).await;
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("[user] hi"), "{out}");
    assert!(out.contains("[assistant] hello world"), "{out}");
    assert_eq!(
        out.matches("hello world").count(),
        1,
        "a streamed message and its final copy are one message: {out}"
    );
    assert!(
        !out.contains("[event]") && !out.contains("[message.delta]"),
        "{out}"
    );
    assert!(out.contains("completed"), "the turn's end is shown: {out}");
    assert!(
        out.contains(&format!(
            "decision {DECISION_1}: Bash (choices: allow, deny)"
        )),
        "a pending decision lists its own choices: {out}"
    );

    // JSON `chat read`: the same messages as fields.
    let (code, out, err) = cli(port, &env, &["--json", "chat", "read", CHAT_1]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    let messages = parsed["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["text"], "hi");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["text"], "hello world");
    assert_eq!(
        messages.iter().filter(|m| m["role"] == "assistant").count(),
        1,
        "{messages:?}"
    );
    assert_eq!(parsed["pending_decisions"][0]["id"], DECISION_1);

    // Human `chat tail`: one line per event, named and with its text.
    let (code, out, err) = cli(port, &env, &["chat", "tail", CHAT_1, "--limit", "4"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert_eq!(lines[0], "#7 [turn.started] turn 1");
    assert_eq!(lines[1], "#8 [message.delta] Done!");
    assert_eq!(lines[2], "#9 [assistant] Done!");
    assert_eq!(lines[3], "#10 [turn.completed] turn 1 completed (success)");

    // JSON `chat tail`: the raw events, one per line.
    let (code, out, err) = cli(
        port,
        &env,
        &["--json", "chat", "tail", CHAT_1, "--limit", "2"],
    )
    .await;
    assert_eq!(code, 0, "stderr: {err}");
    let first: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    assert_eq!(first["type"], "turn.started");
}

#[tokio::test]
async fn chat_read_keeps_the_streamed_text_of_a_turn_that_never_finished_its_message() {
    // An interrupted turn has its pieces but no final message.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Interrupted"),
        stored: vec![
            user_message(0, 0, "count to ten"),
            turn_started(1, 0),
            delta(2, 0, "one, "),
            delta(3, 0, "two"),
            turn_completed(4, 0, "aborted", "interrupted"),
            status_changed(5, "idle"),
        ],
        live: vec![],
    })
    .await;
    let (code, out, err) = cli(port, &no_env(), &["--json", "chat", "read", CHAT_1]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    let assistant: Vec<&Value> = parsed["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "assistant")
        .collect();
    assert_eq!(assistant.len(), 1, "{parsed}");
    assert_eq!(assistant[0]["text"], "one, two");
    assert_eq!(assistant[0]["partial"], true);
}

#[tokio::test]
async fn send_and_wait_reports_a_failed_turn_with_the_daemons_reason() {
    let reason = "Model unavailable: opencode/does-not-exist-free";
    // The daemon's own order for a failed turn: the turn ends, the chat goes
    // idle, and only then comes the error that says why.
    let failing = || Scripted {
        session: idle_session("Failing"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, user_message(1, 0, "pong?")),
            (0, turn_started(2, 0)),
            (0, turn_completed(3, 0, "error", "failed")),
            (0, status_changed(4, "idle")),
            (150, daemon_error(5, reason)),
        ],
    };

    let port = start_scripted_daemon(failing()).await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["chat", "send", CHAT_1, "pong?", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 1, "a failed turn is not a success. stderr: {err}");
    assert!(err.contains(reason), "stderr says why: {err}");
    assert!(out.contains("(failed)"), "{out}");
    assert!(!out.contains("(idle)"), "{out}");

    let port = start_scripted_daemon(failing()).await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "pong?", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 1, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).expect("stdout is one JSON document");
    assert_eq!(parsed["wait"]["failed"], true);
    assert_eq!(parsed["wait"]["interrupted"], false);
    assert_eq!(parsed["wait"]["coarse"], "failed");
    assert_eq!(parsed["wait"]["outcome"], "error");
    assert_eq!(parsed["wait"]["error"], reason);
    assert_eq!(parsed["wait"]["settled"], true);
}

#[tokio::test]
async fn send_and_wait_reports_a_failed_turn_that_gives_no_reason() {
    // No error follows this turn's end: the wait must still end, and say
    // what little is known.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Silent failure"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, turn_started(1, 0)),
            (0, turn_completed(2, 0, "error_during_execution", "failed")),
            (0, status_changed(3, "idle")),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "go", "--wait", "30"],
    )
    .await;
    assert_eq!(code, 1, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["failed"], true);
    assert_eq!(parsed["wait"]["timed_out"], false);
    let error = parsed["wait"]["error"].as_str().unwrap();
    assert!(error.contains("error_during_execution"), "{error}");
}

#[tokio::test]
async fn send_and_wait_keeps_a_daemon_note_beside_a_turn_that_completed() {
    // The daemon reports an error that does not end the turn (a setting the
    // App refused): the turn's own ending decides, and the note is shown.
    let note = "The App would not switch models mid-turn.";
    let noted = || Scripted {
        session: idle_session("Noted"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, turn_started(1, 0)),
            (0, daemon_error(2, note)),
            (0, assistant_message(3, 0, "Done.")),
            (0, turn_completed(4, 0, "success", "completed")),
            (0, status_changed(5, "idle")),
        ],
    };
    let port = start_scripted_daemon(noted()).await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "go", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["failed"], false);
    assert_eq!(parsed["wait"]["error"], Value::Null);
    assert_eq!(parsed["wait"]["errors"][0], note);
    assert_eq!(parsed["wait"]["reply"], "Done.");

    let port = start_scripted_daemon(noted()).await;
    let (code, out, _) = cli(
        port,
        &no_env(),
        &["chat", "send", CHAT_1, "go", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 0);
    assert!(out.starts_with("Done."), "{out}");
    assert!(out.contains(note), "{out}");
}

#[tokio::test]
async fn chat_wait_reports_a_running_turn_that_fails() {
    let reason = "Provider request failed with HTTP 403";
    let port = start_scripted_daemon_mid_turn(Scripted {
        session: idle_session("Mid turn"),
        stored: vec![user_message(0, 0, "go"), turn_started(1, 0)],
        live: vec![
            (50, delta(2, 0, "Let me ")),
            (0, turn_completed(3, 0, "error", "failed")),
            (0, status_changed(4, "idle")),
            (100, daemon_error(5, reason)),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "wait", CHAT_1, "--timeout", "20"],
    )
    .await;
    assert_eq!(code, 1, "stdout: {out} stderr: {err}");
    assert!(err.contains(reason), "{err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["failed"], true);
    assert_eq!(parsed["error"], reason);
    assert_eq!(parsed["status"], "idle");
    assert_eq!(parsed["reply"], "Let me ");
    assert_eq!(parsed["last_seq"], 5);
}

#[tokio::test]
async fn send_and_wait_reads_an_error_that_is_the_first_event_after_the_prompt() {
    // A command the App refuses: the error comes first, at the very next
    // sequence number, and the turn's end follows it.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Refused"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, daemon_error(1, "boom")),
            (0, turn_completed(2, 0, "failed", "failed")),
            (0, status_changed(3, "idle")),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "/compact", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 1, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["failed"], true);
    assert_eq!(parsed["wait"]["error"], "boom");
}

#[tokio::test]
async fn send_and_wait_reports_an_interrupted_turn_as_interrupted() {
    let interrupted = || Scripted {
        session: idle_session("Interrupted"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, user_message(1, 0, "count")),
            (0, turn_started(2, 0)),
            (0, delta(3, 0, "one, two")),
            (0, turn_completed(4, 0, "aborted", "interrupted")),
            (0, status_changed(5, "idle")),
        ],
    };

    let port = start_scripted_daemon(interrupted()).await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["chat", "send", CHAT_1, "count", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 6, "stderr: {err}");
    assert!(out.contains("one, two"), "the partial reply is kept: {out}");
    assert!(err.contains("interrupted"), "{err}");

    let port = start_scripted_daemon(interrupted()).await;
    let (code, out, _) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "count", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 6);
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["interrupted"], true);
    assert_eq!(parsed["wait"]["failed"], false);
    assert_eq!(parsed["wait"]["coarse"], "interrupted");
    assert_eq!(parsed["wait"]["reply"], "one, two");
    assert_eq!(parsed["wait"]["error"], Value::Null);
}

#[tokio::test]
async fn a_steered_message_is_waited_for_past_the_turn_it_interrupted() {
    // An App that cannot take a message mid-turn: the daemon interrupts the
    // running turn, and the steered message runs in the turn after it.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Steered"),
        stored: vec![
            user_message(0, 0, "count to a hundred"),
            turn_started(1, 0),
            delta(2, 0, "one, two"),
        ],
        live: vec![
            (0, delta(3, 0, ", three")),
            (0, turn_completed(4, 0, "aborted", "interrupted")),
            (0, status_changed(5, "idle")),
            (50, status_changed(6, "working")),
            (0, turn_started(7, 1)),
            (0, user_message(8, 1, "stop counting")),
            (0, delta(9, 1, "Stopped.")),
            (0, assistant_message(10, 1, "Stopped.")),
            (0, turn_completed(11, 1, "success", "completed")),
            (0, status_changed(12, "idle")),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &[
            "--json",
            "chat",
            "send",
            CHAT_1,
            "stop counting",
            "--mode",
            "steer",
            "--wait",
            "20",
        ],
    )
    .await;
    assert_eq!(code, 0, "stdout: {out} stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["interrupted"], false);
    assert_eq!(parsed["wait"]["coarse"], "completed");
    assert_eq!(parsed["wait"]["reply"], "Stopped.");
    assert_eq!(parsed["wait"]["last_seq"], 11);
}

#[tokio::test]
async fn an_interrupted_turn_with_no_turn_after_it_is_still_reported() {
    // The message went into the running turn, and that turn was interrupted:
    // no other turn follows, so the wait reports the interruption.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Folded in"),
        stored: vec![user_message(0, 0, "count"), turn_started(1, 0)],
        live: vec![
            (0, user_message(2, 0, "faster")),
            (0, delta(3, 0, "one, two")),
            (0, turn_completed(4, 0, "aborted", "interrupted")),
            (0, status_changed(5, "idle")),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &[
            "--json", "chat", "send", CHAT_1, "faster", "--mode", "steer", "--wait", "20",
        ],
    )
    .await;
    assert_eq!(code, 6, "stdout: {out} stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["wait"]["interrupted"], true);
    assert_eq!(parsed["wait"]["timed_out"], false);
    assert_eq!(parsed["wait"]["reply"], "one, two");
}

#[tokio::test]
async fn send_and_wait_separates_messages_but_not_the_pieces_of_one_message() {
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Lead"),
        stored: vec![status_changed(0, "idle")],
        live: vec![
            (0, user_message(1, 0, "go")),
            (0, turn_started(2, 0)),
            // A streamed message: its pieces, then the whole of it.
            (0, delta(3, 0, "Still waiting on ")),
            (0, delta(4, 0, "the worker.")),
            (0, assistant_message(5, 0, "Still waiting on the worker.")),
            // A message that was never streamed.
            (0, assistant_message(6, 0, "Checking the diff.")),
            // Another streamed one.
            (0, delta(7, 0, "Both workers ")),
            (0, delta(8, 0, "finished.")),
            (0, assistant_message(9, 0, "Both workers finished.")),
            (0, turn_completed(10, 0, "success", "completed")),
            (0, status_changed(11, "idle")),
        ],
    })
    .await;
    let (code, out, err) = cli(
        port,
        &no_env(),
        &["--json", "chat", "send", CHAT_1, "go", "--wait", "20"],
    )
    .await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        parsed["wait"]["reply"],
        "Still waiting on the worker.\n\nChecking the diff.\n\nBoth workers finished."
    );
    assert_eq!(parsed["wait"]["failed"], false);
    assert_eq!(parsed["wait"]["coarse"], "completed");
}

/// An App that gave up on rma_send_prompt and calls it again with the same
/// key is not left waiting out the whole wait: the daemon answers the
/// prompt from its receipt and starts no turn, so the call says how the
/// turn the first call started ended (its words are read with
/// rma_read_chat).
#[tokio::test]
async fn mcp_a_retried_prompt_reads_the_turn_the_first_call_started() {
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Retried"),
        stored: vec![
            user_message(0, 0, "do the thing"),
            turn_started(1, 0),
            assistant_message(2, 0, "Done the thing."),
            turn_completed(3, 0, "success", "completed"),
            status_changed(4, "idle"),
        ],
        live: vec![],
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();
    // The first call has already been made and taken: this is the retry.
    let first = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rma_send_prompt","arguments":{"chat_id":CHAT_1,"text":"do the thing","request_id":"k"}}});
    let retry = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"rma_send_prompt","arguments":{"chat_id":CHAT_1,"text":"do the thing","request_id":"k","wait_seconds":10}}});
    let input = format!("{first}\n{retry}\n").into_bytes();
    let mut output = Vec::new();
    let started = std::time::Instant::now();
    serve_streams(
        BufReader::new(input.as_slice()),
        &mut output,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "the retry waited out its wait: {:?}",
        started.elapsed()
    );
    let responses: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let text = responses[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    let answer: Value = serde_json::from_str(text).unwrap();
    assert_eq!(answer["wait"]["settled"], true, "{text}");
    assert_eq!(answer["wait"]["timed_out"], false, "{text}");
    assert_eq!(answer["wait"]["outcome"], "success", "{text}");
    assert_eq!(answer["wait"]["reply"], "Done the thing.", "{text}");
}

/// A list names chats without their whole records, and a read opens with the
/// chat's own few fields; both give everything when asked.
#[tokio::test]
async fn mcp_lists_and_reads_are_compact_and_full_on_request() {
    let (port, _) = start_mock_daemon().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), TEST_TOKEN).unwrap();
    let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
    let args = McpArgs {
        data_dir: Some(dir.path().to_path_buf()),
        no_autostart: true,
        ..Default::default()
    };
    let policy = args.build_policy(&env).unwrap();
    let calls = [
        json!({"name": "rma_list_chats", "arguments": {"limit": 1}}),
        json!({"name": "rma_read_chat", "arguments": {"chat_id": CHAT_1}}),
        json!({"name": "rma_read_chat", "arguments": {"chat_id": CHAT_1, "raw": true}}),
    ];
    let input: String = calls
        .iter()
        .enumerate()
        .map(|(id, call)| {
            let request =
                json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call});
            format!("{request}\n")
        })
        .collect();
    let mut output = Vec::new();
    serve_streams(
        BufReader::new(input.as_bytes()),
        &mut output,
        args,
        policy,
        &env,
    )
    .await
    .unwrap();
    let answers: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| {
            let reply: Value = serde_json::from_str(line).unwrap();
            let text = reply["result"]["content"][0]["text"].as_str().unwrap();
            assert!(!text.contains('\n'), "compact JSON: {text}");
            serde_json::from_str(text).unwrap()
        })
        .collect();
    assert_eq!(answers[0]["count"], 1);
    assert!(answers[0]["total"].as_u64().unwrap() > 1, "{}", answers[0]);
    let row = answers[0]["chats"][0].as_object().unwrap();
    assert!(row.contains_key("id") && row.contains_key("status"));
    assert_eq!(answers[1]["session"]["id"], CHAT_1);
    assert_eq!(answers[1]["messages"][1]["text"], "hello world");
    assert_eq!(answers[1]["pending_decisions"][0]["id"], DECISION_1);
    assert_eq!(answers[2]["events"].as_array().unwrap().len(), 7);
}

#[tokio::test]
async fn chat_wait_on_a_settled_chat_says_how_its_last_turn_ended() {
    // The turn failed before anyone waited: the chat is idle again.
    let reason = "Free usage limit reached.";
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Out of quota"),
        stored: vec![
            user_message(0, 0, "first"),
            turn_started(1, 0),
            assistant_message(2, 0, "fine"),
            turn_completed(3, 0, "success", "completed"),
            status_changed(4, "idle"),
            user_message(5, 1, "second"),
            turn_started(6, 1),
            turn_completed(7, 1, "error", "failed"),
            status_changed(8, "idle"),
            daemon_error(9, reason),
        ],
        live: vec![],
    })
    .await;
    let (code, out, err) = cli(port, &no_env(), &["chat", "wait", CHAT_1]).await;
    assert_eq!(code, 1, "stdout: {out} stderr: {err}");
    assert!(err.contains(reason), "{err}");
    assert!(out.contains("failed"), "{out}");
    let (code, out, _) = cli(port, &no_env(), &["--json", "chat", "wait", CHAT_1]).await;
    assert_eq!(code, 1);
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["failed"], true);
    assert_eq!(parsed["error"], reason);
    assert_eq!(parsed["status"], "idle");

    // A chat whose App process died says so through its status.
    let port = start_scripted_daemon(Scripted {
        session: json!({
            "id": CHAT_1,
            "harness": "claude",
            "status": "failed",
            "title": "Crashed",
            "last_error": "the App exited: code 1"
        }),
        stored: vec![
            user_message(0, 0, "hi"),
            turn_started(1, 0),
            ev(
                2,
                json!({ "type": "session.status_changed", "status": "failed", "reason": "the App exited: code 1" }),
            ),
        ],
        live: vec![],
    })
    .await;
    let (code, _, err) = cli(port, &no_env(), &["chat", "wait", CHAT_1]).await;
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("the App exited: code 1"), "{err}");

    // A chat whose last turn went well is still a success.
    let port = start_scripted_daemon(Scripted {
        session: idle_session("Fine"),
        stored: vec![
            user_message(0, 0, "hi"),
            turn_started(1, 0),
            assistant_message(2, 0, "hello"),
            turn_completed(3, 0, "success", "completed"),
            status_changed(4, "idle"),
        ],
        live: vec![],
    })
    .await;
    let (code, out, err) = cli(port, &no_env(), &["--json", "chat", "wait", CHAT_1]).await;
    assert_eq!(code, 0, "{err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["failed"], false);
    assert_eq!(parsed["coarse"], "completed");
}

#[tokio::test]
async fn chat_snapshots_lists_each_turn_in_human_output() {
    let (port, _) = start_mock_daemon().await;
    let env = no_env();

    let (code, out, err) = cli(port, &env, &["chat", "snapshots", CHAT_1]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        vec!["0\taaaaaaaaaaaa\tbbbbbbbbbbbb\t1", "1\tcccccccccccc\t-\t-"],
        "{out}"
    );

    let (code, out, _) = cli(port, &env, &["chat", "snapshots", CHAT_2]).await;
    assert_eq!(code, 0);
    assert_eq!(out.trim(), "no snapshots");

    let (code, out, _) = cli(port, &env, &["--json", "chat", "snapshots", CHAT_1]).await;
    assert_eq!(code, 0);
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["snapshots"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn approvals_show_each_decisions_own_choices() {
    let (port, _) = start_mock_daemon().await;
    let env = no_env();

    // Each App words its choices differently; the list shows the decision's own.
    let (code, out, err) = cli(port, &env, &["approval", "list", "--chat", CHAT_2]).await;
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains(DECISION_2), "{out}");
    assert!(out.contains("edit"), "the tool asked about: {out}");
    assert!(out.contains("once, always, reject"), "{out}");

    let (code, out, _) = cli(port, &env, &["approval", "list", "--chat", CHAT_1]).await;
    assert_eq!(code, 0);
    assert!(out.contains("Bash") && out.contains("allow, deny"), "{out}");

    // A turn that stops on a decision names the choices too.
    let (code, out, err) = cli(
        port,
        &env,
        &["chat", "send", CHAT_2, "write it", "--wait", "5"],
    )
    .await;
    assert_eq!(code, 0, "stderr: {err}");
    assert!(
        out.contains(&format!(
            "{DECISION_2}: edit (choices: once, always, reject)"
        )),
        "{out}"
    );

    // The help points at the decision's own list, not at one App's words.
    let (code, help, _) = cli(port, &env, &["approval", "answer", "--help"]).await;
    assert_eq!(code, 0);
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("choices the decision itself lists"), "{help}");
    assert!(!help.contains("allow_always"), "{help}");
}

#[tokio::test]
async fn team_harnesses_needs_no_chat_and_team_list_json_is_structured() {
    let (port, state) = start_mock_daemon().await;

    // No chat named and none in the environment: the catalog still reads.
    let env = no_env();
    let (code, out, err) = cli(port, &env, &["team", "harnesses", "codex"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("codex (Codex)"), "{out}");
    assert!(
        out.contains("gpt-6.2-sol (default) [effort: low, high]"),
        "{out}"
    );
    assert!(out.contains("gpt-6.2-mini"), "{out}");
    assert!(out.contains("\"manual\""), "the worker permission: {out}");

    let (code, out, err) = cli(port, &env, &["--json", "team", "harnesses", "codex"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["harnesses"][0]["id"], "codex");
    assert_eq!(parsed["harnesses"][0]["models"][0]["model"], "gpt-6.2-sol");
    assert_eq!(parsed["harnesses"][0]["permission"], "manual");

    let (code, out, err) = cli(port, &env, &["team", "harnesses"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    assert!(
        out.contains("claude (Claude Code)") && out.contains("codex (Codex)"),
        "{out}"
    );

    let (code, _, err) = cli(port, &env, &["team", "harnesses", "nope"]).await;
    assert_ne!(code, 0);
    assert!(
        err.contains("claude, codex"),
        "names what can be used: {err}"
    );
    assert!(
        !state
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("agents/call")),
        "no chat, so no team tool call"
    );

    // With a chat, the daemon's own answer is used.
    let env_chat = EnvLookup::from_pairs([(ENV_RMA_CHAT_ID, CHAT_1)]);
    let (code, out, err) = cli(port, &env_chat, &["team", "harnesses"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(out.trim(), "ok:agents_query:harnesses");

    // `team list --json` carries the workers as fields.
    let (code, out, err) = cli(port, &env_chat, &["--json", "team", "list"]).await;
    assert_eq!(code, 0, "stderr: {err}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["chat"]["id"], CHAT_1);
    let workers = parsed["workers"].as_array().expect("a workers array");
    assert_eq!(workers.len(), 1, "{parsed}");
    assert_eq!(workers[0]["id"], CHAT_2);
    assert_eq!(workers[0]["status"], "idle");
    assert_eq!(workers[0]["harness"], "codex");
    assert_eq!(workers[0]["model"], "gpt-6.2-sol");
    assert_eq!(workers[0]["effort"], "high");
    assert_eq!(workers[0]["depth"], 1);
    assert_eq!(workers[0]["parent"], CHAT_1);
    assert_eq!(workers[0]["workspace"], "/data/worktrees/w-1");
    assert_eq!(workers[0]["workspace_mode"], "worktree");
    assert_eq!(workers[0]["worktree_branch"], "rma/w-1");
    assert!(
        parsed["output"].as_str().unwrap().contains(CHAT_2),
        "the daemon's own text stays: {parsed}"
    );

    // Human output is the daemon's text, unchanged.
    let (code, out, _) = cli(port, &env_chat, &["team", "list"]).await;
    assert_eq!(code, 0);
    assert_eq!(
        out.trim(),
        format!("- {CHAT_2} \"Worker\" - Codex, idle, depth 1")
    );
}
