//! `/connections` and `/model-defaults`.
//!
//! Another of the user's devices may see and change the servers connected
//! here. It cannot have an address tested that nobody tested on this computer,
//! and ChatGPT connections do not exist for it.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxumPath, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use openremote_core::address::{self, ApiRoot};
use openremote_core::store::StoreError;
use openremote_core::{
    AppState, Connection, ConnectionKind, ConnectionView, EndpointAuthKind, EndpointSecret,
    ModelChoice, ModelType, Receipt, ReceiptStatus, clean_key,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::check::{Check, Checker, Outcome, Target};
use super::{NOT_TESTED, app_name, detect, plans, server_view};
use crate::app::App;
use crate::http::PeerRequest;
use crate::supervisor::{SupervisorError, lock_recovering};

mod moves;

/// How long a server that did not list its models is left alone.
const LIST_RETRY_MS: i64 = 60 * 1000;

type Peer = Option<Extension<PeerRequest>>;
type Body = Result<Json<Value>, JsonRejection>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/connections", get(list).post(save))
        .route("/connections/detect", post(find_local))
        .route("/connections/checks", post(start_check))
        .route("/connections/checks/{id}", get(read_check))
        .route("/connections/{id}", patch(change).delete(remove))
        .route("/connections/{id}/key", post(set_key))
        .route("/model-defaults", get(defaults).put(set_default))
        .route(
            "/model-defaults/moves",
            get(moves::offers).post(moves::accept),
        )
}

/// A request that is not carried out, in the words the user reads.
#[derive(Debug)]
struct Refusal(StatusCode, String);

