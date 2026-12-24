use super::*;
use crate::ids::DeviceId;
use crate::store::STATE_SCHEMA_VERSION;
use crate::store::tests::{endpoint, session, tempdir};
use serde_json::{Value, json};

const KEY: &str = "fake-key-for-tests";

fn state_json(dir: &Path) -> Value {
    serde_json::from_slice(&fs::read(dir.join("state.json")).unwrap()).unwrap()
}

fn old_endpoint(id: &str, harness: &str, name: &str, is_default: bool) -> ModelEndpoint {
    let mut entry = endpoint(id, harness, name);
    entry.key = Some(EndpointSecret::new(KEY.into()));
    entry.is_default = is_default;
    entry
}

/// A data folder as an RMA from before connections left it.
fn old_data(endpoints: &[ModelEndpoint], sessions: &[Session], extra: &[(&str, Value)]) -> PathBuf {
    let dir = tempdir();
    let endpoints: BTreeMap<_, _> = endpoints.iter().map(|e| (e.id.clone(), e)).collect();
    let sessions: BTreeMap<_, _> = sessions.iter().map(|s| (s.id, s)).collect();
    let mut state = json!({
        "schema_version": 1,
        "sessions": sessions,
        "decisions": {},
        "receipts": {},
        "model_endpoints": endpoints,
    });
    for (field, value) in extra {
        state[*field] = value.clone();
    }
    fs::write(dir.join("state.json"), state.to_string()).unwrap();
    dir
}

fn server(id: &str, name: &str, apps: &[&str]) -> Connection {
    Connection {
        id: id.into(),
        name: name.into(),
        kind: ConnectionKind::Server,
        base_url: Some("http://localhost:4000".into()),
        models_path: None,
        default_model: None,
        auth_kind: EndpointAuthKind::None,
        has_key: false,
        account_id: None,
        account_label: None,
        enabled: true,
        formats: vec![WireFormat::Messages],
        models: Vec::new(),
        apps: apps
            .iter()
            .map(|app| {
                let used = AppUse {
                    enabled: true,
                    ..AppUse::default()
                };
                (app.to_string(), used)
            })
            .collect(),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: 0,
        updated_at: 0,
    }
}

fn keyed(id: &str, name: &str) -> Connection {
    Connection {
        auth_kind: EndpointAuthKind::Bearer,
        ..server(id, name, &["claude"])
    }
}

fn secret(value: &str) -> Option<EndpointSecret> {
    Some(EndpointSecret::new(value.into()))
}

fn saved_key(store: &Store, id: &str) -> Option<String> {
    store
        .connection_key(id)
        .unwrap()
        .map(|key| key.expose_secret().to_string())
}

#[test]
fn old_endpoints_become_connections_with_their_ids_and_keys() {
    let dir = old_data(
        &[
            old_endpoint("e-claude", "claude", "Office", true),
            old_endpoint("e-codex", "codex", "Office", true),
            old_endpoint("e-grok", "grok", "Lab", true),
        ],
        &[],
        &[],
    );
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(store.connections().len(), 3);

    let claude = store.connection("e-claude").unwrap();
    assert_eq!(claude.name, "Office");
    assert_eq!(claude.apps.keys().collect::<Vec<_>>(), ["claude"]);
    assert!(claude.is_on_for("claude") && claude.is_default_for("claude"));
    assert_eq!(claude.formats, [WireFormat::Messages]);
    for (id, app) in [("e-codex", "codex"), ("e-grok", "grok")] {
        let connection = store.connection(id).unwrap();
        assert!(!connection.enabled, "{id}");
        assert!(!connection.apps[app].is_default, "{id}");
        assert!(store.resolve_connection(app, None).unwrap().is_none());
    }
    for id in ["e-claude", "e-codex", "e-grok"] {
        assert_eq!(saved_key(&store, id).as_deref(), Some(KEY), "{id}");
    }

    // The keys left the state file, and the new files hold none in a record.
    for file in ["state.json", "connections.json"] {
        let raw = fs::read_to_string(dir.join(file)).unwrap();
        assert!(!raw.contains(KEY), "{file}");
    }
    assert_eq!(state_json(&dir)["model_endpoints"], json!({}));
    #[cfg(windows)]
    {
        let sealed = fs::read(dir.join("connections/e-claude.key")).unwrap();
        assert!(!sealed.windows(KEY.len()).any(|w| w == KEY.as_bytes()));
    }

    // A second start changes nothing.
    drop(store);
    let again = Store::open(dir).unwrap();
    assert_eq!(again.connections().len(), 3);
    assert_eq!(saved_key(&again, "e-claude").as_deref(), Some(KEY));
}

