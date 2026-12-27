//! Chats on an added account: the App starts on that account alone, lists its
//! own models, and is chosen from another device too. Every login is made up.

mod common;

use std::sync::Arc;

use common::cloud::{config, device, make_machine, sees, until};
use common::{
    TestDaemon, accounts, call, fixture_agent, spawn_daemon_process, until_count, until_status,
    workspace,
};
use fake_cloud::FakeCloud;
use futures_util::future::BoxFuture;
use openremote_cloud::rpc::{Request, Response};
use openremote_cloud::{Cloud, CloudHost, PeerContext};
use openremote_core::{DeviceId, SessionId};
use serde_json::{Value, json};

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn say(daemon: &TestDaemon, chat: &str) {
    let path = format!("/sessions/{chat}/prompts");
    let body = json!({"request_id": rid(), "text": "hello"});
    let said = call(daemon, "POST", &path, Some(body)).await;
    assert_eq!(said.status, 200, "{}", said.raw);
    let events = format!("/sessions/{chat}/events");
    until_count(daemon, &events, "turn.completed", 1).await;
}

/// Claude Code says what each sign-in has left, so RMA opens no login.
#[tokio::test]
async fn each_claude_account_reports_its_own_limits() {
    let own = tempfile::tempdir().unwrap();
    let daemon = spawn_daemon_process(&[
        (
            "OPENREMOTE_CLAUDE_PATH",
            fixture_agent().to_str().unwrap().to_owned(),
        ),
        ("CLAUDE_CONFIG_DIR", own.path().to_str().unwrap().to_owned()),
    ])
    .await;
    until("Claude Code can have accounts", || async {
        let caps = call(&daemon, "GET", "/capabilities", None).await.body;
        let mut rows = caps["harnesses"].as_array()?.iter();
        let row = rows.find(|row| row["id"] == "claude")?["app_accounts"].clone();
        (row["supported"] == true && row["usage"] == true).then_some(())
    })
    .await;
    let (account, home) = accounts::signed_in(&daemon, "claude");
    std::fs::write(own.path().join("fixture-usage"), "90").unwrap();
    std::fs::write(home.join("fixture-usage"), "40").unwrap();
    let read = call(&daemon, "GET", "/app-usage", None).await;
    let rows = read.body["accounts"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == account.as_str());
    let row = row.unwrap_or_else(|| panic!("no row for the account: {}", read.raw));
    assert_eq!(row["label"], "Work");
    assert_eq!(row["plan"], "team");
    assert_eq!(row["windows"][0]["left"], 60, "{}", read.raw);
    if let Some(existing) = rows.iter().find(|row| row["id"].is_null()) {
        assert_eq!(existing["windows"][0]["left"], 10, "{}", read.raw);
    }
}

