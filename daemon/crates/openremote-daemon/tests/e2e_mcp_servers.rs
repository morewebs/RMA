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
