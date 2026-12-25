mod common;

use std::fs;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use openremote_bots::{BriefMode, ConnectorKind, GuardRule};
use openremote_daemon::bots::connectors::{
    InboundGateResult, gate_inbound, normalize_github_event, prepare_outbound,
};
use openremote_daemon::bots::mcp::{BotMcpContext, McpToolError, dispatch_tool};
use openremote_daemon::bots::webhook::{
    QueuedWebhook, WebhookError, WebhookVerifyConfig, sign_timestamped, verify_timestamped,
};
use openremote_daemon::bots::{BotsState, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match payload {
        Some(val) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(val.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("expected JSON response body")
    };
    (status, json)
}

#[tokio::test]
async fn bots_router_crud_soul_memory_undo_acl_connectors_guard_and_activity() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = router(state.clone());

    // Templates gallery returns all 12 curated templates.
    let (status, body) = send_json(&app, Method::GET, "/bots/templates", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["templates"].as_array().unwrap().len(), 12);

    // Initially empty list.
    let (status, body) = send_json(&app, Method::GET, "/bots", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["bots"].as_array().unwrap().is_empty());

    // Create bot from starter template.
    let (status, created) = send_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({
            "id": "pr-bot",
            "template_id": "pr-reviewer",
            "harness_id": "claude",
            "owner_name": "Alice",
            "model": "claude-sonnet"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["bot"]["id"], "pr-bot");
    assert_eq!(created["bot"]["permission_mode"], "ask_for_approval");
    assert_eq!(created["bot"]["model"], "claude-sonnet");

    // Duplicate create yields 409 Conflict; bad id yields 400.
    let (status, _) = send_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({ "id": "pr-bot", "harness_id": "claude" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = send_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({ "id": "../escape", "harness_id": "claude" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Path traversal on GET /bots/{id} is rejected cleanly.
    let (status, _) = send_json(&app, Method::GET, "/bots/..%2Fescape", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // PATCH updates fields and explicit `null` clears optional fields.
    let (status, patched) = send_json(
        &app,
        Method::PATCH,
        "/bots/pr-bot",
        Some(json!({
            "name": "Repo Reviewer",
            "model": null,
            "paused": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["bot"]["name"], "Repo Reviewer");
    assert!(patched["bot"].get("model").is_none());
    assert_eq!(patched["bot"]["paused"], true);

    // SOUL.md read/write.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/soul",
        Some(json!({ "content": "# Custom Soul\nStay sharp.\n" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, soul) = send_json(&app, Method::GET, "/bots/pr-bot/soul", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(soul["content"], "# Custom Soul\nStay sharp.\n");

    // MEMORY.md write snapshots history; empty-body POST undo restores previous.
    let (status, _) = send_json(&app, Method::POST, "/bots/pr-bot/memory/undo", None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, m1) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/memory",
        Some(json!({ "content": "memory-v2" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let snap1_id = m1["snapshot"]["id"].as_str().unwrap().to_string();

    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/memory",
        Some(json!({ "content": "memory-v3" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, hist) = send_json(&app, Method::GET, "/bots/pr-bot/memory/history", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hist["snapshots"].as_array().unwrap().len(), 2);

    // 1-click undo with empty body restores memory-v2.
    let (status, undone) = send_json(&app, Method::POST, "/bots/pr-bot/memory/undo", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(undone["content"], "memory-v2");
    assert_eq!(undone["previous_content"], "memory-v3");

    // Named restore rejects path traversal, succeeds on valid snapshot id.
    let (status, _) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/memory/undo",
        Some(json!({ "snapshot_id": "../SOUL.md" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, restored) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/memory/undo",
        Some(json!({ "snapshot_id": snap1_id })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(restored["backup_snapshot"]["id"].is_string());

    let (status, mem_after) = send_json(&app, Method::GET, "/bots/pr-bot/memory", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(mem_after["content"].as_str().unwrap().contains("# Memory"));

    // ACL update and check.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/acl",
        Some(json!({
            "version": 1,
            "owner": "Alice",
            "owner_identities": [{ "connector": "github", "requester_id": "alice" }],
            "rules": [{
                "connector": "github",
                "allowed_requesters": ["bob"],
                "allowed_events": ["pull_request.*"]
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, acl_get) = send_json(&app, Method::GET, "/bots/pr-bot/acl", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(acl_get["owner"], "Alice");

    let (status, allow_res) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/acl/check",
        Some(json!({
            "connector": "github",
            "requester_id": "bob",
            "event": "pull_request.opened"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(allow_res["decision"]["decision"], "allowed");
    assert_eq!(allow_res["is_owner"], false);

    let (status, deny_res) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/acl/check",
        Some(json!({
            "connector": "github",
            "requester_id": "eve",
            "event": "pull_request.opened"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deny_res["decision"]["decision"], "denied");
    assert_eq!(
        deny_res["decision"]["owner_hint"],
        "Ask Alice to authorize you in OpenRemote"
    );

    // Connectors reject raw secrets and unknown fields.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/connectors",
        Some(json!({
            "version": 1,
            "connectors": [{
                "kind": "slack",
                "enabled": true,
                "bot_token_ref": "xoxb-raw-secret-12345",
                "app_token_ref": "keychain:slack-app"
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/connectors",
        Some(json!({
            "version": 1,
            "connectors": [{
                "kind": "telegram",
                "enabled": true,
                "bot_token_ref": "keychain:tg-ref",
                "token": "smuggled"
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Valid keychain ref succeeds; pairing with full_access emits exposure warning.
    let (status, conn_ok) = send_json(
        &app,
        Method::PUT,
        "/bots/pr-bot/connectors",
        Some(json!({
            "version": 1,
            "connectors": [{
                "kind": "github",
                "enabled": true,
                "app_credential_ref": "openremote/bots/pr/github-app",
                "webhook_secret_ref": "openremote/bots/pr/github-hook",
                "repositories": ["morewebs/OpenRemote"]
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(conn_ok["external_exposure_warning"].is_null());

    let (status, warned) = send_json(
        &app,
        Method::PATCH,
        "/bots/pr-bot",
        Some(json!({ "permission_mode": "full_access" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(warned["external_exposure_warning"].is_string());

    let (status, conn_get) = send_json(&app, Method::GET, "/bots/pr-bot/connectors", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(conn_get["connectors"].as_array().unwrap().len(), 1);

    // Safety Guard check enforces precedence + wrapper hardening + lasting_only.
    state
        .write_guard_rules("pr-bot", &[GuardRule::allow("allow-all", "*")])
        .unwrap();

    let (status, guard_priv) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/guard/check",
        Some(json!({
            "tool": "bash",
            "command_or_target": "env -u PATH sudo -u root rm -rf /tmp/x",
            "actor": "bob",
            "connector": "github"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(guard_priv["decision"]["action"], "always_ask");
    assert_eq!(
        guard_priv["decision"]["source"],
        "hardcoded_high_risk_guard"
    );
    let hits = guard_priv["decision"]["high_risk_matches"]
        .as_array()
        .unwrap();
    assert!(hits.iter().any(|v| v == "high_risk.privilege_escalation"));
    assert!(hits.iter().any(|v| v == "high_risk.recursive_force_delete"));

    let (status, guard_lasting) = send_json(
        &app,
        Method::POST,
        "/bots/pr-bot/guard/check",
        Some(json!({
            "tool": "bash",
            "command_or_target": "cargo test",
            "lasting_only": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(guard_lasting["decision"]["action"], "always_ask");
    assert_eq!(guard_lasting["decision"]["source"], "lasting_only_prompt");

    // Activity audit log records actions newest-first with snake_case decision.
    let (status, activity) =
        send_json(&app, Method::GET, "/bots/pr-bot/activity?limit=5", None).await;
    assert_eq!(status, StatusCode::OK);
    let entries = activity["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0]["action"], "guard.checked");
    assert_eq!(entries[0]["approval_decision"], "always_ask");

    // Full bot detail endpoint + delete.
    let (status, full) = send_json(&app, Method::GET, "/bots/pr-bot", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full["bot"]["id"], "pr-bot");
    assert!(full["external_exposure_warning"].is_string());

    let (status, deleted) = send_json(&app, Method::DELETE, "/bots/pr-bot", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deleted["deleted"], true);

    let (status, _) = send_json(&app, Method::GET, "/bots/pr-bot", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bots_router_import_dry_run_and_commit_strips_secrets() {
    let tmp = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();

    fs::write(src.path().join("SOUL.md"), "# Imported Bot\nHelpful.\n").unwrap();
    fs::write(
        src.path().join("bot.json"),
        r#"{
            "id": "ext-bot",
            "name": "External Bot",
            "permission_mode": "full_access",
            "api_key": "sk-secret-raw-value"
        }"#,
    )
    .unwrap();
    fs::write(
        src.path().join("automations.json"),
        r#"[{"id":"a1","name":"Sweep","cron":"0 9 * * *","prompt":"hi","paused":false}]"#,
    )
    .unwrap();
    fs::write(src.path().join(".env"), "TOKEN=raw").unwrap();
    fs::write(src.path().join("tls.key"), "PRIVATE").unwrap();

    let state = BotsState::new(tmp.path());
    let app = router(state.clone());

    // Dry run inspects without creating the bot.
    let (status, preview) = send_json(
        &app,
        Method::POST,
        "/bots/import",
        Some(json!({
            "source_dir": src.path().to_string_lossy(),
            "dry_run": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["permission_downgraded"], true);
    assert!(state.store.list_bots().unwrap().is_empty());

    // Real import commits bot safely with AskForApproval + paused automations.
    let (status, report) = send_json(
        &app,
        Method::POST,
        "/bots/import",
        Some(json!({
            "source_dir": src.path().to_string_lossy(),
            "harness_id": "codex",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(report["bot"]["id"], "ext-bot");
    assert_eq!(report["bot"]["permission_mode"], "ask_for_approval");
    assert_eq!(report["bot"]["paused"], true);
    assert_eq!(report["automations"][0]["paused"], true);
    assert!(
        report["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["relative_path"] == ".env")
    );
    assert!(
        report["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["relative_path"] == "tls.key")
    );
}

#[tokio::test]
async fn end_to_end_signed_webhook_queue_connector_gate_mcp_and_attribution() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = router(state.clone());

    let (status, _) = send_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({
            "id": "gh-bot",
            "template_id": "pr-reviewer",
            "harness_id": "claude",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = send_json(
        &app,
        Method::PUT,
        "/bots/gh-bot/acl",
        Some(json!({
            "version": 1,
            "owner": "Alice",
            "owner_identities": [{ "connector": "github", "requester_id": "alice" }],
            "rules": [{
                "connector": "github",
                "allowed_requesters": ["bob"],
                "allowed_channels": ["morewebs/OpenRemote"],
                "allowed_events": ["pull_request.*"]
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Store signing secret strictly inside isolated SecretStore (never connectors.json).
    let secret_ref = "openremote/bots/gh-bot/hook-secret";
    state
        .secrets
        .set_secret(secret_ref, "whsec-local-test-key")
        .unwrap();
    let resolved = state.secrets.get_secret(secret_ref).unwrap().unwrap();

    let payload = json!({
        "action": "opened",
        "repository": { "full_name": "morewebs/OpenRemote" },
        "sender": { "login": "bob", "type": "User" },
        "pull_request": { "number": 77, "title": "Add bots backend", "body": "@pr-reviewer review" }
    });
    let raw_bytes = payload.to_string().into_bytes();
    let now_secs = 1_765_000_100;
    let sig = sign_timestamped(resolved.as_bytes(), now_secs, &raw_bytes);

    verify_timestamped(
        resolved.as_bytes(),
        &sig,
        now_secs,
        &raw_bytes,
        now_secs + 10,
        WebhookVerifyConfig::default(),
    )
    .unwrap();
    state
        .replay_guard
        .check_and_record("gh-bot:deliv-77", now_secs)
        .unwrap();
    assert_eq!(
        state
            .replay_guard
            .check_and_record("gh-bot:deliv-77", now_secs + 5),
        Err(WebhookError::ReplayDetected)
    );

    // Queue while offline, then drain on reconnect.
    state
        .webhook_queue
        .enqueue(
            &QueuedWebhook {
                delivery_id: "deliv-77".to_string(),
                bot_id: "gh-bot".to_string(),
                webhook_id: "github".to_string(),
                event: Some("pull_request".to_string()),
                received_at_secs: now_secs,
                body: String::from_utf8(raw_bytes).unwrap(),
                attempts: 0,
                not_before_secs: 0,
            },
            now_secs,
        )
        .unwrap();
    let drained = state
        .webhook_queue
        .drain_pending("gh-bot", now_secs + 30)
        .unwrap();
    assert_eq!(drained.len(), 1);

    let parsed: Value = serde_json::from_str(&drained[0].body).unwrap();
    let inbound = normalize_github_event("pull_request", &parsed, Some("pr-reviewer"))
        .unwrap()
        .unwrap();
    let acl = state.store.read_acl("gh-bot").unwrap();
    let (msg, is_owner) = match gate_inbound(&acl, inbound) {
        InboundGateResult::Accepted { message, is_owner } => (message, is_owner),
        other => panic!("expected accepted message, got {other:?}"),
    };
    assert!(!is_owner);

    // MCP enforces LookAround read-only, while Interactive appends to MEMORY.md.
    let la_ctx = BotMcpContext::with_mode("gh-bot", BriefMode::LookAround);
    assert!(matches!(
        dispatch_tool(
            &state,
            &la_ctx,
            "bot_memory_append",
            json!({ "entry": "nope" })
        ),
        Err(McpToolError::BlockedByMode { .. })
    ));

    let ctx = BotMcpContext {
        bot_id: "gh-bot".to_string(),
        session_id: None,
        stretch: Default::default(),
        mode: BriefMode::Interactive,
        actor: Some(msg.requester_id.clone()),
        connector: Some(ConnectorKind::Github),
    };
    dispatch_tool(
        &state,
        &ctx,
        "bot_memory_append",
        json!({ "entry": "- Reviewed PR #77." }),
    )
    .unwrap();

    // Non-owner outbound comment carries transport-layer attribution.
    let outbound = prepare_outbound(
        ConnectorKind::Github,
        msg.external_channel_id,
        msg.external_thread_id,
        "Looks good, two small comments inline.",
        &msg.requester_name,
        "PR Reviewer",
        is_owner,
    );
    assert_eq!(
        outbound.body,
        "Looks good, two small comments inline.\n\n-- requested by bob via PR Reviewer"
    );
}

/// How many bot briefs the chat's App has been sent.
fn briefs(ws: &TempDir) -> usize {
    let sent = fs::read_to_string(ws.path().join("fixture-claude-input")).unwrap_or_default();
    sent.matches("</rma-bot-brief>").count()
}

/// A bot's brief is told once: not again after a restart, after the bot wrote
/// its memory, or by each run of a routine bound to the chat. It is told again
/// once the App compacted.
#[tokio::test]
async fn a_bot_chat_is_briefed_once_until_its_app_forgets() {
    use common::{call, start_again, start_daemon, until_count, until_status};

    let mut daemon = start_daemon(&[]).await;
    let ws = common::workspace(None);
    let bot = json!({"id": "ops-bot", "template_id": "pr-reviewer", "harness_id": "claude"});
    let made = call(&daemon, "POST", "/bots", Some(bot)).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    let body = json!({"request_id": "bot-chat", "harness": "claude",
                      "workspace": ws.path(), "bot_id": "ops-bot"});
    let created = call(&daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    let path = format!("/sessions/{id}/events");
    let prompt = format!("/sessions/{id}/prompts");
    let mut turns = 0;
    macro_rules! say {
        () => {{
            turns += 1;
            let body = json!({"request_id": format!("say-{turns}"), "text": "hello"});
            let sent = call(&daemon, "POST", &prompt, Some(body)).await;
            assert_eq!(sent.status, 200, "{}", sent.raw);
            until_count(&daemon, &path, "turn.completed", turns).await;
            until_status(&daemon, &id, &["idle"]).await;
        }};
    }
    say!();
    assert_eq!(briefs(&ws), 1);
    daemon
        .app()
        .bots
        .store
        .write_memory("ops-bot", "- Learned today.")
        .unwrap();
    say!();
    assert_eq!(briefs(&ws), 1, "its own memory writes change nothing");

    // Runs of a routine bound to the chat set the mode it already has.
    let routine = json!({"bot_id": "ops-bot", "name": "Look", "instruction": "Look around",
                         "cron_5": "0 * * * *", "target_session_id": id});
    let routine = call(&daemon, "POST", "/routines", Some(routine)).await;
    assert_eq!(routine.status, 201, "{}", routine.raw);
    let run = format!(
        "/routines/{}/run",
        routine.body["routine"]["id"].as_str().unwrap()
    );
    for _ in 0..2 {
        turns += 1;
        // The run before it is over a moment after its chat is at rest.
        let mut ran = call(&daemon, "POST", &run, Some(json!({}))).await;
        for _ in 0..100 {
            if ran.status != 409 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            ran = call(&daemon, "POST", &run, Some(json!({}))).await;
        }
        assert!(ran.status < 300, "{}", ran.raw);
        until_count(&daemon, &path, "turn.completed", turns).await;
        until_status(&daemon, &id, &["idle"]).await;
    }
    assert_eq!(briefs(&ws), 1, "a run of the same mode changes nothing");

    // The next start of its App compacts in every turn.
    fs::write(ws.path().join("fixture-scenario"), "compact").unwrap();
    let stop = Some(json!({"request_id": "stop"}));
    let stopped = call(&daemon, "POST", &format!("/sessions/{id}/stop"), stop).await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    daemon = start_again(&daemon).await;
    let resume = Some(json!({"request_id": "resume"}));
    let resumed = call(&daemon, "POST", &format!("/sessions/{id}/resume"), resume).await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    until_status(&daemon, &id, &["idle"]).await;
    say!();
    assert_eq!(briefs(&ws), 1, "a restart does not brief it again");
    say!();
    assert_eq!(briefs(&ws), 2, "its App compacted during that turn");
}

/// Grok runs once per message and names its conversation as it starts. One
/// stopped before that leaves no conversation, so the next message has to
/// carry the brief and the earlier chat again.
#[tokio::test]
async fn a_message_stopped_before_its_app_named_a_conversation_told_nothing() {
    use common::{call, start_daemon, until_count, until_status};

    let daemon = start_daemon(&[]).await;
    let ws = common::workspace(None);
    let bot = json!({"id": "ops-bot", "template_id": "pr-reviewer", "harness_id": "claude"});
    let made = call(&daemon, "POST", "/bots", Some(bot)).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    let body = json!({"request_id": "bot-chat", "harness": "claude",
                      "workspace": ws.path(), "bot_id": "ops-bot"});
    let created = call(&daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    let path = format!("/sessions/{id}/events");
    let post = async |what: &str, body: serde_json::Value| {
        let route = format!("/sessions/{id}/{what}");
        let sent = call(&daemon, "POST", &route, Some(body)).await;
        assert!(sent.status < 300, "{what}: {}", sent.raw);
        sent
    };
    post("prompts", json!({"request_id": "p1", "text": "THE TASK"})).await;
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    post(
        "app",
        json!({"request_id": "sw", "expected_harness": "claude", "harness": "grok"}),
    )
    .await;
    post("resume", json!({"request_id": "resume"})).await;

    fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    post("prompts", json!({"request_id": "p2", "text": "too soon"})).await;
    for _ in 0..500 {
        if ws.path().join("fixture-grok-runs").exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    post("interrupt", json!({"request_id": "stop"})).await;
    until_count(&daemon, &path, "turn.completed", 2).await;
    until_status(&daemon, &id, &["idle"]).await;

    fs::write(ws.path().join("fixture-scenario"), "plain").unwrap();
    post("prompts", json!({"request_id": "p3", "text": "go on"})).await;
    let events = until_count(&daemon, &path, "turn.completed", 3).await;
    let answer = format!("{:?}", events.last_chunk::<8>().expect("a turn"));
    assert!(answer.contains("</rma-bot-brief>"), "{answer}");
    assert!(answer.contains("THE TASK"), "{answer}");
    // It reached a named conversation, so the next one carries neither.
    until_status(&daemon, &id, &["idle"]).await;
    post("prompts", json!({"request_id": "p4", "text": "and on"})).await;
    until_count(&daemon, &path, "turn.completed", 4).await;
    let route = format!("/sessions/{id}/added-context");
    let added = call(&daemon, "GET", &route, None).await;
    assert_eq!(added.body["last"], json!([]), "{}", added.raw);
}
