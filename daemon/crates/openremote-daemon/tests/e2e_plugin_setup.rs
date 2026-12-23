//! A plugin that looks after something of its own, such as a local server: its
//! program starts with the daemon, says how it stands, answers the actions it
//! offers, and is told before it is stopped.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};

const PLUGIN: &str = "fixture-server@local";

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

/// Install a process plugin that takes `plugin/shutdown` and adds this.
async fn install(daemon: &TestDaemon, name: &str, contributes: Value, scope: Value) {
    let folder = tempfile::tempdir().expect("plugin folder");
    let program = if cfg!(windows) {
        "bin/plugin.exe"
    } else {
        "bin/plugin"
    };
    std::fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::fs::copy(fixture_driver(), folder.path().join(program)).unwrap();
    let manifest = json!({
        "api": 1,
        "name": name,
        "version": "0.1.0",
        "runtime": "process",
        "requires": ["plugin_setup"],
        "entry": {
            "command": format!("${{OPENREMOTE_PLUGIN_ROOT}}/{program}"),
            "args": ["--plugin-rpc", "--accepts", "shutdown"]
        },
        "contributes": contributes
    });
    std::fs::write(folder.path().join("openremote.json"), manifest.to_string()).unwrap();
    let source = json!({"source": {"kind": "folder", "path": folder.path()}});
    let staged = post(daemon, "/plugins/stage", source).await;
    let id = staged.body["result"]["stage_id"]
        .as_str()
        .expect("stage id");
    post(daemon, &format!("/plugins/stage/{id}/install"), scope).await;
}

fn server() -> Value {
    json!({"start": "boot", "actions": [{"id": "install", "label": "Install"}]})
}

async fn status(daemon: &TestDaemon, plugin: &str) -> Value {
    let path = format!("/plugins/{plugin}/status").replace('~', "%7E");
    let reply = call(daemon, "GET", &path, None).await;
    assert_eq!(reply.status, 200, "{}", reply.raw);
    reply.body
}

