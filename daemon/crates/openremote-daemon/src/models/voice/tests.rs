use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response as HttpResponse};
use axum::routing::post;
use openremote_core::{ConnectionKind, ConnectionModel, ModelChoice, WireFormat};
use tower::ServiceExt;

use super::*;
use crate::app::App;
use crate::models::listing;
use crate::models::routes::tests::app;

const KEY: &str = "sk-voice-secret";

/// What the fixture server was sent: path, authorization, body.
type Heard = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

/// A voice server that answers every upload with words, and every text with
/// audio. `status` other than 200 is given with the key in the answer.
async fn server(status: u16) -> (String, Heard) {
    let heard: Heard = Arc::default();
    let answer = |path: &'static str, heard: Heard| {
        post(move |headers: HeaderMap, body: Bytes| async move {
            let auth = headers.get("authorization");
            let auth = auth.and_then(|v| v.to_str().ok()).unwrap_or_default();
            let seen = (path.to_string(), auth.to_string(), body.to_vec());
            heard.lock().unwrap().push(seen);
            let status = StatusCode::from_u16(status).unwrap();
            if status != StatusCode::OK {
                return (status, format!("bad key {KEY}")).into_response();
            }
            if path == "speech" {
                return ([("content-type", "audio/mpeg")], "ID3 audio").into_response();
            }
            axum::Json(json!({"text": " hello there "})).into_response()
        })
    };
    let router = Router::new()
        .route(
            "/v1/audio/transcriptions",
            answer("transcriptions", Arc::clone(&heard)),
        )
        .route("/v1/audio/speech", answer("speech", Arc::clone(&heard)))
        .layer(axum::extract::DefaultBodyLimit::disable());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, heard)
}

fn plugin(runtime: &str, powers: &[&str]) -> InstalledPlugin {
    serde_json::from_value(json!({
        "name": "notes",
        "marketplace": "local",
        "runtime": runtime,
        "powers": powers,
        "source": {"kind": "folder", "path": "notes"},
        "scope": "machine",
        "installed_at": 0,
        "updated_at": 0,
    }))
    .unwrap()
}

fn voice_model(id: &str, model_type: ModelType) -> ConnectionModel {
    ConnectionModel {
        model_type,
        ..listing::unlisted(id)
    }
}

fn connect(app: &App, id: &str, base: &str) {
    let connection = Connection {
        id: id.to_string(),
        name: base.to_string(),
        kind: ConnectionKind::Server,
        base_url: Some(base.to_string()),
        models_path: None,
        default_model: None,
        auth_kind: EndpointAuthKind::Bearer,
        has_key: false,
        account_id: None,
        account_label: None,
        enabled: true,
        formats: vec![WireFormat::Transcribe, WireFormat::Speech],
        models: vec![
            voice_model("whisper-1", ModelType::SpeechToText),
            voice_model("whisper-large", ModelType::SpeechToText),
            voice_model("kokoro", ModelType::TextToSpeech),
        ],
        apps: Default::default(),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: 0,
        updated_at: 0,
    };
    let key = Some(EndpointSecret::new(KEY.to_string()));
    let mut store = lock_recovering(&app.store);
    store.put_connection(connection, key).unwrap();
}

fn choose(app: &App, kind: ModelType, plugin: Option<&str>, model: &str) {
    let choice = ModelChoice {
        connection_id: "voice".to_string(),
        model: model.to_string(),
    };
    let mut store = lock_recovering(&app.store);
    store.set_model_default(kind, plugin, Some(choice)).unwrap();
}

