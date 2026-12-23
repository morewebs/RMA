//! End-to-end stdio subprocess test for `openremote-acp`.
//!
//! Uses a `harness = false` test binary that re-execs itself as a mock ACP
//! server when `OPENREMOTE_ACP_MOCK_MODE` is set in the child's environment.
//! That exercises real OS pipes, `config.args` / `config.env` forwarding,
//! prompt isolation from argv, mid-turn approval answering, cancellation,
//! stderr capture, handshake crash racing, and process-tree shutdown without
//! external runtimes (no Python/Node/shell required).

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::time::Duration;

use openremote_acp::{
    AcpHarnessConfig, Driver, DriverEvent, Profile, Resolution, SpawnOptions, StartFailure,
};
use openremote_core::TurnOutcome;
use openremote_harness::Prompt;
use serde_json::{Value, json};

const MOCK_ENV_KEY: &str = "OPENREMOTE_ACP_MOCK_MODE";

fn main() {
    if let Ok(mode) = std::env::var(MOCK_ENV_KEY) {
        run_mock_acp_child(&mode);
        return;
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime.block_on(async {
        test_real_stdio_session_lifecycle().await;
        test_handshake_crash_surfaces_stderr_promptly().await;
        test_a_profile_learns_why_the_start_failed().await;
    });

    println!("stdio_process: 3 passed, 0 failed");
}

fn write_stdout(value: &Value) {
    let mut out = io::stdout().lock();
    let line = serde_json::to_string(value).expect("serialize");
    writeln!(out, "{line}").expect("write stdout");
    out.flush().expect("flush stdout");
}

fn run_mock_acp_child(mode: &str) {
    if mode == "crash" {
        eprintln!("mock-acp fatal: missing auth token");
        std::process::exit(42);
    }

    let argv: Vec<String> = std::env::args().collect();
    let custom_env = std::env::var("OPENREMOTE_ACP_TEST_TOKEN").unwrap_or_default();
    eprintln!("mock-acp booted args={} token={}", argv.len(), custom_env);

    let stdin = io::stdin().lock();
    let mut active_prompt_id: Option<Value> = None;

    for line in stdin.lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = frame.get("method").and_then(Value::as_str);
        match method {
            Some("initialize") => {
                write_stdout(&json!({
                    "jsonrpc": "2.0",
                    "id": frame["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": {
                            "loadSession": false,
                            "promptCapabilities": { "image": false }
                        },
                        "agentInfo": { "name": "mock-acp-child", "version": "1.0.0" }
                    }
                }));
            }
            Some("session/new") => {
                write_stdout(&json!({
                    "jsonrpc": "2.0",
                    "id": frame["id"],
                    "result": {
                        "sessionId": "child-sess-1",
                        "models": { "currentModelId": "mock-1" }
                    }
                }));
            }
            Some("session/prompt") => {
                let text = frame
                    .pointer("/params/prompt/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                // Verify the prompt never rode process argv.
                let prompt_in_argv = argv.iter().any(|arg| arg.contains(text));
                assert!(!prompt_in_argv, "prompt leaked into child argv: {argv:?}");

                if text == "wait-for-cancel" {
                    active_prompt_id = Some(frame["id"].clone());
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": "child-sess-1",
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "working..." }
                            }
                        }
                    }));
                } else {
                    active_prompt_id = Some(frame["id"].clone());
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": "child-sess-1",
                            "update": {
                                "sessionUpdate": "tool_call",
                                "toolCallId": "call-1",
                                "title": "Echo check",
                                "kind": "execute",
                                "status": "in_progress",
                                "rawInput": { "flag": argv.get(1).cloned().unwrap_or_default() }
                            }
                        }
                    }));
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "id": 7,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": "child-sess-1",
                            "toolCall": { "toolCallId": "call-1", "title": "Echo check" },
                            "options": [
                                { "optionId": "allow_once", "name": "Allow once", "kind": "allow_once" },
                                { "optionId": "allow_always", "name": "Always allow", "kind": "allow_always" }
                            ]
                        }
                    }));
                }
            }
            Some("session/cancel") => {
                if let Some(pid) = active_prompt_id.take() {
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "id": pid,
                        "result": { "stopReason": "cancelled" }
                    }));
                }
            }
            None if frame.get("id") == Some(&json!(7)) => {
                let chosen = frame
                    .pointer("/result/outcome/optionId")
                    .and_then(Value::as_str)
                    .unwrap_or("missing");
                write_stdout(&json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "child-sess-1",
                        "update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "call-1",
                            "status": "completed",
                            "rawOutput": format!("approved:{chosen}:{custom_env}")
                        }
                    }
                }));
                for text in ["completed ", "cleanly"] {
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": "child-sess-1",
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": text }
                            }
                        }
                    }));
                }
                if let Some(pid) = active_prompt_id.take() {
                    write_stdout(&json!({
                        "jsonrpc": "2.0",
                        "id": pid,
                        "result": { "stopReason": "end_turn" }
                    }));
                }
            }
            _ => {}
        }
    }
}

