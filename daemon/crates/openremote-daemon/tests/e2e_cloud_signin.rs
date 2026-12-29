//! Joining OpenRemote Cloud: a desktop signs in through the browser and the
//! loopback callback; a machine enrolls with an install code.

mod common;

use common::{call, raw_http, start_cloud_daemon};
use fake_cloud::FakeCloud;
use openremote_cloud::https::Http;
use openremote_cloud::{Cloud, CloudConfig, CloudError};

fn config(cloud: &FakeCloud, name: &str) -> CloudConfig {
    CloudConfig {
        api_base: cloud.api(),
        auth_issuer: cloud.issuer(),
        client_id: openremote_cloud::config::CLIENT_ID.into(),
        device_name: name.into(),
        platform: std::env::consts::OS.into(),
        redirect_uri: None,
    }
}

/// What the system browser does with the sign-in page: moreweb redirects to
/// the daemon's callback, and the browser follows.
async fn browser_sign_in(daemon: &common::TestDaemon) -> (u16, String, String) {
    let started = call(daemon, "POST", "/cloud/signin", None).await;
    assert_eq!(started.status, 200, "{}", started.raw);
    finish_browser_sign_in(daemon, started.body["authorize_url"].as_str().unwrap()).await
}

async fn finish_browser_sign_in(daemon: &common::TestDaemon, url: &str) -> (u16, String, String) {
    let page = Http::new().request("GET", url, &[], None).await.unwrap();
    assert!(
        page.status == 302 || page.status == 303,
        "authorize redirects"
    );
    let location = page.headers["location"].to_str().unwrap().to_string();
    let path = location
        .split_once("/cloud/callback")
        .map(|(_, rest)| format!("/cloud/callback{rest}"))
        .expect("back to this daemon");
    let landed = raw_http(daemon, "GET", &path, &[], None).await;
    (landed.status, landed.raw, path)
}

#[tokio::test]
async fn a_desktop_signs_in_through_the_browser_and_stays_the_same_device() {
    let cloud = FakeCloud::start().await;
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-1"))).await;

    let view = call(&daemon, "GET", "/cloud", None).await;
    assert_eq!(
        view.body["state"], "signed_out",
        "first launch never signs in"
    );

    let (status, html, path) = browser_sign_in(&daemon).await;
    assert_eq!(status, 200, "{html}");
    assert!(html.contains("You're signed in"), "{html}");
    // The relay can already be online by the time the callback returns.
    let view = common::cloud::until("the signed-in desktop is online", || async {
        let view = call(&daemon, "GET", "/cloud", None).await.body;
        (view["state"] == "online").then_some(view)
    })
    .await;
    assert_eq!(view["account"]["email"], "user@example.test");
    assert_eq!(view["device"]["kind"], "desktop");
    let device_id = view["device"]["id"].as_str().unwrap().to_string();
    let devices = cloud.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(
        (devices[0].id.as_str(), devices[0].name.as_str()),
        (device_id.as_str(), "desk-1")
    );

    // The callback is single-use.
    let replay = raw_http(&daemon, "GET", &path, &[], None).await;
    assert_eq!(replay.status, 400, "{}", replay.raw);

    // Signing out keeps the identity: signing in again is the same device.
    let out = call(&daemon, "POST", "/cloud/signout", None).await;
    assert_eq!(out.body["state"], "signed_out");
    assert_eq!(out.body["device"], serde_json::Value::Null);
    let (status, _, _) = browser_sign_in(&daemon).await;
    assert_eq!(status, 200);
    let again = call(&daemon, "GET", "/cloud", None).await.body;
    assert_eq!(again["device"]["id"], device_id.as_str());
    assert_eq!(cloud.devices().len(), 1, "no second device");

    // Another account on the same computer joins as a new device.
    call(&daemon, "POST", "/cloud/signout", None).await;
    cloud.set_user("other@example.test");
    let (status, _, _) = browser_sign_in(&daemon).await;
    assert_eq!(status, 200);
    let other = call(&daemon, "GET", "/cloud", None).await.body;
    assert_eq!(other["account"]["email"], "other@example.test");
    assert_ne!(other["device"]["id"], device_id.as_str());
}

