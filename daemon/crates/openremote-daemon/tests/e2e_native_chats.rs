mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn app_history_is_local_opt_in_and_is_not_an_executable_chat() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects").join("scratch");
    std::fs::create_dir_all(&root).unwrap();
    let id = "01910000-0000-7000-8000-000000000001";
    std::fs::write(
        root.join(format!("{id}.jsonl")),
        format!(
            "{}\n",
            json!({
                "type": "user", "sessionId": id,
                "message": {"role":"user","content":"private native fixture"}
            })
        ),
    )
    .unwrap();
    let home_env = home.path().to_string_lossy();
    let daemon = spawn_daemon_process(&[
        ("CLAUDE_CONFIG_DIR", home_env.into_owned()),
        ("OPENREMOTE_CLOUD_API", "http://127.0.0.1:9".into()),
        ("OPENREMOTE_AUTH_ISSUER", "http://127.0.0.1:9".into()),
    ])
    .await;
    let index = call(&daemon, "GET", "/native-chats", None).await;
    assert_eq!(index.status, 200);
    assert_eq!(index.body["rows"].as_array().unwrap().len(), 0);
    assert!(
        !raw_http(&daemon, "GET", "/native-chats", &[], None)
            .await
            .raw
            .contains("native fixture")
    );
    let claude = index.body["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["app"] == "claude")
        .unwrap();
    let ids = json!([claude["id"]]);
    assert_eq!(
        call(
            &daemon,
            "PUT",
            "/native-chats/sources",
            Some(json!({"ids":ids,"enabled":true}))
        )
        .await
        .status,
        204
    );
    let row = tokio::time::timeout(std::time::Duration::from_secs(4), async {
        loop {
            let body = call(&daemon, "GET", "/native-chats", None).await.body;
            if let Some(row) = body["rows"].as_array().and_then(|rows| rows.first()) {
                break row.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(row["title"], "private native fixture");
    assert!(row.get("path").is_none());
    let anonymous = try_raw_http(daemon.addr, "GET", "/native-chats", None, &[], None)
        .await
        .unwrap();
    assert_eq!(anonymous.status, 401);
    assert!(!anonymous.raw.contains("native fixture"));
    let external_id = row["id"].as_str().unwrap();
    let history = format!("/native-chats/{external_id}/history");
    assert_eq!(
        call(&daemon, "GET", &history, None).await.body["items"][0]["text"],
        "private native fixture"
    );
    assert_eq!(
        call(&daemon, "GET", "/sessions", None).await.body,
        json!([])
    );
    assert!(
        !call(&daemon, "GET", "/sync/summary", None)
            .await
            .raw
            .contains("native fixture")
    );
    assert_eq!(
        call(
            &daemon,
            "PUT",
            "/native-chats/sources",
            Some(json!({"ids":ids,"enabled":false}))
        )
        .await
        .status,
        204
    );
    assert_eq!(call(&daemon, "GET", &history, None).await.status, 404);
}

#[tokio::test]
async fn native_chat_routes_do_not_exist_on_the_peer_router() {
    use tower::ServiceExt;
    let (_daemon, app) = start_embedded(dead_cloud()).await;
    let router = openremote_daemon::http::peer_router(app);
    for (method, path) in [
        ("GET", "/native-chats"),
        ("GET", "/native-chats/stream"),
        ("PUT", "/native-chats/sources"),
        ("GET", "/native-chats/sample/history"),
    ] {
        let request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
    }
}
