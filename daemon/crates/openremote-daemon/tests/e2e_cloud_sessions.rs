//! Chats that run on one of the user's devices and are read and driven from
//! the others, copied to every device, and deleted everywhere.

mod common;

use common::cloud::{device, make_machine, until};
use common::{call, kind, until_count, until_kinds, workspace};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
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
async fn a_chat_runs_on_a_machine_and_is_driven_from_a_desktop() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    make_machine(&desk, &machine, &machine_id).await;
    until("the desk sees the machine online", || {
        common::cloud::sees(&desk, &machine_id, "online", json!(true))
    })
    .await;
    let ws = workspace(Some("approve"));

    // Created from the desk, it runs on the machine and is copied back.
    let created = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "device_id": machine_id})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    assert_eq!(created.body["executor"], machine_id.as_str());
    let copy = sessions(&desk).await;
    assert!(
        copy.iter().any(|s| s["id"] == id.as_str()),
        "the desk holds a copy"
    );
    let on_machine = sessions(&machine).await;
    assert!(
        on_machine
            .iter()
            .any(|s| s["id"] == id.as_str() && s["executor"] == machine_id.as_str())
    );

    // Prompted from the desk; the desk's open chat streams the machine's turn.
    let prompt = call(
        &desk,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": rid(), "text": "run the thing"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    let events = until_kinds(
        &desk,
        &format!("/sessions/{id}/events"),
        &["decision.requested"],
    )
    .await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .map(|(_, p)| p["decision"].clone())
        .expect("the machine's question reached the desk");

    // Answered from the desk, on the machine.
    let choice = decision["options"][0]["id"]
        .as_str()
        .unwrap_or("allow")
        .to_string();
    let answer = call(
        &desk,
        "POST",
        &format!("/decisions/{}/answer", decision["id"].as_str().unwrap()),
        Some(json!({"request_id": rid(), "choice": choice})),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.raw);
    until_count(
        &desk,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;

    // A copy can't be acted on here directly, and the desk's private chats
    // stay out of the machine's reach.
    let private_ws = workspace(None);
    let private = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": private_ws.path()})),
    )
    .await;
    assert_eq!(private.status, 201);
    assert!(
        private.body["executor"].is_null(),
        "Local chats stay private"
    );
    make_machine(&machine, &desk, &desk_id).await;
    let reach = call(
        &machine,
        "POST",
        &format!(
            "/devices/{desk_id}/sessions/{}/prompts",
            private.body["id"].as_str().unwrap()
        ),
        Some(json!({"request_id": rid(), "text": "hi"})),
    )
    .await;
    assert_eq!(
        reach.status, 404,
        "a private chat is invisible to peers: {}",
        reach.raw
    );
}

#[tokio::test]
async fn laptops_that_are_never_online_together_meet_through_a_machine() {
    let cloud = FakeCloud::start().await;
    let (machine, machine_id) = device(&cloud, "box").await;
    let ws = workspace(Some("plain"));
    let id;
    {
        let (first, first_id) = device(&cloud, "laptop-1").await;
        make_machine(&first, &machine, &machine_id).await;
        until("laptop-1 sees the machine", || {
            common::cloud::sees(&first, &machine_id, "online", json!(true))
        })
        .await;
        let created = call(
            &first,
            "POST",
            "/sessions",
            Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "device_id": machine_id})),
        )
        .await;
        assert_eq!(created.status, 201, "{}", created.raw);
        id = created.body["id"].as_str().unwrap().to_string();
        let prompt = call(
            &first,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({"request_id": rid(), "text": "hello"})),
        )
        .await;
        assert_eq!(prompt.status, 200, "{}", prompt.raw);
        until_count(
            &first,
            &format!("/sessions/{id}/events"),
            "turn.completed",
            1,
        )
        .await;

        // Dropping the HTTP test handle does not stop the in-process daemon.
        let signed_out = call(&first, "POST", "/cloud/signout", None).await;
        assert_eq!(signed_out.status, 200, "{}", signed_out.raw);
        until("laptop-1 is offline on the machine", || {
            common::cloud::sees(&machine, &first_id, "online", json!(false))
        })
        .await;
    }

    // Laptop 2 signs in later and gets the chat, whole, from the machine.
    let (second, _) = device(&cloud, "laptop-2").await;
    let copied = until("laptop-2 has the chat", || async {
        sessions(&second)
            .await
            .into_iter()
            .find(|s| s["id"] == id.as_str() && s["title"] == "hello")
    })
    .await;
    assert_eq!(copied["executor"], machine_id.as_str());
    until_count(
        &second,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;

    // Deleted from laptop 2: gone on the machine too, and never comes back.
    let deleted = call(&second, "DELETE", &format!("/sessions/{id}"), None).await;
    assert_eq!(deleted.status, 204, "{}", deleted.raw);
    until("the machine deletes it", || async {
        (!sessions(&machine)
            .await
            .iter()
            .any(|s| s["id"] == id.as_str()))
        .then_some(())
    })
    .await;
    assert!(
        !sessions(&second)
            .await
            .iter()
            .any(|s| s["id"] == id.as_str())
    );
}

