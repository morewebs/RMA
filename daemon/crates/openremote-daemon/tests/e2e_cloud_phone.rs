//! The phone apps run the daemon in-process with no harnesses. A phone
//! signs in through the app's own return address, and drives chats that
//! run on the user's machines. It is never a machine itself.

mod common;

use common::cloud::{config, device, make_machine, sees, until};
use common::{call, kind, start_embedded, until_count, until_kinds, workspace};
use fake_cloud::FakeCloud;
use openremote_cloud::https::Http;
use serde_json::{Value, json};

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[tokio::test]
async fn ios_finishes_a_browser_signin_after_multiple_relaunches_only_once() {
    let cloud = FakeCloud::start().await;
    let mut cfg = config(&cloud, "iPhone");
    cfg.platform = "ios".into();
    cfg.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let dir = tempfile::tempdir().unwrap();
    let first = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
    let (url, _) = first.begin_signin(0);
    drop(first);
    let handoff = dir.path().join("rma-ios-signin.json");
    let original = std::fs::read(&handoff).unwrap();
    let interim = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
    assert_eq!(interim.phase(), openremote_cloud::Phase::SigningIn);
    // "Open the page again" after a restart uses the original authorization,
    // even though the in-app daemon's loopback port has changed.
    let (reopened, _) = interim.begin_signin(52882);
    assert!(reopened == url);
    drop(interim);
    assert!(std::fs::read(&handoff).unwrap() == original);
    let page = Http::new()
        .request("GET", &reopened, &[], None)
        .await
        .unwrap();
    let callback = page.headers["location"].to_str().unwrap();
    let restarted = openremote_daemon::embedded::start(dir.path().into(), cfg)
        .await
        .unwrap();
    let deliver = |url| openremote_daemon::embedded::sign_in_returned(&restarted.app, url);
    assert!(!deliver("space.moreweb.openremote:/cloud/callback?state=other&code=other").await);
    assert!(handoff.exists());
    assert!(deliver(callback).await);
    assert!(restarted.app.cloud.enrolled());
    assert!(!handoff.exists());
    assert!(!deliver(callback).await);
}

#[tokio::test]
async fn ios_does_not_restore_a_cancelled_browser_signin() {
    let cloud = FakeCloud::start().await;
    let mut cfg = config(&cloud, "iPhone");
    cfg.platform = "ios".into();
    cfg.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let dir = tempfile::tempdir().unwrap();
    let first = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
    let (url, _) = first.begin_signin(0);
    drop(first);
    let interim = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
    interim.cancel_signin();
    assert!(interim.begin_signin(0).0 != url);
    interim.cancel_signin();
    drop(interim);
    let page = Http::new().request("GET", &url, &[], None).await.unwrap();
    let callback = page.headers["location"].to_str().unwrap();
    let restarted = openremote_daemon::embedded::start(dir.path().into(), cfg)
        .await
        .unwrap();
    assert!(!openremote_daemon::embedded::sign_in_returned(&restarted.app, callback).await);
    assert_eq!(
        restarted.app.cloud.phase(),
        openremote_cloud::Phase::SignedOut
    );
}

#[tokio::test]
async fn ios_late_cancellation_leaves_the_reopened_replacement_finishable() {
    let cloud = FakeCloud::start().await;
    let mut cfg = config(&cloud, "iPhone");
    cfg.platform = "ios".into();
    cfg.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let dir = tempfile::tempdir().unwrap();
    let handoff = dir.path().join("rma-ios-signin.json");
    let first = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
    let (url, _) = first.begin_signin(0);
    let cancelled = reqwest::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1
        .into_owned();
    first.cancel_signin();
    let (replacement, _) = first.begin_signin(0);
    drop(first);

    // The phone reopens a request that is already eight minutes old.
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&handoff).unwrap()).unwrap();
    saved["started_ms"] = json!(openremote_core::now_ms() - 480_000);
    std::fs::write(&handoff, serde_json::to_vec(&saved).unwrap()).unwrap();
    let phone = openremote_daemon::embedded::start(dir.path().into(), cfg)
        .await
        .unwrap();
    assert!(phone.app.cloud.begin_signin(0).0 == replacement);
    let remaining = phone.app.cloud.ios_signin_remaining().unwrap();
    assert!(remaining.as_secs() <= 120);
    let late =
        format!("space.moreweb.openremote:/cloud/callback?error=access_denied&state={cancelled}");
    assert!(!openremote_daemon::embedded::sign_in_returned(&phone.app, &late).await);
    assert_eq!(phone.app.cloud.view()["state"], "signing_in");
    assert!(handoff.exists());
    let page = Http::new()
        .request("GET", &replacement, &[], None)
        .await
        .unwrap();
    let callback = page.headers["location"].to_str().unwrap();
    assert!(openremote_daemon::embedded::sign_in_returned(&phone.app, callback).await);
    assert!(phone.app.cloud.enrolled());
    assert!(!handoff.exists());
}