async fn next_non_stderr(rx: &mut tokio::sync::mpsc::Receiver<DriverEvent>) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let ev = rx.recv().await.expect("channel unexpectedly closed");
            if !matches!(ev, DriverEvent::Stderr { .. }) {
                return ev;
            }
        }
    })
    .await
    .expect("timed out waiting for driver event")
}

async fn test_real_stdio_session_lifecycle() {
    let exe = std::env::current_exe().expect("current_exe");
    let mut env = BTreeMap::new();
    env.insert(MOCK_ENV_KEY.to_string(), "serve".to_string());
    env.insert(
        "OPENREMOTE_ACP_TEST_TOKEN".to_string(),
        "env-ok-123".to_string(),
    );

    let config = AcpHarnessConfig {
        id: "mock-stdio".to_string(),
        label: "Mock Stdio ACP".to_string(),
        command: exe.to_string_lossy().into_owned(),
        args: vec!["--acp".to_string()],
        env,
        icon: None,
    };
    let resolution = config.resolve(Some(&exe));
    assert_eq!(resolution, Resolution::Executable(exe));

    let temp = tempfile::tempdir().expect("tempdir");
    let opts = SpawnOptions {
        cwd: temp.path().to_path_buf(),
        ..Default::default()
    };

    let (mut driver, mut rx) = Driver::spawn(&config, &resolution, opts)
        .await
        .expect("spawn mock ACP child");

    assert_eq!(driver.session_id(), "child-sess-1");
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::Initialized { ref session_ref, ref model, .. }
            if session_ref == "child-sess-1" && model.as_deref() == Some("mock-1")
    ));

    // Turn 1: prompt with special marker asserting it never appears in argv.
    driver
        .send_prompt(&Prompt::text("SECRET_PROMPT_NEVER_IN_ARGV"))
        .await
        .expect("send turn 1");

    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::ToolStarted { ref input, .. } if input["flag"] == "--acp"
    ));

    let approval = match next_non_stderr(&mut rx).await {
        DriverEvent::ApprovalRequested { approval } => approval,
        other => panic!("expected ApprovalRequested, got {other:?}"),
    };
    assert_eq!(approval.harness_ref, "7");
    driver
        .answer(&approval.harness_ref, "allow_always", &approval.request)
        .await
        .expect("answer permission");

    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::ToolResult { ref text, is_error: false, .. }
            if text == "approved:allow_always:env-ok-123"
    ));
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::TextDelta { ref text } if text == "completed "
    ));
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::TextDelta { ref text } if text == "cleanly"
    ));
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::AssistantText { ref text } if text == "completed cleanly"
    ));
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::TurnCompleted { ref subtype, coarse: TurnOutcome::Completed, is_error: false, .. }
            if subtype == "end_turn"
    ));

    // Turn 2: cancel a running turn via session/cancel notification.
    driver
        .send_prompt(&Prompt::text("wait-for-cancel"))
        .await
        .expect("send turn 2");
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::TextDelta { ref text } if text == "working..."
    ));
    driver.interrupt().await.expect("interrupt turn 2");
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::AssistantText { ref text } if text == "working..."
    ));
    assert!(matches!(
        next_non_stderr(&mut rx).await,
        DriverEvent::TurnCompleted { ref subtype, coarse: TurnOutcome::Interrupted, is_error: false, .. }
            if subtype == "cancelled"
    ));

    let _exit = driver.shutdown().await.expect("shutdown and reap child");
}

async fn test_handshake_crash_surfaces_stderr_promptly() {
    let exe = std::env::current_exe().expect("current_exe");
    let mut env = BTreeMap::new();
    env.insert(MOCK_ENV_KEY.to_string(), "crash".to_string());
    let config = AcpHarnessConfig {
        id: "mock-crash".to_string(),
        label: "Mock Crash ACP".to_string(),
        command: exe.to_string_lossy().into_owned(),
        args: Vec::new(),
        env,
        icon: None,
    };
    let resolution = Resolution::Executable(exe);
    let temp = tempfile::tempdir().expect("tempdir");
    let opts = SpawnOptions {
        cwd: temp.path().to_path_buf(),
        ..Default::default()
    };

    let started = std::time::Instant::now();
    let err = match Driver::spawn(&config, &resolution, opts).await {
        Ok(_) => panic!("crashing child must fail handshake"),
        Err(err) => err,
    };
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "handshake must fail promptly when child exits, took {:?}",
        started.elapsed()
    );
    let msg = err.to_string();
    assert!(
        msg.contains("missing auth token"),
        "expected stderr tail spliced into error, got: {msg}"
    );
}

async fn test_a_profile_learns_why_the_start_failed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let missing = temp.path().join("no-such-app");
    let exe = std::env::current_exe().expect("current_exe");
    for (program, expected) in [(exe, StartFailure::Exited), (missing, StartFailure::Spawn)] {
        let mut command = tokio::process::Command::new(program);
        command.env(MOCK_ENV_KEY, "crash");
        let opts = SpawnOptions {
            cwd: temp.path().to_path_buf(),
            ..Default::default()
        };
        let profile = Profile::antigravity(Vec::new());
        let start = match Driver::spawn_with_profile("Mock", command, opts, profile).await {
            Ok(_) => panic!("must fail to start"),
            Err(start) => start,
        };
        assert_eq!(start.failure, expected, "{start}");
    }
}