/// The machine has keys of its own, and an account never sees them.
#[tokio::test]
async fn a_chat_runs_on_its_account_and_lists_that_accounts_models() {
    let agent = fixture_agent().to_str().unwrap().to_owned();
    let own = tempfile::tempdir().unwrap();
    let own = own.path().to_str().unwrap().to_owned();
    let daemon = spawn_daemon_process(&[
        ("OPENREMOTE_GROK_PATH", agent.clone()),
        ("OPENREMOTE_PI_PATH", agent.clone()),
        ("OPENREMOTE_OPENCODE_PATH", agent),
        ("GROK_HOME", own.clone()),
        ("PI_CODING_AGENT_DIR", own),
        ("XAI_API_KEY", "made-up".into()),
        ("OPENAI_API_KEY", "made-up".into()),
        ("ANTHROPIC_API_KEY", "made-up".into()),
    ])
    .await;
    let folder = workspace(None);
    for (app, model) in [
        ("grok", "grok-account-model"),
        ("pi", "openai/pi-account-model"),
        ("opencode", "openai/opencode-account-model"),
    ] {
        // The Apps are looked for once the daemon is up.
        let row = until("the App can have accounts", || async {
            let caps = call(&daemon, "GET", "/capabilities", None).await.body;
            let mut rows = caps["harnesses"].as_array()?.iter();
            let row = rows.find(|row| row["id"] == app)?["app_accounts"].clone();
            (row["supported"] == true).then_some(row)
        })
        .await;
        assert_eq!(row["models"], true, "{app}: {row}");

        let (account, home) = accounts::signed_in(&daemon, app);
        let path = format!("/harnesses/{app}/accounts/{account}/models");
        let listed = call(&daemon, "GET", &path, None).await;
        assert_eq!(listed.status, 200, "{app}: {}", listed.raw);
        let names = listed.body.as_array().unwrap().iter();
        let names = names.map(|row| &row["model"]).collect::<Vec<_>>();
        assert_eq!(names, [model], "{app} lists the account's models only");

        let created = call(
            &daemon,
            "POST",
            "/sessions/with-app-account",
            Some(json!({
                "request_id": rid(), "harness": app, "app_account_id": account,
                "workspace": folder.path(),
            })),
        )
        .await;
        assert_eq!(created.status, 201, "{app}: {}", created.raw);
        let chat = created.body["id"].as_str().unwrap();
        say(&daemon, chat).await;
        if app == "opencode" {
            // Nobody picked one, and OpenCode was still told which.
            let row = call(&daemon, "GET", &format!("/sessions/{chat}"), None).await;
            assert_eq!(row.body["model"], model, "{}", row.raw);
        }

        // Its worker is on the account too, and picks from its models. One
        // on another App is on that App's existing sign-in.
        let other = if app == "grok" { "pi" } else { "grok" };
        for (harness, account) in [(app, Some(&account)), (other, None)] {
            let mut brief = json!({"harness": harness, "brief": "say hello"});
            if account.is_some() {
                brief["model"] = json!(model);
            }
            let path = format!("/sessions/{chat}/agents/call");
            let body = json!({"name": "agents_spawn", "arguments": brief});
            let started = call(&daemon, "POST", &path, Some(body)).await;
            assert_ne!(started.body["isError"], true, "{app}: {}", started.raw);
            let said = started.body["content"][0]["text"].as_str().unwrap();
            let said: Value = serde_json::from_str(said.lines().next().unwrap()).unwrap();
            let worker = said["agent"].as_str().unwrap();
            let events = format!("/sessions/{worker}/events");
            until_count(&daemon, &events, "turn.completed", 1).await;
            let row = call(&daemon, "GET", &format!("/sessions/{worker}"), None).await;
            let on = row.body["app_account_id"].as_str();
            assert_eq!(on, account.map(|id| id.as_str()), "{app}: {}", row.raw);
        }

        let runs = std::fs::read_to_string(home.join("fixture-account-runs")).unwrap();
        for run in runs.lines() {
            let run: Value = serde_json::from_str(run).unwrap();
            // The one key that Grok reads.
            let keys = run["keys"].as_array().unwrap();
            let own = |key: &Value| app != "grok" || key == "XAI_API_KEY";
            assert!(!keys.iter().any(own), "{app} got a key: {run}");
            let served = run["argv"][0] == "serve";
            if served {
                let config = run["config"].as_str().expect("OpenCode's settings");
                let config: Value = serde_json::from_str(config).unwrap();
                assert_eq!(config["enabled_providers"], json!(["openai"]));
                let address = &config["provider"]["openai"]["options"]["baseURL"];
                assert_eq!(address, "https://api.openai.com/v1");
            }
            assert!(app != "opencode" || served || run["argv"][0] == "auth");
        }
    }

    let unknown = format!("/harnesses/pi/accounts/{}/models", rid());
    let refused = call(&daemon, "GET", &unknown, None).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
}

