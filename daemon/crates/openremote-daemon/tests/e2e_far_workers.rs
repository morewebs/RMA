//! A worker on another of the user's machines, over the relay between two
//! daemons: the user is asked once, the worker starts from the lead's commit
//! in a worktree there, and its work comes back as a branch.

mod common;

use std::path::{Path, PathBuf};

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

fn project(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.join(".gitignore"), "fixture-*\n").unwrap();
    std::fs::write(dir.join("tax.txt"), "7%\n").unwrap();
    // Two projects made in the same second would have the same first commit,
    // and so be the same project.
    std::fs::write(dir.join("where.txt"), dir.to_str().unwrap()).unwrap();
    commit(dir, "first");
}

/// One team tool, as the chat's MCP server calls it: (is it an error, text).
async fn tool(daemon: &TestDaemon, chat: &str, name: &str, arguments: Value) -> (bool, String) {
    let at = format!("/sessions/{chat}/agents/call");
    let body = json!({"name": name, "arguments": arguments});
    let reply = call(daemon, "POST", &at, Some(body)).await;
    assert_eq!(reply.status, 200, "raw: {}", reply.raw);
    let text = reply.body["content"][0]["text"].as_str();
    (
        reply.body["isError"].as_bool().unwrap_or(false),
        text.unwrap_or_default().to_string(),
    )
}

