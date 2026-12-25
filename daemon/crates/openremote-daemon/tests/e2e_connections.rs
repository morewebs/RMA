//! Connecting a model server: what a check finds in the servers people run,
//! what is saved from it, and that a key goes nowhere it should not.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use common::*;
use serde_json::{Value, json};

const KEY: &str = "fixture-key-1";

/// How a fixture model server behaves.
#[derive(Clone)]
struct Kind {
    /// Where its API is: `/v1`, or nothing.
    prefix: &'static str,
    formats: &'static [&'static str],
    /// The header it takes its key in. None takes no key.
    key: Option<&'static str>,
    models: &'static [&'static str],
    tools: Tools,
    /// Lists its models without a key.
    open_list: bool,
    hangs: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Tools {
    Works,
    /// Answers in words.
    Ignored,
    /// Refuses a request that has tools.
    Refused,
}

const PLAIN: Kind = Kind {
    prefix: "/v1",
    formats: &["chat/completions"],
    key: None,
    models: &["qwen-coder", "qwen-chat"],
    tools: Tools::Works,
    open_list: false,
    hangs: false,
};

/// (path, key header as sent) of every request that arrived.
type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

async fn server(kind: Kind) -> (String, Seen) {
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    let app = axum::Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (kind, log) = (kind.clone(), Arc::clone(&log));
            async move { answer(&kind, &log, &method, &uri, &headers, &body).await }
        },
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address").to_string();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (address, seen)
}

async fn answer(
    kind: &Kind,
    seen: &Seen,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &[u8],
) -> Response {
    let sent = ["authorization", "x-api-key"].into_iter().find_map(|name| {
        let value = headers.get(name)?.to_str().ok()?;
        Some(format!("{name}: {value}"))
    });
    seen.lock()
        .unwrap()
        .push((uri.path().to_string(), sent.clone()));
    if kind.hangs {
        std::future::pending::<()>().await;
    }
    let missing = || (StatusCode::NOT_FOUND, "404 page not found").into_response();
    let Some(path) = uri.path().strip_prefix(kind.prefix) else {
        return missing();
    };
    let path = path.trim_start_matches('/');
    let lists = path == "models" && method == Method::GET;
    if !lists && !(kind.formats.contains(&path) && method == Method::POST) {
        return missing();
    }
    let wanted = kind.key.map(|header| match header {
        "authorization" => format!("authorization: Bearer {KEY}"),
        other => format!("{other}: {KEY}"),
    });
    if wanted.is_some() && sent != wanted && !(lists && kind.open_list) {
        let error = json!({"error": {"message": format!("bad key {sent:?}")}});
        return (StatusCode::UNAUTHORIZED, axum::Json(error)).into_response();
    }
    if lists {
        let models: Vec<Value> = kind.models.iter().map(|id| json!({"id": id})).collect();
        return axum::Json(json!({"object": "list", "data": models})).into_response();
    }
    let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if body["model"].is_null() {
        let error = json!({"error": {"message": "model is required"}});
        return (StatusCode::BAD_REQUEST, axum::Json(error)).into_response();
    }
    if body["model"] == "broken" {
        let error = json!({"error": {"message": "this model could not be loaded"}});
        return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(error)).into_response();
    }
    let asks_tool = body["tools"].is_array();
    if asks_tool && kind.tools == Tools::Refused {
        let error = json!({"error": {"message": "this model does not support tools"}});
        return (StatusCode::BAD_REQUEST, axum::Json(error)).into_response();
    }
    axum::Json(reply(path, asks_tool && kind.tools == Tools::Works)).into_response()
}

/// A whole answer in one of the three formats.
fn reply(path: &str, calls: bool) -> Value {
    let arguments = json!({"word": "ready"});
    match (path, calls) {
        ("messages", true) => json!({"type": "message", "role": "assistant", "content": [
            {"type": "tool_use", "id": "t", "name": "rma_check", "input": arguments}],
            "stop_reason": "tool_use"}),
        ("messages", false) => json!({"type": "message", "role": "assistant",
            "content": [{"type": "text", "text": "ready"}], "stop_reason": "end_turn"}),
        ("responses", true) => json!({"id": "r", "status": "completed", "output": [
            {"type": "function_call", "id": "f", "call_id": "c", "name": "rma_check",
             "arguments": arguments.to_string()}]}),
        ("responses", false) => json!({"id": "r", "status": "completed", "output": [
            {"type": "message", "id": "m", "role": "assistant",
             "content": [{"type": "output_text", "text": "ready"}]}]}),
        (_, true) => json!({"choices": [{"index": 0, "finish_reason": "tool_calls",
            "message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c", "type": "function", "function":
                    {"name": "rma_check", "arguments": arguments.to_string()}}]}}]}),
        (_, false) => json!({"choices": [{"index": 0, "finish_reason": "stop",
            "message": {"role": "assistant", "content": "ready"}}]}),
    }
}

