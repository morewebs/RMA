//! Managed Codex logins and chat starts use the same machine-local account.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::{TestDaemon, call, fixture_agent, spawn_daemon_process, until_status};
use serde_json::{Value, json};

const ACCOUNTS: &str = "/harnesses/codex/accounts";
const MACHINE_SIGN_IN: &str = "/harnesses/codex/signin";
const BROWSER_URL: &str = "https://auth.openai.com/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=fixture";

/// While this file is in the workspace, Codex cannot print its help.
const HELP_FAILS: &str = "codex-help-fails";

/// A folder in the workspace whose Codex the system will not start.
const REFUSED: &str = "refused";

fn codex_methods(harnesses: &Value) -> &Value {
    &harnesses
        .as_array()
        .unwrap()
        .iter()
        .find(|harness| harness["id"] == "codex")
        .unwrap()["sign_in_methods"]
}

async fn request(daemon: &TestDaemon, method: &str, path: &str, body: Option<Value>) -> Value {
    let reply = call(daemon, method, path, body).await;
    assert!(
        (200..300).contains(&reply.status),
        "{method} {path}: {}",
        reply.raw
    );
    reply.body
}

/// The credentials the provider writes for the person called `label`.
fn login_of(label: &str) -> Value {
    let claims = json!({
        "https://api.openai.com/auth": {
            "chatgpt_user_id": format!("fixture-{label}"),
            "chatgpt_account_id": "workspace-1"
        }
    });
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
    json!({
        "auth_mode": "chatgpt",
        "tokens": {
            "id_token": format!("eyJhbGciOiJSUzI1NiJ9.{payload}.c2ln"),
            "access_token": "fixture-access",
            "refresh_token": "fixture-refresh"
        }
    })
}

