//! Plugins e2e: installs written by hand on this machine (dedup, the
//! needs-key lifecycle), and the ride-along - a session with plugins
//! enabled still spawns and turns through the real fixture path.

mod common;

use common::*;
use serde_json::json;

async fn this_machine_id(daemon: &TestDaemon) -> String {
    let machines = call(daemon, "GET", "/machines", None).await;
    machines
        .body
        .as_array()
        .expect("machines")
        .iter()
        .find(|m| m["machine"]["this_machine"] == json!(true))
        .expect("this machine")["machine"]["id"]
        .as_str()
        .expect("machine id")
        .to_string()
}

// Every install mints its own request_id - the receipt contract dedups by
// it, so a reused id answers with the recorded outcome instead of running.
fn install_body(machine: &str, over: serde_json::Value) -> serde_json::Value {
    let mut body = json!({"request_id": uuid::Uuid::new_v4().to_string(), "machine": machine});
    let obj = body.as_object_mut().unwrap();
    for (key, value) in over.as_object().unwrap() {
        obj.insert(key.clone(), value.clone());
    }
    body
}

#[tokio::test]
async fn remote_connections_keep_values_private() {
    let daemon = start_daemon(&[]).await;
    let machine = this_machine_id(&daemon).await;
    for (url, status) in [("file:///bad", 422), ("https://example.org/mcp", 201)] {
        let body = install_body(
            &machine,
            json!({"name":"Docs","detail":"","command":url,
            "connection":{"transport":"http","timeout_ms":5000,"values":{"Authorization":"Bearer private-example"}}}),
        );
        let result = call(&daemon, "POST", "/mcp-servers", Some(body)).await;
        assert_eq!(result.status, status);
        if status == 201 {
            assert_eq!(result.body["connection"]["transport"], "http");
            assert!(!result.raw.contains("private-example"));
            assert!(
                !call(&daemon, "GET", "/mcp-servers", None)
                    .await
                    .raw
                    .contains("private-example")
            );
        }
    }
}

#[tokio::test]
async fn project_template_omits_credentials_and_limits_the_server_to_its_project() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let folder = tempfile::tempdir().unwrap();
    let saved = call(
        &daemon,
        "POST",
        "/projects",
        Some(json!({"request_id":uuid::Uuid::new_v4().to_string(),"folders":[folder.path()]})),
    )
    .await;
    assert_eq!(saved.status, 201, "{}", saved.raw);
    let machine = this_machine_id(&daemon).await;
    let body = install_body(
        &machine,
        json!({"name":"ProjectNotes","command":"npx","detail":"Notes",
        "connection":{"transport":"stdio","args":["-y","notes"],"timeout_ms":30000,
        "project":saved.body["id"],"publish":true,"values":{"TOKEN":"private-value"}}}),
    );
    let added = call(&daemon, "POST", "/mcp-servers", Some(body)).await;
    assert_eq!(added.status, 201, "{}", added.raw);
    let path = std::fs::read_dir(folder.path().join(".openremote/mcp"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let template = std::fs::read_to_string(path).unwrap();
    assert!(template.contains("TOKEN") && !template.contains("private-value"));
    let other = tempfile::tempdir().unwrap();
    for (root, expected) in [(folder.path(), true), (other.path(), false)] {
        let encoded = reqwest::Url::parse("http://localhost")
            .unwrap()
            .query_pairs_mut()
            .append_pair("workspace", &root.to_string_lossy())
            .finish()
            .query()
            .unwrap()
            .to_owned();
        let view = call(
            &daemon,
            "GET",
            &format!("/commands?harness=claude&{encoded}"),
            None,
        )
        .await;
        assert_eq!(view.status, 200, "{}", view.raw);
        assert_eq!(view.raw.contains("projectnotes"), expected);
    }
}

/// A connection's private launch profile, as the daemon saves it, for the
/// fixture's MCP server.
fn bridge_profile(dir: &std::path::Path, timeout_ms: u64, share: bool) -> std::path::PathBuf {
    let path = dir.join("profile.json");
    let profile = json!([fixture_agent(), {
        "transport": "stdio",
        "args": ["mcp-server"],
        "timeout_ms": timeout_ms,
        "protocol": null,
        "project": null,
        "share": share,
        "values": {},
    }]);
    std::fs::write(&path, profile.to_string()).unwrap();
    path
}

/// `openremote-daemon mcp-bridge` as a chat's App runs it: MCP over stdio.
struct Bridge {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl Bridge {
    fn start(profile: &std::path::Path, project: &str) -> Self {
        use tokio::io::AsyncBufReadExt;
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
            .arg("mcp-bridge")
            .arg(profile)
            .arg(project)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            child,
            stdin,
            lines,
        }
    }

    async fn send(&mut self, frame: serde_json::Value) {
        use tokio::io::AsyncWriteExt;
        self.stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
        self.stdin.flush().await.unwrap();
    }

    /// The answer to one request; None when the bridge's stdout closed or
    /// nothing answered in time.
    async fn request(
        &mut self,
        id: u64,
        method: &str,
        params: serde_json::Value,
    ) -> Option<serde_json::Value> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        let answer = async {
            while let Ok(Some(line)) = self.lines.next_line().await {
                let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
                if frame["id"] == id {
                    return Some(frame);
                }
            }
            None
        };
        tokio::time::timeout(std::time::Duration::from_secs(20), answer)
            .await
            .ok()?
    }

    /// The App introduces itself, once, as MCP has it.
    async fn introduce(&mut self) {
        let hello = self
            .request(
                1,
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
            )
            .await
            .expect("the bridge answers initialize");
        assert!(hello.get("result").is_some(), "{hello}");
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
    }
}

