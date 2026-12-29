//! The file manager's routes, on this computer and from another device.

mod common;

use std::path::Path;

use common::cloud::{device, make_machine, sees, until};
use common::{TestDaemon, call, start_daemon};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

fn in_a_query(path: &Path) -> String {
    let bytes = path.to_str().expect("a plain path").bytes();
    bytes.map(|b| format!("%{b:02X}")).collect()
}

/// The end of something that may take a while.
async fn ended(daemon: &TestDaemon, base: &str, path: &str, body: Value) -> Value {
    let mut reply = call(daemon, "POST", &format!("{base}{path}"), Some(body)).await;
    for _ in 0..30 {
        if reply.status != 202 {
            break;
        }
        let work = reply.body["work"].as_str().unwrap().to_string();
        let look = format!("{base}/machine/files/work/{work}");
        reply = call(daemon, "GET", &look, None).await;
    }
    assert_eq!(reply.status, 200, "{path}: {}", reply.raw);
    assert_eq!(reply.body["done"], true, "{path}: {}", reply.raw);
    reply.body
}

/// What a person does in an afternoon, through `base`.
async fn work_through(daemon: &TestDaemon, base: &str) {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let get = |path: String| async move { call(daemon, "GET", &path, None).await };
    let list = format!("{base}/machine/files/list?path={}", in_a_query(dir.path()));

    let made = call(
        daemon,
        "POST",
        &format!("{base}/machine/files/create"),
        Some(json!({"folder": dir.path(), "name": "a.txt", "kind": "file"})),
    )
    .await;
    assert_eq!(made.status, 200, "{}", made.raw);

    let text = format!("{base}/machine/files/text");
    let query = format!("{text}?path={}", in_a_query(&at("a.txt")));
    let opened = get(query).await;
    assert_eq!(opened.body["content"], "", "{}", opened.raw);
    let save = json!({"path": at("a.txt"), "content": "one\n", "stamp": opened.body["stamp"]});
    let saved = call(daemon, "PUT", &text, Some(save.clone())).await;
    assert_eq!(saved.status, 200, "{}", saved.raw);
    let again = call(daemon, "PUT", &text, Some(save)).await;
    assert_eq!(
        (again.status, &again.body["code"]),
        (409, &json!("changed"))
    );
    assert_eq!(std::fs::read_to_string(at("a.txt")).unwrap(), "one\n");

    let read = format!(
        "{base}/machine/files/read?path={}",
        in_a_query(&at("a.txt"))
    );
    let part = get(format!("{read}&from=1&size=2")).await;
    assert!(part.raw.ends_with("\r\n\r\nne"), "{}", part.raw);

    // The text goes as JSON, so its quotes are two of the four bytes.
    let upload = format!(
        "{base}/machine/files/upload?path={}&id=u1&total=4",
        in_a_query(&at("up.bin"))
    );
    let sent = call(daemon, "PUT", &upload, Some(json!("ab"))).await;
    assert_eq!(sent.body["whole"], true, "{}", sent.raw);
    assert_eq!(std::fs::read(at("up.bin")).unwrap(), b"\"ab\"");

    let copied = ended(
        daemon,
        base,
        "/machine/files/copy",
        json!({"paths": [at("a.txt")], "folder": dir.path()}),
    )
    .await;
    assert!(
        copied["paths"][0].as_str().unwrap().ends_with("a 2.txt"),
        "{copied}"
    );

    let gone = ended(
        daemon,
        base,
        "/machine/files/delete",
        json!({"paths": [at("a.txt"), at("up.bin")]}),
    )
    .await;
    let names = |reply: &common::Reply| {
        let mut names: Vec<String> = reply.body["entries"]
            .as_array()
            .unwrap_or_else(|| panic!("{}", reply.raw))
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(&get(list.clone()).await), ["a 2.txt"]);
    let id = gone["binned"]["id"].as_str().unwrap();
    let back = format!("/machine/files/bin/{id}/restore");
    ended(daemon, base, &back, json!({})).await;
    assert_eq!(names(&get(list).await), ["a 2.txt", "a.txt", "up.bin"]);
}

async fn stays_closed(daemon: &TestDaemon, base: &str, data: &Path) {
    for path in ["list", "about", "read", "text"] {
        let path = format!("{base}/machine/files/{path}?path={}", in_a_query(data));
        let refused = call(daemon, "GET", &path, None).await;
        assert_eq!(refused.status, 400, "{path}: {}", refused.raw);
        assert_eq!(refused.body["code"], "refused", "{path}");
    }
}

#[tokio::test]
async fn the_console_manages_files_and_every_change_is_logged() {
    let daemon = start_daemon(&[]).await;
    work_through(&daemon, "").await;
    stays_closed(&daemon, "", daemon.data_dir()).await;
    let log = call(&daemon, "GET", "/audit-events", None).await;
    for action in ["create", "save", "upload", "copy", "delete", "restore"] {
        assert!(log.raw.contains(&format!("files.{action}")), "{action}");
    }
}

#[tokio::test]
async fn another_device_manages_the_files_of_a_machine_only() {
    let cloud = FakeCloud::start().await;
    let (desk, desk_id) = device(&cloud, "desk").await;
    let (server, server_id) = device(&cloud, "server").await;
    until("they see each other", || async {
        sees(&desk, &server_id, "online", json!(true)).await?;
        sees(&server, &desk_id, "online", json!(true)).await
    })
    .await;
    let base = format!("/devices/{server_id}");
    let places = format!("{base}/machine/files/places");
    let refused = call(&desk, "GET", &places, None).await;
    assert_eq!(refused.body["code"], "not_a_machine", "{}", refused.raw);

    make_machine(&desk, &server, &server_id).await;
    let places = call(&desk, "GET", &places, None).await;
    assert!(places.body["places"].is_array(), "{}", places.raw);
    work_through(&desk, &base).await;
    stays_closed(&desk, &base, server.data_dir()).await;
}
