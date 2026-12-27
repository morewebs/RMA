//! An account-bearing request must fail before a default provider process can run.

mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn the_desktop_console_can_preflight_account_updates() {
    let daemon = start_daemon(&[]).await;
    let reply = raw_http(
        &daemon,
        "OPTIONS",
        "/harnesses/codex/accounts/fdaf1dac-c4b1-441c-9daa-19fe60cf2594",
        &[
            ("Origin", "http://localhost:5175"),
            ("Access-Control-Request-Method", "PATCH"),
            (
                "Access-Control-Request-Headers",
                "authorization, content-type",
            ),
        ],
        None,
    )
    .await;
    assert_eq!(reply.status, 200, "{}", reply.raw);
    assert_eq!(
        reply.header("access-control-allow-origin"),
        Some("http://localhost:5175")
    );
    assert!(
        reply
            .header("access-control-allow-methods")
            .is_some_and(|methods| methods.split(',').any(|method| method.trim() == "PATCH")),
        "{}",
        reply.raw
    );
}

#[tokio::test]
async fn a_managed_account_request_never_falls_back_to_the_default() {
    let daemon = start_daemon(&[]).await;
    let missing = call(
        &daemon,
        "POST",
        "/sessions/with-app-account",
        Some(json!({"request_id": "missing", "harness": "codex"})),
    )
    .await;
    assert_eq!(missing.status, 400, "{}", missing.raw);

    let wrong_app = call(
        &daemon,
        "POST",
        "/sessions/with-app-account",
        Some(json!({
            "request_id": "wrong-app",
            "harness": "claude",
            "app_account_id": "fdaf1dac-c4b1-441c-9daa-19fe60cf2594"
        })),
    )
    .await;
    assert_eq!(wrong_app.status, 409, "{}", wrong_app.raw);
    assert!(wrong_app.raw.contains("account"), "{}", wrong_app.raw);

    let sessions = call(&daemon, "GET", "/sessions", None).await;
    assert!(sessions.body.as_array().unwrap().is_empty());
}

/// The Apps that RMA itself can run on several accounts.
const WITH_ACCOUNTS: &[&str] = &[
    "codex",
    "claude",
    "grok",
    "pi",
    "opencode",
    "agy",
    "freehand",
    "hermes",
    "copilot",
    "cursor-agent",
    "kilo",
    "muse",
];

#[tokio::test]
async fn an_app_without_accounts_refuses_every_account_route() {
    let daemon = start_daemon(&[]).await;
    let account = "fdaf1dac-c4b1-441c-9daa-19fe60cf2594";
    let request = |body: serde_json::Value| {
        let mut body = body;
        body["request_id"] = json!("request");
        Some(body)
    };
    for app in ["my-acp-app", "no-such-app"] {
        let accounts = format!("/harnesses/{app}/accounts");
        let one = format!("{accounts}/{account}");
        for (method, path, body) in [
            ("GET", accounts.clone(), None),
            ("POST", accounts, request(json!({ "label": "Work" }))),
            ("POST", format!("{one}/signin"), request(json!({}))),
            (
                "PUT",
                format!("{one}/key"),
                request(json!({ "key": "made-up" })),
            ),
        ] {
            let refused = call(&daemon, method, &path, body).await;
            assert_eq!(refused.status, 409, "{method} {path}: {}", refused.raw);
        }
    }
    let caps = call(&daemon, "GET", "/capabilities", None).await;
    for row in caps.body["harnesses"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        if !WITH_ACCOUNTS.contains(&id) {
            assert!(row["app_accounts"].is_null(), "{row}");
        }
    }
}

/// A key on the machine is a way in for the person's own chats only.
#[tokio::test]
async fn a_signed_out_account_does_not_start_on_the_machines_key() {
    let agent = fixture_agent().to_str().unwrap().to_owned();
    let mut env = ["CLAUDE", "GROK", "PI", "OPENCODE", "AGY", "MUSE"]
        .map(|app| (format!("OPENREMOTE_{app}_PATH"), agent.clone()))
        .to_vec();
    env.extend(
        [
            "ANTHROPIC_API_KEY",
            "XAI_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "META_API_KEY",
        ]
        .map(|name| (name.to_owned(), "made-up".to_owned())),
    );
    let env = env
        .iter()
        .map(|(name, value)| (name.as_str(), value.clone()))
        .collect::<Vec<_>>();
    let daemon = spawn_daemon_process(&env).await;
    let workspace = tempfile::tempdir().unwrap();
    for app in ["claude", "grok", "pi", "opencode", "agy", "muse"] {
        let accounts = format!("/harnesses/{app}/accounts");
        // The Apps are looked for once the daemon is up.
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            while call(&daemon, "GET", &accounts, None).await.status != 200 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{app} can have accounts"));
        let body = json!({ "request_id": format!("create-{app}"), "label": "Work" });
        let created = call(&daemon, "POST", &accounts, Some(body)).await;
        let id = created.body["result"]["id"].as_str().expect("an account");
        let body = json!({ "request_id": format!("again-{app}"), "label": " work" });
        let again = call(&daemon, "POST", &accounts, Some(body)).await;
        assert_eq!(again.status, 409, "{app}: {}", again.raw);
        assert!(again.raw.contains("has this name"), "{}", again.raw);
        let refused = call(
            &daemon,
            "POST",
            "/sessions/with-app-account",
            Some(json!({
                "request_id": format!("chat-{app}"),
                "harness": app,
                "app_account_id": id,
                "workspace": workspace.path(),
            })),
        )
        .await;
        assert_eq!(refused.status, 409, "{app}: {}", refused.raw);
        assert!(refused.raw.contains("Reconnect the"), "{}", refused.raw);
    }
    let sessions = call(&daemon, "GET", "/sessions", None).await;
    assert!(sessions.body.as_array().unwrap().is_empty());
}