async fn session(daemon: &TestDaemon, id: &str) -> Value {
    call(daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body
}

async fn lead_in(daemon: &TestDaemon, folder: &Path) -> String {
    let made = json!({"request_id": rid(), "harness": "claude", "workspace": folder});
    let made = call(daemon, "POST", "/sessions", Some(made)).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    let id = made.body["id"].as_str().unwrap().to_string();
    until_status(daemon, &id, &["idle"]).await;
    id
}

/// The user's answer to the question whether a machine may be used.
async fn answer(daemon: &TestDaemon, lead: &str, choice: &str) -> Value {
    let asked = until("the question", || async {
        let at = format!("/sessions/{lead}/decisions");
        let all = call(daemon, "GET", &at, None).await.body;
        let asked = all.as_array()?.iter().find(|d| d["state"] == "pending")?;
        Some(asked.clone())
    })
    .await;
    let at = format!("/decisions/{}/answer", asked["id"].as_str().unwrap());
    let body = json!({"request_id": rid(), "choice": choice});
    let answered = call(daemon, "POST", &at, Some(body)).await;
    assert_eq!(answered.status, 200, "{}", answered.raw);
    asked
}

fn first_line(text: &str) -> Value {
    serde_json::from_str(text.lines().next().unwrap_or("")).unwrap_or_else(|_| panic!("{text}"))
}

/// The nth report a lead got, once it has.
async fn report(daemon: &TestDaemon, lead: &str, nth: usize) -> String {
    let at = format!("/sessions/{lead}/events");
    let mut need = 1;
    loop {
        // Waits for one event more than last time, and gives up by itself.
        let events = common::sse_collect(daemon, &at, need).await;
        let mut reports = events
            .iter()
            .filter(|(_, e)| e["message"]["origin"]["report"] == true);
        if let Some((_, e)) = reports.nth(nth) {
            return e["message"]["text"].as_str().unwrap().to_string();
        }
        need = events.len() + 1;
    }
}

#[tokio::test]
async fn a_worker_on_another_machine_brings_its_work_back() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    until("the desk sees the other one", || {
        sees(&desk, &machine_id, "online", json!(true))
    })
    .await;
    let here = workspace(None);
    let here = here.path();
    project(here);
    let other = workspace(None);
    let there = other.path().join("shop");
    let (from, into) = (here.to_str().unwrap(), there.to_str().unwrap());
    let quiet = ["clone", "-q", "-c", "core.autocrlf=false", from, into];
    git(other.path(), &quiet);
    // The clone is a commit behind, and one change is in no commit.
    std::fs::write(here.join("later.txt"), "later\n").unwrap();
    commit(here, "second");
    std::fs::write(here.join("tax.txt"), "9%\n").unwrap();
    let known = json!({"request_id": rid(), "folders": [there]});
    let known = call(&machine, "POST", "/projects", Some(known)).await;
    assert_eq!(known.status, 201, "{}", known.raw);
    let lead = lead_in(&desk, here).await;

    let start = |title: &str| json!({"harness": "codex", "brief": "fix the tax", "title": title, "machine": "box"});
    // A computer that is no machine takes no workers.
    let (error, text) = tool(&desk, &lead, "agents_spawn", start("Early")).await;
    assert!(error, "{text}");
    make_machine(&desk, &machine, &machine_id).await;
    until("the desk knows it is one", || {
        sees(&desk, &machine_id, "kind", json!("machine"))
    })
    .await;
    let query = json!({"action": "machines"});
    let (error, text) = tool(&desk, &lead, "agents_query", query).await;
    assert!(
        !error && text.contains("box") && text.contains("is asked"),
        "{text}"
    );

    // What cannot work is said before anybody is asked.
    let mut shared = start("Shared");
    shared["workspace"] = json!("inherit");
    let (error, text) = tool(&desk, &lead, "agents_spawn", shared).await;
    assert!(error && text.contains("cannot share"), "{text}");
    let mut unknown = start("Unknown");
    unknown["harness"] = json!("nope");
    let (error, text) = tool(&desk, &lead, "agents_spawn", unknown).await;
    assert!(error && text.contains("on box"), "{text}");

    // The user is asked, and the worker starts from the lead's commit.
    let (started, asked) = tokio::join!(
        tool(&desk, &lead, "agents_spawn", start("Tax")),
        answer(&desk, &lead, "allow")
    );
    let title = asked["harness_request"]["title"].as_str().unwrap();
    assert!(title.contains("box"), "{asked}");
    let (error, text) = started;
    assert!(!error, "{text}");
    let said = first_line(&text);
    assert_eq!(said["machine"], "box", "{text}");
    assert!(
        said["note"].as_str().unwrap().contains("1 uncommitted"),
        "{text}"
    );
    let worker = said["agent"].as_str().unwrap().to_string();
    let branch = said["branch"].as_str().unwrap().to_string();
    let chat = session(&machine, &worker).await;
    assert_eq!(chat["parent"]["chat"], lead.as_str(), "{chat}");
    assert_eq!(chat["parent"]["device"], desk_id.as_str(), "{chat}");
    // It is told its permission, and does not take what its machine has set.
    assert_eq!(chat["permission_mode"], "manual", "{chat}");
    let folder = PathBuf::from(chat["workspace"].as_str().unwrap());
    assert!(!folder.starts_with(&there), "{chat}");
    assert_eq!(git(&folder, &["log", "-1", "--format=%s"]), "second");
    let tax = std::fs::read_to_string(folder.join("tax.txt")).unwrap();
    assert_eq!(tax, "7%\n");
    assert_eq!(git(&there, &["log", "-1", "--format=%s"]), "first");

    // It changed nothing yet, so its report names no branch.
    let told = report(&desk, &lead, 0).await;
    assert!(
        told.contains("\"Tax\"") && told.contains("finished its turn"),
        "{told}"
    );
    assert!(!told.contains("Its work"), "{told}");
    let mine = ["branch", "--list", branch.as_str()];
    assert_eq!(git(here, &mine), "");

    // What it commits and what it leaves both come back.
    until_status(&machine, &worker, &["idle"]).await;
    std::fs::write(folder.join("tax.txt"), "19%\n").unwrap();
    commit(&folder, "raise the tax");
    std::fs::write(folder.join("note.txt"), "note\n").unwrap();
    let more = json!({"agent": worker, "text": "go on"});
    let (error, text) = tool(&desk, &lead, "agents_message", more).await;
    assert!(!error, "{text}");
    let told = report(&desk, &lead, 1).await;
    assert!(told.contains(&format!("on branch {branch}")), "{told}");
    assert!(told.contains("had not committed"), "{told}");
    let at = |what: &str| git(here, &["show", &format!("{branch}{what}")]);
    assert_eq!(
        (at(":tax.txt"), at(":note.txt")),
        ("19%".into(), "note".into())
    );
    let parent = format!("{branch}~1");
    let raised = git(here, &["log", "-1", "--format=%s", &parent]);
    assert_eq!(raised, "raise the tax");
    // The lead's own folder is as it was, and so is the worker's.
    assert_eq!(
        std::fs::read_to_string(here.join("tax.txt")).unwrap(),
        "9%\n"
    );
    assert!(git(&folder, &["status", "--porcelain"]).contains("note.txt"));
    let seen = json!({"action": "diff", "agent": worker});
    let (error, text) = tool(&desk, &lead, "agents_query", seen).await;
    assert!(!error && text.contains("19%"), "{text}");

    // Only the machine of its lead may act as that.
    let local = json!({"lead": lead, "title": "x", "compact": true, "act": "interrupt"});
    let refused = format!("/sessions/{worker}/as-lead");
    let refused = call(&machine, "POST", &refused, Some(local.clone())).await;
    assert_eq!(refused.status, 403, "{}", refused.raw);
    let own = lead_in(&machine, &there).await;
    let not_led = format!("/devices/{machine_id}/sessions/{own}/as-lead");
    let refused = call(&desk, "POST", &not_led, Some(local)).await;
    assert!(refused.body["error"].is_string(), "{}", refused.raw);
    assert_eq!(session(&machine, &own).await["status"], "idle");

    // Its permission goes with its lead's.
    let less = json!({"request_id": rid(), "permission_mode": "accept_edits"});
    let less = call(
        &desk,
        "POST",
        &format!("/sessions/{lead}/settings"),
        Some(less),
    )
    .await;
    assert_eq!(less.status, 200, "{}", less.raw);
    until("the worker has it too", || async {
        let chat = session(&machine, &worker).await;
        (chat["permission_mode"] == "accept_edits").then_some(())
    })
    .await;

    // It is stopped and cleaned from here. The branch stays.
    let (error, text) = tool(&desk, &lead, "agents_stop", json!({"agent": worker})).await;
    assert!(!error, "{text}");
    until_status(&machine, &worker, &["stopped"]).await;
    let clean = json!({"action": "clean", "agent": worker, "force": true});
    let (error, text) = tool(&desk, &lead, "agents_act", clean).await;
    assert!(!error, "{text}");
    assert!(!folder.exists());
    assert_eq!(at(":note.txt"), "note");

    // The answer holds, until the user changes it.
    let (error, text) = tool(&desk, &lead, "agents_spawn", start("Again")).await;
    assert!(!error, "{text}");
    let no = json!({"machines": {machine_id.as_str(): false}});
    let no = call(&desk, "POST", "/agents/settings", Some(no)).await;
    assert_eq!(no.status, 200, "{}", no.raw);
    let (error, text) = tool(&desk, &lead, "agents_spawn", start("Never")).await;
    assert!(error && text.contains("does not allow"), "{text}");

    // Once its chat is deleted, only the branch keeps its work here.
    let kept = format!("refs/rma/workers/{worker}");
    let kept = || git(here, &["for-each-ref", &kept]);
    assert_ne!(kept(), "");
    let gone = call(&desk, "DELETE", &format!("/sessions/{worker}"), None).await;
    assert!(matches!(gone.status, 200 | 204), "{}", gone.raw);
    until("its work is let go of", || async {
        kept().is_empty().then_some(())
    })
    .await;
    assert_eq!(at(":note.txt"), "note");
}