/// Runs one check to its end. No answer on the way may hold the key.
async fn check(daemon: &TestDaemon, body: Value) -> (String, Value) {
    let started = call(daemon, "POST", "/connections/checks", Some(body)).await;
    assert_eq!(started.status, 200, "{}", started.raw);
    let id = started.body["check_id"].as_str().expect("id").to_string();
    for _ in 0..300 {
        let answer = call(daemon, "GET", &format!("/connections/checks/{id}"), None).await;
        assert_eq!(answer.status, 200, "{}", answer.raw);
        assert!(!answer.raw.contains(KEY), "{}", answer.raw);
        if answer.body["done"] == true {
            return (id, answer.body);
        }
        assert_eq!(answer.body["draft"], Value::Null, "no draft before the end");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the check never finished");
}

fn failed(answer: &Value) -> Option<&str> {
    let steps = answer["steps"].as_array().expect("steps");
    let step = steps.iter().find(|step| step["state"] == "failed")?;
    assert!(step["message"].is_string(), "{step}");
    step["id"].as_str()
}

async fn save(daemon: &TestDaemon, request: &str, check: &str, name: &str, extra: Value) -> Reply {
    let mut body = json!({"request_id": request, "check_id": check, "name": name});
    for (key, value) in extra.as_object().into_iter().flatten() {
        body[key] = value.clone();
    }
    call(daemon, "POST", "/connections", Some(body)).await
}

#[tokio::test]
async fn each_format_alone_is_found_with_or_without_v1() {
    let daemon = start_daemon(&[]).await;
    for (route, format, claude, codex) in [
        ("messages", "messages", "ready", "unsupported"),
        ("responses", "responses", "translated", "ready"),
        ("chat/completions", "chat", "translated", "translated"),
    ] {
        let formats: &'static [&'static str] = match route {
            "messages" => &["messages"],
            "responses" => &["responses"],
            _ => &["chat/completions"],
        };
        let (address, seen) = server(Kind { formats, ..PLAIN }).await;
        for typed in [
            address.clone(),
            format!("http://{address}/v1/"),
            format!(" \"http://{address}/v1/chat/completions\" "),
        ] {
            let (_, answer) = check(&daemon, json!({"address": typed})).await;
            assert_eq!(failed(&answer), None, "{typed}: {answer}");
            let draft = &answer["draft"];
            assert_eq!(draft["base_url"], format!("http://{address}/v1"));
            assert_eq!(draft["formats"], json!([format]));
            assert_eq!(draft["auth_kind"], "none");
            assert_eq!(draft["apps"]["claude"]["state"], claude);
            assert_eq!(draft["apps"]["codex"]["state"], codex);
            assert_eq!(draft["apps"]["opencode"]["state"], "ready");
            assert_eq!(draft["models"][0]["tested"], true);
            assert_eq!(draft["models"][0]["tools"], true);
            assert_eq!(draft["models"][1]["tested"], false);
            assert!(draft.get("id").is_none());
        }
        assert!(
            seen.lock().unwrap().iter().all(|(_, key)| key.is_none()),
            "a server without a key was sent one"
        );
    }
}

#[tokio::test]
async fn a_server_without_v1_is_found_and_keeps_working() {
    let daemon = start_daemon(&[]).await;
    let (address, seen) = server(Kind {
        prefix: "",
        ..PLAIN
    })
    .await;
    let (id, answer) = check(&daemon, json!({"address": format!("{address}/v1")})).await;
    assert_eq!(failed(&answer), None, "{answer}");
    let saved = save(&daemon, "s", &id, "Bare", json!({})).await;
    assert_eq!(saved.status, 200, "{}", saved.raw);
    seen.lock().unwrap().clear();
    let connection = json!({"connection_id": saved.body["id"]});
    let (_, again) = check(&daemon, connection).await;
    assert_eq!(failed(&again), None, "{again}");
    // The place that worked is asked first the next time.
    assert_eq!(seen.lock().unwrap()[0].0, "/models");
}

