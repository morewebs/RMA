use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::bots::secrets::{FileSecretStore, SecretRedactor};

const TOKEN: &str = "features-test-token";

fn assemble(dir: &std::path::Path) -> Arc<App> {
    let store = Arc::new(std::sync::Mutex::new(
        openremote_core::Store::open(dir.to_path_buf()).expect("store"),
    ));
    let supervisor = crate::supervisor::Supervisor::new(
        Arc::clone(&store),
        crate::registry::HarnessRegistry::none(),
    );
    App::assemble(
        crate::app::AppOptions {
            data_dir: dir.to_path_buf(),
            token: TOKEN.to_string(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        store,
        supervisor,
    )
}

fn hub_parts(dir: &std::path::Path) -> HubParts {
    HubParts {
        data_dir: dir.to_path_buf(),
        secrets: Arc::new(FileSecretStore::in_data_dir(dir)),
        redactor: Arc::new(SecretRedactor::new()),
        notify: Arc::new(|_, _| {}),
    }
}

async fn call(
    router: &axum::Router,
    method: Method,
    uri: &str,
    bearer: bool,
    body: Option<Value>,
) -> (StatusCode, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if bearer {
        req = req.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
    }
    let req = match body {
        Some(body) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[test]
fn every_registered_feature_has_a_valid_unique_id() {
    let mut seen = Vec::new();
    for reg in registry() {
        check_id(reg.id).unwrap();
        assert!(!seen.contains(&reg.id), "'{}' is registered twice", reg.id);
        seen.push(reg.id);
    }
    // The OpenAPI parts of every feature are objects, so they join the document.
    for reg in registry() {
        let part = (reg.openapi)();
        assert!(part.paths.is_object(), "{} paths", reg.id);
        assert!(part.schemas.is_object(), "{} schemas", reg.id);
    }
}

#[test]
fn ids_that_could_leave_the_folder_or_collide_are_left_out() {
    for bad in [
        "", "Pulse", "1pulse", "-pulse", "pul se", "pulse/x", "..", "pulse_x",
    ] {
        assert!(check_id(bad).is_err(), "{bad:?}");
    }
    assert!(check_id(&"a".repeat(41)).is_err());
    assert!(check_id("pulse-2").is_ok());

    fn nothing(_: FeatureContext) -> Mounted {
        Mounted::new()
    }
    let list = [
        Registration {
            id: "pulse",
            mount: nothing,
            openapi: OpenApiPart::none,
        },
        Registration {
            id: "Bad Id",
            mount: nothing,
            openapi: OpenApiPart::none,
        },
        Registration {
            id: "pulse",
            mount: nothing,
            openapi: OpenApiPart::none,
        },
    ];
    let tmp = tempfile::TempDir::new().unwrap();
    let features = Features::mount_all(list.iter(), &hub_parts(tmp.path()));
    assert_eq!(features.ids(), vec!["pulse"]);
}

#[tokio::test]
async fn features_route_needs_the_token_and_lists_what_is_mounted() {
    let tmp = tempfile::TempDir::new().unwrap();
    let app = assemble(tmp.path());
    let console = crate::http::router(Arc::clone(&app));

    for (method, uri) in [
        (Method::GET, "/features"),
        (Method::GET, "/hub-probe"),
        (Method::PUT, "/hub-probe/note"),
        (Method::PUT, "/hub-probe/key"),
        (Method::DELETE, "/hub-probe/key"),
        (Method::GET, "/hub-probe/daemon"),
    ] {
        let (status, _) = call(&console, method.clone(), uri, false, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }

    let (status, body) = call(&console, Method::GET, "/features", true, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        listed,
        json!({ "features": [{ "id": "hub-probe", "loops": ["tick"] }] })
    );
}

#[tokio::test]
async fn other_devices_reach_no_feature_route_without_a_peer_row() {
    let tmp = tempfile::TempDir::new().unwrap();
    let app = assemble(tmp.path());
    let peer = crate::http::peer_router(Arc::clone(&app));
    for (method, uri) in [
        (Method::GET, "/features"),
        (Method::GET, "/hub-probe"),
        (Method::PUT, "/hub-probe/note"),
        (Method::PUT, "/hub-probe/key"),
        (Method::GET, "/hub-probe/daemon"),
    ] {
        // With or without the console's token: the mesh never carries it,
        // and the gate answers by route alone.
        for bearer in [false, true] {
            let (status, _) = call(&peer, method.clone(), uri, bearer, None).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
}

#[tokio::test]
async fn a_feature_module_serves_its_routes_folder_secrets_and_signal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let app = assemble(tmp.path());
    let console = crate::http::router(Arc::clone(&app));

    let (status, body) = call(&console, Method::GET, "/hub-probe", true, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let first: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(first["id"], "hub-probe");
    assert_eq!(first["note"], Value::Null);
    assert_eq!(first["key_set"], false);

    // The feature's folder, written privately, and the console told.
    let rev = app.supervisor.workspace_rev();
    let (status, _) = call(
        &console,
        Method::PUT,
        "/hub-probe/note",
        true,
        Some(json!({ "note": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(app.supervisor.workspace_rev() > rev, "data_changed fired");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("features/hub-probe/note.txt")).unwrap(),
        "hello"
    );

    // A secret: stored encrypted, reported as set, its value never sent.
    let value = "sk-live-feature-secret-0123456789";
    let (status, body) = call(
        &console,
        Method::PUT,
        "/hub-probe/key",
        true,
        Some(json!({ "value": value })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains(value));
    let (_, body) = call(&console, Method::GET, "/hub-probe", true, None).await;
    assert!(!body.contains(value));
    let now: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(now["note"], "hello");
    assert_eq!(now["key_set"], true);
    let raw = std::fs::read_to_string(tmp.path().join("bots-secrets.json")).unwrap();
    assert!(!raw.contains(value), "stored encrypted");
    assert!(
        app.bots
            .secrets
            .list_refs()
            .unwrap()
            .contains(&"rma/features/hub-probe/api-key".to_string())
    );
    assert_eq!(
        app.bots.redactor.redact(&format!("key {value}")),
        "key [REDACTED]"
    );
    let (_, body) = call(&console, Method::DELETE, "/hub-probe/key", true, None).await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["removed"],
        true
    );

    // A route over the whole daemon's state.
    let (status, body) = call(&console, Method::GET, "/hub-probe/daemon", true, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["started_at_ms"],
        app.started_at_ms
    );

    // The background loop started with the daemon's own loops.
    assert_eq!(app.features.running_loops(), 1);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let (_, body) = call(&console, Method::GET, "/hub-probe", true, None).await;
    let ticks = serde_json::from_str::<Value>(&body).unwrap()["ticks"]
        .as_u64()
        .unwrap();
    assert!(ticks > 0, "the loop ran");
    assert_eq!(app.features.spawn(), 0, "a second spawn starts nothing");
}

#[test]
fn feature_paths_join_the_openapi_document() {
    let doc = crate::openapi::spec_json();
    assert!(doc["paths"]["/features"]["get"].is_object());
    assert!(doc["paths"]["/hub-probe"]["get"].is_object());
    assert!(doc["components"]["schemas"]["FeatureListResponse"].is_object());
    assert!(doc["components"]["schemas"]["HubProbeStatus"].is_object());
}

static LOOP_ENDED: AtomicUsize = AtomicUsize::new(0);

struct EndsWithLoop;

impl Drop for EndsWithLoop {
    fn drop(&mut self) {
        LOOP_ENDED.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn loops_end_when_the_hub_drops() {
    fn mount(_: FeatureContext) -> Mounted {
        Mounted::new().background("wait", || async {
            let _guard = EndsWithLoop;
            std::future::pending::<()>().await;
        })
    }
    let list = [Registration {
        id: "waiter",
        mount,
        openapi: OpenApiPart::none,
    }];
    let tmp = tempfile::TempDir::new().unwrap();
    let features = Features::mount_all(list.iter(), &hub_parts(tmp.path()));
    assert_eq!(features.running_loops(), 0, "nothing runs before spawn");
    assert_eq!(features.spawn(), 1);
    tokio::task::yield_now().await;
    assert_eq!(features.running_loops(), 1);
    assert_eq!(LOOP_ENDED.load(Ordering::SeqCst), 0);
    drop(features);
    for _ in 0..20 {
        if LOOP_ENDED.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(LOOP_ENDED.load(Ordering::SeqCst), 1, "the loop was aborted");
}