#[test]
fn the_older_endpoint_views_still_come_out_right() {
    let mut office = old_endpoint("e-1", "claude", "Office", true);
    office.default_model = Some("my-model".into());
    office.models_path = Some("v1/models".into());
    let before = serde_json::to_value(office.view()).unwrap();
    let dir = old_data(
        &[office, old_endpoint("e-2", "codex", "Lab", true)],
        &[],
        &[],
    );
    let store = Store::open(dir).unwrap();
    assert_eq!(
        serde_json::to_value(store.model_endpoint("e-1").unwrap().view()).unwrap(),
        before
    );
    let codex = store.model_endpoints(Some("codex"));
    assert_eq!(codex.len(), 1);
    assert_eq!(codex[0].harness, "codex");
    assert!(!codex[0].enabled && !codex[0].is_default);
    assert_eq!(store.model_endpoints(None).len(), 2);
}

#[test]
fn an_existing_chat_is_fixed_once_to_the_default_it_resolved_to() {
    let claude = session();
    let mut codex = session();
    codex.harness = "codex".into();
    let mut named = session();
    named.endpoint_id = Some("e-2".into());
    let dir = old_data(
        &[
            old_endpoint("e-1", "claude", "One", true),
            old_endpoint("e-2", "claude", "Two", false),
            old_endpoint("e-3", "codex", "Three", true),
        ],
        &[claude.clone(), codex.clone(), named.clone()],
        &[],
    );
    let source = |store: &Store, id: &SessionId| store.session(id).unwrap().endpoint_id.clone();
    let mut store = Store::open(dir.clone()).unwrap();
    assert_eq!(source(&store, &claude.id).as_deref(), Some("e-1"));
    assert_eq!(source(&store, &named.id).as_deref(), Some("e-2"));
    // The Codex default never worked, so its chats go to Codex itself.
    assert_eq!(source(&store, &codex.id), None);

    // Once: a chat moved to the App's own provider stays there.
    store
        .set_session_source(&claude.id, Some(APP_SOURCE), None)
        .unwrap();
    drop(store);
    let store = Store::open(dir).unwrap();
    assert_eq!(source(&store, &claude.id), None);
    let stored = store.session(&claude.id).unwrap();
    assert!(store.chat_connection(stored).unwrap().is_none());
    assert_eq!(
        store
            .resolve_connection("claude", None)
            .unwrap()
            .unwrap()
            .id,
        "e-1"
    );
}

#[test]
fn a_synced_chat_tells_other_devices_and_a_copy_is_left_alone() {
    let here = DeviceId::new();
    let mut mine = session();
    mine.executor = Some(here);
    let mut copy = session();
    copy.executor = Some(DeviceId::new());
    let dir = old_data(
        &[old_endpoint("e-1", "claude", "One", true)],
        &[mine.clone(), copy.clone()],
        &[("this_device", json!(here))],
    );
    let store = Store::open(dir).unwrap();
    assert!(store.session(&copy.id).unwrap().endpoint_id.is_none());
    let told = store
        .events_after(&mine.id, None)
        .unwrap()
        .into_iter()
        .any(|event| {
            matches!(event.payload, EventPayload::SessionUpdated { session }
                if session.endpoint_id.as_deref() == Some("e-1"))
        });
    assert!(told);
}

#[test]
fn a_key_that_cannot_be_protected_leaves_the_old_record_and_moves_later() {
    let dir = old_data(&[old_endpoint("e-1", "claude", "One", true)], &[], &[]);
    // A file where the key folder goes: no key can be written.
    fs::write(dir.join("connections"), b"in the way").unwrap();
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(state_json(&dir)["model_endpoints"]["e-1"]["key"], KEY);
    // The connection works from the old record meanwhile.
    assert_eq!(saved_key(&store, "e-1").as_deref(), Some(KEY));
    drop(store);

    fs::remove_file(dir.join("connections")).unwrap();
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(state_json(&dir)["model_endpoints"], json!({}));
    assert_eq!(saved_key(&store, "e-1").as_deref(), Some(KEY));
}

