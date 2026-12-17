//! A chat's own git, through the routes the console calls: a chat started
//! with `worktree: true` runs in a new worktree on a branch of its own; its
//! Git side reads the real status and diff, commits, pushes to a remote, and
//! finally removes the worktree, which is refused while it holds uncommitted
//! work and moves the chat back to the folder it came from.

mod common;

use std::path::Path;

use common::{call, fixture_agent, start_daemon, until_status, workspace};
use serde_json::json;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A repository with one commit (the fixture's scenario file is in it, so a
/// worktree of it runs the same scenario) and a bare remote named origin.
fn a_repo(dir: &Path, remote: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    // The fixture App leaves a note of its argv in the folder it runs in.
    std::fs::write(dir.join(".gitignore"), "fixture-*-argv\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "first"]);
    git(remote, &["init", "-q", "--bare"]);
    git(dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
}

#[tokio::test]
async fn a_worktree_chat_commits_pushes_and_goes_home() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let folder = workspace(Some("plain"));
    let remote = tempfile::tempdir().unwrap();
    a_repo(folder.path(), remote.path());

    let made = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-wt",
            "harness": "claude",
            "workspace": folder.path(),
            "worktree": true,
        })),
    )
    .await;
    assert_eq!(made.status, 201, "raw: {}", made.raw);
    let id = made.body["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(made.body["workspace"].as_str().unwrap());
    assert_ne!(
        wt,
        folder.path(),
        "the chat runs in a worktree, not the folder"
    );
    assert!(wt.starts_with(daemon.data_dir().join("chat-worktrees")));
    until_status(&daemon, &id, &["idle"]).await;

    let status = call(&daemon, "GET", &format!("/sessions/{id}/git"), None).await;
    assert_eq!(status.status, 200, "raw: {}", status.raw);
    let branch = status.body["branch"].as_str().unwrap().to_string();
    assert!(branch.starts_with("rma/chat-"), "raw: {}", status.raw);
    assert_eq!(status.body["worktree"]["origin"], json!(folder.path()));
    assert_eq!(status.body["remote"]["name"], "origin");
    assert_eq!(
        status.body["commits"],
        json!([]),
        "a fresh branch has no commits of its own"
    );
    // The user's own folder is untouched and still on its branch.
    assert_eq!(
        git(folder.path(), &["branch", "--show-current"]).trim(),
        "main"
    );

    std::fs::write(wt.join("notes.txt"), "from the chat\n").unwrap();
    let status = call(&daemon, "GET", &format!("/sessions/{id}/git"), None).await;
    assert_eq!(status.body["files_total"], 1, "raw: {}", status.raw);
    let diff = call(&daemon, "GET", &format!("/sessions/{id}/git/diff"), None).await;
    assert_eq!(diff.status, 200, "raw: {}", diff.raw);
    assert!(
        diff.body["diff"]
            .as_str()
            .unwrap()
            .contains("+from the chat")
    );

    // Removing a worktree that holds uncommitted work is refused.
    let refused = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/worktree/remove"),
        Some(json!({})),
    )
    .await;
    assert_eq!(refused.status, 409, "raw: {}", refused.raw);
    assert!(wt.join("notes.txt").exists());

    let committed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/commit"),
        Some(json!({"message": "Add notes"})),
    )
    .await;
    assert_eq!(committed.status, 200, "raw: {}", committed.raw);
    assert_eq!(committed.body["subject"], "Add notes");
    let nothing = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/commit"),
        Some(json!({"message": "Again"})),
    )
    .await;
    assert_eq!(nothing.status, 409, "raw: {}", nothing.raw);

    let pushed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/push"),
        Some(json!({})),
    )
    .await;
    assert_eq!(pushed.status, 200, "raw: {}", pushed.raw);
    assert_eq!(
        git(remote.path(), &["log", "-1", "--format=%s", &branch]).trim(),
        "Add notes"
    );
    // Right after the push, the pull request still has the commit to carry.
    let status = call(&daemon, "GET", &format!("/sessions/{id}/git"), None).await;
    assert_eq!(status.body["ahead"], 0, "raw: {}", status.raw);
    assert_eq!(
        status.body["commits"][0]["subject"], "Add notes",
        "raw: {}",
        status.raw
    );

    // The fixture App left a file git ignores: removal names it and waits
    // for the go-ahead, because it would go with the worktree.
    let asked = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/worktree/remove"),
        Some(json!({})),
    )
    .await;
    assert_eq!(asked.status, 409, "raw: {}", asked.raw);
    assert_eq!(asked.body["code"], "ignored-files", "raw: {}", asked.raw);
    assert_eq!(asked.body["ignored"][0], "fixture-claude-argv");
    assert!(wt.exists());

    let removed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/git/worktree/remove"),
        Some(json!({"discard_ignored": true})),
    )
    .await;
    assert_eq!(removed.status, 200, "raw: {}", removed.raw);
    // The branch holds a commit main does not, so it is kept.
    assert_eq!(removed.body["branch_kept"], true, "raw: {}", removed.raw);
    assert!(!wt.exists(), "the worktree folder is gone");
    assert!(
        !git(folder.path(), &["branch", "--list", &branch])
            .trim()
            .is_empty()
    );
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["workspace"],
        json!(folder.path()),
        "the chat is back in the folder it came from"
    );
}

#[tokio::test]
async fn a_worktree_needs_a_folder_in_git() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let plain = workspace(Some("plain"));
    let refused = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-nogit",
            "harness": "claude",
            "workspace": plain.path(),
            "worktree": true,
        })),
    )
    .await;
    assert_eq!(refused.status, 422, "raw: {}", refused.raw);
    assert!(
        refused.body["error"]
            .as_str()
            .is_some_and(|e| e.contains("not in a git repository")),
        "raw: {}",
        refused.raw
    );
    let homeless = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-home", "harness": "claude", "worktree": true})),
    )
    .await;
    assert_eq!(homeless.status, 422, "raw: {}", homeless.raw);
}
