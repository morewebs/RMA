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
        ("GET", "/native-chats/sample/state"),
        ("GET", "/native-chats/sample/settings"),
        ("GET", "/native-chats/sample/pictures/0/0"),
        ("POST", "/native-chats/sample/continue"),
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

const CHAT: &str = "01910000-0000-7000-8000-000000000002";

/// A Claude Code home with one finished chat in `folder`, and a daemon that
/// lists it.
async fn listed_chat(folder: &std::path::Path) -> (tempfile::TempDir, TestDaemon, String) {
    let home = tempfile::tempdir().unwrap();
    let cwd = folder.to_string_lossy().into_owned();
    let root = home
        .path()
        .join("projects")
        .join(openremote_claude::conversations::folder_key(&cwd));
    std::fs::create_dir_all(&root).unwrap();
    let records = [
        json!({"type":"user","sessionId":CHAT,"cwd":cwd,"timestamp":"2026-01-02T03:04:05.000Z",
            "message":{"role":"user","content":"List the files"}}),
        json!({"type":"assistant","sessionId":CHAT,"message":{"role":"assistant","stop_reason":"tool_use",
            "content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}),
        json!({"type":"user","sessionId":CHAT,"message":{"role":"user",
            "content":[{"type":"tool_result","tool_use_id":"t1","content":"a.txt"}]}}),
        json!({"type":"assistant","sessionId":CHAT,"message":{"role":"assistant","stop_reason":"end_turn",
            "content":[{"type":"text","text":"One file."}]}}),
    ];
    let log: String = records.iter().map(|record| format!("{record}\n")).collect();
    std::fs::write(root.join(format!("{CHAT}.jsonl")), log).unwrap();
    let daemon = spawn_daemon_process(&[
        (
            "CLAUDE_CONFIG_DIR",
            home.path().to_string_lossy().into_owned(),
        ),
        (
            "OPENREMOTE_CLAUDE_PATH",
            fixture_agent().to_string_lossy().into_owned(),
        ),
        ("OPENREMOTE_CLOUD_API", "http://127.0.0.1:9".into()),
        ("OPENREMOTE_AUTH_ISSUER", "http://127.0.0.1:9".into()),
    ])
    .await;
    let index = call(&daemon, "GET", "/native-chats", None).await.body;
    let sources = index["sources"].as_array().unwrap();
    let claude = sources.iter().find(|s| s["app"] == "claude").unwrap();
    let consent = json!({"ids":[claude["id"]],"enabled":true});
    call(&daemon, "PUT", "/native-chats/sources", Some(consent)).await;
    let id = tokio::time::timeout(std::time::Duration::from_secs(4), async {
        loop {
            let body = call(&daemon, "GET", "/native-chats", None).await.body;
            if let Some(id) = body["rows"][0]["id"].as_str() {
                break id.to_string();
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    (home, daemon, id)
}

/// Every file under a folder with its bytes.
fn files(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            if file.path().is_dir() {
                folders.push(file.path());
            } else {
                found.push((file.path(), std::fs::read(file.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// The arguments the App was started with, once it is up.
async fn started_with(ledger: &std::path::Path) -> String {
    for _ in 0..400 {
        if let Ok(argv) = std::fs::read_to_string(ledger) {
            if argv.ends_with('\n') {
                return argv;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the App never started");
}

#[tokio::test]
async fn an_app_chat_continues_as_one_chat_on_its_own_session() {
    let ws = workspace(None);
    let (home, daemon, id) = listed_chat(ws.path()).await;
    let before = files(home.path());
    let page = call(&daemon, "GET", &format!("/native-chats/{id}/history"), None)
        .await
        .body;
    let kinds: Vec<_> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["type"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        kinds,
        [
            "message.added",
            "tool.started",
            "tool.result",
            "message.added",
            "turn.completed"
        ]
    );
    assert_eq!(page["events"][2]["name"], "Bash");
    let state = call(&daemon, "GET", &format!("/native-chats/{id}/state"), None).await;
    assert_eq!(state.body["open"], "no", "raw: {}", state.raw);

    let path = format!("/native-chats/{id}/continue");
    let first = call(&daemon, "POST", &path, Some(json!({}))).await;
    assert_eq!(first.status, 200, "raw: {}", first.raw);
    let again = call(&daemon, "POST", &path, Some(json!({}))).await;
    assert_eq!(first.body["id"], again.body["id"], "never two chats of one");
    assert_eq!(first.body["harness_session_ref"], CHAT);
    assert_eq!(files(home.path()), before, "nothing was written yet");
    let sessions = call(&daemon, "GET", "/sessions", None).await.body;
    assert_eq!(sessions.as_array().unwrap().len(), 1);
    let rows = call(&daemon, "GET", "/native-chats", None).await.body;
    assert_eq!(rows["rows"][0]["managed"], true);

    let chat = first.body["id"].as_str().unwrap();
    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{chat}/resume"),
        Some(json!({"request_id": "resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    let argv = started_with(&ws.path().join("fixture-claude-argv")).await;
    assert!(argv.contains(&format!("--resume={CHAT}")), "{argv}");
    assert!(!argv.contains("--fork-session"), "{argv}");
}

/// Adds records to the chat's log, as Claude Code would.
fn write_on(home: &std::path::Path, folder: &std::path::Path, records: &str) {
    use std::io::Write;
    let key = openremote_claude::conversations::folder_key(&folder.to_string_lossy());
    let log = home
        .join("projects")
        .join(key)
        .join(format!("{CHAT}.jsonl"));
    let mut log = std::fs::File::options().append(true).open(log).unwrap();
    log.write_all(records.as_bytes()).unwrap();
}

#[tokio::test]
async fn a_chat_goes_on_with_its_own_permission_until_the_person_picks_one() {
    let ws = workspace(None);
    let (home, daemon, id) = listed_chat(ws.path()).await;
    let path = format!("/native-chats/{id}/continue");
    let last = json!({"permission_mode":"bypass_permissions"});
    // Nothing says what it ran with, and a part of the log can't be read.
    write_on(
        home.path(),
        ws.path(),
        "{\"type\":\"user\",\"permissionMo\n",
    );
    let refused = call(&daemon, "POST", &path, Some(last.clone())).await;
    assert_eq!(refused.status, 409, "raw: {}", refused.raw);
    assert!(refused.raw.contains("which permission"), "{}", refused.raw);
    let sessions = call(&daemon, "GET", "/sessions", None).await.body;
    assert_eq!(sessions, json!([]));

    // The App ran it with another one meanwhile: that counts, not the guess.
    let turn = json!({"type":"user","sessionId":CHAT,"isMeta":true,"permissionMode":"dontAsk",
        "message":{"role":"user","content":"x"}});
    write_on(home.path(), ws.path(), &format!("{turn}\n"));
    let settings = format!("/native-chats/{id}/settings");
    let read = call(&daemon, "GET", &settings, None).await.body;
    assert_eq!(read["permission_mode"], "manual");
    let first = call(&daemon, "POST", &path, Some(last)).await;
    assert_eq!(first.status, 200, "raw: {}", first.raw);
    assert_eq!(first.body["permission_mode"], "manual");

    // The first message failed, and the person changed the box before the next.
    let chosen =
        json!({"permission_mode":"plan","model":"opus","picked":["permission_mode","model"]});
    let again = call(&daemon, "POST", &path, Some(chosen)).await;
    assert_eq!(again.body["id"], first.body["id"], "raw: {}", again.raw);
    assert_eq!(again.body["permission_mode"], "plan");
    assert_eq!(again.body["model"], "opus");
    let chat = first.body["id"].as_str().unwrap();
    let resume = format!("/sessions/{chat}/resume");
    let ask = Some(json!({"request_id": "resume"}));
    let resumed = call(&daemon, "POST", &resume, ask).await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    let argv = started_with(&ws.path().join("fixture-claude-argv")).await;
    assert!(argv.contains("--permission-mode plan"), "{argv}");
}

#[tokio::test]
async fn a_chat_open_elsewhere_is_refused_at_the_moment_of_sending() {
    let ws = workspace(None);
    let (home, daemon, id) = listed_chat(ws.path()).await;
    let continue_path = format!("/native-chats/{id}/continue");
    // This test's own process stands in for a terminal's Claude Code.
    let live = home.path().join("sessions");
    std::fs::create_dir_all(&live).unwrap();
    let live = live.join(format!("{}.json", std::process::id()));
    let row = json!({
        "pid": std::process::id(), "sessionId": CHAT, "entrypoint": "cli", "status": "busy",
        "startedAt": openremote_core::now_ms(),
    });
    std::fs::write(&live, row.to_string()).unwrap();
    let state = call(&daemon, "GET", &format!("/native-chats/{id}/state"), None)
        .await
        .body;
    assert_eq!(state["open"], "elsewhere");
    assert_eq!(state["place"], "a terminal");
    assert_eq!(state["busy"], true);
    let refused = call(&daemon, "POST", &continue_path, Some(json!({}))).await;
    assert_eq!(refused.status, 409, "raw: {}", refused.raw);
    assert!(
        refused.raw.contains("open in a terminal"),
        "{}",
        refused.raw
    );

    // A copy may go on beside it, on a session of its own.
    let copy = call(&daemon, "POST", &continue_path, Some(json!({"copy":true}))).await;
    assert_eq!(copy.status, 200, "raw: {}", copy.raw);
    let copy_id = copy.body["id"].as_str().unwrap();
    let rows = call(&daemon, "GET", "/native-chats", None).await.body;
    assert!(rows["rows"][0].get("managed").is_none(), "{rows}");
    let resume = |chat: &str| format!("/sessions/{chat}/resume");
    let ask = |id: &str| Some(json!({"request_id": id}));
    let started = call(&daemon, "POST", &resume(copy_id), ask("copy")).await;
    assert_eq!(started.status, 200, "raw: {}", started.raw);
    let argv_file = ws.path().join("fixture-claude-argv");
    let argv = started_with(&argv_file).await;
    assert!(
        argv.contains(&format!("--resume={CHAT} --fork-session")),
        "{argv}"
    );

    // Closed there, continued here, and opened there again before the send.
    std::fs::remove_file(&live).unwrap();
    let chat = call(&daemon, "POST", &continue_path, Some(json!({}))).await;
    assert_eq!(chat.status, 200, "raw: {}", chat.raw);
    let chat = chat.body["id"].as_str().unwrap();
    std::fs::write(&live, row.to_string()).unwrap();
    let late = call(&daemon, "POST", &resume(chat), ask("late")).await;
    assert_eq!(late.status, 409, "raw: {}", late.raw);
    assert_eq!(
        std::fs::read_to_string(&argv_file).unwrap(),
        argv,
        "no second program was started on it"
    );
}