async fn until_running(daemon: &TestDaemon) {
    for _ in 0..300 {
        if status(daemon, PLUGIN).await["process"]["state"] == "running" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the program never started");
}

/// Press Install; the fixture answers with the plugin's shared folder.
async fn press(daemon: &TestDaemon, plugin: &str) -> PathBuf {
    let path = format!("/plugins/{plugin}/action").replace('~', "%7E");
    let reply = call(daemon, "POST", &path, Some(json!({"id": "install"}))).await;
    assert_eq!(reply.status, 200, "{}", reply.raw);
    PathBuf::from(reply.body["message"].as_str().expect("the shared folder"))
}

fn data(daemon: &TestDaemon, plugin: &str) -> PathBuf {
    daemon.data_dir().join("plugin-data").join(plugin)
}

/// What the program was told before it was stopped, each time.
fn farewells(daemon: &TestDaemon, plugin: &str) -> Vec<Value> {
    std::fs::read_to_string(data(daemon, plugin).join("hooks.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|call| call["method"] == "plugin/shutdown")
        .map(|call| call["params"].clone())
        .collect()
}

#[tokio::test]
async fn an_action_runs_and_the_status_it_sets_goes_when_the_program_does() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, "fixture-server", server(), json!({})).await;
    let at_first = status(&daemon, PLUGIN).await;
    assert_eq!(at_first["process"]["state"], "stopped", "{at_first}");
    assert_eq!(at_first["status"], Value::Null);
    assert_eq!(at_first["has_data"], false);

    let path = format!("/plugins/{PLUGIN}/action");
    let refused = call(&daemon, "POST", &path, Some(json!({"id": "format"}))).await;
    assert_eq!(refused.status, 400, "{}", refused.raw);
    assert_eq!(
        status(&daemon, PLUGIN).await["process"]["state"],
        "stopped",
        "an action it does not declare starts nothing"
    );

    let shared = press(&daemon, PLUGIN).await;
    let expected = daemon.data_dir().join("plugin-shared").join(PLUGIN);
    assert_eq!(shared, expected);
    let working = status(&daemon, PLUGIN).await;
    assert_eq!(working["process"]["state"], "running");
    assert_eq!(
        working["status"],
        json!({"state": "working", "title": "Running install", "progress": 0.5, "actions": ["cancel"]})
    );

    let enabled = format!("/plugins/{PLUGIN}/enabled");
    post(&daemon, &enabled, json!({"enabled": false})).await;
    let off = status(&daemon, PLUGIN).await;
    assert_eq!(off["process"]["state"], "stopped");
    assert_eq!(off["status"], Value::Null);
    let refused = call(&daemon, "POST", &path, Some(json!({"id": "install"}))).await;
    assert_eq!(refused.status, 502, "{}", refused.raw);
}

#[tokio::test]
async fn a_plugin_turned_off_is_told_and_started_for_that_only_if_it_starts_by_itself() {
    let daemon = start_daemon(&[]).await;
    install(&daemon, "fixture-server", server(), json!({})).await;
    let actions = json!({"actions": [{"id": "install", "label": "Install"}]});
    install(&daemon, "fixture-tool", actions, json!({})).await;
    for plugin in [PLUGIN, "fixture-tool@local"] {
        let path = format!("/plugins/{plugin}/enabled");
        post(&daemon, &path, json!({"enabled": false})).await;
    }
    let told = json!({"reason": "disabled", "grace_ms": 15000, "delete_data": false});
    assert_eq!(farewells(&daemon, PLUGIN), [told]);
    assert!(farewells(&daemon, "fixture-tool@local").is_empty());

    // On again, it starts by itself.
    let path = format!("/plugins/{PLUGIN}/enabled");
    post(&daemon, &path, json!({"enabled": true})).await;
    until_running(&daemon).await;
}

#[tokio::test]
async fn it_starts_once_the_settings_it_shows_are_set_and_then_with_the_daemon() {
    let daemon = spawn_daemon_process(&[]).await;
    let mut adds = server();
    adds["settings"] = json!([
        {"key": "server", "type": "enum", "label": "Server", "required": true,
         "options": [{"value": "local", "label": "Local"}, {"value": "cloud", "label": "Cloud"}]},
        {"key": "address", "type": "string", "label": "Address", "required": true,
         "show_when": {"key": "server", "in": ["cloud"]}}
    ]);
    install(&daemon, "fixture-server", adds, json!({})).await;
    let settings = format!("/plugins/{PLUGIN}/settings");
    let cloud = post(&daemon, &settings, json!({"values": {"server": "cloud"}})).await;
    assert_eq!(cloud.body["missing"], json!(["Address"]));
    assert_eq!(status(&daemon, PLUGIN).await["process"]["state"], "stopped");
    let local = post(&daemon, &settings, json!({"values": {"server": "local"}})).await;
    assert_eq!(local.body["missing"], json!([]));
    until_running(&daemon).await;

    let daemon = spawn_daemon_over(daemon.killed(), &[]).await;
    assert_eq!(status(&daemon, PLUGIN).await["process"]["state"], "stopped");
    until_running(&daemon).await;
}

#[tokio::test]
async fn a_removal_deletes_what_was_kept_only_when_told_to() {
    let daemon = start_daemon(&[]).await;
    let remove = format!("/plugins/{PLUGIN}/remove");

    install(&daemon, "fixture-server", server(), json!({})).await;
    let shared = press(&daemon, PLUGIN).await;
    std::fs::write(shared.join("memory"), "x").unwrap();
    assert_eq!(status(&daemon, PLUGIN).await["has_data"], true);
    post(&daemon, &remove, json!({})).await;
    let told = json!({"reason": "removed", "grace_ms": 60000, "delete_data": false});
    assert_eq!(farewells(&daemon, PLUGIN), [told]);
    assert!(shared.join("memory").exists());

    install(&daemon, "fixture-server", server(), json!({})).await;
    post(&daemon, &remove, json!({"delete_data": true})).await;
    assert!(!data(&daemon, PLUGIN).exists());
    assert!(!shared.exists());
}

#[tokio::test]
async fn installs_for_two_projects_share_one_folder_until_the_last_is_removed() {
    let daemon = start_daemon(&[]).await;
    let mut ids = Vec::new();
    let repos = [workspace(None), workspace(None)];
    for repo in &repos {
        let saved = post(&daemon, "/projects", json!({"folders": [repo.path()]})).await;
        let project = saved.body["id"].as_str().expect("project id").to_string();
        let scope = json!({"scope": "project_local", "project": project});
        install(&daemon, "fixture-server", server(), scope).await;
        ids.push(format!("{PLUGIN}~{project}"));
    }
    let shared = press(&daemon, &ids[0]).await;
    assert_eq!(press(&daemon, &ids[1]).await, shared);
    std::fs::write(shared.join("memory"), "x").unwrap();
    for (id, left) in ids.iter().zip([true, false]) {
        let path = format!("/plugins/{id}/remove").replace('~', "%7E");
        post(&daemon, &path, json!({"delete_data": true})).await;
        assert!(!data(&daemon, id).exists());
        assert_eq!(shared.join("memory").exists(), left);
    }
}

#[tokio::test]
async fn an_exit_gives_every_plugin_the_same_five_seconds() {
    let daemon = spawn_daemon_process(&[]).await;
    let names = ["fixture-one", "fixture-two", "fixture-three"];
    for name in names {
        install(&daemon, name, server(), json!({})).await;
        let id = format!("{name}@local");
        press(&daemon, &id).await;
        // None of them answers, so each uses all of its time.
        std::fs::write(data(&daemon, &id).join("hang"), "").unwrap();
    }
    let started = Instant::now();
    let force = json!({"force": true});
    let stop = call(&daemon, "POST", "/daemon/shutdown", Some(force)).await;
    assert!((200..300).contains(&stop.status), "{}", stop.raw);
    while tokio::net::TcpStream::connect(daemon.addr).await.is_ok() {
        assert!(
            started.elapsed() < Duration::from_secs(12),
            "the daemon stayed for each plugin in turn"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let told = json!({"reason": "exit", "grace_ms": 5000, "delete_data": false});
    for name in names {
        assert_eq!(farewells(&daemon, &format!("{name}@local")), [told.clone()]);
    }
}