#[tokio::test]
async fn a_wrong_or_cancelled_callback_changes_nothing() {
    let cloud = FakeCloud::start().await;
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-2"))).await;
    let started = call(&daemon, "POST", "/cloud/signin", None).await;
    let authorize = reqwest::Url::parse(started.body["authorize_url"].as_str().unwrap()).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1;

    let forged = raw_http(
        &daemon,
        "GET",
        "/cloud/callback?code=x&state=forged",
        &[],
        None,
    )
    .await;
    assert_eq!(forged.status, 400);
    assert_eq!(
        call(&daemon, "GET", "/cloud", None).await.body["state"],
        "signing_in",
        "a forged state doesn't cancel the real sign-in"
    );

    let missing = raw_http(
        &daemon,
        "GET",
        "/cloud/callback?error=access_denied",
        &[],
        None,
    )
    .await;
    assert_eq!(missing.status, 400);
    let cancelled = raw_http(
        &daemon,
        "GET",
        &format!("/cloud/callback?error=access_denied&state={state}"),
        &[],
        None,
    )
    .await;
    assert_eq!(cancelled.status, 200);
    assert!(cancelled.raw.contains("Sign-in cancelled"));
    assert_eq!(
        call(&daemon, "GET", "/cloud", None).await.body["state"],
        "signed_out"
    );

    // The routes besides the callback still need the daemon token.
    let anonymous = common::call_with_token(&daemon, "wrong", "POST", "/cloud/signin", None).await;
    assert_eq!(anonymous.status, 401);
}

/// Runs the daemon binary with `args` against `cloud`, in `data_dir`.
fn run_binary(data_dir: &std::path::Path, cloud: &FakeCloud, args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(common::daemon_binary())
        .args(args)
        .env("OPENREMOTE_DATA_DIR", data_dir)
        .env("OPENREMOTE_CLOUD_API", cloud.api())
        .env("OPENREMOTE_AUTH_ISSUER", cloud.issuer())
        .env("OPENREMOTE_DEVICE_NAME", "build-box")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run the daemon binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[tokio::test]
async fn a_machine_enrolls_with_an_install_code() {
    let cloud = FakeCloud::start().await;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let code = cloud.enrollment_code("owner@example.test");

    let (status, _) = tokio::task::spawn_blocking({
        let (data, cloud) = (data.clone(), cloud.clone());
        move || run_binary(&data, &cloud, &["agent"])
    })
    .await
    .unwrap();
    assert_eq!(status, 78, "an agent that hasn't enrolled stops for good");
    let (status, _) = tokio::task::spawn_blocking({
        let (data, cloud) = (data.clone(), cloud.clone());
        move || run_binary(&data, &cloud, &["status"])
    })
    .await
    .unwrap();
    assert_eq!(status, 1);

    let (status, out) = tokio::task::spawn_blocking({
        let (data, cloud, code) = (data.clone(), cloud.clone(), code.clone());
        move || run_binary(&data, &cloud, &["enroll", &code])
    })
    .await
    .unwrap();
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("owner@example.test"), "{out}");
    let machine = cloud
        .devices()
        .into_iter()
        .find(|d| d.name == "build-box")
        .expect("registered");
    assert_eq!(
        (machine.kind.as_str(), machine.created_via),
        ("machine", "enrollment")
    );

    let (status, out) = tokio::task::spawn_blocking({
        let (data, cloud) = (data.clone(), cloud.clone());
        move || run_binary(&data, &cloud, &["status"])
    })
    .await
    .unwrap();
    assert_eq!(status, 0, "{out}");
    let (status, _) = tokio::task::spawn_blocking({
        let (data, cloud) = (data.clone(), cloud.clone());
        move || run_binary(&data, &cloud, &["enroll", &code])
    })
    .await
    .unwrap();
    assert_ne!(status, 0, "a second enroll is refused");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data.join("cloud/credentials.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the device credential is owner-only");
    }
}

/// This machine's device id as it sits in `cloud/identity.json`.
fn disk_identity(data: &std::path::Path) -> String {
    let raw = std::fs::read(data.join("cloud/identity.json")).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    value["device_id"].as_str().unwrap().to_string()
}