/// Muse signs in over its protocol: on Meta's page, or with a pasted key. The
/// machine has a key and a setup of its own, and no account runs on either.
#[tokio::test]
async fn a_muse_account_signs_in_on_the_page_or_with_a_key() {
    let own = tempfile::tempdir().unwrap();
    let grant = own.path().join("grant");
    let daemon = spawn_daemon_process(&[
        (
            "OPENREMOTE_MUSE_PATH",
            fixture_agent().to_str().unwrap().to_owned(),
        ),
        ("XDG_CONFIG_HOME", own.path().to_str().unwrap().to_owned()),
        ("FIXTURE_MUSE_GRANT", grant.to_str().unwrap().to_owned()),
        ("META_API_KEY", "machine-key".into()),
    ])
    .await;
    until("Muse Code can have accounts", || async {
        let caps = call(&daemon, "GET", "/capabilities", None).await.body;
        let mut rows = caps["harnesses"].as_array()?.iter();
        let row = rows.find(|row| row["id"] == "muse")?["app_accounts"].clone();
        (row["supported"] == true && row["sign_in"] == "paste").then_some(())
    })
    .await;
    let daemon = &daemon;
    let add = |label: &'static str| async move {
        let body = json!({"request_id": rid(), "label": label});
        let made = call(daemon, "POST", "/harnesses/muse/accounts", Some(body)).await;
        let id = made.body["result"]["id"].as_str().expect("an account");
        format!("/harnesses/muse/accounts/{id}")
    };
    // Answers the run's path, once it shows the page.
    let start = |account: String| async move {
        let path = format!("{account}/signin");
        let begun = call(daemon, "POST", &path, Some(json!({"request_id": rid()}))).await;
        assert_eq!(begun.status, 200, "{}", begun.raw);
        let run = format!("{path}/{}", begun.body["run_id"].as_str().unwrap());
        until("Meta's page", || async {
            let view = call(daemon, "GET", &run, None).await;
            let shown = view.raw.contains("https://auth.meta.ai/device")
                && view.raw.contains("one-time code: MUSE-1234");
            (shown && view.body["takes_key"] == true).then_some(())
        })
        .await;
        run
    };
    let ended = |run: String| async move {
        until("the sign-in ends", || async {
            let view = call(daemon, "GET", &run, None).await;
            view.body["done"].is_object().then_some(view)
        })
        .await
    };
    let paste = |run: String, line: &'static str| async move {
        let body = json!({"request_id": rid(), "line": line});
        call(daemon, "POST", &format!("{run}/input"), Some(body)).await
    };

    let work = add("Work").await;
    let run = start(work.clone()).await;
    std::fs::write(&grant, "someone@example.test").unwrap();
    let done = ended(run).await;
    assert_eq!(done.body["done"]["ok"], true, "{}", done.raw);
    assert!(!done.raw.contains("someone@"), "{}", done.raw);
    std::fs::write(&grant, "").unwrap();

    let models = call(daemon, "GET", &format!("{work}/models"), None).await;
    assert!(models.raw.contains("muse-account-model"), "{}", models.raw);
    let id = work.rsplit('/').next().unwrap();
    let limits = call(daemon, "GET", "/app-usage", None).await;
    let rows = limits.body["accounts"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == id);
    let row = row.unwrap_or_else(|| panic!("no row for the account: {}", limits.raw));
    assert_eq!(row["windows"][0]["left"], 58, "{}", limits.raw);

    let folder = workspace(None);
    let body = json!({
        "request_id": rid(), "harness": "muse", "app_account_id": id,
        "workspace": folder.path(),
    });
    let created = call(daemon, "POST", "/sessions/with-app-account", Some(body)).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    say(daemon, created.body["id"].as_str().unwrap()).await;
    let home = daemon.data_dir().join("app-accounts/muse/homes").join(id);
    let runs = std::fs::read_to_string(home.join("fixture-account-runs")).unwrap();
    assert!(
        !runs.contains("META_API_KEY"),
        "an account got a key: {runs}"
    );

    // A login that Meta ends takes the account off, so that the chat can
    // offer to reconnect it.
    let folder = workspace(Some("signed-out"));
    let body = json!({
        "request_id": rid(), "harness": "muse", "app_account_id": id,
        "workspace": folder.path(),
    });
    let created = call(daemon, "POST", "/sessions/with-app-account", Some(body)).await;
    let chat = format!("/sessions/{}", created.body["id"].as_str().unwrap());
    let body = json!({"request_id": rid(), "text": "hello"});
    call(daemon, "POST", &format!("{chat}/prompts"), Some(body)).await;
    until("the account needs a sign-in and its chat stops", || async {
        let list = call(daemon, "GET", "/harnesses/muse/accounts", None).await;
        let stopped = call(daemon, "GET", &chat, None).await.body["status"] == "stopped";
        (stopped && !list.raw.contains("\"ready\"")).then_some(())
    })
    .await;
    assert!(!home.join("muse/auth.json").exists());

    let other = add("Key").await;
    let run = start(other.clone()).await;
    let code = paste(run.clone(), "MUSE-1234").await;
    assert_eq!(code.status, 409, "{}", code.raw);
    let fed = paste(run.clone(), "refused-key").await;
    let done = ended(run).await;
    assert_eq!(done.body["done"]["ok"], false, "{}", done.raw);
    assert!(!(fed.raw + &done.raw).contains("refused-key"));
    let run = start(other).await;
    let fed = paste(run.clone(), "account-key").await;
    let done = ended(run).await;
    assert_eq!(done.body["done"]["ok"], true, "{}", done.raw);
    assert!(!(fed.raw + &done.raw).contains("account-key"));
    assert!(
        !own.path().join("muse/auth.json").exists(),
        "the person's own sign-in is untouched"
    );
}