fn echoed(answer: &serde_json::Value) -> &str {
    answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
}

/// A call that outlasts the connection's limit ends the server it went to.
/// The next call starts the server again and introduces the App to it
/// first: the App introduced itself once and does not do it again.
#[tokio::test]
async fn a_bridged_server_started_again_meets_the_app_first() {
    let dir = tempfile::tempdir().unwrap();
    let profile = bridge_profile(dir.path(), 2_000, false);
    let mut bridge = Bridge::start(&profile, "isolated");
    bridge.introduce().await;
    let slow = bridge
        .request(
            2,
            "tools/call",
            json!({"name": "sleep", "arguments": {"ms": 6_000}}),
        )
        .await
        .expect("the bridge answers");
    assert_eq!(slow["error"]["message"], "MCP request timed out", "{slow}");
    let after = bridge
        .request(
            3,
            "tools/call",
            json!({"name": "echo", "arguments": {"text": "still here"}}),
        )
        .await
        .expect("the bridge answers");
    assert_eq!(echoed(&after), "still here", "{after}");
}

/// A project's shared server runs in the bridge of the chat that started
/// first. When that chat goes (the user stops it), the other chats' bridges
/// carry on: one of them takes the server over, the rest join it, and each
/// App's calls reach the server again without the App introducing itself a
/// second time.
#[tokio::test]
async fn a_shared_server_outlives_the_bridge_that_started_it() {
    let dir = tempfile::tempdir().unwrap();
    let profile = bridge_profile(dir.path(), 10_000, true);
    let mut first = Bridge::start(&profile, "project-1");
    first.introduce().await;
    let mut others = Vec::new();
    for name in ["second", "third"] {
        let mut bridge = Bridge::start(&profile, "project-1");
        bridge.introduce().await;
        let before = bridge
            .request(
                2,
                "tools/call",
                json!({"name": "echo", "arguments": {"text": name}}),
            )
            .await
            .expect("a joined bridge answers");
        assert_eq!(echoed(&before), name, "{before}");
        others.push(bridge);
    }

    first.child.kill().await.unwrap();
    for bridge in &mut others {
        // A call in flight as the server went is answered with an error, so
        // the App asks again; one made once the bridges have sorted out who
        // runs the server now works.
        let mut id = 3;
        loop {
            let pong = bridge
                .request(id, "ping", json!({}))
                .await
                .expect("the bridge still answers");
            if pong.get("result").is_some() {
                break;
            }
            assert!(id < 40, "the bridges never took over: {pong}");
            id += 1;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        let after = bridge
            .request(
                100,
                "tools/call",
                json!({"name": "echo", "arguments": {"text": "after"}}),
            )
            .await
            .expect("the bridge answers");
        assert_eq!(echoed(&after), "after", "{after}");
    }
}

#[tokio::test]
async fn a_hand_written_plugin_lives_its_lifecycle() {
    let daemon = start_daemon(&[]).await;
    let machine = this_machine_id(&daemon).await;

    // A plugin that needs no key rides immediately.
    let installed = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({
                "name": "GitHub",
                "detail": "Issues, pull requests, and checks.",
                "command": "npx -y @modelcontextprotocol/server-github",
                "needs_key": false
            }),
        )),
    )
    .await;
    assert_eq!(installed.status, 201, "raw: {}", installed.raw);
    assert_eq!(installed.body["enabled"], true);
    assert_eq!(installed.body["needs_key"], false);
    assert_eq!(installed.body["has_key"], false);
    let github_id = installed.body["id"].as_str().expect("id").to_string();

    // One that needs a key waits on it.
    let needs_key = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({
                "name": "GitLab",
                "detail": "Merge requests and pipelines.",
                "command": "npx -y @modelcontextprotocol/server-gitlab",
                "needs_key": true
            }),
        )),
    )
    .await;
    assert_eq!(needs_key.status, 201, "raw: {}", needs_key.raw);
    let gitlab_id = needs_key.body["id"].as_str().expect("id").to_string();

    // Duplicates never install twice.
    let dup = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({
                "name": "GitHub",
                "detail": "again",
                "command": "npx -y other",
                "needs_key": false
            }),
        )),
    )
    .await;
    assert_eq!(dup.status, 409, "raw: {}", dup.raw);

    // Disable: github goes off.
    let off = call(
        &daemon,
        "POST",
        &format!("/mcp-servers/{github_id}/enabled"),
        Some(json!({"request_id": "p-off", "enabled": false})),
    )
    .await;
    assert_eq!(off.status, 200, "raw: {}", off.raw);
    assert_eq!(off.body["enabled"], false);

    // The key acknowledgment: gitlab has one after this (the key itself
    // never crosses the API).
    let key = call(
        &daemon,
        "POST",
        &format!("/mcp-servers/{gitlab_id}/key"),
        Some(json!({"request_id": "p-key"})),
    )
    .await;
    assert_eq!(key.status, 200, "raw: {}", key.raw);
    assert_eq!(key.body["has_key"], true);

    // GitHub doesn't need a key - an explicit error, not a silent ok.
    let no_key = call(
        &daemon,
        "POST",
        &format!("/mcp-servers/{github_id}/key"),
        Some(json!({"request_id": "p-nokey"})),
    )
    .await;
    assert_eq!(no_key.status, 409, "raw: {}", no_key.raw);

    // Remove both.
    for id in [&github_id, &gitlab_id] {
        let removed = call(
            &daemon,
            "DELETE",
            &format!("/mcp-servers/{id}?request_id=p-remove-{id}"),
            None,
        )
        .await;
        assert_eq!(removed.status, 200, "raw: {}", removed.raw);
    }
    let list = call(&daemon, "GET", "/mcp-servers", None).await;
    assert_eq!(
        list.body.as_array().map(Vec::len),
        Some(0),
        "raw: {}",
        list.raw
    );
}

