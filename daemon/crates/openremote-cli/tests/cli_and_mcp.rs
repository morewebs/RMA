//! End-to-end integration tests for `rma-cli` and `rma-mcp` against a real
//! loopback Axum mock daemon (including SSE streaming, race-free send+wait,
//! live `mcp-port` rotation recovery, prefix/name resolution, `--read-only`,
//! and self-approval recursion protection).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::BufReader;

use openremote_cli::config::{ENV_DATA_DIR, ENV_RMA_CHAT_ID, PORT_FILE, TOKEN_FILE};
use openremote_cli::mcp::{McpArgs, serve_streams};
use openremote_cli::{EnvLookup, run_cli};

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
                            { "id": "codex", "name": "Codex", "available": true, "enabled": true, "signed_in": true, "version": "0.9.0" }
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
                        { "id": CHAT_2, "harness": "codex", "status": "idle", "title": "Refactor Bots" }
                    ])),
                )
            })
            .post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Json(body): Json<Value>| async move {
                if !check_auth(&headers) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauth" })));
                }
                st.calls.lock().unwrap().push(format!("POST /sessions {}", body["harness"]));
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
                        "head": 2,
                        "events": [
                            { "seq": 1, "payload": { "type": "user_message", "text": "hi" } },
                            { "seq": 2, "payload": { "type": "assistant_delta", "text": "hello world" } }
                        ],
                        "decisions": []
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
                    "id: 3\nevent: delta\ndata: {\"seq\":3,\"payload\":{\"type\":\"assistant_delta\",\"text\":\"Done!\"}}\n\n",
                    "id: 4\nevent: status\ndata: {\"seq\":4,\"payload\":{\"type\":\"status\",\"status\":\"idle\"}}\n\n"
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
                    json!([{ "id": DECISION_1, "session_id": CHAT_1, "state": "pending", "summary": "Run cargo test" }])
                } else {
                    json!([{ "id": DECISION_2, "session_id": CHAT_2, "state": "pending", "summary": "Write file" }])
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