#[tokio::test]
async fn a_key_is_cleaned_and_sent_the_way_the_server_takes_it() {
    let daemon = start_daemon(&[]).await;
    for (header, kind) in [("authorization", "bearer"), ("x-api-key", "api_key")] {
        for open_list in [false, true] {
            let (address, _) = server(Kind {
                key: Some(header),
                open_list,
                ..PLAIN
            })
            .await;
            let pasted = format!("  Bearer {KEY}\r\n");
            let (id, answer) = check(&daemon, json!({"address": address, "key": pasted})).await;
            assert_eq!(failed(&answer), None, "{header} {open_list}: {answer}");
            assert_eq!(answer["draft"]["auth_kind"], kind);
            assert_eq!(answer["draft"]["has_key"], true);
            let name = format!("{kind} {open_list}");
            let saved = save(&daemon, &name, &id, &name, json!({})).await;
            assert_eq!(saved.status, 200, "{}", saved.raw);
            assert!(!saved.raw.contains(KEY));

            for body in [
                json!({"address": address}),
                json!({"address": address, "key": "wrong"}),
            ] {
                let (_, refused) = check(&daemon, body).await;
                assert_eq!(failed(&refused), Some("key"), "{refused}");
                assert!(!refused.to_string().contains("wrong"), "{refused}");
            }
        }
    }
    let listed = call(&daemon, "GET", "/connections", None).await;
    assert_eq!(listed.body["connections"].as_array().map(Vec::len), Some(4));
    assert!(!listed.raw.contains(KEY));
    let state = std::fs::read_to_string(daemon.data_dir().join("connections.json")).unwrap();
    assert!(!state.contains(KEY));
}

#[tokio::test]
async fn a_failed_step_is_named_and_the_rest_are_skipped() {
    let daemon = start_daemon(&[]).await;
    let closed = "127.0.0.1:9".to_string();
    let (_, answer) = check(&daemon, json!({"address": closed})).await;
    assert_eq!(failed(&answer), Some("reach"));
    assert_eq!(answer["steps"][4]["state"], "skipped");

    let (address, _) = server(Kind {
        models: &[],
        ..PLAIN
    })
    .await;
    let (_, answer) = check(&daemon, json!({"address": address})).await;
    assert_eq!(failed(&answer), Some("models"), "{answer}");

    let (address, _) = server(Kind {
        formats: &[],
        ..PLAIN
    })
    .await;
    let (_, answer) = check(&daemon, json!({"address": address})).await;
    assert_eq!(failed(&answer), Some("reply"), "{answer}");

    for tools in [Tools::Ignored, Tools::Refused] {
        let (address, _) = server(Kind { tools, ..PLAIN }).await;
        let (_, answer) = check(&daemon, json!({"address": address})).await;
        assert_eq!(failed(&answer), Some("tools"), "{answer}");
        assert_eq!(answer["steps"][3]["state"], "ok");
        assert_eq!(answer["draft"]["models"][0]["tools"], false);
        assert_eq!(answer["draft"]["apps"]["pi"]["state"], "failed");
    }
}

#[tokio::test]
async fn a_server_that_never_answers_fails_after_ten_seconds() {
    let daemon = start_daemon(&[]).await;
    let (address, _) = server(Kind {
        hangs: true,
        ..PLAIN
    })
    .await;
    let started = std::time::Instant::now();
    let (_, answer) = check(&daemon, json!({"address": address})).await;
    assert_eq!(failed(&answer), Some("reach"), "{answer}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[tokio::test]
async fn a_server_with_only_voice_models_sends_no_message() {
    let daemon = start_daemon(&[]).await;
    let (address, seen) = server(Kind {
        models: &["whisper-1"],
        ..PLAIN
    })
    .await;
    let (id, answer) = check(&daemon, json!({"address": address})).await;
    assert_eq!(failed(&answer), None);
    assert_eq!(answer["steps"][3]["state"], "skipped");
    assert_eq!(answer["draft"]["formats"], json!(["transcribe"]));
    assert_eq!(answer["draft"]["apps"]["claude"]["state"], "unsupported");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(path, _)| path == "/v1/models")
    );

    let saved = save(&daemon, "v", &id, "Voice", json!({})).await;
    let choice = json!({"connection_id": saved.body["id"], "model": "whisper-1"});
    let body = json!({"request_id": "d", "kind": "speech_to_text", "choice": choice});
    let set = call(&daemon, "PUT", "/model-defaults", Some(body)).await;
    assert_eq!(set.status, 200, "{}", set.raw);
    let defaults = call(&daemon, "GET", "/model-defaults", None).await.body;
    assert_eq!(
        defaults,
        json!({"speech_to_text": choice, "text_to_speech": null, "plugins": {}})
    );
    let body = json!({"request_id": "d2", "kind": "speech_to_text", "choice": null});
    let cleared = call(&daemon, "PUT", "/model-defaults", Some(body)).await;
    assert_eq!(cleared.body["speech_to_text"], Value::Null);
}

