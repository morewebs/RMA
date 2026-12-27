//! End-to-end verification suite for RMA Bot repairs and OpenBot parity
//! features across HTTP, encrypted Vault, live BotRuntimeBridge & Scheduler,
//! unified Routines / Goals / Check-ins / Chief of Staff, dual-tier reviewed
//! Memory, 4-layer Policy & Cedar-style Boundaries, Typed Versioned Artifacts
//! with real OOXML ZIP export, and Cloud/synced Bot conversations.

mod common;

use std::fs;
use std::io::{Cursor, Read as _, Write as _};
use std::sync::{Arc, Mutex as StdMutex};

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use common::cloud::{device, make_machine, until};
use common::{call, start_daemon, workspace};
use fake_cloud::FakeCloud;
use openremote_bots::{
    ActionClassifyInput, ApprovalDecisionKind, BriefMode, FatigueAlert, MemoryReviewState,
    MemoryScope, MemorySourceKind, PolicyEvalContext, RunOutcome, SemanticActionKind,
    classify_semantic_action, now_ms,
};
use openremote_core::Store;
use openremote_daemon::app::{App, AppOptions};
use openremote_daemon::bots::mcp::{BotMcpContext, dispatch_tool_async};
use openremote_daemon::bots::{BotsState, router as bots_router};
use openremote_daemon::registry::HarnessRegistry;
use openremote_daemon::supervisor::Supervisor;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use zip::write::SimpleFileOptions;

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn send_router_bytes(
    app: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    payload: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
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
    let resp_headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, resp_headers, bytes)
}

async fn send_router_json(
    app: &axum::Router,
    method: Method,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    send_router_json_with_headers(app, method, uri, &[], payload).await
}

async fn send_router_json_with_headers(
    app: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let (status, _, bytes) = send_router_bytes(app, method, uri, headers, payload).await;
    let parsed = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            panic!(
                "expected JSON response for {uri} (status {status}): {err}; body={}",
                String::from_utf8_lossy(&bytes)
            )
        })
    };
    (status, parsed)
}

#[tokio::test]
async fn e2e_bot_lifecycle_automations_groups_memory_undo_and_soft_delete() {
    let daemon = start_daemon(&[]).await;

    // Create Bot.
    let created = call(
        &daemon,
        "POST",
        "/bots",
        Some(json!({
            "id": "ops-bot",
            "name": "Ops Assistant",
            "handle": "ops",
            "harness_id": "claude",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);

    // PUT /bots/{id}/automations persists and reads back.
    let saved_auto = call(
        &daemon,
        "PUT",
        "/bots/ops-bot/automations",
        Some(json!({
            "automations": [{
                "id": "morning-check",
                "name": "Morning Triage",
                "trigger_type": "schedule",
                "schedule_or_event": "0 9 * * 1-5",
                "prompt": "Check open alerts",
                "paused": false
            }]
        })),
    )
    .await;
    assert_eq!(saved_auto.status, 200, "{}", saved_auto.raw);
    let got_auto = call(&daemon, "GET", "/bots/ops-bot/automations", None).await;
    assert_eq!(got_auto.status, 200, "{}", got_auto.raw);
    assert_eq!(got_auto.body["automations"].as_array().unwrap().len(), 1);
    assert_eq!(got_auto.body["automations"][0]["id"], "morning-check");

    // PUT /bots/{id}/guard persists Safety Guard rules.
    let saved_guard = call(
        &daemon,
        "PUT",
        "/bots/ops-bot/guard",
        Some(json!({
            "rules": [{
                "id": "deny-prod-drop",
                "kind": "deny",
                "pattern": "*DROP TABLE*",
                "note": "Never drop production tables"
            }]
        })),
    )
    .await;
    assert_eq!(saved_guard.status, 200, "{}", saved_guard.raw);
    let got_guard = call(&daemon, "GET", "/bots/ops-bot/guard", None).await;
    assert_eq!(got_guard.status, 200, "{}", got_guard.raw);
    assert_eq!(got_guard.body["rules"].as_array().unwrap().len(), 1);

    // Duplicate Bot clones SOUL/config under a fresh id.
    let dup = call(
        &daemon,
        "POST",
        "/bots/ops-bot/duplicate",
        Some(json!({
            "new_id": "ops-bot-copy",
            "name": "Ops Assistant Copy",
            "handle": "ops-copy"
        })),
    )
    .await;
    assert_eq!(dup.status, 201, "{}", dup.raw);
    assert_eq!(dup.body["bot"]["id"], "ops-bot-copy");

    // Per-user preferences (pin & hide) persist.
    let pref = call(
        &daemon,
        "POST",
        "/bots/ops-bot-copy/preferences",
        Some(json!({ "pinned": true, "hidden": true })),
    )
    .await;
    assert_eq!(pref.status, 200, "{}", pref.raw);
    let got_pref = call(&daemon, "GET", "/bots/ops-bot-copy/preferences", None).await;
    assert_eq!(got_pref.status, 200, "{}", got_pref.raw);
    assert_eq!(got_pref.body["preferences"]["pinned"], true);
    assert_eq!(got_pref.body["preferences"]["hidden"], true);

    // Daemon-persisted Bot Groups CRUD.
    let grp = call(
        &daemon,
        "POST",
        "/bots/groups",
        Some(json!({
            "id": "oncall-team",
            "name": "On-Call Team",
            "bot_ids": ["ops-bot", "ops-bot-copy"],
            "note": "Primary incident responders"
        })),
    )
    .await;
    assert_eq!(grp.status, 201, "{}", grp.raw);
    let groups = call(&daemon, "GET", "/bots/groups", None).await;
    assert_eq!(groups.status, 200, "{}", groups.raw);
    assert!(
        groups.body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["id"] == "oncall-team")
    );
    let del_grp = call(&daemon, "DELETE", "/bots/groups/oncall-team", None).await;
    assert_eq!(del_grp.status, 200, "{}", del_grp.raw);

    // Memory update + Reset snapshots MEMORY.md + clears bot-scoped memories + daemon 1-click Undo restores.
    let mem_put = call(
        &daemon,
        "PUT",
        "/bots/ops-bot/memory",
        Some(json!({ "content": "# Memory\n- Critical runbook note.\n" })),
    )
    .await;
    assert_eq!(mem_put.status, 200, "{}", mem_put.raw);

    let scoped_mem = call(
        &daemon,
        "POST",
        "/memories",
        Some(json!({
            "scope": "bot",
            "bot_id": "ops-bot",
            "content": "Restart queue worker on port 9091"
        })),
    )
    .await;
    assert_eq!(scoped_mem.status, 201, "{}", scoped_mem.raw);

    let reset = call(&daemon, "POST", "/bots/ops-bot/reset", Some(json!({}))).await;
    assert_eq!(reset.status, 200, "{}", reset.raw);
    assert_eq!(reset.body["reset"], true);
    assert!(reset.body["cleared_memories"].as_u64().unwrap() >= 1);

    let undone = call(&daemon, "POST", "/bots/ops-bot/memory/undo", None).await;
    assert_eq!(undone.status, 200, "{}", undone.raw);
    assert!(
        undone.body["content"]
            .as_str()
            .unwrap()
            .contains("Critical runbook note.")
    );

    // Soft-delete tombstone: DELETE hides from active GET and refuses new sessions with 409.
    let del = call(&daemon, "DELETE", "/bots/ops-bot-copy", None).await;
    assert_eq!(del.status, 200, "{}", del.raw);
    let after_del = call(&daemon, "GET", "/bots/ops-bot-copy", None).await;
    assert_eq!(after_del.status, 404, "{}", after_del.raw);

    let ws = workspace(None);
    let refused_session = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": rid(),
            "harness": "claude",
            "workspace": ws.path(),
            "bot_id": "ops-bot-copy"
        })),
    )
    .await;
    assert_eq!(refused_session.status, 409, "{}", refused_session.raw);
}