const UPDATE: &str = "Update RMA on that machine to use an App account.";

#[tokio::test]
async fn an_account_on_another_machine_is_chosen_from_the_desk() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    make_machine(&desk, &machine, &machine_id).await;
    until("the desk sees the machine online", || {
        sees(&desk, &machine_id, "online", json!(true))
    })
    .await;
    let (account, _) = accounts::signed_in(&machine, "pi");
    let folder = workspace(None);
    // What the machine says about an account it does not have arrives as it is.
    let refused = |reply: common::Reply| {
        assert_eq!(reply.status, 409, "{}", reply.raw);
        assert!(!reply.raw.contains(UPDATE), "{}", reply.raw);
        assert!(reply.raw.contains("account"), "{}", reply.raw);
    };

    let start = |account: &str| {
        json!({
            "request_id": rid(), "harness": "pi", "app_account_id": account,
            "device_id": machine_id, "workspace": folder.path(),
        })
    };
    // The account's own models are read from here, but not those of a ChatGPT
    // plan, which is the machine's alone.
    let models = |app: &str, account: &str| {
        format!("/devices/{machine_id}/harnesses/{app}/accounts/{account}/models")
    };
    let listed = call(&desk, "GET", &models("pi", &account), None).await;
    assert_eq!(listed.status, 200, "{}", listed.raw);
    let listed = listed.body.as_array().unwrap();
    assert_eq!(listed[0]["model"], "openai/pi-account-model");
    let plan = rid();
    let plans = machine.data_dir().join("app-accounts/codex/chatgpt-plan");
    std::fs::create_dir_all(&plans).unwrap();
    std::fs::write(plans.join(format!("{plan}.session")), "{}").unwrap();
    let hidden = call(&desk, "GET", &models("codex", &plan), None).await;
    assert_eq!(hidden.status, 404, "{}", hidden.raw);

    let new_chat = "/sessions/with-app-account";
    refused(call(&desk, "POST", new_chat, Some(start(&rid()))).await);
    let created = call(&desk, "POST", new_chat, Some(start(&account))).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    assert_eq!(created.body["executor"], machine_id.as_str());
    let path = format!("/sessions/{}", created.body["id"].as_str().unwrap());
    let there = call(&machine, "GET", &path, None).await.body;
    assert_eq!(there["app_account_id"], account.as_str(), "{there}");

    // A chat that is under way there changes its App from here, now or with
    // the next message.
    for next in [false, true] {
        let body = json!({
            "request_id": rid(), "harness": "claude", "device_id": machine_id,
            "workspace": folder.path(),
        });
        let created = call(&desk, "POST", "/sessions", Some(body)).await;
        assert_eq!(created.status, 201, "{}", created.raw);
        let chat = created.body["id"].as_str().unwrap();
        say(&desk, chat).await;
        until_status(&machine, chat, &["idle"]).await;
        let route = if next { "next-app" } else { "app" };
        let route = format!("/sessions/{chat}/{route}");
        let to = |account: &str| {
            json!({
                "request_id": rid(), "expected_harness": "claude", "harness": "pi",
                "app_account_id": account,
            })
        };
        refused(call(&desk, "POST", &route, Some(to(&rid()))).await);
        let moved = call(&desk, "POST", &route, Some(to(&account))).await;
        assert_eq!(moved.status, 200, "{route}: {}", moved.raw);
        let row = until("the chat runs on the account", || async {
            let path = format!("/sessions/{chat}");
            let row = call(&machine, "GET", &path, None).await.body;
            (row["harness"] == "pi").then_some(row)
        })
        .await;
        assert_eq!(row["app_account_id"], account.as_str(), "{row}");
    }
}