/// Asks as the console does for a plugin's frame. No answer may hold the key
/// or the server's address.
async fn ask(app: &Arc<App>, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(format!("/plugins/notes@local/{path}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let router = crate::plugin_runtime::js::routes().with_state(Arc::clone(app));
    let answer: HttpResponse = router.oneshot(request).await.unwrap();
    let status = answer.status();
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("sk-voice"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn install(app: &App, plugin: InstalledPlugin) {
    let mut store = lock_recovering(&app.store);
    store.put_installed_plugin(plugin).unwrap();
}

fn recording(bytes: &[u8]) -> Value {
    json!({"audio": STANDARD.encode(bytes), "mime": "audio/webm;codecs=opus",
           "language": "en", "prompt": "Tauri"})
}

#[tokio::test]
async fn a_plugin_without_the_power_reaches_no_model() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (base, heard) = server(200).await;
    connect(&app, "voice", &base);
    choose(&app, ModelType::SpeechToText, None, "whisper-1");
    choose(&app, ModelType::TextToSpeech, None, "kokoro");
    install(&app, plugin("js", &["microphone", "network"]));
    for (method, path, body) in [
        ("POST", "transcribe", recording(b"opus")),
        ("POST", "speak", json!({"text": "hi"})),
        ("GET", "voice/speech_to_text", json!({})),
    ] {
        let (status, _) = ask(&app, method, path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    // One power is not the other.
    install(&app, plugin("js", &["speech_to_text"]));
    let (status, _) = ask(&app, "POST", "speak", json!({"text": "hi"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn with_nothing_chosen_the_refusal_is_no_model_and_names_the_kind() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    install(&app, plugin("js", &["speech_to_text", "text_to_speech"]));
    for (method, path, body, kind) in [
        ("POST", "transcribe", recording(b"opus"), "speech_to_text"),
        ("GET", "voice/speech_to_text", json!({}), "speech_to_text"),
        ("POST", "speak", json!({"text": "hi"}), "text_to_speech"),
    ] {
        let (status, answer) = ask(&app, method, path, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}");
        assert_eq!(answer["code"], "no_model");
        assert_eq!(answer["kind"], kind);
    }
    let (status, _) = ask(&app, "GET", "voice/chat", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn words_and_audio_come_back_with_the_models_name_and_nothing_of_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (base, heard) = server(200).await;
    connect(&app, "voice", &base);
    choose(&app, ModelType::SpeechToText, None, "whisper-1");
    choose(&app, ModelType::TextToSpeech, None, "kokoro");
    install(&app, plugin("js", &["speech_to_text", "text_to_speech"]));

    let (status, answer) = ask(&app, "POST", "transcribe", recording(b"opus")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"text": "hello there", "model": "whisper-1"}));
    let (status, answer) = ask(&app, "POST", "speak", json!({"text": "hi"})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["mime"], "audio/mpeg");
    assert_eq!(answer["model"], "kokoro");
    let audio = STANDARD.decode(answer["audio"].as_str().unwrap()).unwrap();
    assert_eq!(audio, b"ID3 audio");

    let heard = heard.lock().unwrap();
    let bearer = format!("Bearer {KEY}");
    assert_eq!(
        (heard[0].0.as_str(), &heard[0].1),
        ("transcriptions", &bearer)
    );
    let upload = String::from_utf8_lossy(&heard[0].2);
    for part in [
        "name=\"model\"\r\n\r\nwhisper-1\r\n",
        "name=\"language\"\r\n\r\nen\r\n",
        "name=\"prompt\"\r\n\r\nTauri\r\n",
        "filename=\"speech.webm\"\r\nContent-Type: audio/webm\r\n\r\nopus\r\n",
    ] {
        assert!(upload.contains(part), "{part} is not in {upload}");
    }
    let spoken: Value = serde_json::from_slice(&heard[1].2).unwrap();
    assert_eq!(spoken["input"], "hi");
    assert_eq!(spoken["voice"], ANY_VOICE);
    // Both have answered a real request now.
    let store = lock_recovering(&app.store);
    let models = &store.connection("voice").unwrap().models;
    let tested: Vec<bool> = models.iter().map(|model| model.tested).collect();
    assert_eq!(tested, [true, false, true]);
}

#[tokio::test]
async fn a_plugins_own_choice_beats_the_default_and_never_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (base, _) = server(200).await;
    connect(&app, "voice", &base);
    choose(&app, ModelType::SpeechToText, None, "whisper-1");
    let own = Some("notes@local");
    choose(&app, ModelType::SpeechToText, own, "whisper-large");
    install(&app, plugin("js", &["speech_to_text"]));
    let (_, answer) = ask(&app, "POST", "transcribe", recording(b"opus")).await;
    assert_eq!(answer["model"], "whisper-large");
    let (_, answer) = ask(&app, "GET", "voice/speech_to_text", json!({})).await;
    assert_eq!(answer, json!({"model": "whisper-large"}));

    let mut off = lock_recovering(&app.store)
        .connection("voice")
        .unwrap()
        .clone();
    off.enabled = false;
    lock_recovering(&app.store)
        .put_connection(off, None)
        .unwrap();
    let (status, answer) = ask(&app, "POST", "transcribe", recording(b"opus")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["code"], "model_unavailable");
}

#[tokio::test]
async fn a_server_that_refuses_is_put_in_our_words() {
    for (given, expected) in [
        (401, StatusCode::CONFLICT),
        (404, StatusCode::CONFLICT),
        (413, StatusCode::PAYLOAD_TOO_LARGE),
        (429, StatusCode::BAD_GATEWAY),
        (500, StatusCode::BAD_GATEWAY),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let (base, _) = server(given).await;
        connect(&app, "voice", &base);
        choose(&app, ModelType::SpeechToText, None, "whisper-1");
        install(&app, plugin("js", &["speech_to_text"]));
        // `ask` checks that the key the server repeated is not passed on.
        let (status, _) = ask(&app, "POST", "transcribe", recording(b"opus")).await;
        assert_eq!(status, expected, "{given}");
    }
}

#[tokio::test]
async fn a_program_gets_the_same_calls_with_its_own_codes_and_a_smaller_limit() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (base, heard) = server(200).await;
    let runtime = &app.plugin_runtime;
    let id = "notes@local";
    install(&app, plugin("process", &["run_programs"]));
    let call = |method: &'static str, params: Value| runtime.answer(id, method, params);
    let refused = call("models/transcribe", recording(b"opus")).await;
    assert_eq!(refused.unwrap_err().code, -32003);

    install(&app, plugin("process", &["run_programs", "speech_to_text"]));
    let refused = call("models/transcribe", recording(b"opus")).await;
    assert_eq!(refused.unwrap_err().code, -32004);
    let refused = call("models/list", json!({})).await;
    assert_eq!(refused.unwrap_err().code, -32601);

    connect(&app, "voice", &base);
    choose(&app, ModelType::SpeechToText, None, "whisper-1");
    let kind = json!({"kind": "speech_to_text"});
    let chosen = call("models/chosen", kind).await.unwrap();
    assert_eq!(chosen["model"], "whisper-1");
    let long = vec![0u8; MOST_IN_A_LINE + 1];
    let refused = call("models/transcribe", recording(&long)).await;
    assert_eq!(refused.unwrap_err().code, -32602);
    assert!(heard.lock().unwrap().is_empty());
    let answer = call("models/transcribe", recording(b"opus")).await.unwrap();
    assert_eq!(answer["text"], "hello there");
}

#[test]
fn a_recording_is_held_to_its_limit_and_its_kind() {
    assert_eq!(MOST_IN_CONSOLE, 25 * 1024 * 1024);
    assert_eq!(PATIENCE.as_secs(), 300);
    let why = |params: Value, most| Recording::read(params, most).err().map(|r| r.why);
    assert_eq!(why(recording(&[0; 8]), 8), None);
    assert_eq!(why(recording(&[0; 9]), 8), Some(Why::TooLarge));
    assert_eq!(why(recording(&[0; 99]), 8), Some(Why::TooLarge));
    assert_eq!(why(recording(b""), 8), Some(Why::BadRequest));
    assert_eq!(why(json!({"audio": "%%%"}), 8), Some(Why::BadRequest));
    assert_eq!(why(json!({}), 8), Some(Why::BadRequest));
    let picture = json!({"audio": "AAAA", "mime": "image/png"});
    assert_eq!(why(picture, 8), Some(Why::BadRequest));
}