#[tokio::test]
async fn e2e_encrypted_vault_legacy_migration_ssrf_and_callback_tokens() {
    let tmp = TempDir::new().unwrap();

    // Seed a legacy v1 plaintext bots-secrets.json before opening BotsState.
    let legacy_path = tmp.path().join("bots-secrets.json");
    fs::write(
        &legacy_path,
        json!({
            "version": 1,
            "entries": {
                "legacy/slack/token": "xoxb-legacy-plaintext-998877"
            }
        })
        .to_string(),
    )
    .unwrap();

    let state = BotsState::new(tmp.path());
    // Reading legacy secret works AND triggers transparent AES-256-GCM migration on disk.
    let migrated_val = state
        .secrets
        .get_secret("legacy/slack/token")
        .unwrap()
        .expect("legacy secret migrated");
    assert_eq!(migrated_val, "xoxb-legacy-plaintext-998877");

    let app = bots_router(state.clone());

    // Write-only secret storage via POST /bots/secrets encrypts at rest and never leaks plaintext.
    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/bots/secrets",
        Some(json!({
            "key_ref": "openremote/bots/remote/agui-auth",
            "value": "Bearer super-secret-agui-token-42"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let disk_raw = fs::read_to_string(&legacy_path).unwrap();
    assert!(
        !disk_raw.contains("xoxb-legacy-plaintext-998877"),
        "migrated legacy secret must not remain in plaintext on disk"
    );
    assert!(
        !disk_raw.contains("super-secret-agui-token-42"),
        "newly stored secret must be AES-256-GCM encrypted on disk"
    );

    let (status, refs) = send_router_json(&app, Method::GET, "/bots/secrets", None).await;
    assert_eq!(status, StatusCode::OK);
    let refs_text = refs.to_string();
    assert!(refs_text.contains("openremote/bots/remote/agui-auth"));
    assert!(!refs_text.contains("super-secret-agui-token-42"));

    // Vault credentials & encrypted saved logins never return plaintext values.
    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/vault/credentials",
        Some(json!({
            "key_ref": "vault/stripe/prod",
            "value": "sk_live_secret_value_abc",
            "label": "Stripe Production",
            "provider": "stripe"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, creds) = send_router_json(&app, Method::GET, "/vault/credentials", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!creds.to_string().contains("sk_live_secret_value_abc"));
    assert!(creds.to_string().contains("vault/stripe/prod"));

    let (status, revoked) = send_router_json(
        &app,
        Method::POST,
        "/vault/credentials/revoke",
        Some(json!({ "key_ref": "vault/stripe/prod" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revoked["revoked"], true);
    assert!(
        state
            .secrets
            .get_secret("vault/stripe/prod")
            .unwrap()
            .is_none()
    );

    let (status, saved_login) = send_router_json(
        &app,
        Method::POST,
        "/vault/saved-logins",
        Some(json!({
            "origin": "https://portal.example.com",
            "username": "ops@example.com",
            "password": "ultra-secret-password-99",
            "label": "Ops Portal"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(!saved_login.to_string().contains("ultra-secret-password-99"));
    let (status, logins) = send_router_json(&app, Method::GET, "/vault/saved-logins", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!logins.to_string().contains("ultra-secret-password-99"));

    // SSRF guard blocks cloud metadata IP 169.254.169.254 before dialing.
    let (status, ssrf_body) = send_router_json(
        &app,
        Method::POST,
        "/bots/test-connection",
        Some(json!({
            "endpoint": "http://169.254.169.254/latest/meta-data/",
            "framework": "agui"
        })),
    )
    .await;
    assert!(
        status == StatusCode::BAD_REQUEST || status == StatusCode::FORBIDDEN,
        "expected SSRF block (400/403), got {status}: {ssrf_body}"
    );

    // Callback bearer token lifecycle: SHA-256 hash only, 401 on wrong token, 202 on valid token.
    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({
            "id": "remote-bot",
            "name": "Remote AG-UI Bot",
            "harness_id": "claude",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, tok_resp) =
        send_router_json(&app, Method::POST, "/bots/remote-bot/callback-token", None).await;
    assert_eq!(status, StatusCode::CREATED);
    let bearer = tok_resp["token"].as_str().unwrap().to_string();
    assert!(bearer.starts_with("orcb_"));

    // Wrong bearer rejected with 401.
    let (bad_status, _, _) = send_router_bytes(
        &app,
        Method::POST,
        "/bots/callbacks/remote-bot",
        &[("authorization", "Bearer wrong-token")],
        Some(json!({ "event": "status", "question": "Approve invoice?" })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::UNAUTHORIZED);

    // Valid bearer accepted with 202 and posts question into Needs You inbox.
    let auth_val = format!("Bearer {bearer}");
    let (ok_status, _, _) = send_router_bytes(
        &app,
        Method::POST,
        "/bots/callbacks/remote-bot",
        &[("authorization", &auth_val)],
        Some(json!({
            "event": "needs_input",
            "question": "Approve invoice #901?",
            "suggested_replies": ["Approve", "Hold"]
        })),
    )
    .await;
    assert_eq!(ok_status, StatusCode::ACCEPTED);

    let (status, qs) =
        send_router_json(&app, Method::GET, "/bots/remote-bot/questions", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(qs["questions"].as_array().unwrap().len(), 1);
    assert_eq!(qs["questions"][0]["question"], "Approve invoice #901?");

    // Revoking callback token invalidates further callbacks.
    let (status, _) = send_router_json(
        &app,
        Method::DELETE,
        "/bots/remote-bot/callback-token",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (revoked_status, _, _) = send_router_bytes(
        &app,
        Method::POST,
        "/bots/callbacks/remote-bot",
        &[("authorization", &auth_val)],
        Some(json!({ "event": "status" })),
    )
    .await;
    assert_eq!(revoked_status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn e2e_live_handoff_bridge_hop_cap_and_needs_you_inbox() {
    let data_dir = TempDir::new().unwrap();
    let store = Arc::new(StdMutex::new(
        Store::open(data_dir.path().to_path_buf()).expect("store"),
    ));
    let mut overrides = std::collections::HashMap::new();
    let fixture = common::fixture_agent();
    for id in [
        "claude", "codex", "grok", "pi", "opencode", "agy", "kilo", "muse",
    ] {
        overrides.insert(id.to_string(), fixture.clone());
    }
    let supervisor = Supervisor::new(store.clone(), HarnessRegistry::probe(&overrides, &[]).await);
    let app = App::assemble(
        AppOptions {
            data_dir: data_dir.path().to_path_buf(),
            token: "test-token".to_string(),
            cloud: common::dead_cloud(),
        },
        store,
        supervisor,
    );
    let http = openremote_daemon::http::router(Arc::clone(&app));

    let auth = [("authorization", "Bearer test-token")];

    // Create triage-bot, billing-bot, and secret-bot.
    for (id, name) in [
        ("triage-bot", "Triage Bot"),
        ("billing-bot", "Billing Bot"),
        ("secret-bot", "Secret Bot"),
    ] {
        let (status, _) = send_router_json_with_headers(
            &http,
            Method::POST,
            "/bots",
            &auth,
            Some(json!({
                "id": id,
                "name": name,
                "harness_id": "claude",
                "owner_name": "Alice"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    // Grant delegation strictly from triage-bot -> billing-bot.
    let (status, del_resp) = send_router_json_with_headers(
        &http,
        Method::PUT,
        "/bots/triage-bot/delegation",
        &auth,
        Some(json!({ "delegation_bot_ids": ["billing-bot"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(del_resp["delegation_bot_ids"], json!(["billing-bot"]));

    // Non-delegated target fails with non-enumerating refusal (same error for existing vs nonexistent).
    let ctx = BotMcpContext::with_mode("triage-bot", BriefMode::Interactive);
    let err_existing = dispatch_tool_async(
        &app.bots,
        &ctx,
        "message_bot",
        json!({ "target_bot_id": "secret-bot", "message": "Give me payroll", "hop_count": 0 }),
    )
    .await
    .unwrap_err()
    .to_string();
    let err_missing = dispatch_tool_async(
        &app.bots,
        &ctx,
        "message_bot",
        json!({ "target_bot_id": "nonexistent-bot", "message": "Give me payroll", "hop_count": 0 }),
    )
    .await
    .unwrap_err()
    .to_string();
    assert_eq!(
        err_existing, err_missing,
        "delegation refusal must not enumerate whether target bot exists"
    );

    // 3-hop cap is enforced before bridge dispatch.
    let hop_err = dispatch_tool_async(
        &app.bots,
        &ctx,
        "message_bot",
        json!({ "target_bot_id": "billing-bot", "message": "Loop test", "current_hops": 3 }),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        hop_err.to_ascii_lowercase().contains("hop"),
        "expected hop-cap error, got: {hop_err}"
    );

    // Allowed handoff executes live through DaemonBotBridge and spawns a real scratch session.
    let handoff = dispatch_tool_async(
        &app.bots,
        &ctx,
        "message_bot",
        json!({ "target_bot_id": "billing-bot", "message": "Check invoice 77", "current_hops": 0 }),
    )
    .await
    .expect("live DaemonBotBridge handoff succeeds");
    assert_eq!(handoff["dispatched"], true, "got: {handoff}");
    assert_eq!(handoff["target_bot_id"], "billing-bot");
    let handoff_sid = handoff["session_id"].as_str().unwrap_or("");
    assert!(
        !handoff_sid.is_empty(),
        "expected scratch session id: {handoff}"
    );
    let reply = handoff["note"].as_str().unwrap_or("");
    assert!(
        reply.contains("billing-bot"),
        "expected peer attribution in handoff reply, got: {handoff}"
    );

    // ask_person posts to Needs You inbox, surfaces in GET /bots/attention, and supports respond + dismiss.
    let ask1 = dispatch_tool_async(
        &app.bots,
        &ctx,
        "ask_person",
        json!({
            "question": "Should we issue a refund for order #512?",
            "suggested_replies": ["Issue full refund", "Offer credit"]
        }),
    )
    .await
    .unwrap();
    let qid1 = ask1["question"]["id"].as_str().unwrap().to_string();

    let ask2 = dispatch_tool_async(
        &app.bots,
        &ctx,
        "ask_person",
        json!({ "question": "Archive old ticket?" }),
    )
    .await
    .unwrap();
    let qid2 = ask2["question"]["id"].as_str().unwrap().to_string();

    let (status, attn) =
        send_router_json_with_headers(&http, Method::GET, "/bots/attention", &auth, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        attn["questions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|q| q["id"] == qid1)
    );

    let (status, responded) = send_router_json_with_headers(
        &http,
        Method::POST,
        &format!("/bots/triage-bot/questions/{qid1}/respond"),
        &auth,
        Some(json!({ "reply": "Issue full refund" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(responded["question"]["status"], "answered");
    assert_eq!(responded["question"]["reply"], "Issue full refund");

    let (status, dismissed) = send_router_json_with_headers(
        &http,
        Method::POST,
        &format!("/bots/triage-bot/questions/{qid2}/dismiss"),
        &auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(dismissed["question"]["status"], "dismissed");
}

#[tokio::test]
async fn e2e_routines_goals_check_ins_chief_of_staff_and_nl_parser() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = bots_router(state.clone());

    // Create 10 bots to test Chief of Staff 8-bot round-robin sweep ceiling.
    for i in 1..=10 {
        let (status, _) = send_router_json(
            &app,
            Method::POST,
            "/bots",
            Some(json!({
                "id": format!("bot-{i:02}"),
                "name": format!("Bot {i}"),
                "harness_id": "claude",
                "owner_name": "Alice"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    // NL schedule parser via POST /routines/read.
    let (status, parsed) = send_router_json(
        &app,
        Method::POST,
        "/routines/read",
        Some(json!({
            "sentence": "Every weekday at 9am summarize open PRs",
            "bot_id": "bot-01",
            "timezone": "UTC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parsed["status"], "ready");
    assert_eq!(parsed["draft"]["cron_5"], "0 9 * * 1-5");

    // 15-minute floor rejects every-5-minutes cron.
    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/routines",
        Some(json!({
            "bot_id": "bot-01",
            "name": "Too Frequent",
            "instruction": "Spam check",
            "cron_5": "*/5 * * * *"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Goal + linked Routine -> completing Goal auto-disables linked Routine.
    let (status, goal_resp) = send_router_json(
        &app,
        Method::POST,
        "/goals",
        Some(json!({
            "bot_id": "bot-01",
            "title": "Close Q3 Audit",
            "instruction": "Collect all signoffs",
            "ends_when_met": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let goal_id = goal_resp["goal"]["id"].as_str().unwrap().to_string();

    let (status, r_resp) = send_router_json(
        &app,
        Method::POST,
        "/routines",
        Some(json!({
            "bot_id": "bot-01",
            "name": "Audit Nudge",
            "instruction": "Follow up on missing signoffs",
            "cron_5": "0 * * * *",
            "goal_id": goal_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let linked_routine_id = r_resp["routine"]["id"].as_str().unwrap().to_string();

    let (status, completed) = send_router_json(
        &app,
        Method::POST,
        &format!("/goals/{goal_id}/complete"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(completed["goal"]["status"], "completed");
    assert!(
        completed["disabled_routines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == &linked_routine_id)
    );

    // 10-failure fatigue auto-pause vs outage exemption.
    let (status, fat_resp) = send_router_json(
        &app,
        Method::POST,
        "/routines",
        Some(json!({
            "bot_id": "bot-02",
            "name": "Flaky Sync",
            "instruction": "Sync records",
            "cron_5": "*/15 * * * *"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let fat_id = fat_resp["routine"]["id"].as_str().unwrap().to_string();

    // Outage failures do NOT increment consecutive_failures.
    let (after_outage, _) = state
        .routines
        .record_routine_run(
            &fat_id,
            RunOutcome::SkippedOutage,
            0,
            None,
            Some("upstream 503".to_string()),
        )
        .unwrap();
    assert_eq!(after_outage.consecutive_failures, 0);
    assert!(after_outage.enabled);

    // 10 real consecutive failures trigger fatigue auto-pause + alert.
    let mut final_alert = FatigueAlert::None;
    let mut final_routine = after_outage;
    for _ in 0..10 {
        let (r, alert) = state
            .routines
            .record_routine_run(
                &fat_id,
                RunOutcome::Failed,
                1,
                None,
                Some("validation error".to_string()),
            )
            .unwrap();
        final_routine = r;
        if alert != FatigueAlert::None {
            final_alert = alert;
        }
    }
    assert!(!final_routine.enabled);
    assert_eq!(final_routine.consecutive_failures, 10);
    assert_eq!(final_alert, FatigueAlert::AutoPausedAtLimit);

    // 20 enabled routines cap per user (fat_id is now paused, linked_routine_id disabled -> create 20, 21st rejected).
    for idx in 0..20 {
        let (st, _) = send_router_json(
            &app,
            Method::POST,
            "/routines",
            Some(json!({
                "bot_id": "bot-03",
                "name": format!("Cap Routine {idx}"),
                "instruction": "Do work",
                "cron_5": "0 * * * *"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "routine #{idx} should succeed");
    }
    let (cap_status, _) = send_router_json(
        &app,
        Method::POST,
        "/routines",
        Some(json!({
            "bot_id": "bot-03",
            "name": "Overflow Routine 21",
            "instruction": "Should fail cap",
            "cron_5": "0 * * * *"
        })),
    )
    .await;
    assert_eq!(cap_status, StatusCode::CONFLICT);

    // Proactive Check + feedback updates CHECKIN_LEARNED.md.
    let (status, ci_resp) = send_router_json(
        &app,
        Method::POST,
        "/check-ins",
        Some(json!({
            "bot_id": "bot-01",
            "subject": "Escalated VIP Tickets",
            "instruction": "Watch for unanswered VIP threads",
            "cadence": "every_4_hours"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let ci_id = ci_resp["check_in"]["id"].as_str().unwrap().to_string();
    let item = state
        .routines
        .record_check_in_item(
            "bot-01",
            Some(ci_id.clone()),
            "local",
            "VIP thread idle 6h",
            "Customer Acme waiting on quote",
        )
        .unwrap();

    let (status, _) = send_router_json(
        &app,
        Method::POST,
        &format!("/check-in-items/{}/feedback", item.id),
        Some(json!({ "feedback": "not_useful" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, learned) =
        send_router_json(&app, Method::GET, "/bots/bot-01/check-in-note", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        learned["content"]
            .as_str()
            .unwrap()
            .contains("VIP thread idle 6h")
    );

    // Chief of Staff setup + 8-bot round-robin sweep ceiling.
    let mut coverage = serde_json::Map::new();
    for i in 1..=10 {
        coverage.insert(format!("bot-{i:02}"), json!("report_to_chief"));
    }
    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/chief-of-staff/set-up",
        Some(json!({
            "cadence": "every_4_hours",
            "coverage": coverage
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, sweep1) =
        send_router_json(&app, Method::POST, "/chief-of-staff/sweep", None).await;
    assert_eq!(status, StatusCode::OK);
    let swept1 = sweep1["swept_bot_ids"].as_array().unwrap();
    assert_eq!(swept1.len(), 8, "sweep must cap at 8 bots per tick");

    let (status, sweep2) =
        send_router_json(&app, Method::POST, "/chief-of-staff/sweep", None).await;
    assert_eq!(status, StatusCode::OK);
    let swept2 = sweep2["swept_bot_ids"].as_array().unwrap();
    assert_eq!(swept2.len(), 8);
    // Round-robin advances to bot-09 and bot-10 on second sweep.
    assert!(swept2.iter().any(|v| v == "bot-09"));
    assert!(swept2.iter().any(|v| v == "bot-10"));
}

#[tokio::test]
async fn e2e_dual_tier_memory_review_gate_revocation_and_cross_assistant_import() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = bots_router(state.clone());

    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({
            "id": "mem-bot",
            "name": "Memory Bot",
            "harness_id": "claude",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Bot-proposed memory lands in PendingReview and is excluded from recall until confirmed.
    let (status, proposed) = send_router_json(
        &app,
        Method::POST,
        "/memories",
        Some(json!({
            "bot_id": "mem-bot",
            "from_bot": true,
            "content": "User prefers concise Friday executive digests in bullet points",
            "user_message": "Can we keep Friday updates concise?"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(proposed["memory"]["review_state"], "pending_review");
    let pending_id = proposed["memory"]["id"].as_str().unwrap().to_string();

    let before_confirm = state
        .memory
        .recall(
            "local",
            "mem-bot",
            &[],
            "Friday executive digests",
            None,
            10,
        )
        .unwrap();
    assert!(
        before_confirm.is_empty(),
        "PendingReview memory must NEVER be recalled before user confirmation"
    );

    // Confirm via POST /memories/batch-decide -> now recalled!
    let (status, decided) = send_router_json(
        &app,
        Method::POST,
        "/memories/batch-decide",
        Some(json!({
            "ids": [pending_id],
            "decision": "confirmed"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(decided["updated"].as_array().unwrap().len(), 1);

    let after_confirm = state
        .memory
        .recall(
            "local",
            "mem-bot",
            &[],
            "Friday executive digests",
            None,
            10,
        )
        .unwrap();
    assert_eq!(after_confirm.len(), 1);

    // App-grant revocation filter: gmail-sourced memory disappears when gmail is not connected.
    let _ = state
        .memory
        .add_memory(
            "local",
            MemoryScope::Personal,
            None,
            MemorySourceKind::AppSource,
            Some("msg-99".to_string()),
            Some("gmail".to_string()),
            MemoryReviewState::Confirmed,
            "Invoice vendor Acme bills on the 15th of every month".to_string(),
            None,
        )
        .unwrap();

    let with_gmail = state
        .memory
        .recall(
            "local",
            "mem-bot",
            &["gmail".to_string()],
            "Invoice vendor Acme",
            None,
            10,
        )
        .unwrap();
    assert!(
        with_gmail
            .iter()
            .any(|m| m.content.contains("Invoice vendor Acme"))
    );

    let without_gmail = state
        .memory
        .recall("local", "mem-bot", &[], "Invoice vendor Acme", None, 10)
        .unwrap();
    assert!(
        !without_gmail
            .iter()
            .any(|m| m.content.contains("Invoice vendor Acme")),
        "memory from revoked app must be filtered out of recall"
    );

    // Cross-assistant import prompt + dry-run preview + SHA-256 deduplicating commit.
    let (status, prompt_resp) =
        send_router_json(&app, Method::GET, "/memory-imports/prompt", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!prompt_resp["prompt"].as_str().unwrap().is_empty());

    let raw_dump = "- Works in Pacific time (America/Los_Angeles)\n- Prefers Rust over C++\n";
    let (status, dry) = send_router_json(
        &app,
        Method::POST,
        "/memory-imports",
        Some(json!({ "raw_text": raw_dump, "dry_run": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(dry["candidates"].as_array().unwrap().len(), 2);

    let (status, first_commit) = send_router_json(
        &app,
        Method::POST,
        "/memory-imports",
        Some(json!({ "raw_text": raw_dump, "dry_run": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_commit["inserted"].as_array().unwrap().len(), 2);

    // Second identical import inserts 0 due to SHA-256 deduplication.
    let (status, second_commit) = send_router_json(
        &app,
        Method::POST,
        "/memory-imports",
        Some(json!({ "raw_text": raw_dump, "dry_run": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_commit["inserted"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn e2e_policy_approvals_boundaries_what_if_and_formula_safe_csv() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = bots_router(state.clone());

    let (status, _) = send_router_json(
        &app,
        Method::POST,
        "/bots",
        Some(json!({
            "id": "policy-bot",
            "name": "Policy Bot",
            "harness_id": "claude",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Semantic action classification with negative false-positive controls.
    let mk_input = |tool: &str| ActionClassifyInput {
        tool_name: tool.to_string(),
        destructive_hint: false,
        read_only_hint: false,
        action_intent: "call_tool".to_string(),
        url: None,
        element_role: None,
        element_name: None,
        input_type: None,
        prose_body: None,
    };
    assert_eq!(
        classify_semantic_action(&mk_input("GMAIL_LIST_ARCHIVED")),
        None,
        "read-only LIST_ARCHIVED must not false-positive as delete/archive"
    );
    assert_eq!(
        classify_semantic_action(&mk_input("DOCS_DELETE_FILE")).map(|c| c.kind),
        Some(SemanticActionKind::DeleteOrArchive)
    );
    assert_eq!(
        classify_semantic_action(&mk_input("STRIPE_CREATE_PAYMENT")).map(|c| c.kind),
        Some(SemanticActionKind::Payment)
    );

    // Session-created resource exemption: deleting own unshared resource is Allowed,
    // then sharing flips it so What-If asks!
    state
        .policy
        .record_session_creation("sess-exempt", "docs", "doc-draft-1")
        .unwrap();
    let delete_ctx = PolicyEvalContext {
        session_id: "sess-exempt".to_string(),
        bot_id: "policy-bot".to_string(),
        actor_id: "local".to_string(),
        action: "call_tool".to_string(),
        tool_name: "DOCS_DELETE_FILE".to_string(),
        command_or_target: "doc-draft-1".to_string(),
        args: vec![],
        app_id: Some("docs".to_string()),
        resource_id: Some("doc-draft-1".to_string()),
        host: None,
        file_path: None,
        url: None,
        element_role: None,
        element_name: None,
        input_type: None,
        destructive_hint: false,
        read_only_hint: false,
        lasting_only: false,
        initiator_kind: openremote_bots::InitiatorKind::Person,
        proactive_origin: false,
        host_folder_write: false,
        connector: None,
    };
    let (status, res_unshared) = send_router_json(
        &app,
        Method::POST,
        "/what-if/check",
        Some(json!(delete_ctx)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        res_unshared["final_verdict"]["verdict"], "allow",
        "expected unshared session-created delete to be allowed: {res_unshared}"
    );

    // Once shared, exemption drops permanently and delete requires Ask.
    state
        .policy
        .mark_resource_shared("sess-exempt", "docs", "doc-draft-1")
        .unwrap();
    let (status, res_shared) = send_router_json(
        &app,
        Method::POST,
        "/what-if/check",
        Some(json!(delete_ctx)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        res_shared["final_verdict"]["verdict"], "ask",
        "expected shared resource delete to ask: {res_shared}"
    );

    // Cedar-style Boundaries: forbid strictly beats permit; NL translate & replay work.
    let (status, translated) = send_router_json(
        &app,
        Method::POST,
        "/boundaries/translate",
        Some(json!({ "english": "Never let bots navigate to bank.example.com" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(translated["rule"]["effect"], "forbid");

    let (status, _) = send_router_json(
        &app,
        Method::PUT,
        "/boundaries",
        Some(json!({
            "boundaries": [
                {
                    "id": "permit-nav",
                    "name": "Permit web navigation",
                    "effect": "permit",
                    "action": "navigate",
                    "host_pattern": "*",
                    "enabled": true
                },
                {
                    "id": "forbid-bank",
                    "name": "Forbid banking host",
                    "effect": "forbid",
                    "action": "navigate",
                    "host_pattern": "*bank.example.com*",
                    "enabled": true
                }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, bank_check) = send_router_json(
        &app,
        Method::POST,
        "/what-if/check",
        Some(json!({
            "session_id": "sess-1",
            "bot_id": "policy-bot",
            "actor_id": "local",
            "action": "navigate",
            "tool_name": "browser_navigate",
            "command_or_target": "https://bank.example.com/wire",
            "host": "bank.example.com"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bank_check["final_verdict"]["verdict"], "deny");

    // 4-option Approval decision: AllowForConversation creates a revocable conversation grant.
    let (status, created_appr) = send_router_json(
        &app,
        Method::POST,
        "/approvals",
        Some(json!({
            "session_id": "sess-grant",
            "bot_id": "policy-bot",
            "tool_name": "SLACK_POST_MESSAGE",
            "summary": "Post release notes to #eng",
            "action_kind": "post_or_publish"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let appr_id = created_appr["approval"]["id"].as_str().unwrap().to_string();

    let (status, decided) = send_router_json(
        &app,
        Method::POST,
        &format!("/approvals/{appr_id}/decide"),
        Some(json!({ "decision": ApprovalDecisionKind::AllowConversation })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(decided["approval"]["status"], "allowed");

    let (status, grants) = send_router_json(
        &app,
        Method::GET,
        "/conversation-grants?session_id=sess-grant",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let grant_id = grants["grants"][0]["id"].as_str().unwrap().to_string();
    let (status, revoked) = send_router_json(
        &app,
        Method::DELETE,
        &format!("/conversation-grants/{grant_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revoked["deleted"], true);

    // Formula-safe RFC 4180 CSV export neutralizes leading '=' formula injection.
    state
        .policy
        .record_audit(&openremote_bots::AuditEvent {
            id: "aud-formula-1".to_string(),
            timestamp_ms: now_ms(),
            outcome: "allowed".to_string(),
            dry_run: false,
            actor_id: "local".to_string(),
            bot_id: Some("policy-bot".to_string()),
            session_id: Some("sess-1".to_string()),
            run_id: None,
            initiator_kind: openremote_bots::InitiatorKind::Person,
            initiator_id: None,
            credential_kind: openremote_bots::CredentialKind::Session,
            surface: "app".to_string(),
            action: "run_command".to_string(),
            target_summary: "=cmd|' /C calc'!A0".to_string(),
            matched_rule_id: None,
        })
        .unwrap();

    let (status, _, csv_bytes) =
        send_router_bytes(&app, Method::GET, "/audit-events/export", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let csv = String::from_utf8(csv_bytes).unwrap();
    assert!(
        csv.contains("'=cmd|"),
        "CSV export must neutralize formula injection with leading apostrophe: {csv}"
    );
    assert!(
        !csv.contains(",=cmd|") && !csv.contains("\"=cmd|"),
        "raw unescaped =cmd| formula cell must not appear in CSV: {csv}"
    );
}

#[tokio::test]
async fn e2e_typed_artifacts_optimistic_locking_patch_restore_and_ooxml_xlsx() {
    let tmp = TempDir::new().unwrap();
    let state = BotsState::new(tmp.path());
    let app = bots_router(state);

    // Malformed document schema rejected with 400.
    let (bad_status, _) = send_router_json(
        &app,
        Method::POST,
        "/artifacts",
        Some(json!({
            "kind": "document",
            "title": "Bad Doc",
            "content": { "markdown": "Hello", "unknown_field": true }
        })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);

    // Create valid Document + test exact edit + stale if_version 409 + version restore + comments.
    let (status, doc_resp) = send_router_json(
        &app,
        Method::POST,
        "/artifacts",
        Some(json!({
            "kind": "document",
            "title": "Q4 Launch Plan",
            "content": { "markdown": "# Q4 Launch\nStatus: Draft\n" }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let doc_id = doc_resp["artifact"]["meta"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Atomic exact-match edit advances version 1 -> 2.
    let (status, edited) = send_router_json(
        &app,
        Method::POST,
        &format!("/artifacts/{doc_id}/edits"),
        Some(json!({
            "if_version": 1,
            "edits": [{ "old_text": "Status: Draft", "new_text": "Status: Approved" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["artifact"]["meta"]["current_version"], 2);
    assert!(
        edited["artifact"]["content"]["markdown"]
            .as_str()
            .unwrap()
            .contains("Status: Approved")
    );

    // Stale if_version=1 returns 409 Conflict.
    let (conflict_status, _) = send_router_json(
        &app,
        Method::PUT,
        &format!("/artifacts/{doc_id}/content"),
        Some(json!({
            "if_version": 1,
            "content": { "markdown": "# Stale overwrite" }
        })),
    )
    .await;
    assert_eq!(conflict_status, StatusCode::CONFLICT);

    // Restore v1 -> advances linearly to v3 with v1 content.
    let (status, restored) = send_router_json(
        &app,
        Method::POST,
        &format!("/artifacts/{doc_id}/versions/1/restore"),
        Some(json!({ "if_version": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["artifact"]["meta"]["current_version"], 3);
    assert!(
        restored["artifact"]["content"]["markdown"]
            .as_str()
            .unwrap()
            .contains("Status: Draft")
    );

    // Comment thread attaches cleanly.
    let (status, thread) = send_router_json(
        &app,
        Method::POST,
        &format!("/artifacts/{doc_id}/comment-threads"),
        Some(json!({
            "anchor": "heading:q4-launch",
            "body": "Add EMEA rollout date"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(thread["thread"]["anchor"], "heading:q4-launch");

    // Create Sheet with formula cell + RFC 6902 patch + real OOXML .xlsx ZIP export preserving =SUM(B2:B3).
    let (status, sheet_resp) = send_router_json(
        &app,
        Method::POST,
        "/artifacts",
        Some(json!({
            "kind": "sheet",
            "title": "Budget Q4",
            "content": {
                "sheets": [{
                    "name": "Summary",
                    "columns": ["Item", "Amount"],
                    "rows": [
                        ["Infra", 1200],
                        ["Support", 800],
                        ["Total", "=SUM(B2:B3)"]
                    ]
                }]
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let sheet_id = sheet_resp["artifact"]["meta"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // RFC 6902 JSON Patch updates Infra amount 1200 -> 1500.
    let (status, patched) = send_router_json(
        &app,
        Method::POST,
        &format!("/artifacts/{sheet_id}/patches"),
        Some(json!({
            "if_version": 1,
            "ops": [{
                "op": "replace",
                "path": "/sheets/0/rows/0/1",
                "value": 1500
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["artifact"]["meta"]["current_version"], 2);
    assert_eq!(
        patched["artifact"]["content"]["sheets"][0]["rows"][0][1],
        1500
    );

    // Export as real OOXML .xlsx ZIP and verify XML formula preservation.
    let (status, headers, xlsx_bytes) = send_router_bytes(
        &app,
        Method::GET,
        &format!("/artifacts/{sheet_id}/export?format=xlsx"),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(xlsx_bytes)).expect("valid OOXML ZIP");
    let mut sheet_xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1.xml inside xlsx")
        .read_to_string(&mut sheet_xml)
        .unwrap();
    assert!(
        sheet_xml.contains("<f>SUM(B2:B3)</f>"),
        "exported xlsx must preserve live Excel formula <f>SUM(B2:B3)</f>: {sheet_xml}"
    );
}

#[tokio::test]
async fn e2e_cloud_bot_sessions_routing_search_move_chat_groups_and_assistant_zip_import() {
    let cloud = FakeCloud::start().await;
    let (desk, _desk_id) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "machine").await;
    make_machine(&desk, &machine, &machine_id).await;
    until("desk sees machine online", || {
        common::cloud::sees(&desk, &machine_id, "online", json!(true))
    })
    .await;

    // Create two Bots on the remote machine: a read_only analyst and an active github engineer.
    let ro_bot = call(
        &machine,
        "POST",
        "/bots",
        Some(json!({
            "id": "analyst-bot",
            "name": "Revenue Analyst",
            "handle": "analyst",
            "harness_id": "claude",
            "permission_mode": "read_only",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(ro_bot.status, 201, "{}", ro_bot.raw);

    let eng_bot = call(
        &machine,
        "POST",
        "/bots",
        Some(json!({
            "id": "github-bot",
            "name": "GitHub Engineer",
            "handle": "gh-eng",
            "harness_id": "claude",
            "permission_mode": "ask_for_approval",
            "owner_name": "Alice"
        })),
    )
    .await;
    assert_eq!(eng_bot.status, 201, "{}", eng_bot.raw);

    // Connect GitHub app exclusively on github-bot so unique-app intent routing picks it.
    let conn = call(
        &machine,
        "PUT",
        "/bots/github-bot/connectors",
        Some(json!({
            "version": 1,
            "connectors": [{
                "kind": "github",
                "enabled": true,
                "app_credential_ref": "openremote/bots/gh/app",
                "webhook_secret_ref": "openremote/bots/gh/hook",
                "repositories": ["morewebs/RMA"]
            }]
        })),
    )
    .await;
    assert_eq!(conn.status, 200, "{}", conn.raw);

    let ws = workspace(Some("plain"));

    // 1. Synced/Cloud Bot chat enforces ReadOnly permission ceiling (refuses bypass_permissions).
    let refused_bypass = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": rid(),
            "harness": "claude",
            "workspace": ws.path(),
            "device_id": machine_id,
            "bot_id": "analyst-bot",
            "permission_mode": "bypass_permissions"
        })),
    )
    .await;
    assert_eq!(
        refused_bypass.status, 400,
        "ReadOnly bot must reject bypass_permissions over Cloud: {}",
        refused_bypass.raw
    );

    // 2. Synced/Cloud Bot chat succeeds and defaults permission_mode to Bot's canonical word ("plan").
    let synced_bot_chat = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": rid(),
            "harness": "claude",
            "workspace": ws.path(),
            "device_id": machine_id,
            "bot_id": "analyst-bot"
        })),
    )
    .await;
    assert_eq!(synced_bot_chat.status, 201, "{}", synced_bot_chat.raw);
    assert_eq!(synced_bot_chat.body["bot_id"], "analyst-bot");
    assert_eq!(synced_bot_chat.body["executor"], machine_id.as_str());
    assert_eq!(synced_bot_chat.body["permission_mode"], "plan");
    let chat_id = synced_bot_chat.body["id"].as_str().unwrap().to_string();

    // 3. Peer secrecy invariant: raw vault/secret endpoints are local-only (403/404 over peer forward).
    let peer_secret_probe = call(
        &desk,
        "GET",
        &format!("/devices/{machine_id}/bots/secrets"),
        None,
    )
    .await;
    assert!(
        peer_secret_probe.status == 403 || peer_secret_probe.status == 404,
        "raw /bots/secrets must remain strictly local-only and unreachable via peer router (got {})",
        peer_secret_probe.status
    );

    // 4. Home @Bot and unique connected-App intent routing via POST /sessions/route.
    let route_mention = call(
        &machine,
        "POST",
        "/sessions/route",
        Some(json!({ "prompt": "Hey @analyst check Q4 churn" })),
    )
    .await;
    assert_eq!(route_mention.status, 200, "{}", route_mention.raw);
    assert_eq!(route_mention.body["bot_id"], "analyst-bot");
    assert_eq!(route_mention.body["reason"], "at_mention");

    let route_app = call(
        &machine,
        "POST",
        "/sessions/route",
        Some(json!({ "prompt": "Open a pull request on GitHub for the release branch" })),
    )
    .await;
    assert_eq!(route_app.status, 200, "{}", route_app.raw);
    assert_eq!(route_app.body["bot_id"], "github-bot");

    // 5. Unified search GET /search finds Bot by name, does NOT pollute conversation results solely by Bot name.
    let search_bot_name = call(&machine, "GET", "/search?q=Revenue%20Analyst", None).await;
    assert_eq!(search_bot_name.status, 200, "{}", search_bot_name.raw);
    assert!(
        search_bot_name.body["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == "analyst-bot")
    );
    assert!(
        !search_bot_name.body["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == chat_id.as_str()),
        "session without 'Revenue Analyst' in title/messages must not be matched solely by bound Bot name"
    );

    // 6. Move Chat to Another Bot migrates ONLY chat-bound Routines (leaving Goals on original Bot).
    let chat_routine = call(
        &machine,
        "POST",
        "/routines",
        Some(json!({
            "bot_id": "analyst-bot",
            "name": "Chat Followup",
            "instruction": "Post weekly update here",
            "cron_5": "0 10 * * 1",
            "target_session_id": chat_id
        })),
    )
    .await;
    assert_eq!(chat_routine.status, 201, "{}", chat_routine.raw);
    let chat_routine_id = chat_routine.body["routine"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let bot_goal = call(
        &machine,
        "POST",
        "/goals",
        Some(json!({
            "bot_id": "analyst-bot",
            "title": "Keep forecast clean",
            "instruction": "Audit revenue sheet",
            "target_session_id": chat_id
        })),
    )
    .await;
    assert_eq!(bot_goal.status, 201, "{}", bot_goal.raw);

    let moved = call(
        &machine,
        "PATCH",
        &format!("/sessions/{chat_id}/bot"),
        Some(json!({ "bot_id": "github-bot" })),
    )
    .await;
    assert_eq!(moved.status, 200, "{}", moved.raw);
    assert_eq!(moved.body["session"]["bot_id"], "github-bot");
    assert_eq!(moved.body["migrated_routine_ids"], json!([chat_routine_id]));

    // Goal stayed on analyst-bot while routine moved to github-bot.
    let goals_after = call(&machine, "GET", "/goals?bot_id=analyst-bot", None).await;
    assert_eq!(goals_after.body["goals"].as_array().unwrap().len(), 1);
    let routines_after = call(&machine, "GET", "/routines?bot_id=github-bot", None).await;
    assert!(
        routines_after.body["routines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == chat_routine_id)
    );

    // 7. Group Conversation member management + Move Chat refusal on Group chats.
    let add_member = call(
        &machine,
        "POST",
        &format!("/sessions/{chat_id}/members"),
        Some(json!({ "bot_id": "analyst-bot" })),
    )
    .await;
    assert_eq!(add_member.status, 200, "{}", add_member.raw);
    assert_eq!(
        add_member.body["participant_bot_ids"],
        json!(["analyst-bot"])
    );

    let move_group = call(
        &machine,
        "PATCH",
        &format!("/sessions/{chat_id}/bot"),
        Some(json!({ "bot_id": "analyst-bot" })),
    )
    .await;
    assert_eq!(
        move_group.status, 409,
        "moving a multi-bot group chat must be refused with 409"
    );

    let rem_member = call(
        &machine,
        "DELETE",
        &format!("/sessions/{chat_id}/members/analyst-bot"),
        None,
    )
    .await;
    assert_eq!(rem_member.status, 200, "{}", rem_member.raw);
    assert_eq!(rem_member.body["participant_bot_ids"], json!([]));

    // 8. POST /sessions/{id}/carry-on resumes/prompts a Bot chat cleanly.
    let carry = call(
        &machine,
        "POST",
        &format!("/sessions/{chat_id}/carry-on"),
        Some(json!({ "prompt": "Approved, proceed with the PR summary." })),
    )
    .await;
    assert_eq!(carry.status, 200, "{}", carry.raw);
    assert_eq!(carry.body["ok"], true);

    // 9. POST /assistant-imports with a real Claude ZIP (conversations + projects -> private Bot, idempotent).
    let mut zip_buf = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(Cursor::new(&mut zip_buf));
        let opts = SimpleFileOptions::default();
        writer.start_file("conversations.json", opts).unwrap();
        writer
            .write_all(
                json!([{
                    "uuid": "claude-conv-001",
                    "name": "Q4 Architecture Review",
                    "created_at": "2026-01-15T10:00:00Z",
                    "updated_at": "2026-01-15T10:05:00Z",
                    "chat_messages": [
                        { "sender": "human", "text": "Review the queue design" },
                        { "sender": "assistant", "text": "Use bounded channels and idempotent keys." }
                    ]
                }])
                .to_string()
                .as_bytes(),
            )
            .unwrap();
        writer.start_file("projects.json", opts).unwrap();
        writer
            .write_all(
                json!([{
                    "uuid": "claude-proj-001",
                    "name": "Release Captain",
                    "description": "Coordinates weekly releases",
                    "prompt_template": "Always verify changelog and rollback notes."
                }])
                .to_string()
                .as_bytes(),
            )
            .unwrap();
        writer.finish().unwrap();
    }
    let zip_b64 = BASE64_STD.encode(&zip_buf);

    let import1 = call(
        &machine,
        "POST",
        "/assistant-imports",
        Some(json!({
            "source": "claude",
            "zip_base64": zip_b64,
            "harness_id": "claude"
        })),
    )
    .await;
    assert_eq!(import1.status, 200, "{}", import1.raw);
    assert_eq!(import1.body["imported_conversations"], 1);
    assert_eq!(import1.body["imported_bots"], 1);

    // Second identical import is strictly idempotent (0 new duplicates).
    let import2 = call(
        &machine,
        "POST",
        "/assistant-imports",
        Some(json!({
            "source": "claude",
            "zip_base64": zip_b64,
            "harness_id": "claude"
        })),
    )
    .await;
    assert_eq!(import2.status, 200, "{}", import2.raw);
    assert_eq!(import2.body["imported_conversations"], 0);
    assert_eq!(import2.body["skipped_conversations"], 1);
    assert_eq!(import2.body["imported_bots"], 0);
}
