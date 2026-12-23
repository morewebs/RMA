//! What a plugin must hear even when it can't hear it now: the end of a turn,
//! a chat deleted, a chat taken back. Each reaches the plugin's program once
//! it can be reached, over an error, a crash of the program, the plugin being
//! off and the daemon being killed, and is not told again once answered.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::cloud::device;
use common::*;
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

const PLUGIN: &str = "fixture-memory@local";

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

async fn post(daemon: &TestDaemon, path: &str, mut body: Value) -> Reply {
    body["request_id"] = json!(uuid::Uuid::new_v4());
    let reply = call(daemon, "POST", path, Some(body)).await;
    assert!(
        (200..300).contains(&reply.status),
        "{path}: {} {}",
        reply.status,
        reply.raw
    );
    reply
}

/// Install a plugin with these hooks whose program accepts these words.
async fn install(daemon: &TestDaemon, hooks: &[&str], accepts: Option<&str>) {
    let folder = tempfile::tempdir().expect("plugin folder");
    let program = if cfg!(windows) {
        "bin/plugin.exe"
    } else {
        "bin/plugin"
    };
    std::fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::fs::copy(fixture_driver(), folder.path().join(program)).unwrap();
    let mut args = vec!["--plugin-rpc"];
    args.extend(accepts.into_iter().flat_map(|words| ["--accepts", words]));
    let manifest = json!({
        "api": 1,
        "name": "fixture-memory",
        "version": "0.1.0",
        "runtime": "process",
        "entry": {"command": format!("${{OPENREMOTE_PLUGIN_ROOT}}/{program}"), "args": args},
        "contributes": {"hooks": hooks}
    });
    std::fs::write(folder.path().join("openremote.json"), manifest.to_string()).unwrap();
    let source = json!({"source": {"kind": "folder", "path": folder.path()}});
    let staged = post(daemon, "/plugins/stage", source).await;
    let id = staged.body["result"]["stage_id"]
        .as_str()
        .expect("stage id");
    post(daemon, &format!("/plugins/stage/{id}/install"), json!({})).await;
}

async fn chat(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    let body = json!({"harness": "claude", "workspace": ws.path()});
    let created = post(daemon, "/sessions", body).await;
    created.body["id"].as_str().expect("chat id").to_string()
}

async fn prompt(daemon: &TestDaemon, chat: &str, text: &str) {
    let path = format!("/sessions/{chat}/prompts");
    post(daemon, &path, json!({"text": text})).await;
}

/// Send a message, and wait until its turn, the chat's `turn`th, is over.
async fn turn(daemon: &TestDaemon, chat: &str, turn: usize, text: &str) {
    prompt(daemon, chat, text).await;
    let events = format!("/sessions/{chat}/events");
    until_count(daemon, &events, "turn.completed", turn).await;
}

async fn enable(daemon: &TestDaemon, enabled: bool) {
    let path = format!("/plugins/{PLUGIN}/enabled");
    post(daemon, &path, json!({"enabled": enabled})).await;
}

fn data(daemon: &TestDaemon) -> PathBuf {
    daemon.data_dir().join("plugin-data").join(PLUGIN)
}

fn journal(daemon: &TestDaemon) -> PathBuf {
    let folder = daemon.data_dir().join("plugin-events");
    folder.join(format!("{PLUGIN}.jsonl"))
}

/// From now on the program answers these calls with an error, or `exit`s.
fn fail(daemon: &TestDaemon, how: &str) {
    std::fs::create_dir_all(data(daemon)).unwrap();
    std::fs::write(data(daemon).join("fail"), how).unwrap();
}

fn recover(daemon: &TestDaemon) {
    std::fs::remove_file(data(daemon).join("fail")).unwrap();
}