#[tokio::test]
async fn a_connection_is_saved_once_changed_and_removed() {
    let daemon = start_daemon(&[]).await;
    let (address, _) = server(Kind {
        tools: Tools::Ignored,
        ..PLAIN
    })
    .await;
    let (id, _) = check(&daemon, json!({"address": address})).await;
    let unnamed = save(&daemon, "a", &id, " ", json!({})).await;
    assert_eq!(unnamed.status, 400, "{}", unnamed.raw);
    let extra = json!({"use_anyway": true, "apps": {"pi": {"enabled": false}}});
    let saved = save(&daemon, "b", &id, "Mine", extra.clone()).await;
    assert_eq!(saved.status, 200, "{}", saved.raw);
    // Used although it failed: offered as not tested, and the failure stays.
    assert_eq!(saved.body["apps"]["claude"]["state"], "untested");
    assert_eq!(saved.body["apps"]["pi"]["enabled"], false);
    assert_eq!(saved.body["last_check"]["ok"], false);
    let repeated = save(&daemon, "b", &id, "Mine", extra).await;
    assert_eq!(repeated.body, saved.body);
    let late = save(&daemon, "c", &id, "Mine 2", json!({})).await;
    assert_eq!(late.status, 404, "{}", late.raw);

    let path = format!("/connections/{}", saved.body["id"].as_str().unwrap());
    let change = |request: &str, body: Value| {
        let mut body = body;
        body["request_id"] = json!(request);
        body
    };
    let body = change(
        "p1",
        json!({"name": "Ours", "apps": {"claude": {"is_default": true}}}),
    );
    let changed = call(&daemon, "PATCH", &path, Some(body)).await;
    assert_eq!(changed.body["name"], "Ours", "{}", changed.raw);
    assert_eq!(changed.body["apps"]["claude"]["is_default"], true);
    let body = change("p2", json!({"apps": {"pi": {"is_default": true}}}));
    let refused = call(&daemon, "PATCH", &path, Some(body)).await;
    assert_eq!(refused.status, 409, "{}", refused.raw);
    let body = change(
        "p3",
        json!({"model_types": {"qwen-chat": "text_to_speech"}}),
    );
    let typed = call(&daemon, "PATCH", &path, Some(body)).await;
    assert_eq!(typed.body["models"][1]["type"], "text_to_speech");

    // Another check keeps the person's own choices.
    let connection = json!({"connection_id": saved.body["id"]});
    let (_, again) = check(&daemon, connection).await;
    let draft = &again["draft"];
    assert_eq!(draft["name"], "Ours");
    assert_eq!(draft["models"][1]["type"], "text_to_speech");
    assert_eq!(draft["apps"]["pi"]["enabled"], false);

    // The older route shows the same record.
    let old = call(&daemon, "GET", "/model-endpoints?harness=claude", None).await;
    assert_eq!(old.body[0]["name"], "Ours", "{}", old.raw);

    let gone = call(&daemon, "DELETE", &format!("{path}?request_id=x"), None).await;
    assert_eq!(gone.body, json!({"removed": saved.body["id"]}));
    let listed = call(&daemon, "GET", "/connections", None).await;
    assert_eq!(listed.body["connections"], json!([]));
    assert_eq!(
        listed.body["chatgpt_sharing"],
        json!({"on": true, "reason": null})
    );
}