#[tokio::test]
async fn custom_plugins_carry_their_own_command_and_dedup() {
    let daemon = start_daemon(&[]).await;
    let machine = this_machine_id(&daemon).await;

    let custom = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({
                "name": "Notes",
                "detail": "Read the notes repo",
                "command": "npx -y @scope/server",
                "needs_key": false
            }),
        )),
    )
    .await;
    assert_eq!(custom.status, 201, "raw: {}", custom.raw);
    assert!(
        custom.body["id"]
            .as_str()
            .unwrap_or_default()
            .starts_with("custom-")
    );
    assert_eq!(custom.body["catalog_id"], serde_json::Value::Null);

    // Same name on the same machine: a duplicate, whatever the id would be.
    let dup = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({"name": "Notes", "detail": "again", "command": "npx -y other", "needs_key": false}),
        )),
    )
    .await;
    assert_eq!(dup.status, 409, "raw: {}", dup.raw);

    // A custom plugin without a launch command is not a plugin.
    let bare = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({"name": "Bare", "detail": "no command"}),
        )),
    )
    .await;
    assert_eq!(bare.status, 422, "raw: {}", bare.raw);

    // There is no catalog to name an entry from: an MCP server is written
    // by hand, and a body that names only a catalog id is incomplete.
    let unknown = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({"catalog_id": "no-such-entry"}),
        )),
    )
    .await;
    assert_eq!(unknown.status, 422, "raw: {}", unknown.raw);
}

#[tokio::test]
async fn plugins_ride_sessions_without_breaking_their_spawns() {
    let daemon = start_daemon(&[]).await;
    let machine = this_machine_id(&daemon).await;
    let ws = workspace(Some("plain"));

    // One plugin that rides immediately, and one that needs a key - it does
    // NOT ride until its key is acknowledged.
    let github = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({
                "name": "GitHub",
                "detail": "Issues, pull requests, and checks.",
                "command": "npx -y @modelcontextprotocol/server-github",
                "needs_key": false
            }),
        )),
    )
    .await;
    assert_eq!(github.status, 201, "raw: {}", github.raw);
    let notes = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(install_body(
            &machine,
            json!({"name": "Notes", "detail": "notes", "command": "npx -y @scope/server", "needs_key": true}),
        )),
    )
    .await;
    assert_eq!(notes.status, 201, "raw: {}", notes.raw);

    // The session spawns through the real driver argv with the plugins in
    // SpawnOptions (the fixture takes the flags in stride) and the turn
    // completes - plugins never break a chat.
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "p-session", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "p-prompt", "text": "hello fixture"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "turn.started",
            "message.added",
            "message.added",
            "context.used",
            "usage.cost",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "turn.completed"),
        "events:\n{}",
        dump(&events)
    );
}