impl Refusal {
    fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, message.into())
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, message.into())
    }

    fn missing(message: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, message.into())
    }
}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(_) => Self::missing("No such model connection."),
            StoreError::Conflict(message) => Self::conflict(message),
            other => Self(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<SupervisorError> for Refusal {
    fn from(error: SupervisorError) -> Self {
        Self::conflict(error.to_string())
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

type Answer<T> = Result<T, Refusal>;

fn read<T: DeserializeOwned>(body: Body) -> Answer<T> {
    // The parser's own words could repeat a key from the body.
    let Json(value) = body.map_err(|_| Refusal::bad("The request is not valid JSON."))?;
    serde_json::from_value(value).map_err(|_| Refusal::bad("The request is missing something."))
}

fn request_id(body: &Body) -> Answer<String> {
    body.as_ref()
        .ok()
        .and_then(|Json(value)| value["request_id"].as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| Refusal::bad("request_id is required"))
}

/// Carries out one change. A repeated request gets the first one's answer.
async fn once<T, F>(app: &Arc<App>, id: String, work: F) -> Response
where
    T: Serialize,
    F: Future<Output = Answer<T>>,
{
    let _turn = app.models.changes.lock().await;
    if let Some(receipt) = app.supervisor.receipt(&id) {
        return match (receipt.status, receipt.result) {
            (ReceiptStatus::Completed, Some(result)) => Json(result).into_response(),
            _ => Refusal::conflict("This request was already made.").into_response(),
        };
    }
    let result = match work.await {
        Ok(result) => serde_json::to_value(result).unwrap_or(Value::Null),
        Err(refusal) => return refusal.into_response(),
    };
    app.supervisor.record_receipt(Receipt {
        request_id: id,
        session_id: None,
        status: ReceiptStatus::Completed,
        result: Some(result.clone()),
        error: None,
        updated_at: openremote_core::now_ms(),
    });
    app.notify_data_changed("connections", None);
    Json(result).into_response()
}

/// The connection, if the caller may know of it.
fn known(app: &App, id: &str, peer: bool) -> Answer<Connection> {
    let connection = lock_recovering(&app.store).connection(id)?.clone();
    if peer && connection.kind == ConnectionKind::Chatgpt {
        return Err(Refusal::missing("No such model connection."));
    }
    Ok(connection)
}

fn view(app: &App, connection: &Connection) -> ConnectionView {
    match connection.kind {
        ConnectionKind::Server => server_view(connection),
        ConnectionKind::Chatgpt => plans::view(app, connection, plans::accounts(app).as_ref()),
    }
}

fn put(app: &App, connection: Connection, key: Option<EndpointSecret>) -> Answer<ConnectionView> {
    let saved = lock_recovering(&app.store).put_connection(connection, key)?;
    Ok(view(app, &saved))
}

async fn list(State(app): State<Arc<App>>, peer: Peer) -> Response {
    let peer = peer.is_some();
    list_unchecked(&app);
    let mut accounts = None;
    if !peer {
        plans::sync(&app);
        accounts = plans::accounts(&app);
        let app = Arc::clone(&app);
        tokio::spawn(async move { app.models.refresh_sharing(&app).await });
    }
    let mut connections: Vec<Connection> = lock_recovering(&app.store)
        .connections()
        .into_iter()
        .filter(|connection| !peer || connection.kind != ConnectionKind::Chatgpt)
        .cloned()
        .collect();
    connections.sort_by_key(|connection| connection.created_at);
    let views: Vec<ConnectionView> = connections
        .iter()
        .map(|connection| match connection.kind {
            ConnectionKind::Server => server_view(connection),
            ConnectionKind::Chatgpt => plans::view(&app, connection, accounts.as_ref()),
        })
        .collect();
    Json(json!({
        "connections": views,
        "chatgpt_sharing": app.models.sharing.view(),
    }))
    .into_response()
}

async fn find_local(State(app): State<Arc<App>>, peer: Peer) -> Response {
    if peer.is_some() {
        return only_here().into_response();
    }
    let connected: Vec<String> = lock_recovering(&app.store)
        .connections()
        .into_iter()
        .filter_map(|connection| connection.base_url.clone())
        .collect();
    let servers = detect::servers(&app.models.http, &connected).await;
    Json(json!({ "servers": servers })).into_response()
}

fn only_here() -> Refusal {
    Refusal(
        StatusCode::FORBIDDEN,
        "Connect a server on the computer that will use it.".to_string(),
    )
}

// ---- checks ----

#[derive(Default, Deserialize)]
#[serde(default)]
struct CheckBody {
    connection_id: Option<String>,
    address: Option<String>,
    key: Option<String>,
    auth_kind: Option<EndpointAuthKind>,
    model: Option<String>,
}

/// The key as the server gets it, or why it cannot be one. None when empty.
fn read_key(raw: Option<&str>) -> Answer<Option<EndpointSecret>> {
    let key = clean_key(raw.unwrap_or_default());
    if key.is_empty() {
        return Ok(None);
    }
    if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Refusal::bad(
            "This key has characters no key has. Copy it again.",
        ));
    }
    Ok(Some(EndpointSecret::new(key)))
}

async fn start_check(State(app): State<Arc<App>>, peer: Peer, body: Body) -> Response {
    match begin(&app, peer.is_some(), body) {
        Ok(id) => Json(json!({ "check_id": id })).into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

fn begin(app: &Arc<App>, peer: bool, body: Body) -> Answer<String> {
    let body: CheckBody = read(body)?;
    if peer && body.connection_id.is_none() {
        return Err(only_here());
    }
    let given = read_key(body.key.as_deref())?;
    let model = body
        .model
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty());
    if let Some(model) = &model {
        openremote_core::validate_model_id(model).map_err(Refusal::bad)?;
    }
    let Some(id) = body.connection_id else {
        let roots = address::candidates(body.address.as_deref().unwrap_or_default())
            .map_err(|error| Refusal::bad(error.to_string()))?;
        if given.is_none() && body.auth_kind.is_some_and(|k| k != EndpointAuthKind::None) {
            return Err(Refusal::bad("Enter a key."));
        }
        let target = Target {
            roots,
            list: None,
            auth_kind: body.auth_kind,
            key: given.filter(|_| body.auth_kind != Some(EndpointAuthKind::None)),
            model,
            saved: None,
        };
        return Ok(launch(app, target, true));
    };

    let saved = known(app, &id, peer)?;
    if saved.kind == ConnectionKind::Chatgpt {
        let check = Arc::new(Check::new(Some(id.clone())));
        let check_id = check.id.clone();
        let work = plans::run(Arc::clone(app), Arc::clone(&check), id, model);
        app.models.checks.start(check, work);
        return Ok(check_id);
    }
    if saved.address_from_peer {
        if peer {
            return Err(Refusal(
                StatusCode::FORBIDDEN,
                "This address was entered on another device. Test it once on the computer that will use it."
                    .to_string(),
            ));
        }
        lock_recovering(&app.store).hold_address(&id, false)?;
    }
    // A key that is only being tried says nothing about the saved one.
    let record = given.is_none();
    let key = match given {
        Some(key) => Some(key),
        None => lock_recovering(&app.store).connection_key(&id)?,
    };
    let target = Target {
        model,
        auth_kind: body.auth_kind,
        ..saved_target(saved, key)?
    };
    Ok(launch(app, target, record))
}

/// A saved server as something to check.
fn saved_target(saved: Connection, key: Option<EndpointSecret>) -> Answer<Target> {
    let base = saved.base_url.clone().unwrap_or_default();
    let wrong = |error: address::AddressError| Refusal::conflict(error.to_string());
    let mut roots = vec![ApiRoot::saved(&base).map_err(wrong)?];
    for other in address::candidates(&base).map_err(wrong)? {
        if !roots.contains(&other) {
            roots.push(other);
        }
    }
    let list = saved
        .models_path
        .as_deref()
        .map(|path| address::models_url(&base, Some(path)))
        .transpose()
        .map_err(wrong)?;
    Ok(Target {
        roots,
        list,
        auth_kind: Some(saved.auth_kind),
        key,
        model: None,
        saved: Some(saved),
    })
}

/// Lists the models of servers nobody checked since they came over from an
/// older RMA, which asked them each time instead of keeping their list. It
/// reads the list only. No model gets a message.
fn list_unchecked(app: &Arc<App>) {
    let waiting: Vec<Connection> = lock_recovering(&app.store)
        .connections()
        .into_iter()
        .filter(|connection| is_unchecked(connection))
        .cloned()
        .collect();
    for saved in waiting {
        let now = openremote_core::now_ms();
        {
            let mut asked = lock_recovering(&app.models.unchecked);
            if asked.get(&saved.id).is_some_and(|next| now < *next) {
                continue;
            }
            asked.insert(saved.id.clone(), now + LIST_RETRY_MS);
        }
        let Ok(key) = lock_recovering(&app.store).connection_key(&saved.id) else {
            continue;
        };
        let Ok(target) = saved_target(saved.clone(), key) else {
            continue;
        };
        let app = Arc::clone(app);
        tokio::spawn(async move {
            let Some(models) = Checker::models(&app.models.http, &saved, target).await else {
                return;
            };
            // Once is enough, even where the list held nothing new.
            lock_recovering(&app.models.unchecked).insert(saved.id.clone(), i64::MAX);
            plans::change(&app, &saved.id, |now| {
                if now.base_url == saved.base_url && is_unchecked(now) {
                    now.models = models;
                }
            });
        });
    }
}

/// Whether RMA knows no more of a server's models than the name it was given.
fn is_unchecked(connection: &Connection) -> bool {
    let given = connection.default_model.as_deref();
    connection.kind == ConnectionKind::Server
        && connection.enabled
        && connection.last_check.is_none()
        && !connection.address_from_peer
        && connection
            .models
            .iter()
            .all(|model| Some(model.id.as_str()) == given)
}

fn launch(app: &Arc<App>, target: Target, record: bool) -> String {
    let saved = target.saved.as_ref().map(|saved| saved.id.clone());
    let check = Arc::new(Check::new(saved));
    let id = check.id.clone();
    let work = {
        let app = Arc::clone(app);
        let check = Arc::clone(&check);
        async move {
            let asked = target.saved.clone();
            let outcome = Checker::server(&app.models.http, &check, target).await;
            let found = match &asked {
                Some(before) => {
                    if record {
                        settle(&app, before, &outcome);
                    }
                    None
                }
                None => Some(super::check::Found {
                    connection: outcome.connection,
                    key: outcome.key,
                }),
            };
            check.finish(found);
        }
    };
    app.models.checks.start(check, work);
    id
}

/// Writes a check's result into the saved connection, over whatever the user
/// changed meanwhile: they own the name, the switches and the model types.
fn settle(app: &App, before: &Connection, outcome: &Outcome) {
    let result = &outcome.connection;
    let mut store = lock_recovering(&app.store);
    let Ok(mut now) = store.connection(&before.id).cloned() else {
        return;
    };
    if now.base_url != before.base_url {
        return;
    }
    for (id, found) in &result.apps {
        let used = now.apps.entry(id.clone()).or_default();
        used.state = found.state;
        used.reason = found.reason.clone();
    }
    let types: BTreeMap<String, ModelType> = now
        .models
        .iter()
        .map(|model| (model.id.clone(), model.model_type))
        .collect();
    now.models = result.models.clone();
    for model in &mut now.models {
        if let Some(kind) = types.get(&model.id) {
            model.model_type = *kind;
        }
    }
    now.formats = result.formats.clone();
    now.tool_formats = result.tool_formats.clone();
    now.base_url = result.base_url.clone();
    now.models_path = result.models_path.clone();
    now.last_check = result.last_check.clone();
    if now.has_key && now.auth_kind == before.auth_kind && outcome.failure.is_none() {
        now.auth_kind = result.auth_kind;
    }
    let saved = store.put_connection(now, None);
    drop(store);
    match saved {
        Ok(_) => app.notify_data_changed("connections", None),
        Err(e) => eprintln!("warning: a model check could not be saved: {e}"),
    }
}

async fn read_check(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Peer,
) -> Response {
    match progress(&app, &id, peer.is_some()) {
        Ok(answer) => Json(answer).into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

fn gone() -> Refusal {
    Refusal::missing("That check is no longer here. Start it again.")
}

fn progress(app: &App, id: &str, peer: bool) -> Answer<Value> {
    let check = app.models.checks.get(id).ok_or_else(gone)?;
    let saved = match &check.saved {
        Some(id) => known(app, id, peer).ok(),
        None if peer => return Err(gone()),
        None => None,
    };
    let (steps, done) = check.steps();
    let connection = saved.or_else(|| check.found().map(|found| found.connection));
    let draft = connection.filter(|_| done).map(|connection| {
        let mut draft = serde_json::to_value(view(app, &connection)).unwrap_or(Value::Null);
        if let Some(fields) = draft.as_object_mut() {
            for field in ["id", "created_at", "updated_at"] {
                fields.remove(field);
            }
        }
        draft
    });
    Ok(json!({ "steps": steps, "done": done, "draft": draft }))
}

// ---- changes ----

#[derive(Default, Deserialize)]
#[serde(default)]
struct AppChange {
    enabled: Option<bool>,
    is_default: Option<bool>,
}

type AppChanges = BTreeMap<String, AppChange>;

fn apply_apps(app: &App, connection: &mut Connection, changes: AppChanges) -> Answer<()> {
    let seen = view(app, connection);
    for (id, change) in changes {
        let name = match app_name(&id) {
            Some(name) => name.to_string(),
            None if connection.apps.contains_key(&id) => id.clone(),
            None => return Err(Refusal::bad("RMA has no such App.")),
        };
        let on = change.enabled == Some(true) || change.is_default == Some(true);
        let state = seen.apps.get(&id).map(|used| used.state);
        if on && state == Some(AppState::Unsupported) {
            return Err(Refusal::conflict(format!(
                "{} doesn't work in {name}.",
                connection.name
            )));
        }
        if change.is_default == Some(true) && connection.kind == ConnectionKind::Chatgpt {
            return Err(Refusal::conflict(
                "A ChatGPT plan can't be an App's default.",
            ));
        }
        let used = connection.apps.entry(id).or_default();
        used.enabled = change.enabled.unwrap_or(used.enabled);
        if change.is_default == Some(true) && !(used.enabled && connection.enabled) {
            return Err(Refusal::conflict(format!(
                "Turn on {name} for {} first.",
                connection.name
            )));
        }
        used.is_default = used.enabled && change.is_default.unwrap_or(used.is_default);
    }
    Ok(())
}

#[derive(Deserialize)]
struct SaveBody {
    check_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    use_anyway: bool,
    #[serde(default)]
    apps: Option<AppChanges>,
}

async fn save(State(app): State<Arc<App>>, peer: Peer, body: Body) -> Response {
    if peer.is_some() {
        return only_here().into_response();
    }
    let id = match request_id(&body) {
        Ok(id) => id,
        Err(refusal) => return refusal.into_response(),
    };
    once(&app, id, async { save_check(&app, read(body)?) }).await
}

fn save_check(app: &App, body: SaveBody) -> Answer<ConnectionView> {
    let check = app
        .models
        .checks
        .get(&body.check_id)
        .filter(|check| check.saved.is_none())
        .ok_or_else(gone)?;
    if !check.steps().1 {
        return Err(Refusal::conflict("Wait for the check to finish."));
    }
    let found = check.found().ok_or_else(gone)?;
    let mut connection = found.connection;
    connection.name = body.name.trim().to_string();
    if connection.name.is_empty() {
        return Err(Refusal::bad("Give this connection a name."));
    }
    let failed = connection.last_check.as_ref().is_some_and(|last| !last.ok);
    if failed && body.use_anyway {
        for used in connection.apps.values_mut() {
            if used.state == AppState::Failed {
                used.state = AppState::Untested;
                used.reason = Some(NOT_TESTED.to_string());
            }
        }
    }
    apply_apps(app, &mut connection, body.apps.unwrap_or_default())?;
    connection.id = uuid::Uuid::new_v4().to_string();
    let saved = put(app, connection, found.key)?;
    app.models.checks.forget(&check.id);
    Ok(saved)
}

#[derive(Deserialize)]
struct ChangeBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    apps: Option<AppChanges>,
    #[serde(default)]
    model_types: Option<BTreeMap<String, ModelType>>,
}

async fn change(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Peer,
    body: Body,
) -> Response {
    let request = match request_id(&body) {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    once(&app, request, async {
        edit(&app, &id, peer.is_some(), read(body)?)
    })
    .await
}

fn edit(app: &App, id: &str, peer: bool, body: ChangeBody) -> Answer<ConnectionView> {
    let mut connection = known(app, id, peer)?;
    if let Some(name) = body.name {
        connection.name = name.trim().to_string();
        if connection.name.is_empty() {
            return Err(Refusal::bad("Give this connection a name."));
        }
    }
    for (id, kind) in body.model_types.unwrap_or_default() {
        let model = connection.models.iter_mut().find(|model| model.id == id);
        let model = model.ok_or_else(|| Refusal::bad("That model or model type is not known."))?;
        model.model_type = kind;
    }
    for format in super::check::voice_formats(&connection.models) {
        if connection.kind == ConnectionKind::Server && !connection.formats.contains(&format) {
            connection.formats.push(format);
        }
    }
    if let Some(enabled) = body.enabled {
        connection.enabled = enabled;
    }
    apply_apps(app, &mut connection, body.apps.unwrap_or_default())?;
    put(app, connection, None)
}

#[derive(Deserialize)]
struct KeyBody {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    auth_kind: Option<EndpointAuthKind>,
}

async fn set_key(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Peer,
    body: Body,
) -> Response {
    let request = match request_id(&body) {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    once(&app, request, async {
        let body: KeyBody = read(body)?;
        let mut connection = known(&app, &id, peer.is_some())?;
        if connection.kind == ConnectionKind::Chatgpt {
            return Err(Refusal::conflict("Sign in to ChatGPT again instead."));
        }
        let key = read_key(body.key.as_deref())?.ok_or_else(|| Refusal::bad("Enter a key."))?;
        connection.auth_kind = [body.auth_kind, Some(connection.auth_kind)]
            .into_iter()
            .flatten()
            .find(|kind| *kind != EndpointAuthKind::None)
            .unwrap_or(EndpointAuthKind::Bearer);
        put(&app, connection, Some(key))
    })
    .await
}

async fn remove(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Peer,
    RawQuery(query): RawQuery,
) -> Response {
    let request = query
        .as_deref()
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("request_id="))
        .map(openremote_cloud::https::percent_decode)
        .filter(|request| !request.trim().is_empty());
    let Some(request) = request else {
        return Refusal::bad("request_id is required").into_response();
    };
    once(&app, request, async {
        let connection = known(&app, &id, peer.is_some())?;
        // The account, its folder and its chats stay. Only its sign-in ends.
        if connection.kind == ConnectionKind::Chatgpt && app.supervisor.is_plan_account(&id) {
            app.supervisor.disconnect_plan_account(&id, None).await?;
        }
        lock_recovering(&app.store).remove_connection(&id)?;
        Ok(json!({ "removed": id }))
    })
    .await
}

/// A plan account was disconnected in its own place, so its connection goes.
pub(crate) fn plan_disconnected(app: &App, id: &str) {
    let removed = lock_recovering(&app.store).remove_connection(id);
    if removed.is_ok() {
        app.notify_data_changed("connections", None);
    }
}

// ---- voice defaults ----

async fn defaults(State(app): State<Arc<App>>) -> Response {
    let defaults = lock_recovering(&app.store).model_defaults().clone();
    Json(defaults).into_response()
}

#[derive(Deserialize)]
struct DefaultBody {
    kind: ModelType,
    #[serde(default)]
    plugin: Option<String>,
    #[serde(default)]
    choice: Option<ModelChoice>,
}

async fn set_default(State(app): State<Arc<App>>, body: Body) -> Response {
    let request = match request_id(&body) {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    once(&app, request, async {
        let body: DefaultBody = read(body)?;
        let plugin = body.plugin.as_deref().map(str::trim);
        let saved = lock_recovering(&app.store).set_model_default(
            body.kind,
            plugin.filter(|plugin| !plugin.is_empty()),
            body.choice,
        )?;
        Ok(saved)
    })
    .await
}

#[cfg(test)]
pub(crate) mod tests;