/// A machine from before there were App accounts: it has no such routes, and
/// takes the one for new chats for a chat's own address.
struct Older;

impl CloudHost for Older {
    fn dispatch(&self, _: PeerContext, request: Request) -> BoxFuture<'static, Response> {
        let answer = if request.path == "/sessions/with-app-account" {
            let error = "not available to your other devices";
            Response::json(403, &json!({ "error": error }))
        } else if request.path.ends_with("/with-app-account") {
            Response {
                status: 404,
                content_type: None,
                body: Vec::new(),
            }
        } else {
            Response::json(500, &json!({ "error": "not asked in this test" }))
        };
        Box::pin(std::future::ready(answer))
    }
    fn note(&self, _: PeerContext, _: Value) {}
    fn linked(&self, _: DeviceId) {}
    fn online(&self, _: DeviceId) {}
    fn revoked(&self) {}
}

#[tokio::test]
async fn an_older_machine_is_to_be_updated_before_it_takes_an_account() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    let dir = tempfile::tempdir().unwrap();
    let older = Cloud::open(config(&cloud, "older"), dir.path());
    older
        .enroll(&cloud.enrollment_code("user@example.test"))
        .await
        .expect("the older machine joins");
    older.start(Arc::new(Older));
    let runner = older.device_id().expect("its id");
    let id = runner.to_string();
    let kind = format!("/cloud/devices/{id}/kind");
    until("the desk sees it online as a machine", || async {
        let machine = json!({"kind": "machine"});
        call(&desk, "POST", &kind, Some(machine)).await;
        sees(&desk, &id, "kind", json!("machine")).await?;
        sees(&desk, &id, "online", json!(true)).await
    })
    .await;

    let folder = workspace(None);
    let account = rid();
    let body = json!({
        "request_id": rid(), "harness": "pi", "app_account_id": account,
        "device_id": id, "workspace": folder.path(),
    });
    let refused = call(&desk, "POST", "/sessions/with-app-account", Some(body)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert_eq!(refused.body["error"], UPDATE);

    // The desk's copy of a chat that runs there.
    let own = json!({
        "request_id": rid(), "harness": "claude", "workspace": folder.path(),
    });
    let own = call(&desk, "POST", "/sessions", Some(own)).await;
    let own = SessionId::parse(own.body["id"].as_str().unwrap()).unwrap();
    let chat = rid();
    {
        let mut store = desk.app().store.lock().unwrap();
        let (lines, _) = store.raw_range(&own, 0, 1 << 20).unwrap();
        let opened = lines[0].replace(&own.to_string(), &chat);
        let events = vec![serde_json::from_str(&opened).unwrap()];
        let chat = SessionId::parse(&chat).unwrap();
        store.append_replicated(chat, runner, events).unwrap();
    }
    for route in ["app", "next-app"] {
        let route = format!("/sessions/{chat}/{route}");
        let body = json!({
            "request_id": rid(), "expected_harness": "claude", "harness": "pi",
            "app_account_id": account,
        });
        let refused = call(&desk, "POST", &route, Some(body)).await;
        assert_eq!(refused.status, 409, "{route}: {}", refused.raw);
        assert_eq!(refused.body["error"], UPDATE);
    }
}