#[test]
fn a_moved_key_leaves_the_backups_too() {
    let dir = old_data(
        &[old_endpoint("e-1", "claude", "One", true)],
        &[],
        // An older schema makes the upgrade keep its own copy.
        &[("schema_version", json!(0))],
    );
    fs::copy(dir.join("state.json"), dir.join("state.json.bak")).unwrap();
    fs::write(dir.join("state.json.bak-v0-1"), "not json").unwrap();
    // While the key can't be sealed, the copy of its only record keeps it.
    fs::write(dir.join("connections"), b"in the way").unwrap();
    let store = Store::open(dir.clone()).unwrap();
    let bak = || fs::read_to_string(dir.join("state.json.bak")).unwrap();
    assert!(bak().contains(KEY));
    // A new backup never holds one.
    store.backup_state().unwrap();
    assert!(bak().contains("e-1") && !bak().contains(KEY));
    drop(store);

    fs::remove_file(dir.join("connections")).unwrap();
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(saved_key(&store, "e-1").as_deref(), Some(KEY));
    let mut copies = 0;
    for file in fs::read_dir(&dir).unwrap().flatten() {
        if file.file_name().to_string_lossy().starts_with("state.json") {
            copies += 1;
            let raw = fs::read_to_string(file.path()).unwrap();
            assert!(!raw.contains(KEY), "{:?}", file.file_name());
        }
    }
    assert!(copies >= 4, "the upgrade kept a copy of its own");
}

#[test]
fn an_address_from_another_device_is_held_until_released() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    store
        .put_connection(server("c-1", "One", &[]), None)
        .unwrap();
    store.hold_address("c-1", true).unwrap();
    drop(store);
    let mut store = Store::open(dir).unwrap();
    assert!(store.connection("c-1").unwrap().address_from_peer);
    store.hold_address("c-1", false).unwrap();
    assert!(!store.connection("c-1").unwrap().address_from_peer);
    assert!(store.hold_address("gone", true).is_err());
}

#[test]
fn a_connection_and_its_key_change_together_or_not_at_all() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    store
        .put_connection(keyed("c-1", "One"), secret("first"))
        .unwrap();
    // The record cannot be saved: a folder stands where its file goes.
    let file = dir.join("connections.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    fs::write(file.join("x"), b"x").unwrap();
    let mut moved = keyed("c-1", "One");
    moved.base_url = Some("http://elsewhere:1".into());
    assert!(store.put_connection(moved, secret("second")).is_err());
    assert_eq!(
        store.connection("c-1").unwrap().base_url.as_deref(),
        Some("http://localhost:4000")
    );
    assert_eq!(saved_key(&store, "c-1").as_deref(), Some("first"));
}

#[test]
fn an_older_rma_in_between_loses_no_connection() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let mut default = keyed("c-1", "One");
    default.apps.get_mut("claude").unwrap().is_default = true;
    store.put_connection(default, secret("first")).unwrap();
    drop(store);

    // An older RMA refuses a newer schema and needs every field it knows.
    let mut state = state_json(&dir);
    assert_eq!(STATE_SCHEMA_VERSION, 1);
    assert_eq!(state["schema_version"], 1);
    assert_eq!(state["model_endpoints"], json!({}));
    // It drops the fields it does not know, and saves an endpoint and a chat.
    state.as_object_mut().unwrap().remove("chat_sources_pinned");
    let chat = session();
    state["sessions"] = json!({ chat.id.to_string(): chat });
    state["model_endpoints"] = json!({ "e-9": old_endpoint("e-9", "claude", "Nine", false) });
    fs::write(dir.join("state.json"), state.to_string()).unwrap();

    let store = Store::open(dir).unwrap();
    assert_eq!(saved_key(&store, "c-1").as_deref(), Some("first"));
    assert!(store.connection("c-1").unwrap().is_default_for("claude"));
    assert_eq!(saved_key(&store, "e-9").as_deref(), Some(KEY));
    // That chat ran on the App's own provider there, and still does.
    assert!(store.session(&chat.id).unwrap().endpoint_id.is_none());
}