#[tokio::test]
async fn one_failing_model_leaves_what_is_known_of_its_server() {
    let daemon = start_daemon(&[]).await;
    let (address, _) = server(Kind {
        models: &["qwen-coder", "broken"],
        ..PLAIN
    })
    .await;
    let (id, _) = check(&daemon, json!({"address": address})).await;
    let saved = save(&daemon, "s", &id, "Office", json!({})).await;
    assert_eq!(saved.body["apps"]["claude"]["state"], "translated");
    let body = json!({"connection_id": saved.body["id"], "model": "broken"});
    let (_, answer) = check(&daemon, body).await;
    assert_eq!(failed(&answer), Some("reply"), "{answer}");
    let now = &answer["draft"];
    assert_eq!(now["formats"], json!(["chat"]));
    assert_eq!(now["apps"], saved.body["apps"]);
    // The test above says what failed; the server itself still works.
    assert_eq!(now["last_check"], saved.body["last_check"]);
    assert_eq!(now["models"][0]["tested"], true);
    assert_eq!(now["models"][1]["tested"], false);
}

#[tokio::test]
async fn an_older_endpoint_lists_its_models_without_a_test() {
    let daemon = start_daemon(&[]).await;
    let (address, seen) = server(PLAIN).await;
    let body = json!({"request_id": "1", "id": "e-1", "harness": "claude", "name": "Office",
        "base_url": format!("http://{address}"), "auth_kind": "none"});
    let made = call(&daemon, "POST", "/model-endpoints", Some(body)).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    for _ in 0..100 {
        let listed = call(&daemon, "GET", "/connections", None).await;
        let entry = &listed.body["connections"][0];
        if entry["models"].as_array().is_some_and(|m| m.len() == 2) {
            assert!(entry.get("last_check").is_none(), "{entry}");
            assert_eq!(entry["apps"]["claude"]["state"], "untested");
            let seen = seen.lock().unwrap();
            assert!(seen.iter().all(|(path, _)| path.ends_with("/models")));
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the models were never listed");
}

#[tokio::test]
async fn an_older_edit_cannot_send_the_saved_key_somewhere_new() {
    let daemon = start_daemon(&[]).await;
    let (address, _) = server(Kind {
        key: Some("authorization"),
        ..PLAIN
    })
    .await;
    let (elsewhere, seen) = server(PLAIN).await;
    let endpoint = |request: &str, base: &str, extra: Value| {
        let mut body = json!({
            "request_id": request, "id": "e-1", "harness": "claude", "name": "Office",
            "base_url": base, "auth_kind": "bearer",
        });
        for (key, value) in extra.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
        Some(body)
    };
    let here = format!("http://{address}");
    let there = format!("http://{elsewhere}");
    let path = "/model-endpoints";
    let body = endpoint("1", &here, json!({"key": format!("Bearer {KEY}")}));
    let made = call(&daemon, "POST", path, body).await;
    assert_eq!(made.status, 201, "{}", made.raw);
    let models = call(&daemon, "GET", "/model-endpoints/e-1/models", None).await;
    assert_eq!(models.status, 200, "{}", models.raw);

    for (request, base, extra) in [
        ("2", &there, json!({})),
        (
            "3",
            &here,
            json!({"models_path": format!("{there}/v1/models")}),
        ),
    ] {
        let moved = call(&daemon, "POST", path, endpoint(request, base, extra)).await;
        assert_eq!(moved.status, 400, "{}", moved.raw);
    }
    // The same server under another path keeps its key.
    let body = endpoint("4", &format!("{here}/v1"), json!({"name": "Renamed"}));
    let renamed = call(&daemon, "POST", path, body).await;
    assert_eq!(renamed.status, 201, "{}", renamed.raw);
    let body = endpoint("5", &there, json!({"key": "another"}));
    let moved = call(&daemon, "POST", path, body).await;
    assert_eq!(moved.status, 201, "{}", moved.raw);
    call(&daemon, "GET", "/model-endpoints/e-1/models", None).await;
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    assert!(
        seen.iter()
            .all(|(_, key)| key.as_deref() == Some("authorization: Bearer another"))
    );
}

#[tokio::test]
async fn an_address_with_a_password_is_refused_without_repeating_it() {
    let daemon = start_daemon(&[]).await;
    let body = json!({"address": "http://me:hunter2@localhost:4000"});
    let refused = call(&daemon, "POST", "/connections/checks", Some(body)).await;
    assert_eq!(refused.status, 400);
    assert!(!refused.raw.contains("hunter2"), "{}", refused.raw);
    let refused = call(&daemon, "GET", "/connections/checks/none", None).await;
    assert_eq!(refused.status, 404);
}