#[tokio::test]
async fn ios_discards_expired_or_invalid_browser_signins_on_launch() {
    let cloud = FakeCloud::start().await;
    let mut cfg = config(&cloud, "iPhone");
    cfg.platform = "ios".into();
    cfg.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let dir = tempfile::tempdir().unwrap();
    let handoff = dir.path().join("rma-ios-signin.json");
    openremote_cloud::Cloud::open(cfg.clone(), dir.path()).begin_signin(0);
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&handoff).unwrap()).unwrap();
    saved["started_ms"] = json!(0);
    for bytes in [serde_json::to_vec(&saved).unwrap(), b"{".to_vec()] {
        std::fs::write(&handoff, bytes).unwrap();
        let restored = openremote_cloud::Cloud::open(cfg.clone(), dir.path());
        assert_eq!(restored.phase(), openremote_cloud::Phase::SignedOut);
        assert!(!handoff.exists());
    }
}

#[tokio::test]
async fn a_phone_signs_in_with_email_without_a_browser_callback() {
    let cloud = FakeCloud::start().await;
    let mut config = config(&cloud, "iPhone");
    config.platform = "ios".into();
    config.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let (daemon, _) = start_embedded(config).await;
    let start = "/cloud/signin/email/start";
    let verify = "/cloud/signin/email/verify";
    let started = call(
        &daemon,
        "POST",
        start,
        Some(json!({"email": "phone@example.test"})),
    )
    .await;
    assert_eq!(started.status, 200, "{}", started.raw);
    assert!(started.body.get("authorize_url").is_none());
    let id = started.body["id"].as_str().unwrap();
    assert_eq!(
        call(
            &daemon,
            "POST",
            verify,
            Some(json!({"id": id, "code": "000000"}))
        )
        .await
        .status,
        400
    );
    let correct = json!({"id": id, "code": fake_cloud::TEST_EMAIL_CODE});
    let finished = call(&daemon, "POST", verify, Some(correct.clone())).await;
    assert_eq!(finished.status, 200, "{}", finished.raw);
    assert_eq!(finished.body["sign_in_revision"], 1);
    assert_eq!(finished.body["device"]["platform"], "ios");
    assert_eq!(finished.body["account"]["email"], "phone@example.test");
    assert_eq!(
        call(&daemon, "POST", verify, Some(correct)).await.status,
        400
    );
}

/// A phone signed in the way the app does it: the browser lands on the
/// app's scheme, and the OS hands that address to the app.
async fn phone(
    cloud: &FakeCloud,
) -> (
    common::TestDaemon,
    std::sync::Arc<openremote_daemon::app::App>,
    String,
) {
    let mut config = config(cloud, "Pixel 8");
    config.platform = "android".into();
    config.redirect_uri = Some(openremote_cloud::config::APP_REDIRECT.into());
    let (daemon, app) = start_embedded(config).await;

    let started = call(
        &daemon,
        "POST",
        "/cloud/signin",
        Some(json!({"open": false})),
    )
    .await;
    assert_eq!(started.body["opened"], false);
    let url = started.body["authorize_url"].as_str().unwrap().to_string();
    assert!(
        url.contains("redirect_uri=space.moreweb.openremote%3A%2Fcloud%2Fcallback"),
        "{url}"
    );
    let page = Http::new().request("GET", &url, &[], None).await.unwrap();
    let location = page.headers["location"].to_str().unwrap().to_string();
    assert!(
        location.starts_with("space.moreweb.openremote:/cloud/callback?"),
        "{location}"
    );
    assert!(openremote_daemon::embedded::sign_in_returned(&app, &location).await);

    let view = call(&daemon, "GET", "/cloud", None).await.body;
    assert_eq!(view["device"]["platform"], "android");
    assert_eq!(view["device"]["kind"], "desktop");
    let id = view["device"]["id"].as_str().unwrap().to_string();
    (daemon, app, id)
}