#[test]
fn a_source_is_the_app_the_default_or_a_connection_that_is_on() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut one = server("c-1", "One", &["claude"]);
    one.apps.get_mut("claude").unwrap().is_default = true;
    store.put_connection(one.clone(), None).unwrap();
    store
        .put_connection(server("c-2", "Two", &["opencode"]), None)
        .unwrap();
    let id = |found: Option<Connection>| found.map(|c| c.id);
    let pick = |store: &Store, app: &str, source| store.resolve_connection(app, source).map(id);
    assert_eq!(pick(&store, "claude", None).unwrap(), Some("c-1".into()));
    assert_eq!(pick(&store, "claude", Some("app")).unwrap(), None);
    assert_eq!(pick(&store, "opencode", None).unwrap(), None);
    assert_eq!(
        pick(&store, "opencode", Some("c-2")).unwrap(),
        Some("c-2".into())
    );
    // Off for this App, off altogether, removed: each refuses.
    assert!(matches!(
        pick(&store, "claude", Some("c-2")),
        Err(StoreError::Conflict(_))
    ));
    one.enabled = false;
    store.put_connection(one, None).unwrap();
    assert!(matches!(
        pick(&store, "claude", Some("c-1")),
        Err(StoreError::Conflict(_))
    ));
    assert_eq!(pick(&store, "claude", None).unwrap(), None);
    store.remove_connection("c-1").unwrap();
    assert!(matches!(
        pick(&store, "claude", Some("c-1")),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn a_chat_takes_its_source_and_model_together() {
    let mut store = Store::open(tempdir()).unwrap();
    store
        .put_connection(server("c-1", "One", &["claude"]), None)
        .unwrap();
    let chat = session();
    store
        .append(
            chat.id,
            EventPayload::SessionCreated {
                session: chat.clone(),
            },
        )
        .unwrap();
    let updated = store
        .set_session_source(&chat.id, Some("c-1"), Some("qwen-coder"))
        .unwrap();
    assert_eq!(updated.endpoint_id.as_deref(), Some("c-1"));
    assert_eq!(updated.model.as_deref(), Some("qwen-coder"));
    // A model that is refused changes neither.
    assert!(
        store
            .set_session_source(&chat.id, Some("app"), Some("bad\nmodel"))
            .is_err()
    );
    let stored = store.session(&chat.id).unwrap();
    assert_eq!(stored.endpoint_id.as_deref(), Some("c-1"));
    assert_eq!(stored.model.as_deref(), Some("qwen-coder"));
}

#[test]
fn chatgpt_is_never_an_apps_default() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut chatgpt = server("c-1", "ChatGPT", &["codex"]);
    chatgpt.kind = ConnectionKind::Chatgpt;
    chatgpt.account_label = Some("you@example.com".into());
    let saved = store.put_connection(chatgpt.clone(), None).unwrap();
    assert_eq!(saved.base_url, None);
    chatgpt.apps.get_mut("codex").unwrap().is_default = true;
    assert!(store.put_connection(chatgpt, None).is_err());
    assert!(
        store
            .set_model_endpoint_default("codex", Some("c-1"))
            .is_err()
    );
    assert!(store.resolve_connection("codex", None).unwrap().is_none());
    // The older routes have no way to describe it, so they leave it out.
    assert!(store.model_endpoints(None).is_empty());
    assert!(store.remove_model_endpoint("c-1").is_err());
}

#[test]
fn an_older_client_keeps_what_it_does_not_know_until_the_address_changes() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut connection = server("c-1", "One", &["claude", "opencode"]);
    connection.formats.push(WireFormat::Chat);
    store.put_connection(connection, None).unwrap();

    let mut entry = store.model_endpoint("c-1").unwrap();
    assert_eq!(entry.harness, "claude");
    entry.name = "Renamed".into();
    store.put_model_endpoint(entry.clone()).unwrap();
    let after = store.connection("c-1").unwrap();
    assert_eq!(after.name, "Renamed");
    assert!(after.is_on_for("opencode"));
    assert_eq!(after.formats, [WireFormat::Messages, WireFormat::Chat]);

    entry.base_url = "http://elsewhere:1".into();
    store.put_model_endpoint(entry).unwrap();
    assert_eq!(
        store.connection("c-1").unwrap().formats,
        [WireFormat::Messages]
    );
}

#[test]
fn removing_a_connection_takes_its_key_and_voice_defaults() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let mut voice = keyed("c-1", "Voice");
    voice.models = vec![ConnectionModel {
        model_type: ModelType::SpeechToText,
        ..unlisted_model("whisper-1")
    }];
    store.put_connection(voice, secret("first")).unwrap();
    let choice = Some(ModelChoice {
        connection_id: "c-1".into(),
        model: "whisper-1".into(),
    });
    let kind = ModelType::SpeechToText;
    store.set_model_default(kind, None, choice.clone()).unwrap();
    store
        .set_model_default(kind, Some("dictation@openremote"), choice)
        .unwrap();
    let key = dir.join("connections/c-1.key");
    assert!(key.is_file());
    store.remove_connection("c-1").unwrap();
    assert!(!key.exists());
    assert_eq!(store.model_defaults(), &ModelDefaults::default());
}