fn heard(daemon: &TestDaemon) -> Vec<Value> {
    std::fs::read_to_string(data(daemon).join("hooks.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// What the plugin's program was handed, once it is `want` calls.
async fn until_heard(daemon: &TestDaemon, want: usize) -> Vec<Value> {
    for _ in 0..600 {
        let heard = heard(daemon);
        if heard.len() >= want {
            return heard;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the plugin never heard {want} calls: {:?}", heard(daemon));
}

/// Past the first pause before an event is sent again.
async fn past_a_retry() {
    tokio::time::sleep(Duration::from_secs(8)).await;
}

fn methods(heard: &[Value]) -> Vec<&str> {
    heard.iter().filter_map(|h| h["method"].as_str()).collect()
}

#[tokio::test]
async fn an_ended_turn_is_told_once_with_an_event_to_know_it_by() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end"], Some("redelivery")).await;
    let ws = workspace(Some("stream"));
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "blue kettle").await;
    turn(&daemon, &id, 2, "red kettle").await;
    until_heard(&daemon, 2).await;
    past_a_retry().await;

    let heard = heard(&daemon);
    assert_eq!(methods(&heard), ["chat/turn_end", "chat/turn_end"]);
    let (first, second) = (&heard[0]["params"], &heard[1]["params"]);
    assert_eq!(first["chat"]["id"], id.as_str());
    assert_eq!((&first["turn"], &second["turn"]), (&json!(1), &json!(2)));
    assert_eq!(first["user"], "blue kettle");
    assert_eq!(second["user"], "red kettle");
    assert_eq!(first["outcome"], "completed");
    assert!(first["event"]["at"].as_i64().unwrap() > 0, "{first}");
    assert_eq!(first["event"]["attempt"], 1);
    assert!(first["event"]["id"].is_string());
    assert_ne!(first["event"]["id"], second["event"]["id"]);
}

#[tokio::test]
async fn a_refused_turn_comes_again_to_a_plugin_that_takes_repeats() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end"], Some("redelivery")).await;
    fail(&daemon, "error");
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "one").await;
    until_heard(&daemon, 1).await;
    recover(&daemon);
    // The chat's next turn waits behind the first.
    turn(&daemon, &id, 2, "two").await;

    let heard = until_heard(&daemon, 3).await;
    let of = |n: usize, key: &str| heard[n]["params"][key].clone();
    assert_eq!(
        [0, 1, 2].map(|n| of(n, "turn")),
        [1, 1, 2].map(|t| json!(t))
    );
    assert_eq!(of(0, "event")["id"], of(1, "event")["id"]);
    assert_eq!(of(1, "event")["attempt"], 2);
    assert_eq!(of(2, "event")["attempt"], 1);
}

#[tokio::test]
async fn a_program_that_died_over_a_turn_is_not_handed_it_twice_unasked() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end"], None).await;
    fail(&daemon, "exit");
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "one").await;
    until_heard(&daemon, 1).await;
    recover(&daemon);
    turn(&daemon, &id, 2, "two").await;

    let heard = until_heard(&daemon, 2).await;
    assert_eq!(heard[0]["params"]["turn"], 1);
    assert_eq!(heard[1]["params"]["turn"], 2);
}

#[tokio::test]
async fn a_plugin_turned_off_hears_the_end_of_a_turn_it_saw_open() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end"], None).await;
    let ws = workspace(Some("hold"));
    let id = chat(&daemon, &ws).await;
    let events = format!("/sessions/{id}/events");
    prompt(&daemon, &id, "hold on").await;
    until_count(&daemon, &events, "tool.started", 1).await;
    enable(&daemon, false).await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_count(&daemon, &events, "turn.completed", 1).await;
    // One that opens while it is off is none of its business.
    turn(&daemon, &id, 2, "while off").await;
    assert!(heard(&daemon).is_empty());

    enable(&daemon, true).await;
    until_heard(&daemon, 1).await;
    past_a_retry().await;
    let heard = heard(&daemon);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["params"]["user"], "hold on");
}

#[tokio::test]
async fn a_deleted_chat_is_told_until_answered_and_its_turns_go_unsaid() {
    let cloud = FakeCloud::start().await;
    let (daemon, _) = device(&cloud, "desk").await;
    install(&daemon, &["turn_end", "chat_deleted"], Some("redelivery")).await;
    fail(&daemon, "error");
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "a secret").await;
    until_heard(&daemon, 1).await;
    // Off as well: what it kept of the chat is still to go.
    enable(&daemon, false).await;
    post(&daemon, &format!("/sessions/{id}/sync"), json!({})).await;
    let deleted = call(&daemon, "DELETE", &format!("/sessions/{id}"), None).await;
    assert_eq!(deleted.status, 204, "{}", deleted.raw);
    enable(&daemon, true).await;
    until_heard(&daemon, 2).await;
    recover(&daemon);
    until_heard(&daemon, 3).await;
    past_a_retry().await;

    let heard = heard(&daemon);
    let told = ["chat/turn_end", "chat/deleted", "chat/deleted"];
    assert_eq!(methods(&heard), told, "{heard:?}");
    let (first, again) = (&heard[1]["params"], &heard[2]["params"]);
    assert_eq!(first["chat"]["id"], id.as_str());
    assert!(first["deleted_at"].as_i64().unwrap() > 0, "{first}");
    assert_eq!(first["event"]["id"], again["event"]["id"]);
    assert_eq!(again["event"]["attempt"], 2);
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {said}");
}

