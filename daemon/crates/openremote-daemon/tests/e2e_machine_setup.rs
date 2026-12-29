//! Adding machines over a real SSH server and moving them to signed releases:
//! the installers, the service that keeps RMA running, and the launcher that
//! goes back when a release does not start.
//!
//! It installs RMA on the computer it runs on, so it only runs where
//! `scripts/machines-e2e.sh` has prepared one (.github/workflows/machines.yml).
//! That script writes the SSH config with the hosts below, and a folder of
//! releases: 9.0.1, 9.0.2, a 9.0.3 that starts and ends again, and a 9.0.4
//! whose signature is of another release.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use common::cloud::{device, sees, until};
use common::{TestDaemon, call};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

/// The host this user signs in to.
const BOX: &str = "box";
#[cfg(target_os = "linux")]
const ROOT: &str = "root-box";
/// A user that may not administer the computer.
const PLAIN: &str = "plain-box";
const WRONG_KEY: &str = "wrong-key";
const MOVED: &str = "moved";
const NOWHERE: &str = "nowhere";

struct Site {
    /// `v<release>/<asset>` for each release.
    releases: PathBuf,
    installers: PathBuf,
    latest: Mutex<&'static str>,
}

fn file(path: &Path) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => ([(header::CONTENT_TYPE, "text/plain")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// What GitHub and rma.sh serve, at the address in `OPENREMOTE_INSTALLERS`.
async fn serve(site: Arc<Site>, at: &str) {
    let latest = |State(site): State<Arc<Site>>| async move {
        let tag = *site.latest.lock().unwrap();
        Redirect::temporary(&format!("/releases/tag/{tag}"))
    };
    let of_latest = |State(site): State<Arc<Site>>, AxumPath(name): AxumPath<String>| async move {
        let tag = *site.latest.lock().unwrap();
        file(&site.releases.join(tag).join(name))
    };
    let of_release = |State(site): State<Arc<Site>>,
                      AxumPath((tag, name)): AxumPath<(String, String)>| async move {
        file(&site.releases.join(tag).join(name))
    };
    let installer = |State(site): State<Arc<Site>>, AxumPath(name): AxumPath<String>| async move {
        file(&site.installers.join(name))
    };
    let router = Router::new()
        .route("/releases/latest", get(latest))
        .route("/releases/tag/{tag}", get(|| async { "a release" }))
        .route("/releases/latest/download/{name}", get(of_latest))
        .route("/releases/download/{tag}/{name}", get(of_release))
        .route("/{name}", get(installer))
        .with_state(site);
    let listener = tokio::net::TcpListener::bind(at).await.expect("bind");
    tokio::spawn(async move { axum::serve(listener, router).await });
}

struct Console {
    daemon: TestDaemon,
}

impl Console {
    async fn run_of(&self, host: &str) -> Value {
        let runs = call(&self.daemon, "GET", "/machine-setup", None).await.body;
        let runs = runs["runs"].as_array().cloned().unwrap_or_default();
        runs.into_iter()
            .find(|run| run["host"] == host)
            .unwrap_or(Value::Null)
    }

    async fn add(&self, hosts: &[&str]) {
        let body = json!({ "hosts": hosts, "apps": [] });
        let begun = call(&self.daemon, "POST", "/machine-setup/runs", Some(body)).await;
        assert_eq!(begun.status, 200, "{}", begun.raw);
    }

    /// Waits for `host` to be asked about, ready or failed.
    async fn settled(&self, host: &str) -> Value {
        let begun = Instant::now();
        loop {
            let run = self.run_of(host).await;
            if ["confirm_host", "ready", "failed"].contains(&run["state"].as_str().unwrap_or("")) {
                return run;
            }
            assert!(
                begun.elapsed() < Duration::from_secs(300),
                "{host} did not get anywhere: {run}"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Says yes to the key of `host`, if it is new here, and waits for the end.
    async fn trusted(&self, host: &str) -> Value {
        let run = self.settled(host).await;
        if run["state"] != "confirm_host" {
            return run;
        }
        let fingerprint = run["fingerprint"].as_str().unwrap_or_default().to_string();
        let known = std::env::var("RMA_E2E_FINGERPRINTS").expect("the fingerprints");
        assert!(
            known.contains(&fingerprint),
            "{fingerprint} is not of {known}"
        );
        let path = format!("/machine-setup/runs/{}/trust", run["id"].as_str().unwrap());
        let wrong = Some(json!({ "fingerprint": "SHA256:another" }));
        assert_eq!(call(&self.daemon, "POST", &path, wrong).await.status, 409);
        let right = Some(json!({ "fingerprint": fingerprint }));
        let said = call(&self.daemon, "POST", &path, right).await;
        assert_eq!(said.status, 200, "{}", said.raw);
        self.settled(host).await
    }

    async fn ready(&self, host: &str) -> String {
        let run = self.trusted(host).await;
        assert_eq!(run["state"], "ready", "{host}: {run}");
        run["device_id"].as_str().expect("its device").to_string()
    }

    async fn asks(&self, machine: &str, method: &str, path: &str, body: Option<Value>) -> Value {
        let path = format!("/devices/{machine}{path}");
        let said = call(&self.daemon, method, &path, body).await;
        assert!((200..300).contains(&said.status), "{path}: {}", said.raw);
        said.body
    }

    /// The machine's status, once `is` says yes to it. It may be away meanwhile.
    async fn status(&self, machine: &str, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let path = format!("/devices/{machine}/machine/status");
        let begun = Instant::now();
        loop {
            let said = call(&self.daemon, "GET", &path, None).await;
            if said.status == 200 && is(&said.body) {
                return said.body;
            }
            assert!(
                begun.elapsed() < Duration::from_secs(180),
                "timed out waiting for {what}: {}",
                said.raw
            );
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn update(&self, machine: &str, version: &str) {
        let body = Some(json!({ "version": version }));
        self.asks(machine, "POST", "/machine/update", body).await;
    }
}

/// What somebody types in a terminal of their own.
fn over_ssh(host: &str, command: &str) -> String {
    let ssh = if cfg!(windows) {
        "C:/Windows/System32/OpenSSH/ssh.exe"
    } else {
        "ssh"
    };
    let out = std::process::Command::new(ssh)
        .args(["-o", "BatchMode=yes", host, command])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run ssh");
    // Both, so a check that finds other words than it wants shows why.
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said).into_owned();
    assert!(out.status.success(), "{command}: {said}");
    said
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "installs RMA on this computer: scripts/machines-e2e.sh runs it"]
async fn machines_join_over_ssh_and_move_to_signed_releases() {
    let from = std::env::var("OPENREMOTE_INSTALLERS").expect("run by scripts/machines-e2e.sh");
    let site = Arc::new(Site {
        releases: std::env::var_os("RMA_E2E_RELEASES")
            .expect("releases")
            .into(),
        installers: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../install"),
        latest: Mutex::new("v9.0.1"),
    });
    serve(Arc::clone(&site), from.trim_start_matches("http://")).await;

    let cloud = FakeCloud::start().await;
    let (daemon, me) = device(&cloud, "desk").await;
    until("the desk is online", || {
        sees(&daemon, &me, "online", json!(true))
    })
    .await;
    let desk = Console { daemon };

    // The hosts, after the press that asks for them.
    let found = call(&desk.daemon, "POST", "/machine-setup/hosts", None).await;
    let names: Vec<_> = found.body["hosts"].as_array().unwrap().iter().collect();
    for host in [BOX, PLAIN, WRONG_KEY] {
        assert!(names.iter().any(|it| it["name"] == host), "{}", found.raw);
    }

    // Each host goes its own way, and one that fails stops no other.
    desk.add(&[BOX, WRONG_KEY, MOVED, NOWHERE]).await;
    let machine = desk.ready(BOX).await;
    for (host, problem) in [
        (WRONG_KEY, "refused"),
        (MOVED, "key_changed"),
        (NOWHERE, "unreachable"),
    ] {
        let run = desk.trusted(host).await;
        assert_eq!(run["state"], "failed", "{host}: {run}");
        assert_eq!(run["problem"], problem, "{host}: {run}");
    }

    // The SSH connection has ended, and the machine works on without it.
    *site.latest.lock().unwrap() = "v9.0.2";
    let status = desk
        .status(&machine, "the newest release", |s| s["latest"] == "9.0.2")
        .await;
    assert_eq!(status["release"], "9.0.1", "{status}");
    assert_eq!(status["updates"], "here", "{status}");
    if !cfg!(target_os = "macos") {
        assert_eq!(status["keeps"], "always", "{status}");
    }

    // An update from here, without SSH.
    desk.update(&machine, "9.0.2").await;
    let status = desk
        .status(&machine, "9.0.2", |s| s["release"] == "9.0.2")
        .await;
    assert_eq!(status["update"], Value::Null, "{status}");

    // A release that does not start costs nobody their machine.
    desk.update(&machine, "9.0.3").await;
    let status = desk
        .status(&machine, "the way back from 9.0.3", |s| {
            s["update"]["state"] == "failed"
        })
        .await;
    assert_eq!(status["release"], "9.0.2", "{status}");
    assert_eq!(status["update"]["version"], "9.0.3", "{status}");
    assert_eq!(status["update"]["back_on"], "9.0.2", "{status}");
    assert_eq!(status["update"]["reason"], "start", "{status}");

    // One that is not what its signature says never runs.
    desk.update(&machine, "9.0.4").await;
    let status = desk
        .status(&machine, "9.0.4 to be refused", |s| {
            s["update"]["version"] == "9.0.4" && s["update"]["state"] == "failed"
        })
        .await;
    assert_eq!(status["release"], "9.0.2", "{status}");
    assert_eq!(status["update"]["reason"], "check", "{status}");

    let before = status["started_at_ms"].as_i64().unwrap();
    desk.asks(&machine, "POST", "/machine/restart", None).await;
    desk.status(&machine, "the restart", |s| {
        s["started_at_ms"].as_i64().is_some_and(|at| at > before)
    })
    .await;
    let log = desk.asks(&machine, "GET", "/machine/log", None).await;
    let log = log["text"].as_str().unwrap_or_default().to_string();
    assert!(log.contains("9.0.3 did not come online"), "{log}");

    // Added again, it is the same machine, and what it runs stays.
    desk.add(&[BOX]).await;
    assert_eq!(desk.ready(BOX).await, machine);
    let status = desk.status(&machine, "it to be back", |_| true).await;
    assert_eq!(status["release"], "9.0.2", "{status}");

    others(&desk, &machine).await;

    // Taken off, it leaves nothing that runs, and leaves the account.
    let gone = if cfg!(windows) {
        over_ssh(
            BOX,
            &format!(
                "powershell -NoProfile -Command \"$env:RMA_UNINSTALL='purge'; irm {from}/install.ps1 | iex\""
            ),
        )
    } else {
        over_ssh(
            BOX,
            &format!("curl -fsSL {from}/install.sh | sh -s -- --uninstall --purge"),
        )
    };
    assert!(gone.contains("RMA is removed"), "{gone}");
    let left = cloud.devices();
    let left = left.iter().find(|it| it.id == machine);
    assert!(left.is_none_or(|it| it.revoked), "it is still a machine");
}

/// Root, which gets a user of its own, and a user without a way to become it.
#[cfg(target_os = "linux")]
async fn others(desk: &Console, first: &str) {
    desk.add(&[ROOT, PLAIN]).await;
    let machine = desk.ready(ROOT).await;
    assert_ne!(machine, first);
    let status = desk.status(&machine, "root's machine", |_| true).await;
    assert_eq!(status["release"], "9.0.2", "{status}");
    let running = over_ssh(ROOT, "ps -eo user:20,args");
    let kept: Vec<_> = running
        .lines()
        .filter(|line| line.contains("openremote-daemon") && line.contains(" keep"))
        .collect();
    assert!(
        kept.iter()
            .any(|line| line.starts_with("rma ") && line.contains("/home/rma/")),
        "{running}"
    );
    assert!(
        !kept.iter().any(|line| line.starts_with("root ")),
        "{running}"
    );

    // Whether a user may linger without an administrator is up to the system.
    // It is said, and never half done.
    let run = desk.trusted(PLAIN).await;
    if run["state"] == "failed" {
        assert_eq!(run["problem"], "sudo", "{run}");
        let detail = run["detail"].as_str().unwrap_or_default();
        assert!(detail.contains("loginctl enable-linger"), "{run}");
    } else {
        let machine = run["device_id"].as_str().unwrap().to_string();
        let status = desk.status(&machine, "the user's machine", |_| true).await;
        assert_eq!(status["keeps"], "always", "{status}");
    }
}

/// On a server only an administrator may have something start with it.
#[cfg(windows)]
async fn others(desk: &Console, _first: &str) {
    desk.add(&[PLAIN]).await;
    let run = desk.trusted(PLAIN).await;
    assert_eq!(run["state"], "failed", "{run}");
    assert_eq!(run["problem"], "sudo", "{run}");
}

#[cfg(target_os = "macos")]
async fn others(_desk: &Console, _first: &str) {}
