//! Turn hooks end to end: a process plugin is asked before a message goes,
//! its context reaches the App and not the transcript, it is told what was
//! said when the turn closes, and an interrupt while it is still thinking
//! sends nothing.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn fixture_driver() -> PathBuf {
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    let status = std::process::Command::new("cargo")
        .args(["build", "-p", "fixture-driver"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .expect("spawn cargo to build the fixture driver");
    assert!(status.success(), "cargo build -p fixture-driver failed");
    target.join("debug").join(if cfg!(windows) {
        "fixture-driver.exe"
    } else {
        "fixture-driver"
    })
}

fn hook_plugin(hooks: Value) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("plugin folder");
    let program = if cfg!(windows) {
        "bin/plugin.exe"
    } else {
        "bin/plugin"
    };
    std::fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::fs::copy(fixture_driver(), folder.path().join(program)).unwrap();
    std::fs::write(
        folder.path().join("openremote.json"),
        json!({
            "api": 1,
            "name": "fixture-memory",
            "version": "0.1.0",
            "runtime": "process",
            "entry": {"command": format!("${{OPENREMOTE_PLUGIN_ROOT}}/{program}"), "args": ["--plugin-rpc"]},
            "contributes": {"hooks": hooks}
        })
        .to_string(),
    )
    .unwrap();
    folder
}

async fn stage(daemon: &TestDaemon, folder: &Path, tag: &str) -> Reply {
    call(
        daemon,
        "POST",
        "/plugins/stage",
        Some(json!({
            "request_id": format!("{tag}-stage"),
            "source": {"kind": "folder", "path": folder}
        })),
    )
    .await
}

async fn install(daemon: &TestDaemon, folder: &Path) {
    let staged = stage(daemon, folder, "hooks").await;
    assert_eq!(staged.status, 200, "{}", staged.raw);
    let id = staged.body["result"]["stage_id"]
        .as_str()
        .expect("stage id");
    let installed = call(
        daemon,
        "POST",
        &format!("/plugins/stage/{id}/install"),
        Some(json!({"request_id": "hooks-install"})),
    )
    .await;
    assert_eq!(installed.status, 200, "{}", installed.raw);
}

async fn chat(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "hooks-chat", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    created.body["id"].as_str().expect("chat id").to_string()
}

async fn prompt(daemon: &TestDaemon, chat: &str, request: &str, text: &str) -> u16 {
    call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/prompts"),
        Some(json!({"request_id": request, "text": text})),
    )
    .await
    .status
}