#[tokio::test]
async fn a_project_the_machine_does_not_have_is_made_there() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    until("the desk sees the other one", || {
        sees(&desk, &machine_id, "online", json!(true))
    })
    .await;
    make_machine(&desk, &machine, &machine_id).await;
    let here = workspace(None);
    let here = here.path().join("books");
    std::fs::create_dir(&here).unwrap();
    project(&here);
    // New projects land beside the ones that are there.
    let other = workspace(None);
    let shop = other.path().join("shop");
    std::fs::create_dir(&shop).unwrap();
    project(&shop);
    let known = json!({"request_id": rid(), "folders": [shop]});
    let known = call(&machine, "POST", "/projects", Some(known)).await;
    assert_eq!(known.status, 201, "{}", known.raw);
    let lead = lead_in(&desk, &here).await;

    let start =
        json!({"harness": "claude", "brief": "look", "title": "Look", "machine": machine_id});
    // A no is an answer too.
    let (refused, _) = tokio::join!(
        tool(&desk, &lead, "agents_spawn", start.clone()),
        answer(&desk, &lead, "deny")
    );
    assert!(
        refused.0 && refused.1.contains("does not allow"),
        "{}",
        refused.1
    );
    assert!(!other.path().join("books").exists());
    let yes = json!({"machines": {machine_id.as_str(): true}});
    let yes = call(&desk, "POST", "/agents/settings", Some(yes)).await;
    assert_eq!(yes.status, 200, "{}", yes.raw);
    let (error, text) = tool(&desk, &lead, "agents_spawn", start).await;
    assert!(!error, "{text}");
    let worker = first_line(&text)["agent"].as_str().unwrap().to_string();
    let made = other.path().join("books");
    assert_eq!(git(&made, &["log", "-1", "--format=%s"]), "first");
    let folder = session(&machine, &worker).await["workspace"].clone();
    let folder = PathBuf::from(folder.as_str().unwrap());
    assert_ne!(folder, made);
    assert!(folder.join("tax.txt").exists());
    let told = report(&desk, &lead, 0).await;
    assert!(told.contains("\"Look\""), "{told}");
}