async fn sessions(daemon: &common::TestDaemon) -> Vec<Value> {
    call(daemon, "GET", "/sessions", None)
        .await
        .body
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_phone_drives_a_chat_on_a_machine() {
    let cloud = FakeCloud::start().await;
    let (phone, app, phone_id) = phone(&cloud).await;
    let (machine, machine_id) = device(&cloud, "box").await;
    make_machine(&phone, &machine, &machine_id).await;
    until("the phone sees the machine online", || {
        sees(&phone, &machine_id, "online", json!(true))
    })
    .await;
    assert_eq!(
        call(&phone, "GET", "/capabilities", None).await.body["harnesses"],
        json!([]),
        "a phone runs no harnesses"
    );

    // Started from the phone, run on the machine, copied to the phone.
    let ws = workspace(Some("approve"));
    let created = call(
        &phone,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "device_id": machine_id})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    assert!(
        sessions(&phone)
            .await
            .iter()
            .any(|s| s["id"] == id.as_str())
    );

    // Prompted, its question answered and its turn finished, all from the
    // phone, streamed live from the phone's own copy.
    let prompt = call(
        &phone,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": rid(), "text": "run the thing"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    let events = until_kinds(
        &phone,
        &format!("/sessions/{id}/events"),
        &["decision.requested"],
    )
    .await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .map(|(_, p)| p["decision"].clone())
        .expect("the machine's question reached the phone");
    let choice = decision["options"][0]["id"]
        .as_str()
        .unwrap_or("allow")
        .to_string();
    let answer = call(
        &phone,
        "POST",
        &format!("/decisions/{}/answer", decision["id"].as_str().unwrap()),
        Some(json!({"request_id": rid(), "choice": choice})),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.raw);
    until_count(
        &phone,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;

    let stopped = call(
        &phone,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": rid()})),
    )
    .await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);

    // Coming back to the front reconnects without losing anything.
    app.cloud.reconnect_now();
    until("the phone is online again", || async {
        let view = call(&phone, "GET", "/cloud", None).await.body;
        (view["state"] == "online").then_some(())
    })
    .await;

    // Removing the phone from the account (its Settings) wipes its copies.
    let removed = call(
        &phone,
        "DELETE",
        &format!("/cloud/devices/{phone_id}"),
        None,
    )
    .await;
    assert_eq!(removed.status, 200, "{}", removed.raw);
    assert_eq!(removed.body["state"], "signed_out");
    assert!(
        sessions(&phone).await.is_empty(),
        "the phone's copies are gone"
    );
}

#[tokio::test]
async fn a_phone_is_never_a_machine() {
    let cloud = FakeCloud::start().await;
    let (phone, _app, phone_id) = phone(&cloud).await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    until("the desk sees the phone", || {
        sees(&desk, &phone_id, "online", json!(true))
    })
    .await;

    // Not from the phone itself...
    let own = call(
        &phone,
        "POST",
        &format!("/cloud/devices/{phone_id}/kind"),
        Some(json!({"kind": "machine"})),
    )
    .await;
    assert_eq!(own.status, 409, "{}", own.raw);
    // ...and not from another device either.
    let other = call(
        &desk,
        "POST",
        &format!("/cloud/devices/{phone_id}/kind"),
        Some(json!({"kind": "machine"})),
    )
    .await;
    assert_eq!(other.status, 409, "{}", other.raw);

    // A chat can't run on the phone, synced or not.
    let ws = workspace(None);
    for body in [
        json!({"request_id": rid(), "harness": "claude", "workspace": ws.path()}),
        json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "synced": true}),
        json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "device_id": phone_id}),
    ] {
        let refused = call(&phone, "POST", "/sessions", Some(body)).await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
    }
    // From the phone, the desk can still be made a machine.
    make_machine(&phone, &desk, &desk_id).await;
}

#[tokio::test]
async fn a_phone_manages_projects_on_its_machine() {
    let cloud = FakeCloud::start().await;
    let (phone, _app, _phone_id) = phone(&cloud).await;
    let (machine, machine_id) = device(&cloud, "box").await;
    make_machine(&phone, &machine, &machine_id).await;
    until("the phone sees the machine online", || {
        sees(&phone, &machine_id, "online", json!(true))
    })
    .await;

    // The machine's project list, through the phone's device-prefixed
    // route - the same call the console's project picker makes.
    let empty = call(
        &phone,
        "GET",
        &format!("/devices/{machine_id}/projects"),
        None,
    )
    .await;
    assert_eq!(empty.status, 200, "{}", empty.raw);
    assert_eq!(empty.body.as_array().map(Vec::len), Some(0));

    // A folder on the machine registers as a project, from the phone.
    let ws = workspace(None);
    let saved = call(
        &phone,
        "POST",
        &format!("/devices/{machine_id}/projects"),
        Some(json!({"request_id": rid(), "folders": [ws.path()]})),
    )
    .await;
    assert_eq!(saved.status, 201, "{}", saved.raw);
    let project_id = saved.body["id"].as_str().unwrap().to_string();

    let listed = call(
        &phone,
        "GET",
        &format!("/devices/{machine_id}/projects"),
        None,
    )
    .await;
    assert_eq!(listed.status, 200, "{}", listed.raw);
    let one = listed.body.as_array().and_then(|a| a.first()).cloned();
    assert_eq!(
        one.as_ref().and_then(|p| p["id"].as_str()),
        Some(project_id.as_str()),
        "the machine holds the project the phone registered"
    );

    // And the phone can take it back off.
    let removed = call(
        &phone,
        "DELETE",
        &format!(
            "/devices/{machine_id}/projects/{project_id}?request_id={}",
            rid()
        ),
        None,
    )
    .await;
    assert_eq!(removed.status, 200, "{}", removed.raw);
    let after = call(
        &phone,
        "GET",
        &format!("/devices/{machine_id}/projects"),
        None,
    )
    .await;
    assert_eq!(after.body.as_array().map(Vec::len), Some(0));
}
