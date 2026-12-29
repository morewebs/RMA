//! Moving a chat to another machine, over the relay between two daemons: the
//! project, its unsaved changes and the history arrive, the chat goes on
//! there, and the one here can only be read until its owner says otherwise.

mod common;

use std::path::Path;

use common::cloud::{device, make_machine, sees, until};
use common::{TestDaemon, call, until_status, workspace};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=test@example.com", "-c", "user.name=Test"])
        .args(args)
        .output()
        .expect("git runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

async fn prompt(daemon: &TestDaemon, id: &str, text: &str) -> common::Reply {
    let body = json!({"request_id": rid(), "text": text});
    call(
        daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(body),
    )
    .await
}

/// Starts a stopped chat's App again, as the console does before it sends.
async fn wake(daemon: &TestDaemon, id: &str) {
    let resume = format!("/sessions/{id}/resume");
    let woken = call(daemon, "POST", &resume, Some(json!({"request_id": rid()}))).await;
    assert_eq!(woken.status, 200, "{}", woken.raw);
    until_status(daemon, id, &["idle"]).await;
}

/// Sends a message and waits for the turn it started to end.
async fn answered(daemon: &TestDaemon, id: &str, text: &str) {
    let at = format!("/sessions/{id}");
    let before = call(daemon, "GET", &at, None).await.body["next_turn"].as_u64();
    let sent = prompt(daemon, id, text).await;
    assert_eq!(sent.status, 200, "{}", sent.raw);
    until("the reply", || async {
        let chat = call(daemon, "GET", &at, None).await.body;
        (chat["status"] == "idle" && chat["next_turn"].as_u64() > before).then_some(())
    })
    .await;
}

/// The end of a move, however it ends.
async fn moved(daemon: &TestDaemon, at: &str) -> Value {
    until("the move to end", || async {
        let said = call(daemon, "GET", at, None).await.body;
        let ended = said["move"]["step"] == "done" || said["move"]["step"] == "failed";
        ended.then(|| said["move"].clone())
    })
    .await
}

#[tokio::test]
async fn a_chat_moves_with_its_project_and_goes_on_there() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    until("the desk sees the other one", || {
        sees(&desk, &machine_id, "online", json!(true))
    })
    .await;

    // The project here, and a clone of it on the machine that is a commit behind.
    let here = workspace(None);
    let here = here.path();
    git(here, &["init", "-q", "-b", "main"]);
    git(here, &["config", "core.autocrlf", "false"]);
    std::fs::write(here.join(".gitignore"), "fixture-*\n.env\n").unwrap();
    std::fs::write(here.join("tax.txt"), "7%\n").unwrap();
    commit(here, "first");
    let other = workspace(None);
    let there = other.path().join("shop");
    let (from, into) = (here.to_str().unwrap(), there.to_str().unwrap());
    let quiet = ["clone", "-q", "-c", "core.autocrlf=false", from, into];
    git(other.path(), &quiet);
    std::fs::write(here.join("later.txt"), "later\n").unwrap();
    commit(here, "second");
    std::fs::write(here.join("tax.txt"), "9%\n").unwrap();
    std::fs::write(here.join("new.txt"), "new\n").unwrap();
    std::fs::write(here.join(".env"), "KEY=1\n").unwrap();
    let project = json!({"request_id": rid(), "folders": [there]});
    let project = call(&machine, "POST", "/projects", Some(project)).await;
    assert_eq!(project.status, 201, "{}", project.raw);

    let made = json!({"request_id": rid(), "harness": "claude", "workspace": here});
    let made = call(&desk, "POST", "/sessions", Some(made)).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    let id = made.body["id"].as_str().unwrap().to_string();
    answered(&desk, &id, "fix the tax").await;

    let at = format!("/sessions/{id}/move");
    let look = format!("{at}/look");
    let to = Some(json!({"machine": machine_id}));

    // Nobody drives a computer that is no machine, so it takes no chat either.
    let refused = call(&desk, "POST", &look, to.clone()).await;
    assert_eq!(refused.status, 403, "{}", refused.raw);
    assert_eq!(refused.body["code"], "refused");
    make_machine(&desk, &machine, &machine_id).await;

    let seen = call(&desk, "POST", &look, to.clone()).await;
    assert_eq!(seen.status, 200, "{}", seen.raw);
    assert_eq!(seen.body["lands"]["how"], "worktree", "{}", seen.raw);
    assert_eq!(seen.body["commits"], 1, "{}", seen.raw);
    assert_eq!(seen.body["load"]["changed"], 1, "{}", seen.raw);
    assert_eq!(seen.body["load"]["new"], 1, "{}", seen.raw);
    let stays = seen.body["load"]["stays"].as_array().unwrap();
    assert!(stays.contains(&json!(".env")), "{}", seen.raw);

    let started = call(&desk, "POST", &at, to.clone()).await;
    assert_eq!(started.status, 202, "{}", started.raw);
    let done = moved(&desk, &at).await;
    assert_eq!(done["step"], "done", "{done}");
    let new = done["chat"].as_str().unwrap().to_string();
    let folder = Path::new(done["folder"].as_str().unwrap()).to_path_buf();

    // The files are there, unsaved as they were, and the ignored ones are not.
    assert_ne!(folder, there);
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(
        (read("tax.txt"), read("new.txt")),
        ("9%\n".into(), "new\n".into())
    );
    assert!(folder.join("later.txt").exists());
    assert!(!folder.join(".env").exists());
    assert_eq!(git(&folder, &["log", "-1", "--format=%s"]), "second");
    assert!(git(&folder, &["status", "--porcelain"]).contains("new.txt"));
    assert_eq!(git(&there, &["log", "-1", "--format=%s"]), "first");
    assert_eq!(git(&there, &["status", "--porcelain"]), "");

    // So is what was said, and the chat goes on there.
    let events = format!("/sessions/{new}/events?limit=500");
    let chat = call(&machine, "GET", &format!("/sessions/{new}"), None).await;
    assert_eq!(chat.body["status"], "stopped", "{}", chat.raw);
    let said = common::sse_collect(&machine, &events, 3).await;
    assert!(format!("{said:?}").contains("fix the tax"), "{said:?}");
    wake(&machine, &new).await;
    answered(&machine, &new, "and now the rest").await;

    // The one here is to read, until its owner wants it back.
    let chat = call(&desk, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        chat.body["moved_to"],
        json!({"device": machine_id, "chat": new}),
        "{}",
        chat.raw
    );
    let refused = prompt(&desk, &id, "hello?").await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    assert!(here.join("new.txt").exists());
    // Calling off is not a way back: it came too late.
    let late = call(&desk, "DELETE", &at, None).await;
    assert_eq!(late.status, 409, "{}", late.raw);
    assert_eq!(late.body["code"], "arrived");
    let back = call(&desk, "POST", &format!("{at}/stay"), Some(json!({}))).await;
    assert_eq!(back.status, 200, "{}", back.raw);
    assert!(back.body["moved_to"].is_null(), "{}", back.raw);
    wake(&desk, &id).await;
    let sent = prompt(&desk, &id, "go on").await;
    assert_eq!(sent.status, 200, "{}", sent.raw);

    // Back to the desk, which is no machine: only when its own user asks.
    let at = format!("/devices/{machine_id}/sessions/{new}/move");
    let to = Some(json!({"machine": desk_id}));
    let expect = |what: &str| {
        let body = json!({"from": machine_id, "chat": new, "for": what});
        call(&desk, "POST", "/moves/expect", Some(body))
    };
    let refused = call(&desk, "POST", &format!("{at}/look"), to.clone()).await;
    assert_eq!(refused.status, 403, "{}", refused.raw);
    let expected = expect("look").await;
    assert_eq!(expected.status, 204, "{}", expected.raw);
    let seen = call(&desk, "POST", &format!("{at}/look"), to.clone()).await;
    assert_eq!(seen.status, 200, "{}", seen.raw);
    // To look is not to come.
    let started = call(&desk, "POST", &at, to.clone()).await;
    assert_eq!(started.status, 202, "{}", started.raw);
    let refused = moved(&desk, &at).await;
    assert_eq!(refused["code"], "refused", "{refused}");
    let expected = expect("move").await;
    assert_eq!(expected.status, 204, "{}", expected.raw);
    let started = call(&desk, "POST", &at, to.clone()).await;
    assert_eq!(started.status, 202, "{}", started.raw);
    let done = moved(&desk, &at).await;
    assert_eq!(done["step"], "done", "{done}");
    let home = format!("/sessions/{}", done["chat"].as_str().unwrap());
    let home = call(&desk, "GET", &home, None).await;
    assert_eq!(home.status, 200, "{}", home.raw);
    // It came once. The next one is asked for again.
    let refused = call(&desk, "POST", &format!("{at}/look"), to).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    let not_a_row = format!("/devices/{machine_id}/moves/expect");
    let refused = json!({"from": desk_id, "chat": id, "for": "move"});
    let refused = call(&desk, "POST", &not_a_row, Some(refused)).await;
    assert_eq!(refused.status, 403, "{}", refused.raw);
    assert_eq!(refused.body["error"], "not available to your other devices");
}
