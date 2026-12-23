//! Switch Apps through the same receipt route the console calls.

mod common;

use common::{TestDaemon, call, start_daemon, until_count, until_status, workspace};
use serde_json::json;

async fn chat(daemon: &TestDaemon, folder: &std::path::Path) -> String {
    let created = call(daemon, "POST", "/sessions", Some(json!({
        "request_id": "switch-create", "harness": "claude", "workspace": folder, "model": "old-model"
    }))).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    created.body["id"].as_str().unwrap().into()
}

async fn switch(
    daemon: &TestDaemon,
    id: &str,
    request: &str,
    from: &str,
    to: &str,
) -> common::Reply {
    call(
        daemon,
        "POST",
        &format!("/sessions/{id}/app"),
        Some(json!({
            "request_id": request, "expected_harness": from, "harness": to
        })),
    )
    .await
}

async fn prompt(daemon: &TestDaemon, id: &str, request: &str, text: &str) {
    let sent = call(
        daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({
            "request_id": request, "text": text
        })),
    )
    .await;
    assert_eq!(sent.status, 200, "{}", sent.raw);
}

#[tokio::test]
async fn switching_apps_keeps_the_chat_and_carries_context_once() {
    let daemon = start_daemon(&[]).await;
    let folder = workspace(None);
    let id = chat(&daemon, folder.path()).await;
    let events_path = format!("/sessions/{id}/events");
    prompt(&daemon, &id, "switch-first", "Keep the blue header").await;
    until_count(&daemon, &events_path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    let before = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;

    let switched = switch(&daemon, &id, "switch-now", "claude", "opencode").await;
    assert_eq!(switched.status, 200, "{}", switched.raw);
    let session = &switched.body["result"];
    for field in ["id", "title", "workspace", "next_turn"] {
        assert_eq!(session[field], before[field], "{field}");
    }
    assert_eq!(session["harness"], "opencode");
    assert_eq!(session["status"], "stopped");
    for field in [
        "harness_session_ref",
        "model",
        "permission_mode",
        "app_account_id",
        "endpoint_id",
    ] {
        assert!(session[field].is_null(), "{field}: {}", session[field]);
    }
    assert!(session["carry_transcript"].is_u64());
    assert_eq!(
        switch(&daemon, &id, "switch-now", "claude", "opencode")
            .await
            .status,
        200
    );
    assert_eq!(
        switch(&daemon, &id, "switch-stale", "claude", "codex")
            .await
            .status,
        409
    );
    let list = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);

    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "switch-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    until_status(&daemon, &id, &["idle"]).await;
    prompt(&daemon, &id, "switch-next", "Add a footer").await;
    until_count(&daemon, &events_path, "turn.completed", 2).await;
    until_status(&daemon, &id, &["idle"]).await;
    prompt(&daemon, &id, "switch-third", "Now add a link").await;
    let events = until_count(&daemon, &events_path, "turn.completed", 3).await;
    let messages = |role| {
        events
            .iter()
            .filter(|(_, p)| common::kind(p) == "message.added" && p["message"]["role"] == role)
            .map(|(_, p)| p["message"]["text"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        messages("user"),
        ["Keep the blue header", "Add a footer", "Now add a link"]
    );
    let replies = messages("assistant");
    assert!(
        replies[1].contains("Keep the blue header") && replies[1].ends_with("Add a footer"),
        "{replies:?}"
    );
    assert_eq!(replies[2], "done: Now add a link");
    assert_eq!(
        events
            .iter()
            .filter(|(_, p)| common::kind(p) == "note.added"
                && p["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("Switched from")))
            .count(),
        1
    );
}

/// Grok runs once per prompt but reads it from a file, so it is handed as
/// much of the chat as any other App.
#[tokio::test]
async fn an_app_that_reads_its_prompt_from_a_file_is_handed_the_whole_chat() {
    let daemon = start_daemon(&[]).await;
    let folder = workspace(None);
    let id = chat(&daemon, folder.path()).await;
    let events_path = format!("/sessions/{id}/events");
    let long = "a long brief ".repeat(700);
    prompt(&daemon, &id, "long-one", &format!("THE TASK {long}")).await;
    until_count(&daemon, &events_path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    let switched = switch(&daemon, &id, "to-grok", "claude", "grok").await;
    assert_eq!(switched.status, 200, "{}", switched.raw);
    let resume = Some(json!({"request_id": "grok-resume"}));
    let resumed = call(&daemon, "POST", &format!("/sessions/{id}/resume"), resume).await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    // Grok starts with its first prompt, so there is no idle to wait for.
    prompt(&daemon, &id, "grok-next", "Add a footer").await;
    until_count(&daemon, &events_path, "turn.completed", 2).await;
    let added = call(
        &daemon,
        "GET",
        &format!("/sessions/{id}/added-context"),
        None,
    )
    .await;
    let carried = &added.body["last"][0];
    assert_eq!(carried["part"], "carried_history", "{}", added.raw);
    // The task and the answer that repeats it, both whole.
    assert!(carried["chars"].as_u64().unwrap() > 18_000, "{}", added.raw);
}

#[tokio::test]
async fn unavailable_choices_and_running_turns_cannot_change_the_binding() {
    let daemon = start_daemon(&[]).await;
    let folder = workspace(Some("hold"));
    let id = chat(&daemon, folder.path()).await;
    let unavailable = switch(&daemon, &id, "switch-missing", "claude", "not-an-app").await;
    assert_eq!(unavailable.status, 409, "{}", unavailable.raw);
    prompt(&daemon, &id, "switch-hold", "Keep working").await;
    until_status(&daemon, &id, &["working"]).await;
    let busy = switch(&daemon, &id, "switch-busy", "claude", "opencode").await;
    assert_eq!(busy.status, 409, "{}", busy.raw);
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body;
    assert_eq!(session["harness"], "claude");
    assert_eq!(session["status"], "working");

    let queued = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/queue"),
        Some(json!({"request_id": "switch-queued", "text": "Keep this message queued"})),
    )
    .await;
    assert_eq!(queued.status, 200, "{}", queued.raw);
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "switch-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    let switched = switch(&daemon, &id, "switch-after-stop", "claude", "opencode").await;
    assert_eq!(switched.status, 200, "{}", switched.raw);
    let result = &switched.body["result"];
    assert_eq!(result["queue"][0]["text"], "Keep this message queued");
    assert_eq!(result["queue_paused"], true);
    assert_eq!(
        result["next_turn"], session["next_turn"],
        "switching did not send the queue"
    );
}

#[tokio::test]
async fn direct_integration_mode_blocks_app_switch_and_allows_choosing_on_start() {
    let daemon = start_daemon(&[]).await;
    let folder = workspace(None);

    let caps_default = call(&daemon, "GET", "/capabilities", None).await;
    assert_eq!(caps_default.status, 200, "{}", caps_default.raw);
    assert_eq!(caps_default.body["integration_level"], "standard");
    assert_eq!(caps_default.body["chat_app_switch"], true);

    let set_direct = call(
        &daemon,
        "PUT",
        "/integration-mode",
        Some(json!({"integration_level": "direct"})),
    )
    .await;
    assert_eq!(set_direct.status, 200, "{}", set_direct.raw);
    assert_eq!(set_direct.body["integration_level"], "direct");
    assert_eq!(set_direct.body["chat_app_switch"], false);

    let caps_direct = call(&daemon, "GET", "/capabilities", None).await;
    assert_eq!(caps_direct.body["integration_level"], "direct");
    assert_eq!(caps_direct.body["chat_app_switch"], false);

    // Users can still choose which App starts a new chat in Direct mode.
    let started_opencode = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "direct-start-opencode",
            "harness": "opencode",
            "workspace": folder.path().to_string_lossy()
        })),
    )
    .await;
    assert_eq!(started_opencode.status, 201, "{}", started_opencode.raw);
    assert_eq!(started_opencode.body["harness"], "opencode");
    let direct_chat = started_opencode.body["id"].as_str().unwrap().to_string();

    // Mid-chat switching is rejected while in Direct mode.
    let blocked = switch(
        &daemon,
        &direct_chat,
        "switch-blocked",
        "opencode",
        "claude",
    )
    .await;
    assert_eq!(blocked.status, 409, "{}", blocked.raw);

    // Switching to Ultra re-enables in-chat App switching.
    let set_ultra = call(
        &daemon,
        "PUT",
        "/integration-mode",
        Some(json!({"integration_level": "ultra"})),
    )
    .await;
    assert_eq!(set_ultra.status, 200, "{}", set_ultra.raw);
    assert_eq!(set_ultra.body["integration_level"], "ultra");
    assert_eq!(set_ultra.body["chat_app_switch"], true);

    let allowed = switch(
        &daemon,
        &direct_chat,
        "switch-allowed",
        "opencode",
        "claude",
    )
    .await;
    assert_eq!(allowed.status, 200, "{}", allowed.raw);
    assert_eq!(allowed.body["result"]["harness"], "claude");
}