/// A machine the account removed joins again with a fresh code. Its old
/// identity is a dead row on the server now: a redeem that just fails on
/// the collision leaves the machine un-enrollable forever, so the enroll
/// must join as a new device, the same recovery a desktop's sign-in makes.
#[tokio::test]
async fn a_removed_machine_enrolls_again_with_a_fresh_code() {
    let cloud = FakeCloud::start().await;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();

    let code = cloud.enrollment_code("owner@example.test");
    let (status, out) = tokio::task::spawn_blocking({
        let (data, cloud, code) = (data.clone(), cloud.clone(), code);
        move || run_binary(&data, &cloud, &["enroll", &code])
    })
    .await
    .unwrap();
    assert_eq!(status, 0, "{out}");
    let first = cloud
        .devices()
        .into_iter()
        .find(|d| d.name == "build-box")
        .expect("registered the first time");
    assert_eq!(
        disk_identity(&data),
        first.id,
        "the identity on disk is the registered device"
    );

    // The account removes the machine (as a desktop would). Its credential
    // dies with the removal; here unenroll clears it - a running daemon
    // would learn of the removal and clear it - while the identity stays,
    // pinning the dead row.
    cloud.remove_device(&first.id);
    let (status, out) = tokio::task::spawn_blocking({
        let (data, cloud) = (data.clone(), cloud.clone());
        move || run_binary(&data, &cloud, &["unenroll"])
    })
    .await
    .unwrap();
    assert_eq!(status, 0, "{out}");

    let code = cloud.enrollment_code("owner@example.test");
    let (status, out) = tokio::task::spawn_blocking({
        let (data, cloud, code) = (data.clone(), cloud.clone(), code);
        move || run_binary(&data, &cloud, &["enroll", &code])
    })
    .await
    .unwrap();
    assert_eq!(
        status, 0,
        "the machine is enrollable again after its removal: {out}"
    );
    let second = cloud
        .devices()
        .into_iter()
        .find(|d| d.name == "build-box" && !d.revoked)
        .expect("re-enrolled as a live device");
    assert_ne!(second.id, first.id, "it joins as a new device");
    assert_eq!(
        (second.kind.as_str(), second.created_via),
        ("machine", "enrollment")
    );
    assert_eq!(
        disk_identity(&data),
        second.id,
        "the identity on disk followed the new device"
    );
}

#[tokio::test]
async fn a_desktop_mints_an_install_command_for_a_machine() {
    let cloud = FakeCloud::start().await;
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-3"))).await;
    let refused = call(&daemon, "POST", "/cloud/enrollments", None).await;
    assert_eq!(refused.status, 401, "signed out: {}", refused.raw);
    let (status, _, _) = browser_sign_in(&daemon).await;
    assert_eq!(status, 200);
    let minted = call(&daemon, "POST", "/cloud/enrollments", None).await;
    assert_eq!(minted.status, 201, "{}", minted.raw);
    let command = minted.body["install_command"].as_str().unwrap();
    let code = minted.body["code"].as_str().unwrap();
    assert!(command.starts_with("curl -fsSL https://rma.moreweb.space/install.sh |"));
    assert!(command.ends_with(&format!("sh -s -- {code}")), "{command}");
    assert!(
        command.contains(&format!("OPENREMOTE_CLOUD_API={}", cloud.api())),
        "a non-default backend rides along: {command}"
    );
}

/// The device credential outlives the account's sign-in: this computer stays
/// online, Teams is refused, and the console is told so until a new sign-in.
#[tokio::test]
async fn an_ended_account_sign_in_is_told_while_the_computer_stays_online() {
    let cloud = FakeCloud::start().await;
    cloud.set_short_tokens(true);
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-ended"))).await;
    assert_eq!(browser_sign_in(&daemon).await.0, 200);
    let view = || async { call(&daemon, "GET", "/cloud", None).await.body };
    common::cloud::until("the relay is online", || async {
        (view().await["state"] == "online").then_some(())
    })
    .await;
    assert_eq!(view().await["account_sign_in_ended"], false);

    cloud.set_auth_down(true);
    assert_eq!(call(&daemon, "GET", "/cloud/teams", None).await.status, 502);
    assert_eq!(
        view().await["account_sign_in_ended"],
        false,
        "a server that is down says nothing about the sign-in"
    );
    cloud.set_auth_down(false);

    cloud.end_sign_ins();
    let refused = call(&daemon, "GET", "/cloud/teams", None).await;
    assert_eq!(refused.status, 401, "{}", refused.raw);
    assert_eq!(refused.body["code"], "signed_out");
    let ended = view().await;
    assert_eq!(ended["state"], "online");
    assert_eq!(ended["account_sign_in_ended"], true);

    assert_eq!(browser_sign_in(&daemon).await.0, 200);
    assert_eq!(view().await["account_sign_in_ended"], false);
}

/// An installed app and a development build use the same data folder. Each
/// refresh token works once, so a daemon that sent the one it read at its own
/// start would end the sign-in for both.
#[tokio::test]
async fn two_apps_on_one_data_folder_keep_one_account_sign_in() {
    let cloud = FakeCloud::start().await;
    cloud.set_short_tokens(true);
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-shared"))).await;
    assert_eq!(browser_sign_in(&daemon).await.0, 200);
    let open = || Cloud::open(config(&cloud, "desk-shared"), daemon.data_dir());
    let (installed, development) = (open(), open());
    for _ in 0..3 {
        installed.account_token().await.expect("the installed app");
        development
            .account_token()
            .await
            .expect("the development build");
    }
    let (one, other) = tokio::join!(installed.account_token(), development.account_token());
    one.expect("the installed app, at the same moment");
    other.expect("the development build, at the same moment");

    // Signing out in one of them ends it in the others, and none of them
    // writes the old sign-in back.
    call(&daemon, "POST", "/cloud/signout", None).await;
    assert!(matches!(
        installed.account_token().await,
        Err(CloudError::SignedOut)
    ));
    assert_eq!(installed.view()["account_sign_in_ended"], true);
    assert!(!open().can_manage_account());
}