async fn add_account(daemon: &TestDaemon, root: &Path, label: &str, browser: bool) -> String {
    let created = request(
        daemon,
        "POST",
        ACCOUNTS,
        Some(json!({ "request_id": format!("create-{label}"), "label": label })),
    )
    .await;
    let id = created["result"]["id"].as_str().unwrap().to_owned();
    let sign_in = format!("{ACCOUNTS}/{id}/signin");
    let mut body = json!({ "request_id": format!("login-{label}") });
    let (method, prompt) = if browser {
        body["method"] = json!("browser_oauth");
        ("browser_oauth", json!([BROWSER_URL]))
    } else {
        (
            "device_code",
            json!(["https://auth.openai.com/codex/device", "FIXT-URE8"]),
        )
    };
    let started = request(daemon, "POST", &sign_in, Some(body)).await;
    assert_eq!(started["method"], method);
    let run = started["run_id"].as_str().unwrap();
    let poll = format!("{sign_in}/{run}");
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = request(daemon, "GET", &poll, None).await;
            if view["lines"].as_array().unwrap().len() == prompt.as_array().unwrap().len() {
                assert_eq!(view["lines"], prompt);
                break;
            }
            assert!(view["done"].is_null(), "{view}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        // The fixture's login exits once its provider wrote private credentials.
        let stage = root.join("sign-ins").join(&id).join(run);
        openremote_core::fsx::write_private(
            &stage.join("auth.json"),
            &serde_json::to_vec(&login_of(label)).unwrap(),
        )
        .unwrap();
        loop {
            let view = request(daemon, "GET", &poll, None).await;
            if !view["done"].is_null() {
                assert_eq!(view["done"]["ok"], true, "{view}");
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("fixture sign-in settles");
    id
}

async fn start_fixture_daemon(workspace: &Path) -> (TestDaemon, PathBuf) {
    let bin = workspace.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let codex = bin.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::copy(fixture_agent(), &codex).unwrap();
    // A Codex found before the working one, for the test that puts one there.
    let first = Some(workspace.join(REFUSED)).filter(|dir| dir.is_dir());
    let path = std::env::join_paths(
        first
            .into_iter()
            .chain([bin])
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let default_home = workspace.join("default");
    std::fs::create_dir(&default_home).unwrap();
    let default_env = default_home.to_str().unwrap().to_string();
    let env = [
        ("PATH", path.into_string().unwrap()),
        ("FIXTURE_CODEX_DEVICE_AUTH", "1".into()),
        (
            "FIXTURE_CODEX_HELP_FAILS",
            workspace.join(HELP_FAILS).to_str().unwrap().into(),
        ),
        ("CODEX_HOME", default_env.clone()),
        ("CODEX_SQLITE_HOME", default_env),
        ("OPENAI_API_KEY", "fixture-default-key".into()),
        // Another App to switch from, never this computer's own.
        (
            "OPENREMOTE_CLAUDE_PATH",
            fixture_agent().to_str().unwrap().into(),
        ),
    ];
    (spawn_daemon_process(&env).await, default_home)
}

#[tokio::test]
async fn chatgpt_plan_requires_named_local_consent_and_cancel_removes_the_link() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let body = json!({"request_id": "wrong-plan", "method": "chatgpt_plan"});
    assert_eq!(
        call(&daemon, "POST", MACHINE_SIGN_IN, Some(body))
            .await
            .status,
        400
    );
    let created = request(
        &daemon,
        "POST",
        ACCOUNTS,
        Some(json!({"request_id": "create-plan", "label": "My plan"})),
    )
    .await;
    let account = created["result"]["id"].as_str().unwrap();
    let route = format!("{ACCOUNTS}/{account}/signin");
    let started = request(
        &daemon,
        "POST",
        &route,
        Some(json!({"request_id": "local-plan", "method": "chatgpt_plan"})),
    )
    .await;
    assert_eq!(started["method"], "chatgpt_plan");
    let authorize = reqwest::Url::parse(started["lines"][0].as_str().unwrap()).unwrap();
    assert_eq!(authorize.host_str(), Some("auth.openai.com"));
    assert_eq!(authorize.path(), "/api/accounts/authorize");
    assert!(
        authorize
            .query_pairs()
            .any(|(key, value)| key == "code_challenge_method" && value == "S256")
    );
    assert!(
        !authorize
            .query_pairs()
            .any(|(key, _)| key == "id_token_hint")
    );
    let run = started["run_id"].as_str().unwrap();
    let poll = format!("{route}/{run}");
    request(&daemon, "POST", &format!("{poll}/stop"), Some(json!({}))).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = request(&daemon, "GET", &poll, None).await;
            if view["running"] == false {
                assert_eq!(view["done"]["ok"], false);
                assert_eq!(view["lines"], json!([]));
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let accounts = request(&daemon, "GET", ACCOUNTS, None).await;
    assert_eq!(accounts["accounts"][0]["auth_kind"], "chatgpt_plan");
    assert_eq!(accounts["accounts"][0]["status"], "disconnected");
    let models = format!("{ACCOUNTS}/{account}/models");
    assert_eq!(call(&daemon, "GET", &models, None).await.status, 409);
    assert!(!default_home.join("auth.json").exists());
}

/// The Codex row, once `ready` says it is the one waited for.
async fn codex_row(daemon: &TestDaemon, ready: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let caps = request(daemon, "GET", "/capabilities", None).await;
            let rows = caps["harnesses"].as_array().unwrap();
            let row = rows.iter().find(|row| row["id"] == "codex").unwrap();
            if ready(row) {
                return row.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the Codex row settles")
}

/// A Codex that gives no answer is not an old Codex: every sign-in stays on
/// offer, the one that never starts Codex works, and it is asked again.
#[tokio::test]
async fn a_silent_codex_keeps_its_sign_ins_and_is_asked_again() {
    let workspace = tempfile::tempdir().unwrap();
    let silent = workspace.path().join(HELP_FAILS);
    std::fs::write(&silent, b"").unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let row = codex_row(&daemon, |row| row["app_accounts"]["check"] == "unanswered").await;
    assert_eq!(row["app_accounts"]["supported"], true, "{row}");
    assert!(row["app_accounts"]["reason"].is_null(), "{row}");
    assert_eq!(
        row["sign_in_methods"],
        json!(["device_code", "browser_oauth", "chatgpt_plan"])
    );

    let create = json!({"request_id": "silent-plan", "label": "My plan"});
    let created = request(&daemon, "POST", ACCOUNTS, Some(create)).await;
    let account = created["result"]["id"].as_str().unwrap();
    let route = format!("{ACCOUNTS}/{account}/signin");
    let start = json!({"request_id": "silent-sign-in", "method": "chatgpt_plan"});
    let started = request(&daemon, "POST", &route, Some(start)).await;
    assert_eq!(started["method"], "chatgpt_plan");
    let run = started["run_id"].as_str().unwrap();
    let stop = format!("{route}/{run}/stop");
    request(&daemon, "POST", &stop, Some(json!({}))).await;

    // Nobody asks for it: RMA does so by itself.
    std::fs::remove_file(&silent).unwrap();
    let row = codex_row(&daemon, |row| row["app_accounts"]["check"].is_null()).await;
    assert_eq!(row["app_accounts"]["supported"], true, "{row}");
    assert_eq!(row["app_accounts_supported"], true, "{row}");
}

/// Windows can let a user read the ChatGPT app's Codex and deny running it.
/// RMA then goes on to the next one instead of staying with it.
#[tokio::test]
async fn a_codex_the_system_will_not_start_gives_way_to_the_next() {
    let workspace = tempfile::tempdir().unwrap();
    let refused = workspace.path().join(REFUSED);
    std::fs::create_dir(&refused).unwrap();
    let codex = refused.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::copy(fixture_agent(), &codex).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    #[cfg(windows)]
    {
        // Everyone, by the number that has no language.
        let denied = std::process::Command::new("icacls")
            .arg(&codex)
            .args(["/deny", "*S-1-1-0:(X)"])
            .output()
            .unwrap();
        assert!(denied.status.success(), "{denied:?}");
    }
    let started = std::process::Command::new(&codex).arg("--version").output();
    assert_eq!(
        started.unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert!(std::fs::File::open(&codex).is_ok(), "it can still be read");

    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let row = codex_row(&daemon, |row| row["app_accounts_supported"] == true).await;
    let used = Path::new(row["path"].as_str().unwrap());
    assert_eq!(used.parent(), Some(workspace.path().join("bin").as_path()));
    assert_eq!(row["available"], true, "{row}");
    assert!(row["app_accounts"]["check"].is_null(), "{row}");
    assert_eq!(
        row["sign_in_methods"],
        json!(["device_code", "browser_oauth", "chatgpt_plan"])
    );
}

/// Only a Codex that is here can be chosen, and only for Codex.
#[tokio::test]
async fn the_codex_to_use_can_be_chosen_and_is_kept() {
    const CODEX: &str = "/harnesses/codex/preferences";
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    codex_row(&daemon, |row| row["app_accounts_supported"] == true).await;
    for (path, body) in [
        (CODEX, json!({})),
        ("/harnesses/claude/preferences", json!({ "codex": "cli" })),
        // Codex has no guesses at the next message to turn on.
        (CODEX, json!({ "prompt_suggestions": true })),
    ] {
        let reply = call(&daemon, "PATCH", path, Some(body)).await;
        assert_eq!(reply.status, 400, "{path}: {}", reply.raw);
    }
    let unknown = call(&daemon, "PATCH", CODEX, Some(json!({ "codex": "other" }))).await;
    assert_eq!(unknown.status, 422, "{}", unknown.raw);

    let kept = request(&daemon, "PATCH", CODEX, Some(json!({ "codex": "cli" }))).await;
    assert_eq!(kept, json!({ "codex": "cli" }));
    // The switch is over when the answer comes: Codex was asked by then.
    let row = codex_row(&daemon, |_| true).await;
    assert_eq!(row["available"], true, "{row}");
    assert_eq!(row["app_accounts_supported"], true, "{row}");
    assert!(row["version"].is_string(), "{row}");
}

#[tokio::test]
async fn machine_browser_signin_discovery_receipt_poll_and_scoped_stop() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let expected = json!(["device_code", "browser_oauth", "chatgpt_plan"]);
    // Codex is asked what it can sign in with once the daemon is up.
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let caps = request(&daemon, "GET", "/capabilities", None).await;
            if codex_methods(&caps["harnesses"]) == &expected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("Codex offers its sign-in methods");
    let machines = request(&daemon, "GET", "/machines", None).await;
    let machine = machines
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["machine"]["this_machine"] == true)
        .unwrap();
    assert_eq!(codex_methods(&machine["harnesses"]), &expected);

    let started = request(
        &daemon,
        "POST",
        MACHINE_SIGN_IN,
        Some(json!({
            "request_id": "machine-login", "method": "browser_oauth"
        })),
    )
    .await;
    assert_eq!(started["result"]["run_id"], "machine-login");
    assert_eq!(started["result"]["method"], "browser_oauth");
    assert_eq!(started["result"]["lines"], json!([]));

    let stop = format!("{MACHINE_SIGN_IN}/stop");
    request(
        &daemon,
        "POST",
        &stop,
        Some(json!({
            "request_id": "wrong-stop", "run_id": "different-login"
        })),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = request(&daemon, "GET", MACHINE_SIGN_IN, None).await;
            assert_eq!(view["running"], true);
            assert_eq!(view["run_id"], "machine-login");
            if view["lines"] == json!([BROWSER_URL]) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        request(
            &daemon,
            "POST",
            &stop,
            Some(json!({
                "request_id": "correct-stop", "run_id": "machine-login"
            })),
        )
        .await;
        loop {
            let view = request(&daemon, "GET", MACHINE_SIGN_IN, None).await;
            if view["running"] == false {
                assert_eq!(view["done"]["ok"], false);
                assert_eq!(view["lines"], json!([]));
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("fixture login remains active until the corresponding stop");
    assert!(!default_home.join("auth.json").exists());
}

#[tokio::test]
async fn two_codex_accounts_keep_distinct_homes_on_start_and_resume() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let personal = add_account(&daemon, &root, "Personal", false).await;
    let work = add_account(&daemon, &root, "Work", true).await;

    let accounts = request(&daemon, "GET", ACCOUNTS, None).await;
    assert_eq!(
        accounts,
        json!({ "accounts": [
            {"id": personal, "label": "Personal", "status": "ready", "identity_known": true},
            {"id": work, "label": "Work", "status": "ready", "identity_known": true}
        ], "actions": ["delete", "reorder"] })
    );

    let mut sessions = Vec::new();
    for account in [&personal, &work] {
        let reply = request(
            &daemon,
            "POST",
            "/sessions/with-app-account",
            Some(json!({
                "request_id": format!("start-{account}"),
                "harness": "codex",
                "workspace": workspace.path(),
                "app_account_id": account,
            })),
        )
        .await;
        let id = reply["id"].as_str().unwrap().to_owned();
        let row = until_status(&daemon, &id, &["idle"]).await;
        assert_eq!(row["app_account_id"].as_str(), Some(account.as_str()));
        // Codex saves a conversation with its first message.
        request(
            &daemon,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({ "request_id": format!("say-{id}"), "text": "hello" })),
        )
        .await;
        until_status(&daemon, &id, &["idle"]).await;
        sessions.push((id, account));
    }
    for (id, account) in sessions.into_iter().rev() {
        for action in ["stop", "resume"] {
            let path = format!("/sessions/{id}/{action}");
            request(
                &daemon,
                "POST",
                &path,
                Some(json!({ "request_id": format!("{action}-{id}") })),
            )
            .await;
        }
        let home = root.join("homes").join(account);
        assert_eq!(
            profile_calls(home),
            ["thread/start", "thread/resume"],
            "the same account owns both process launches"
        );
    }
    assert!(!default_home.join("fixture-managed-calls").exists());
    assert!(!default_home.join("auth.json").exists());
}

#[tokio::test]
async fn deleting_an_account_stops_its_chat_and_keeps_it_readable() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let personal = add_account(&daemon, &root, "Personal", false).await;
    let work = add_account(&daemon, &root, "Work", false).await;
    let order = json!({ "request_id": "order", "accounts": [work, personal] });
    request(&daemon, "POST", &format!("{ACCOUNTS}/order"), Some(order)).await;
    let listed = request(&daemon, "GET", ACCOUNTS, None).await;
    assert_eq!(listed["accounts"][0]["label"], "Work");

    let started = request(
        &daemon,
        "POST",
        "/sessions/with-app-account",
        Some(json!({
            "request_id": "start",
            "harness": "codex",
            "workspace": workspace.path(),
            "app_account_id": work,
        })),
    )
    .await;
    let chat = started["id"].as_str().unwrap().to_owned();
    until_status(&daemon, &chat, &["idle"]).await;
    let say = json!({ "request_id": "say", "text": "hello" });
    let prompts = format!("/sessions/{chat}/prompts");
    request(&daemon, "POST", &prompts, Some(say)).await;
    until_status(&daemon, &chat, &["idle"]).await;

    let remove = format!("{ACCOUNTS}/{work}/remove");
    for _ in 0..2 {
        // The same request again answers the same, not "already deleted".
        let body = json!({ "request_id": "remove" });
        let gone = request(&daemon, "POST", &remove, Some(body)).await;
        assert_eq!(gone["result"]["status"], "deleted");
    }
    let listed = request(&daemon, "GET", ACCOUNTS, None).await;
    assert_eq!(listed["accounts"].as_array().unwrap().len(), 1);
    until_status(&daemon, &chat, &["stopped"]).await;
    let home = root.join("homes").join(&work);
    assert!(home.join("fixture-managed-calls").exists());
    assert!(!home.join("auth.json").exists());
    let resume = json!({ "request_id": "resume" });
    let refused = call(
        &daemon,
        "POST",
        &format!("/sessions/{chat}/resume"),
        Some(resume),
    )
    .await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(
        refused.raw.contains("Its chats stay readable"),
        "{}",
        refused.raw
    );
    request(&daemon, "GET", &format!("/sessions/{chat}"), None).await;
}

#[tokio::test]
async fn disconnecting_an_account_stops_its_chat_and_says_why() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let work = add_account(&daemon, &root, "Work", false).await;
    let body = json!({
        "request_id": "start",
        "harness": "codex",
        "workspace": workspace.path(),
        "app_account_id": work,
    });
    let started = request(&daemon, "POST", "/sessions/with-app-account", Some(body)).await;
    let chat = started["id"].as_str().unwrap().to_owned();
    until_status(&daemon, &chat, &["idle"]).await;

    let account = format!("{ACCOUNTS}/{work}");
    for _ in 0..2 {
        let body = json!({ "request_id": "disconnect", "disconnect": true });
        let gone = request(&daemon, "PATCH", &account, Some(body)).await;
        assert_eq!(gone["result"]["status"], "disconnected", "{gone}");
    }
    until_status(&daemon, &chat, &["stopped"]).await;
    assert!(!root.join("homes").join(&work).join("auth.json").exists());
    let resume = json!({ "request_id": "resume" });
    let path = format!("/sessions/{chat}/resume");
    let refused = call(&daemon, "POST", &path, Some(resume)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(
        refused.raw.contains("Reconnect the Codex account"),
        "{}",
        refused.raw
    );
}

/// Starts a device sign-in on a saved account: its path, and the folder the
/// provider writes to.
async fn reconnect(daemon: &TestDaemon, root: &Path, id: &str) -> (String, PathBuf) {
    let sign_in = format!("{ACCOUNTS}/{id}/signin");
    let body = json!({ "request_id": format!("again-{id}") });
    let started = request(daemon, "POST", &sign_in, Some(body)).await;
    let run = started["run_id"].as_str().unwrap();
    let stage = root.join("sign-ins").join(id).join(run);
    (format!("{sign_in}/{run}"), stage)
}

async fn settled(daemon: &TestDaemon, poll: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = request(daemon, "GET", poll, None).await;
            if view["running"] == false {
                return view["done"].clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the sign-in settles")
}

async fn start_chat(daemon: &TestDaemon, workspace: &Path, account: &str, request: &str) -> u16 {
    let body = json!({
        "request_id": request,
        "harness": "codex",
        "workspace": workspace,
        "app_account_id": account,
    });
    call(daemon, "POST", "/sessions/with-app-account", Some(body))
        .await
        .status
}

/// Another person's login, or one given up halfway, never takes the place of
/// the login an account has.
#[tokio::test]
async fn a_reconnect_that_fails_leaves_the_account_as_it_was() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let id = add_account(&daemon, &root, "Work", false).await;
    let saved = root.join("homes").join(&id).join("auth.json");
    let before = std::fs::read(&saved).unwrap();

    let (poll, stage) = reconnect(&daemon, &root, &id).await;
    let other = serde_json::to_vec(&login_of("Other")).unwrap();
    openremote_core::fsx::write_private(&stage.join("auth.json"), &other).unwrap();
    let done = settled(&daemon, &poll).await;
    assert_eq!(done["ok"], false);
    let why = done["text"].as_str().unwrap();
    assert!(why.contains("original Codex account"), "{why}");
    assert_eq!(std::fs::read(&saved).unwrap(), before);
    assert!(!stage.exists());

    let sign_in = format!("{ACCOUNTS}/{id}/signin");
    let body = json!({ "request_id": "given-up" });
    let started = request(&daemon, "POST", &sign_in, Some(body)).await;
    let run = started["run_id"].as_str().unwrap();
    let poll = format!("{sign_in}/{run}");
    request(&daemon, "POST", &format!("{poll}/stop"), Some(json!({}))).await;
    assert_eq!(settled(&daemon, &poll).await["text"], "Sign-in cancelled.");
    assert_eq!(std::fs::read(&saved).unwrap(), before);
    assert!(!root.join("sign-ins").join(&id).join(run).exists());
    let status = start_chat(&daemon, workspace.path(), &id, "after").await;
    assert!((200..300).contains(&status), "{status}");
}

/// The daemon runs with an API key in its environment. An account whose own
/// login is gone must refuse, not run on that key.
#[tokio::test]
async fn an_account_without_its_login_refuses_instead_of_using_the_key_around_it() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let id = add_account(&daemon, &root, "Work", false).await;
    let home = root.join("homes").join(&id);
    std::fs::remove_file(home.join("auth.json")).unwrap();
    assert_eq!(
        start_chat(&daemon, workspace.path(), &id, "gone").await,
        409
    );
    assert!(!home.join("fixture-managed-calls").exists());
    assert!(!default_home.join("fixture-managed-calls").exists());
    let sessions = request(&daemon, "GET", "/sessions", None).await;
    assert!(sessions.as_array().unwrap().is_empty());
}

/// Consoles from before the other Apps had accounts read one field, and it
/// means Codex. Codex takes neither a key nor a pasted line.
#[tokio::test]
async fn codex_describes_its_accounts_and_older_consoles_still_find_them() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let id = add_account(&daemon, &root, "Work", false).await;
    // Codex is asked whether it can have accounts once the daemon is up.
    let caps = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let caps = request(&daemon, "GET", "/capabilities", None).await;
            let mut rows = caps["harnesses"].as_array().unwrap().iter();
            if rows.any(|row| row["app_accounts_supported"] == true) {
                return caps;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("Codex can have accounts");
    for row in caps["harnesses"].as_array().unwrap() {
        let codex = row["id"] == "codex";
        assert_eq!(row["app_accounts_supported"] == true, codex, "{row}");
        if codex {
            assert_eq!(row["app_accounts"]["supported"], true);
            assert_eq!(row["app_accounts"]["sign_in"], "codex");
            assert_eq!(row["app_accounts"]["models"], true);
        }
    }
    let listed = request(&daemon, "GET", &format!("{ACCOUNTS}/{id}/models"), None).await;
    assert_eq!(listed[0]["model"], "gpt-5.1-codex", "{listed}");
    let home = root.join("homes").join(&id);
    assert!(home.join("fixture-managed-calls").is_file(), "asked there");

    let key = json!({ "request_id": "key", "key": "made-up-key" });
    let path = format!("{ACCOUNTS}/{id}/key");
    let refused = call(&daemon, "PUT", &path, Some(key)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(!refused.raw.contains("made-up-key"));

    let (poll, _) = reconnect(&daemon, &root, &id).await;
    let line = json!({ "request_id": "line", "line": "made-up-code" });
    let refused = call(&daemon, "POST", &format!("{poll}/input"), Some(line)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(refused.raw.contains("not waiting for a code"));
    request(&daemon, "POST", &format!("{poll}/stop"), Some(json!({}))).await;
    settled(&daemon, &poll).await;
}

fn profile_calls(home: PathBuf) -> Vec<String> {
    std::fs::read_to_string(home.join("fixture-managed-calls"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// An idle chat in Claude Code that has had one reply.
async fn claude_chat(daemon: &TestDaemon, workspace: &Path, request_id: &str) -> String {
    let body = json!({ "request_id": request_id, "harness": "claude", "workspace": workspace });
    let created = request(daemon, "POST", "/sessions", Some(body)).await;
    let chat = created["id"].as_str().unwrap().to_owned();
    let say = json!({ "request_id": format!("say-{request_id}"), "text": "hello" });
    let prompts = format!("/sessions/{chat}/prompts");
    request(daemon, "POST", &prompts, Some(say)).await;
    let events = format!("/sessions/{chat}/events");
    common::until_count(daemon, &events, "turn.completed", 1).await;
    until_status(daemon, &chat, &["idle"]).await;
    chat
}

/// What the notes of a chat that switched Apps twice say, in order.
async fn switch_notes(daemon: &TestDaemon, chat: &str) -> String {
    let path = format!("/sessions/{chat}/events");
    let events = common::until_count(daemon, &path, "note.added", 2).await;
    events
        .iter()
        .filter(|(_, event)| common::kind(event) == "note.added")
        .map(|(_, event)| event["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The chosen account is the one the App starts in, the switch refuses an
/// account that cannot run before it changes anything, and going on without
/// one says so.
#[tokio::test]
async fn a_switch_keeps_the_chosen_account_and_starts_the_app_in_it() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let work = add_account(&daemon, &root, "Work", false).await;
    let empty = json!({ "request_id": "create-empty", "label": "Empty" });
    let empty = request(&daemon, "POST", ACCOUNTS, Some(empty)).await;
    let chat = claude_chat(&daemon, workspace.path(), "from-claude").await;
    let app = format!("/sessions/{chat}/app");
    let on_account = format!("{app}/with-app-account");
    let to = |name: &str, account: Value| {
        json!({
            "request_id": name, "expected_harness": "claude", "harness": "codex",
            "app_account_id": account,
        })
    };

    let unnamed = call(&daemon, "POST", &on_account, Some(to("none", Value::Null))).await;
    assert_eq!(unnamed.status, 400, "{}", unnamed.raw);
    for (name, account) in [
        ("signed-out", empty["result"]["id"].clone()),
        ("unknown", json!("8c533a58-03c9-4025-a823-0cf59702942a")),
    ] {
        let refused = call(&daemon, "POST", &on_account, Some(to(name, account))).await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
    }
    let before = request(&daemon, "GET", &format!("/sessions/{chat}"), None).await;
    assert_eq!(before["harness"], "claude");

    let body = Some(to("to-work", json!(work)));
    let switched = request(&daemon, "POST", &on_account, body).await;
    assert_eq!(switched["result"]["harness"], "codex");
    assert_eq!(switched["result"]["app_account_id"], json!(work));
    let resume = json!({ "request_id": "resume" });
    let path = format!("/sessions/{chat}/resume");
    request(&daemon, "POST", &path, Some(resume)).await;
    let row = until_status(&daemon, &chat, &["idle"]).await;
    assert_eq!(row["app_account_id"], json!(work));
    let home = root.join("homes").join(&work);
    assert_eq!(profile_calls(home), ["thread/start"]);

    let back = json!({
        "request_id": "back", "expected_harness": "codex", "harness": "claude",
    });
    let back = request(&daemon, "POST", &app, Some(back)).await;
    assert!(back["result"]["app_account_id"].is_null(), "{back}");
    let notes = switch_notes(&daemon, &chat).await;
    assert!(notes.contains("on the account ‘Work’"), "{notes}");
    assert!(notes.contains("on its own sign-in"), "{notes}");
}

/// The pick made for the next message goes through the same account checks.
#[tokio::test]
async fn the_next_app_takes_an_account_too() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, _) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let work = add_account(&daemon, &root, "Work", false).await;
    let chat = claude_chat(&daemon, workspace.path(), "next-from-claude").await;
    let route = format!("/sessions/{chat}/next-app/with-app-account");
    let body = json!({
        "request_id": "next-unknown", "harness": "codex",
        "app_account_id": "8c533a58-03c9-4025-a823-0cf59702942a",
    });
    let refused = call(&daemon, "POST", &route, Some(body)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    let body = json!({ "request_id": "next-work", "harness": "codex", "app_account_id": work });
    let picked = request(&daemon, "POST", &route, Some(body)).await;
    let next = &picked["result"]["next_app"];
    assert_eq!(next["app_account_id"], json!(work), "{picked}");
    // With no reply running the chat moves at once, and its App starts.
    let home = root.join("homes").join(&work);
    tokio::time::timeout(Duration::from_secs(30), async {
        while !home.join("fixture-managed-calls").exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the picked App starts in the account");
    let row = until_status(&daemon, &chat, &["idle"]).await;
    assert_eq!(row["harness"], "codex", "{row}");
    assert_eq!(row["app_account_id"], json!(work));
}

/// An automation runs on its account, keeps it when an older console edits
/// the rule, and fails with the reason once the account is gone.
#[tokio::test]
async fn an_automation_runs_on_its_account_or_says_why_not() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let work = add_account(&daemon, &root, "Work", false).await;
    let machines = request(&daemon, "GET", "/machines", None).await;
    let mut machines = machines.as_array().unwrap().iter();
    let here = machines
        .find(|entry| entry["machine"]["this_machine"] == true)
        .unwrap()["machine"]["id"]
        .clone();
    let rule = |name: &str| {
        json!({
            "request_id": name, "name": name, "harness": "codex",
            "trigger": { "kind": "schedule", "time": "09:00" },
            "workspace": workspace.path(), "machine": here, "task": "hello",
        })
    };
    let mut body = rule("unknown");
    body["app_account_id"] = json!("8c533a58-03c9-4025-a823-0cf59702942a");
    let refused = call(&daemon, "POST", "/automations", Some(body)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);

    let mut body = rule("first");
    body["app_account_id"] = json!(work);
    let saved = request(&daemon, "POST", "/automations", Some(body)).await;
    assert_eq!(saved["app_account_id"], json!(work));
    let id = saved["id"].as_str().unwrap().to_owned();
    let mut body = rule("renamed");
    body["id"] = json!(id);
    let saved = request(&daemon, "POST", "/automations", Some(body)).await;
    assert_eq!(saved["app_account_id"], json!(work), "left out keeps it");

    let run = format!("/automations/{id}/run");
    let ran = request(&daemon, "POST", &run, Some(json!({ "request_id": "run" }))).await;
    assert_eq!(ran["app_account_id"], json!(work));
    until_status(&daemon, ran["id"].as_str().unwrap(), &["idle"]).await;
    let home = root.join("homes").join(&work);
    assert_eq!(profile_calls(home.clone()), ["thread/start"]);

    let gone = json!({ "request_id": "remove" });
    let remove = format!("{ACCOUNTS}/{work}/remove");
    request(&daemon, "POST", &remove, Some(gone)).await;
    let again = Some(json!({ "request_id": "run-again" }));
    let failed = call(&daemon, "POST", &run, again).await;
    assert_eq!(failed.status, 409, "{}", failed.raw);
    let rules = request(&daemon, "GET", "/automations", None).await;
    let last = &rules[0]["runs"][0];
    assert_eq!(last["status"], "failed", "{rules}");
    let why = last["error"].as_str().unwrap();
    assert!(
        why.contains("Codex account this runs on was deleted"),
        "{why}"
    );
    assert_eq!(
        profile_calls(home),
        ["thread/start"],
        "nothing else started"
    );
    assert!(!default_home.join("fixture-managed-calls").exists());

    let mut body = rule("existing");
    body["id"] = json!(id);
    body["app_account_id"] = Value::Null;
    let saved = request(&daemon, "POST", "/automations", Some(body)).await;
    assert!(saved["app_account_id"].is_null(), "null clears it: {saved}");
}

/// A bot whose account was deleted fails with the reason and starts no chat
/// on another sign-in.
#[tokio::test]
async fn a_bot_with_a_deleted_account_says_so_instead_of_running() {
    let workspace = tempfile::tempdir().unwrap();
    let (daemon, default_home) = start_fixture_daemon(workspace.path()).await;
    let root = daemon.data_dir().join("app-accounts").join("codex");
    let work = add_account(&daemon, &root, "Work", false).await;
    let bot = |account: &str| {
        json!({
            "id": "ops-bot", "template_id": "pr-reviewer", "harness_id": "codex",
            "app_account_id": account,
        })
    };
    let unknown = Some(bot("8c533a58-03c9-4025-a823-0cf59702942a"));
    let refused = call(&daemon, "POST", "/bots", unknown).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    request(&daemon, "POST", "/bots", Some(bot(&work))).await;
    let saved = call(&daemon, "GET", "/bots/ops-bot", None).await;
    assert!(saved.raw.contains(&work), "{}", saved.raw);

    let routine = json!({
        "bot_id": "ops-bot", "name": "Look", "instruction": "Look around",
        "cron_5": "0 * * * *",
    });
    let routine = request(&daemon, "POST", "/routines", Some(routine)).await;
    let run = format!(
        "/routines/{}/run",
        routine["routine"]["id"].as_str().unwrap()
    );
    let gone = json!({ "request_id": "remove" });
    let remove = format!("{ACCOUNTS}/{work}/remove");
    request(&daemon, "POST", &remove, Some(gone)).await;
    let ran = request(&daemon, "POST", &run, Some(json!({}))).await;
    assert_eq!(ran["dispatched"], false, "{ran}");
    let why = ran["error"].as_str().unwrap();
    assert!(
        why.contains("Codex account this runs on was deleted"),
        "{why}"
    );
    assert!(!default_home.join("fixture-managed-calls").exists());
    let sessions = request(&daemon, "GET", "/sessions", None).await;
    assert!(sessions.as_array().unwrap().is_empty(), "{sessions}");

    // An account belongs to one App, so a bot that changes App lets go of it.
    let other = json!({ "harness_id": "claude" });
    let saved = call(&daemon, "PATCH", "/bots/ops-bot", Some(other)).await;
    assert!(saved.status < 300, "{}", saved.raw);
    let saved = call(&daemon, "GET", "/bots/ops-bot", None).await;
    assert!(!saved.raw.contains(&work), "{}", saved.raw);
}
