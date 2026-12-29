//! The terminals' routes, on this computer and from another device.

mod common;

use std::time::{Duration, Instant};

use common::cloud::{device, make_machine, sees, until};
use common::{Reply, TestDaemon, call, call_with_text, start_daemon};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

/// The line about the output, and the output.
fn drawn(reply: &Reply) -> (Value, String) {
    assert_eq!(reply.status, 200, "{}", reply.raw);
    let (_, body) = reply.raw.split_once("\r\n\r\n").unwrap();
    let (head, output) = body.split_once('\n').unwrap();
    let head = serde_json::from_str(head).unwrap_or_else(|e| panic!("{e}: {body}"));
    (head, output.to_string())
}

/// Reads on from `from` until `seen` is on the screen.
async fn read_until(daemon: &TestDaemon, terminal: &str, seen: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(60);
    let mut at = String::new();
    let mut all = String::new();
    loop {
        let path = format!("{terminal}/output?wait_ms=2000{at}");
        let (head, output) = drawn(&call(daemon, "GET", &path, None).await);
        all.push_str(&output);
        if all.contains(seen) {
            return head;
        }
        assert!(Instant::now() < end, "never saw {seen:?} in {all:?}");
        at = format!("&from={}&about={}", head["next"], head["about"]);
    }
}

async fn use_one(daemon: &TestDaemon, base: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("here-it-is.txt"), "").unwrap();
    let list = format!("{base}/machine/terminals");
    let folder = |path: &std::path::Path| json!({"folder": path, "cols": 100, "rows": 30});

    let nowhere = call(daemon, "POST", &list, Some(folder(&dir.path().join("no")))).await;
    assert_eq!(
        (nowhere.status, &nowhere.body["code"]),
        (404, &json!("missing"))
    );
    let opened = call(daemon, "POST", &list, Some(folder(dir.path()))).await;
    assert_eq!(opened.status, 200, "{}", opened.raw);
    let id = opened.body["id"].as_str().unwrap();
    let terminal = format!("{list}/{id}");

    let typed = format!("{terminal}/input?writer=desk&number=0");
    for _ in 0..2 {
        // The second is what a console sends when the first answer got lost.
        let reply = call_with_text(daemon, &daemon.token, "POST", &typed, "ls\r").await;
        assert_eq!(drawn(&reply).0["expects"], 1);
    }
    let head = read_until(daemon, &terminal, "here-it-is.txt").await;

    let size = json!({"cols": 60, "rows": 20});
    let resized = call(daemon, "PUT", &format!("{terminal}/size"), Some(size)).await;
    assert_eq!(resized.status, 200, "{}", resized.raw);
    let look = format!("{terminal}/output?from={}", head["next"]);
    let (head, _) = drawn(&call(daemon, "GET", &look, None).await);
    assert_eq!((&head["cols"], &head["rows"]), (&json!(60), &json!(20)));

    let listed = call(daemon, "GET", &list, None).await;
    assert_eq!(listed.body["terminals"][0]["id"], id, "{}", listed.raw);
    assert!(listed.body["shells"][0]["name"].is_string());
    let status = call(daemon, "GET", &format!("{base}/machine/status"), None).await;
    assert_eq!(status.body["terminals"], 1, "{}", status.raw);

    let closed = call(daemon, "DELETE", &terminal, None).await;
    assert_eq!(closed.status, 200, "{}", closed.raw);
    let gone = call(daemon, "GET", &format!("{terminal}/output"), None).await;
    assert_eq!((gone.status, &gone.body["code"]), (404, &json!("gone")));
}

#[tokio::test]
async fn the_console_uses_a_shell_and_the_log_says_so() {
    let daemon = start_daemon(&[]).await;
    use_one(&daemon, "").await;
    let log = call(&daemon, "GET", "/audit-events", None).await;
    assert!(log.raw.contains("terminals.open") && log.raw.contains("terminals.close"));
    assert!(!log.raw.contains("here-it-is"), "{}", log.raw);
}

#[tokio::test]
async fn another_device_uses_the_shell_of_a_machine_only() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (server, server_id) = device(&cloud, "server").await;
    until("they see each other", || async {
        sees(&desk, &server_id, "online", json!(true)).await?;
        sees(&server, &desk_id, "online", json!(true)).await
    })
    .await;
    let base = format!("/devices/{server_id}");
    let list = format!("{base}/machine/terminals");
    let refused = call(&desk, "GET", &list, None).await;
    assert_eq!(refused.body["code"], "not_a_machine", "{}", refused.raw);

    make_machine(&desk, &server, &server_id).await;
    use_one(&desk, &base).await;
}