/// What the plugin's program was handed, in order.
async fn hooks_heard(daemon: &TestDaemon, want: usize) -> Vec<Value> {
    let file = daemon
        .data_dir()
        .join("plugin-data")
        .join("fixture-memory@local")
        .join("hooks.jsonl");
    for _ in 0..200 {
        let heard: Vec<Value> = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if heard.len() >= want {
            return heard;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the plugin never heard {want} hooks: {file:?}");
}

fn received(ws: &tempfile::TempDir) -> String {
    std::fs::read_to_string(ws.path().join("fixture-claude-input")).unwrap_or_default()
}

#[tokio::test]
async fn context_reaches_the_app_only_and_the_turn_is_told_in_the_users_words() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start", "turn_end"]));
    let staged = stage(&daemon, folder.path(), "review").await;
    let powers = staged.body["result"]["manifest"]["powers"].to_string();
    assert!(powers.contains("read_chats"), "{}", staged.raw);
    install(&daemon, folder.path()).await;

    // The stream scenario answers in its own words; the plain one echoes the
    // whole prompt, context and all, into the transcript.
    let ws = workspace(Some("stream"));
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    assert_eq!(prompt(&daemon, &id, "one", "blue kettle").await, 200);
    let events = until_count(&daemon, &path, "turn.completed", 1).await;

    let sent = received(&ws);
    assert!(sent.contains("remembered about: blue kettle"), "{sent}");
    assert!(sent.contains("rma-plugin-context"), "{sent}");
    let transcript: String = events.iter().map(|(_, p)| p.to_string()).collect();
    assert!(transcript.contains("blue kettle"), "{transcript}");
    assert!(!transcript.contains("remembered about"), "{transcript}");

    let heard = hooks_heard(&daemon, 2).await;
    assert_eq!(heard[0]["method"], "chat/turn_start");
    assert_eq!(heard[0]["params"]["text"], "blue kettle");
    assert_eq!(heard[1]["method"], "chat/turn_end");
    assert_eq!(heard[1]["params"]["user"], "blue kettle");
    assert_eq!(heard[1]["params"]["outcome"], "completed");
    assert!(
        !heard[1]["params"]["assistant"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "{}",
        heard[1]
    );

    // A command is the App's own: nobody is asked about it.
    assert_eq!(prompt(&daemon, &id, "two", "/model opus").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert_eq!(hooks_heard(&daemon, 2).await.len(), 2);
}

#[tokio::test]
async fn an_interrupt_while_a_hook_is_thinking_sends_nothing() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");

    let sending = prompt(&daemon, &id, "slow", "SLOWHOOK please");
    let interrupting = async {
        hooks_heard(&daemon, 1).await;
        call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/interrupt"),
            Some(json!({"request_id": "stop-it"})),
        )
        .await
    };
    let (sent, interrupted) = tokio::join!(sending, interrupting);
    assert_eq!(interrupted.status, 200, "{}", interrupted.raw);
    assert_eq!(sent, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert!(!received(&ws).contains("SLOWHOOK"), "{}", received(&ws));

    // The chat still works, and the next message goes through.
    assert_eq!(prompt(&daemon, &id, "next", "and now").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert!(received(&ws).contains("remembered about: and now"));
}

#[tokio::test]
async fn a_hook_this_daemon_does_not_know_is_refused_at_review() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_middle"]));
    let staged = stage(&daemon, folder.path(), "bad").await;
    assert_ne!(staged.status, 200, "{}", staged.raw);
    assert!(staged.raw.contains("turn_middle"), "{}", staged.raw);
}

async fn steer(daemon: &TestDaemon, chat: &str, request: &str, text: &str) -> u16 {
    call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/steer"),
        Some(json!({"request_id": request, "text": text})),
    )
    .await
    .status
}

#[tokio::test]
async fn a_follow_up_waits_behind_a_held_message_and_stop_drops_both() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");

    // Both reach the App, in the order they were sent, and only the message
    // that opened the turn asked the plugin.
    let first = prompt(&daemon, &id, "one", "SLOWHOOK first");
    let second = async {
        hooks_heard(&daemon, 1).await;
        steer(&daemon, &id, "two", "second").await
    };
    assert_eq!(tokio::join!(first, second), (200, 200));
    until_status(&daemon, &id, &["idle"]).await;
    let sent = received(&ws);
    let at = |word: &str| sent.find(word).unwrap_or_else(|| panic!("{word}: {sent}"));
    assert!(at("SLOWHOOK first") < at("\"second"), "{sent}");
    assert_eq!(hooks_heard(&daemon, 1).await.len(), 1);
    let before = dump(&sse_collect(&daemon, &path, 1).await)
        .matches("turn.completed")
        .count();

    // Stop during the hook: neither goes, and the turn closes once.
    let third = prompt(&daemon, &id, "three", "SLOWHOOK third");
    let rest = async {
        hooks_heard(&daemon, 2).await;
        let status = steer(&daemon, &id, "four", "fourth");
        let stop = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            call(
                &daemon,
                "POST",
                &format!("/sessions/{id}/interrupt"),
                Some(json!({"request_id": "stop-both"})),
            )
            .await
            .status
        };
        tokio::join!(status, stop)
    };
    let (sent_status, (steered, stopped)) = tokio::join!(third, rest);
    assert_eq!((sent_status, steered, stopped), (200, 200, 200));
    until_status(&daemon, &id, &["idle"]).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let sent = received(&ws);
    assert!(
        !sent.contains("third") && !sent.contains("fourth"),
        "{sent}"
    );
    let events = until_count(&daemon, &path, "turn.completed", before + 1).await;
    assert_eq!(
        dump(&events).matches("turn.completed").count(),
        before + 1,
        "{}",
        dump(&events)
    );
}
