use super::*;
use axum::body::Body as HttpBody;
use axum::http::Request;
use openremote_core::{AppUse, WireFormat};
use tower::ServiceExt;

pub(crate) fn app(dir: &std::path::Path) -> Arc<App> {
    let store = Arc::new(std::sync::Mutex::new(
        openremote_core::Store::open(dir.to_path_buf()).unwrap(),
    ));
    let supervisor = crate::supervisor::Supervisor::new(
        Arc::clone(&store),
        crate::registry::HarnessRegistry::none(),
    );
    App::assemble(
        crate::app::AppOptions {
            data_dir: dir.to_path_buf(),
            token: "t".to_string(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        store,
        supervisor,
    )
}

fn put(app: &App, id: &str, kind: ConnectionKind) {
    let plan = kind == ConnectionKind::Chatgpt;
    let connection = Connection {
        id: id.to_string(),
        name: id.to_string(),
        kind,
        base_url: (!plan).then(|| "http://127.0.0.1:9/v1".to_string()),
        models_path: None,
        default_model: None,
        auth_kind: if plan {
            EndpointAuthKind::None
        } else {
            EndpointAuthKind::Bearer
        },
        has_key: false,
        account_id: None,
        account_label: None,
        enabled: true,
        formats: vec![WireFormat::Responses],
        models: vec![super::super::listing::unlisted("m-1")],
        apps: BTreeMap::from([(
            "codex".to_string(),
            AppUse {
                enabled: true,
                state: AppState::Ready,
                ..AppUse::default()
            },
        )]),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: 0,
        updated_at: 0,
    };
    let key = (!plan).then(|| EndpointSecret::new("sk-saved".to_string()));
    lock_recovering(&app.store)
        .put_connection(connection, key)
        .unwrap();
}

async fn ask(
    app: &Arc<App>,
    peer: bool,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let mut router = routes().with_state(Arc::clone(app));
    if peer {
        router = router.layer(Extension(PeerRequest));
    }
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(HttpBody::from(body.to_string()))
        .unwrap();
    let answer = router.oneshot(request).await.unwrap();
    let status = answer.status();
    let bytes = axum::body::to_bytes(answer.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("sk-"), "a key is in the answer: {text}");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn another_device_sees_servers_but_no_chatgpt_and_tries_no_address() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    put(&app, "server", ConnectionKind::Server);
    put(&app, "plan", ConnectionKind::Chatgpt);

    let (status, seen) = ask(&app, true, "GET", "/connections", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["connections"].as_array().unwrap().len(), 1);
    assert_eq!(seen["connections"][0]["id"], "server");
    let (_, own) = ask(&app, false, "GET", "/connections", json!({})).await;
    assert_eq!(own["connections"].as_array().unwrap().len(), 2);

    for (path, body) in [
        ("/connections/detect", json!({})),
        ("/connections/checks", json!({"address": "localhost:4000"})),
        (
            "/connections",
            json!({"request_id": "r", "check_id": "c", "name": "n"}),
        ),
    ] {
        let (status, _) = ask(&app, true, "POST", path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    for (method, path, body) in [
        (
            "POST",
            "/connections/checks",
            json!({"connection_id": "plan"}),
        ),
        (
            "PATCH",
            "/connections/plan",
            json!({"request_id": "p1", "enabled": false}),
        ),
        (
            "POST",
            "/connections/plan/key",
            json!({"request_id": "p2", "key": "k"}),
        ),
        ("DELETE", "/connections/plan?request_id=p3", json!({})),
    ] {
        let (status, _) = ask(&app, true, method, path, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    assert!(
        lock_recovering(&app.store)
            .connection("plan")
            .unwrap()
            .enabled
    );
    // A server can be managed from another device.
    let off = json!({"request_id": "p4", "enabled": false});
    let (status, _) = ask(&app, true, "PATCH", "/connections/server", off).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn an_address_from_another_device_is_tested_here_first() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    put(&app, "server", ConnectionKind::Server);
    let held = || {
        lock_recovering(&app.store)
            .connection("server")
            .unwrap()
            .address_from_peer
    };
    lock_recovering(&app.store)
        .hold_address("server", true)
        .unwrap();
    let path = "/connections/checks";
    let body = json!({"connection_id": "server"});
    let (status, answer) = ask(&app, true, "POST", path, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(held());
    let (status, _) = ask(&app, false, "POST", path, body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!held());
    let (status, _) = ask(&app, true, "POST", path, body).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_plan_is_for_codex_only_and_never_a_default() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    put(&app, "plan", ConnectionKind::Chatgpt);
    let (_, seen) = ask(&app, false, "GET", "/connections", json!({})).await;
    let apps = &seen["connections"][0]["apps"];
    assert_eq!(apps["codex"]["enabled"], true);
    assert_eq!(apps["codex"]["state"], "ready");
    assert_eq!(apps["claude"]["enabled"], false);
    assert_eq!(apps["claude"]["state"], "unsupported");
    for change in [
        json!({"claude": {"enabled": true}}),
        json!({"codex": {"is_default": true}}),
    ] {
        let body = json!({"request_id": change.to_string(), "apps": change});
        let (status, _) = ask(&app, false, "PATCH", "/connections/plan", body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{change}");
    }
}

#[tokio::test]
async fn every_change_needs_a_request_id_and_happens_once() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    put(&app, "server", ConnectionKind::Server);
    for (method, path) in [
        ("POST", "/connections"),
        ("PATCH", "/connections/server"),
        ("POST", "/connections/server/key"),
        ("DELETE", "/connections/server"),
        ("PUT", "/model-defaults"),
    ] {
        let (status, answer) = ask(&app, false, method, path, json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{method} {path}");
        assert_eq!(answer["error"], "request_id is required");
    }
    let path = "/connections/server?request_id=gone";
    let first = ask(&app, false, "DELETE", path, json!({})).await;
    assert_eq!(first, (StatusCode::OK, json!({"removed": "server"})));
    assert_eq!(ask(&app, false, "DELETE", path, json!({})).await, first);
}

#[tokio::test]
async fn a_pasted_key_is_cleaned_and_a_broken_one_refused() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    put(&app, "server", ConnectionKind::Server);
    let body = json!({"request_id": "k1", "key": " Bearer sk-new\r\n"});
    let (status, answer) = ask(&app, false, "POST", "/connections/server/key", body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let key = lock_recovering(&app.store)
        .connection_key("server")
        .unwrap();
    assert_eq!(key.unwrap().expose_secret(), "sk-new");
    for (id, key) in [("k2", " "), ("k3", "sk-one sk-two"), ("k4", "caf\u{e9}")] {
        let body = json!({"request_id": id, "key": key});
        let (status, _) = ask(&app, false, "POST", "/connections/server/key", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{key:?}");
    }
}

fn dictation(powers: &[&str], settings: Value) -> openremote_core::InstalledPlugin {
    serde_json::from_value(json!({
        "name": "dictation",
        "marketplace": "openremote",
        "runtime": "js",
        "powers": powers,
        "source": {"kind": "folder", "path": "dictation"},
        "scope": "machine",
        "contributes": {"settings": settings},
        "installed_at": 0,
        "updated_at": 0,
    }))
    .unwrap()
}

#[tokio::test]
async fn dictations_server_moves_once_after_a_click_and_only_after_its_update() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let id = "dictation@openremote";
    let old = json!([{"key": "base_url", "type": "string", "label": "Address"}]);
    let before = dictation(&["network", "microphone"], old);
    lock_recovering(&app.store)
        .put_installed_plugin(before)
        .unwrap();
    let kept = json!({
        "base_url": "http://127.0.0.1:8080/", "api_key": "sk-dictation",
        "model": "whisper-large", "language": "de",
    });
    let settings = &app.plugin_runtime.settings;
    settings.save(id, kept.as_object().unwrap()).unwrap();

    let path = "/model-defaults/moves";
    // The older version still uses its own server.
    let (_, seen) = ask(&app, false, "GET", path, json!({})).await;
    assert_eq!(seen["offers"], json!([]));
    let after = dictation(&["microphone", "speech_to_text"], json!([]));
    lock_recovering(&app.store)
        .put_installed_plugin(after)
        .unwrap();
    let (_, seen) = ask(&app, false, "GET", path, json!({})).await;
    assert_eq!(
        seen["offers"],
        json!([{"plugin": id, "address": "127.0.0.1:8080", "model": "whisper-large", "has_key": true}])
    );
    assert!(lock_recovering(&app.store).connections().is_empty());

    let body = json!({"request_id": "m1", "plugin": id});
    for method in ["GET", "POST"] {
        let (status, _) = ask(&app, true, method, path, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}");
    }
    let (status, moved) = ask(&app, false, "POST", path, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    let (_, again) = ask(&app, false, "POST", path, body).await;
    assert_eq!(moved, again);

    let made = moved["connection"]["id"].as_str().unwrap().to_string();
    {
        let store = lock_recovering(&app.store);
        assert_eq!(store.connections().len(), 1);
        let connection = store.connection(&made).unwrap();
        // It answered below exactly this address, so no /v1 is added.
        let root = ApiRoot::saved(connection.base_url.as_deref().unwrap()).unwrap();
        assert_eq!(root.with_v1(), "http://127.0.0.1:8080");
        let on = |used: &AppUse| used.enabled;
        assert!(!connection.apps.values().any(on), "a key reaches no App");
        let key = store.connection_key(&made).unwrap().unwrap();
        assert_eq!(key.expose_secret(), "sk-dictation");
        let chosen = store.resolve_model_default(ModelType::SpeechToText, Some(id));
        assert_eq!(chosen.unwrap().unwrap().1, "whisper-large");
        let others = store.resolve_model_default(ModelType::SpeechToText, None);
        assert!(others.unwrap().is_none(), "only Dictation was moved");
    }

    assert_eq!(
        Value::Object(app.plugin_runtime.settings.load(id)),
        json!({"language": "de"})
    );
    let (_, seen) = ask(&app, false, "GET", path, json!({})).await;
    assert_eq!(seen["offers"], json!([]));
    let twice = json!({"request_id": "m2", "plugin": id});
    let (status, _) = ask(&app, false, "POST", path, twice).await;
    assert_eq!(status, StatusCode::CONFLICT);
}