#[test]
fn a_plugins_own_voice_model_beats_the_default() {
    let mut store = Store::open(tempdir()).unwrap();
    let kind = ModelType::SpeechToText;
    let voice = |id: &str| ConnectionModel {
        model_type: ModelType::SpeechToText,
        ..unlisted_model(id)
    };
    let mut connection = server("c-1", "Voice", &[]);
    connection.models = vec![voice("one"), voice("two"), unlisted_model("chat")];
    store.put_connection(connection.clone(), None).unwrap();
    let choice = |model: &str| {
        Some(ModelChoice {
            connection_id: "c-1".into(),
            model: model.into(),
        })
    };
    let model = |store: &Store, plugin| {
        store
            .resolve_model_default(kind, plugin)
            .map(|found| found.map(|(_, model)| model))
    };
    assert_eq!(model(&store, Some("p")).unwrap(), None);
    store.set_model_default(kind, None, choice("one")).unwrap();
    assert_eq!(model(&store, Some("p")).unwrap().as_deref(), Some("one"));
    store
        .set_model_default(kind, Some("p"), choice("two"))
        .unwrap();
    assert_eq!(model(&store, Some("p")).unwrap().as_deref(), Some("two"));
    assert_eq!(model(&store, None).unwrap().as_deref(), Some("one"));
    // A chat model has no voice, and a chat has no default here.
    assert!(store.set_model_default(kind, None, choice("chat")).is_err());
    assert!(
        store
            .set_model_default(ModelType::Chat, None, choice("chat"))
            .is_err()
    );
    // A source that is off is an error, not a quiet switch to another.
    connection.enabled = false;
    store.put_connection(connection, None).unwrap();
    assert!(model(&store, Some("p")).is_err());
}

#[test]
fn a_damaged_connections_file_is_set_aside() {
    let dir = tempdir();
    fs::write(dir.join("connections.json"), b"{ not json").unwrap();
    let store = Store::open(dir.clone()).unwrap();
    assert!(store.connections().is_empty());
    let kept = fs::read_dir(&dir).unwrap().flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with("connections.json.bad-")
    });
    assert!(kept);
}

#[test]
fn key_files_never_collide_or_leave_their_folder() {
    assert_eq!(key_file_name("e-1"), "e-1.key");
    assert_ne!(
        key_file_name("A").to_lowercase(),
        key_file_name("a").to_lowercase()
    );
    assert_ne!(key_file_name("_41"), key_file_name("A"));
    assert_eq!(key_file_name("../x"), "_2e_2e_2fx.key");
}

#[test]
fn an_address_found_without_v1_survives_an_older_client() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut connection = server("c-1", "One", &["claude"]);
    connection.base_url = Some("http://localhost:4000/".into());
    store.put_connection(connection, None).unwrap();

    // The older editor sends back what it was shown.
    let mut entry = store.model_endpoint("c-1").unwrap();
    entry.name = "Renamed".into();
    let saved = store.put_model_endpoint(entry.clone()).unwrap();
    assert_eq!(saved.base_url, "http://localhost:4000/");

    // An address someone typed is cleaned, slash and all.
    entry.base_url = "localhost:5000/v1/".into();
    let saved = store.put_model_endpoint(entry).unwrap();
    assert_eq!(saved.base_url, "http://localhost:5000/v1");
}

#[test]
fn a_chat_never_takes_one_sources_model_to_another() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut connection = server("c-1", "One", &["claude"]);
    connection.models = vec![
        ConnectionModel {
            model_type: ModelType::SpeechToText,
            ..unlisted_model("whisper-1")
        },
        unlisted_model("qwen-coder"),
    ];
    store.put_connection(connection, None).unwrap();
    let mut chat = session();
    chat.model = Some("opus".into());
    let id = chat.id;
    store
        .append(id, EventPayload::SessionCreated { session: chat })
        .unwrap();
    let moved = store.set_session_source(&id, Some("c-1"), None).unwrap();
    assert_eq!(moved.model.as_deref(), Some("qwen-coder"));
    let voice = store.set_session_source(&id, Some("c-1"), Some("whisper-1"));
    assert!(voice.is_err());
    let back = store
        .set_session_source(&id, Some(APP_SOURCE), None)
        .unwrap();
    assert_eq!(back.model, None);
}

#[test]
fn chatgpt_accounts_may_share_a_name() {
    let mut store = Store::open(tempdir()).unwrap();
    let plan = |id: &str| Connection {
        kind: ConnectionKind::Chatgpt,
        ..server(id, "ChatGPT", &["codex"])
    };
    store.put_connection(plan("p-1"), None).unwrap();
    store.put_connection(plan("p-2"), None).unwrap();
    assert!(
        store
            .put_connection(server("c-1", "chatgpt", &["claude"]), None)
            .is_err()
    );
}
