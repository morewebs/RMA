//! The server Dictation kept in its own settings before voice models were
//! shared, offered once it can use Models. Nothing moves by itself: in Models
//! the key serves every plugin the user lets use speech.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use openremote_core::address::{self, ApiRoot};
use openremote_core::{
    Connection, ConnectionKind, ConnectionModel, EndpointAuthKind, EndpointSecret, InstalledPlugin,
    ModelChoice, ModelType, PluginPower, Store, WireFormat,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Answer, Body, Peer, Refusal, once, only_here, read, read_key, request_id, view};
use crate::app::App;
use crate::models::{check, listing, set_app_states};
use crate::supervisor::lock_recovering;

const DICTATION: &str = "dictation";
/// Dictation's settings until 0.2.0.
const ADDRESS: &str = "base_url";
const KEY: &str = "api_key";
const MODEL: &str = "model";
const USUAL_MODEL: &str = "whisper-1";

struct Kept {
    root: ApiRoot,
    model: String,
    key: Option<EndpointSecret>,
}

/// The server an updated Dictation left in its settings. The older version
/// still uses its own, so there is nothing to offer yet.
fn kept(app: &App, plugin: &InstalledPlugin) -> Option<Kept> {
    let declared = &plugin.contributes.settings;
    let updated = plugin.name == DICTATION
        && plugin.powers.contains(&PluginPower::SpeechToText)
        && !declared.iter().any(|setting| setting.key == ADDRESS);
    if !updated {
        return None;
    }
    let stored = app.plugin_runtime.settings.load(&plugin.id());
    let text = |key: &str| {
        let value = stored.get(key)?.as_str()?.trim();
        (!value.is_empty()).then_some(value)
    };
    let typed = text(ADDRESS)?;
    let mut roots = address::candidates(typed).ok()?;
    // Dictation asked below exactly this address, with no guess about /v1.
    let exact = roots
        .iter()
        .position(|root| root.with_v1() == typed.trim_end_matches('/'));
    Some(Kept {
        root: roots.swap_remove(exact.unwrap_or(0)),
        model: text(MODEL)
            .filter(|model| openremote_core::validate_model_id(model).is_ok())
            .unwrap_or(USUAL_MODEL)
            .to_string(),
        key: read_key(text(KEY)).ok().flatten(),
    })
}

pub(super) async fn offers(State(app): State<Arc<App>>, peer: Peer) -> Response {
    if peer.is_some() {
        return only_here().into_response();
    }
    let plugins: Vec<InstalledPlugin> = lock_recovering(&app.store)
        .installed_plugins()
        .into_iter()
        .cloned()
        .collect();
    let offers: Vec<Value> = plugins
        .iter()
        .filter_map(|plugin| {
            let kept = kept(&app, plugin)?;
            Some(json!({
                "plugin": plugin.id(),
                "address": kept.root.host(),
                "model": kept.model,
                "has_key": kept.key.is_some(),
            }))
        })
        .collect();
    Json(json!({ "offers": offers })).into_response()
}

#[derive(Deserialize)]
struct MoveBody {
    plugin: String,
}

pub(super) async fn accept(State(app): State<Arc<App>>, peer: Peer, body: Body) -> Response {
    if peer.is_some() {
        return only_here().into_response();
    }
    let request = match request_id(&body) {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    once(&app, request, async { move_server(&app, read(body)?) }).await
}

fn move_server(app: &App, body: MoveBody) -> Answer<Value> {
    let plugin = lock_recovering(&app.store)
        .installed_plugin(&body.plugin)
        .cloned()
        .map_err(|_| Refusal::missing("That plugin is not installed."))?;
    let kept = kept(app, &plugin)
        .ok_or_else(|| Refusal::conflict("There is no server left to move to Models."))?;
    let id = plugin.id();
    let (saved, defaults) = {
        let mut store = lock_recovering(&app.store);
        let connection = connection(free_name(&store), &kept);
        let saved = store.put_connection(connection, kept.key)?;
        let choice = ModelChoice {
            connection_id: saved.id.clone(),
            model: kept.model,
        };
        match store.set_model_default(ModelType::SpeechToText, Some(&id), Some(choice)) {
            Ok(defaults) => (saved, defaults),
            Err(error) => {
                let _ = store.remove_connection(&saved.id);
                return Err(error.into());
            }
        }
    };
    // The key is kept in one place, and the offer ends.
    let mut settings = app.plugin_runtime.settings.load(&id);
    for key in [ADDRESS, KEY, MODEL] {
        settings.remove(key);
    }
    if app.plugin_runtime.settings.save(&id, &settings).is_err() {
        // Moving again would otherwise add a second connection.
        let _ = lock_recovering(&app.store).remove_connection(&saved.id);
        return Err(Refusal::conflict(
            "Dictation's settings could not be changed. Nothing was moved.",
        ));
    }
    Ok(json!({ "connection": view(app, &saved), "defaults": defaults }))
}

fn free_name(store: &Store) -> String {
    let taken = |name: &str| {
        let mut all = store.connections().into_iter();
        all.any(|connection| connection.name.eq_ignore_ascii_case(name))
    };
    let first = "Dictation server".to_string();
    std::iter::once(first.clone())
        .chain((2..).map(|n| format!("{first} {n}")))
        .find(|name| !taken(name))
        .unwrap_or(first)
}

fn connection(name: String, kept: &Kept) -> Connection {
    let models = vec![ConnectionModel {
        model_type: ModelType::SpeechToText,
        ..listing::unlisted(&kept.model)
    }];
    let mut connection = Connection {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        kind: ConnectionKind::Server,
        base_url: Some(kept.root.to_saved()),
        models_path: None,
        default_model: None,
        auth_kind: if kept.key.is_some() {
            EndpointAuthKind::Bearer
        } else {
            EndpointAuthKind::None
        },
        has_key: false,
        account_id: None,
        account_label: None,
        enabled: true,
        formats: vec![WireFormat::Transcribe],
        models,
        apps: Default::default(),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: 0,
        updated_at: 0,
    };
    // It serves speech only, so no App can use it.
    set_app_states(&mut connection.apps, false, &check::Replies::new(), true);
    connection
}