#[tokio::test]
async fn the_console_can_detect_reauthentication_while_already_online() {
    let cloud = FakeCloud::start().await;
    let daemon = start_cloud_daemon(&[], Some(config(&cloud, "desk-reauth"))).await;
    assert_eq!(browser_sign_in(&daemon).await.0, 200);
    let online = common::cloud::until("the relay is online before reauthenticating", || async {
        let view = call(&daemon, "GET", "/cloud", None).await.body;
        (view["state"] == "online").then_some(view)
    })
    .await;
    let revision = online["sign_in_revision"].as_u64().unwrap();
    assert_eq!(revision, 1);

    let cancelled = call(&daemon, "POST", "/cloud/signin", None).await;
    assert_eq!(cancelled.body["sign_in_revision"], revision);
    let waiting = call(&daemon, "GET", "/cloud", None).await;
    assert_eq!(waiting.body["state"], "online");
    assert_eq!(waiting.body["sign_in_revision"], revision);
    assert_eq!(waiting.body["sign_in_pending"], true);
    let cancelled = call(&daemon, "POST", "/cloud/signin/cancel", None).await;
    assert_eq!(cancelled.body["sign_in_revision"], revision);
    assert_eq!(cancelled.body["sign_in_pending"], false);

    // Declined in the browser, which is all the page can learn it from.
    let started = call(&daemon, "POST", "/cloud/signin", None).await;
    let authorize = reqwest::Url::parse(started.body["authorize_url"].as_str().unwrap()).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1;
    let path = format!("/cloud/callback?error=access_denied&state={state}");
    let declined = call(&daemon, "GET", &path, None).await;
    assert_eq!(declined.status, 200);
    let after = call(&daemon, "GET", "/cloud", None).await;
    assert_eq!(after.body["sign_in_pending"], false);

    let started = call(&daemon, "POST", "/cloud/signin", None).await;
    assert_eq!(started.body["sign_in_revision"], revision);
    let url = started.body["authorize_url"].as_str().unwrap();
    let (status, html, _) = finish_browser_sign_in(&daemon, url).await;
    assert_eq!(status, 200, "{html}");
    let renewed = call(&daemon, "GET", "/cloud", None).await;
    assert_eq!(renewed.body["device"]["id"], online["device"]["id"]);
    assert_eq!(renewed.body["sign_in_revision"], revision + 1);
    assert_eq!(renewed.body["sign_in_pending"], false);
    assert_eq!(
        call(&daemon, "POST", "/cloud/enrollments", None)
            .await
            .status,
        201
    );
}

/// An install code past its expiry is refused the way the real backend
/// refuses a stale one: the redeem answers invalid_code, the machine
/// exits with the enroll error, and no half-joined device is left behind.
/// A fresh code still enrolls the same machine right after.
#[tokio::test]
async fn an_expired_install_code_is_refused_and_a_fresh_one_still_enrolls() {
    use std::time::Duration;

    let cloud = FakeCloud::start().await;
    // The knob the real backend always has on: codes die after a bound.
    cloud.set_enrollment_expiry(Some(Duration::from_millis(300)));
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let stale = cloud.enrollment_code("owner@example.test");
    // Outlived its lifetime unspent: dead anyway.
    tokio::time::sleep(Duration::from_millis(400)).await;

    let (status, out) = {
        let (data, cloud, stale) = (data.clone(), cloud.clone(), stale);
        tokio::task::spawn_blocking(move || run_binary(&data, &cloud, &["enroll", &stale]))
            .await
            .unwrap()
    };
    assert_eq!(status, 1, "the expired code is refused: {out}");
    assert!(
        out.contains("couldn't join"),
        "the machine sees the enroll error, not a crash: {out}"
    );
    assert!(cloud.devices().is_empty(), "nothing was half-joined");

    // The same machine, a fresh code: the refusal cost nothing.
    cloud.set_enrollment_expiry(None);
    let fresh = cloud.enrollment_code("owner@example.test");
    let (status, out) = {
        let (data, cloud, fresh) = (data.clone(), cloud.clone(), fresh);
        tokio::task::spawn_blocking(move || run_binary(&data, &cloud, &["enroll", &fresh]))
            .await
            .unwrap()
    };
    assert_eq!(status, 0, "a fresh code still enrolls: {out}");
    assert_eq!(cloud.devices().len(), 1, "the machine joined once");
}