#[tokio::test]
async fn a_private_chat_can_be_synced_later_whole() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (laptop, _) = device(&cloud, "laptop").await;
    let ws = workspace(Some("plain"));

    // A private chat with some history.
    let created = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    assert!(created.body["executor"].is_null());
    let prompt = call(
        &desk,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": rid(), "text": "Sketch the release checklist"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    until_count(
        &desk,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;
    let peek = call(&laptop, "GET", "/sessions", None).await;
    assert!(
        !peek
            .body
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == id.as_str()),
        "private: the laptop never sees it"
    );

    // Synced: it keeps running on the desk, and the laptop gets all of it.
    let synced = call(&desk, "POST", &format!("/sessions/{id}/sync"), None).await;
    assert_eq!(synced.status, 200, "{}", synced.raw);
    assert_eq!(synced.body["executor"], desk_id.as_str());
    let copy = until("the laptop copies it", || async {
        sessions(&laptop)
            .await
            .into_iter()
            .find(|s| s["id"] == id.as_str())
    })
    .await;
    assert_eq!(
        copy["executor"],
        desk_id.as_str(),
        "the copy knows where it runs"
    );
    assert_eq!(copy["title"], "Sketch the release checklist");
    until_count(
        &laptop,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;

    // The desk isn't a machine, so the laptop can read but not drive it.
    let driven = call(
        &laptop,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": rid(), "text": "more"})),
    )
    .await;
    assert_eq!(driven.status, 409, "{}", driven.raw);
    let again = call(&desk, "POST", &format!("/sessions/{id}/sync"), None).await;
    assert_eq!(again.status, 200, "syncing twice is fine");
}

/// Deleted from another device, a chat ends where it runs before the delete
/// is answered. Told of it afterwards, that computer could have done newer
/// work by then, and kept the chat.
#[tokio::test]
async fn a_chat_deleted_from_another_device_is_gone_where_it_runs() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (machine, machine_id) = device(&cloud, "box").await;
    make_machine(&desk, &machine, &machine_id).await;
    let _ = desk_id;
    until("the desk sees the machine online", || {
        common::cloud::sees(&desk, &machine_id, "online", json!(true))
    })
    .await;
    let ws = workspace(Some("hold"));
    let created = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path(), "device_id": machine_id})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    let prompt = call(
        &desk,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": rid(), "text": "keep going"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    common::until_status(&machine, &id, &["working"]).await;

    let deleted = call(&desk, "DELETE", &format!("/sessions/{id}"), None).await;
    assert_eq!(deleted.status, 204, "{}", deleted.raw);
    for (name, daemon) in [("machine", &machine), ("desk", &desk)] {
        let left = sessions(daemon).await;
        assert!(
            !left.iter().any(|s| s["id"] == id.as_str()),
            "still on the {name}: {left:?}"
        );
    }
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A chat's workers come along when it is synced, and a deleted worker takes
/// its worktree with it.
#[tokio::test]
async fn workers_sync_with_their_lead_and_leave_no_worktree_behind() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let repo = workspace(None);
    git(repo.path(), &["init", "-q"]);
    std::fs::write(repo.path().join("README.md"), "base\n").unwrap();
    // The fixture agent's notes on its start are no work to keep.
    std::fs::write(repo.path().join(".gitignore"), "fixture-*\n").unwrap();
    git(repo.path(), &["add", "README.md", ".gitignore"]);
    git(repo.path(), &["commit", "-q", "-m", "initial"]);
    let created = call(
        &desk,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": repo.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    common::until_status(&desk, &lead, &["idle"]).await;
    let spawned = call(
        &desk,
        "POST",
        &format!("/sessions/{lead}/agents/call"),
        Some(json!({"name": "agents_act", "arguments": {
            "action": "spawn", "harness": "claude", "workspace": "worktree",
            "brief": "look around", "title": "Scout",
        }})),
    )
    .await;
    assert_ne!(spawned.body["isError"], json!(true), "{}", spawned.raw);
    let worker = until("the worker", || async {
        sessions(&desk)
            .await
            .into_iter()
            .find(|s| s["parent"]["chat"] == lead.as_str())
    })
    .await;
    let worker = worker["id"].as_str().unwrap().to_string();
    common::until_status(&desk, &worker, &["idle"]).await;

    let synced = call(&desk, "POST", &format!("/sessions/{lead}/sync"), None).await;
    assert_eq!(synced.status, 200, "{}", synced.raw);
    let along = call(&desk, "GET", &format!("/sessions/{worker}"), None).await;
    assert_eq!(along.body["executor"], desk_id.as_str(), "{}", along.raw);

    let worktrees = || {
        std::fs::read_dir(desk.data_dir().join("worktrees"))
            .map(|entries| entries.flatten().count())
            .unwrap_or_default()
    };
    assert_eq!(worktrees(), 1);
    let deleted = call(&desk, "DELETE", &format!("/sessions/{worker}"), None).await;
    assert_eq!(deleted.status, 204, "{}", deleted.raw);
    until("the worktree to go", || async {
        (worktrees() == 0).then_some(())
    })
    .await;
}