#[tokio::test]
async fn a_chat_taken_back_says_from_which_turn() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end", "chat_rewound"], None).await;
    let ws = workspace(Some("plain"));
    git(ws.path(), &["init", "-q", "-b", "main"]);
    git(ws.path(), &["config", "user.email", "test@example.com"]);
    git(ws.path(), &["config", "user.name", "Test"]);
    git(ws.path(), &["config", "core.autocrlf", "false"]);
    git(ws.path(), &["add", "-A"]);
    git(ws.path(), &["commit", "-q", "-m", "first"]);
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "keep this").await;
    turn(&daemon, &id, 2, "undo this").await;
    until_heard(&daemon, 2).await;
    until_status(&daemon, &id, &["idle"]).await;
    let revert = format!("/sessions/{id}/turns/2/revert");
    let body = json!({"mode": "files_and_rewind", "force": true});
    let reverted = post(&daemon, &revert, body).await;
    assert_eq!(reverted.body["rewound"], true, "{}", reverted.raw);
    until_heard(&daemon, 3).await;
    turn(&daemon, &id, 2, "do this instead").await;

    let heard = until_heard(&daemon, 4).await;
    let told = [
        "chat/turn_end",
        "chat/turn_end",
        "chat/rewound",
        "chat/turn_end",
    ];
    assert_eq!(methods(&heard), told, "{heard:?}");
    assert_eq!(heard[2]["params"]["chat"]["id"], id.as_str());
    assert_eq!(heard[2]["params"]["from_turn"], 2);
    assert_eq!(heard[3]["params"]["turn"], 2);
    assert_eq!(heard[3]["params"]["user"], "do this instead");
}

/// The real program, killed with one turn refused and another running.
#[tokio::test]
async fn a_killed_daemon_tells_what_it_owed_at_its_next_start() {
    let fixture = fixture_agent().display().to_string();
    let env = [("OPENREMOTE_CLAUDE_PATH", fixture)];
    let daemon = spawn_daemon_process(&env).await;
    install(&daemon, &["turn_end"], Some("redelivery")).await;
    fail(&daemon, "error");
    let (done, cut) = (workspace(None), workspace(Some("hold")));
    let refused = chat(&daemon, &done).await;
    turn(&daemon, &refused, 1, "refused").await;
    until_heard(&daemon, 1).await;
    let running = chat(&daemon, &cut).await;
    prompt(&daemon, &running, "still running").await;
    let events = format!("/sessions/{running}/events");
    until_count(&daemon, &events, "tool.started", 1).await;

    let data_dir = daemon.killed();
    let daemon = spawn_daemon_over(data_dir, &env).await;
    // It waits a moment after a start, so this is in time.
    recover(&daemon);
    let since = heard(&daemon).len();
    let heard = until_heard(&daemon, since + 2).await;
    let of = |chat: &str| {
        let mine = |h: &&Value| h["params"]["chat"]["id"] == chat;
        heard.iter().rev().find(mine).expect("told of the chat")["params"].clone()
    };
    let again = of(&refused);
    assert_eq!(again["event"]["id"], heard[0]["params"]["event"]["id"]);
    assert!(again["event"]["attempt"].as_u64().unwrap() > 1, "{again}");
    assert_eq!(again["outcome"], "completed");
    let cut = of(&running);
    assert_eq!(cut["outcome"], "interrupted", "{cut}");
    assert_eq!(cut["user"], "still running");
    assert_eq!(cut["event"]["attempt"], 1);
}

#[tokio::test]
async fn a_removed_plugin_leaves_nothing_waiting() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, &["turn_end"], Some("redelivery")).await;
    fail(&daemon, "error");
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    turn(&daemon, &id, 1, "one").await;
    until_heard(&daemon, 1).await;
    assert!(journal(&daemon).is_file());
    let path = format!("/plugins/{PLUGIN}/remove");
    post(&daemon, &path, json!({})).await;
    assert!(!journal(&daemon).exists());
}
