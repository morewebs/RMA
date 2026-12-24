use super::*;

// ---- custom model endpoints (machine-local) ----

/// The endpoint records on this machine, metadata only - the secret never
/// leaves the store except into a harness child. `?harness=` narrows to
/// one harness; the console passes it for the Manage-models rows.
pub(super) async fn list_model_endpoints(
    State(app): State<Arc<App>>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let harness = query.get("harness").map(|s| s.as_str());
    if let Some(harness) = harness {
        if openremote_core::model::validate_endpoint_harness(harness).is_err() {
            return error(
                StatusCode::BAD_REQUEST,
                "custom endpoints support claude, codex, and grok",
            );
        }
    }
    let views: Vec<openremote_core::ModelEndpointView> = {
        let store = crate::supervisor::lock_recovering(&app.store);
        // `view` reads the endpoint by reference, so the iterator's items need no clone.
        store
            .model_endpoints(harness)
            .into_iter()
            .map(|e| e.view())
            .collect()
    };
    Json(views).into_response()
}

#[derive(Deserialize)]
pub(super) struct SaveEndpointBody {
    request_id: String,
    #[serde(default)]
    id: Option<String>,
    harness: String,
    name: String,
    base_url: String,
    #[serde(default)]
    models_path: Option<String>,
    #[serde(default)]
    default_model: Option<String>,
    auth_kind: openremote_core::EndpointAuthKind,
    /// The credential. On an edit without a key the stored one is kept,
    /// so the console never has to read one back to change a name.
    #[serde(default)]
    key: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    is_default: bool,
}

pub(super) fn default_true() -> bool {
    true
}

/// Create or replace one endpoint record. The stored secret is never in
/// the answer - only the metadata view.
pub(super) async fn save_model_endpoint(
    State(app): State<Arc<App>>,
    peer: Option<axum::Extension<super::PeerRequest>>,
    Json(body): Json<SaveEndpointBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let new_key = openremote_core::clean_key(body.key.as_deref().unwrap_or_default());
    if new_key.is_empty() && saved_key_would_move(&app, &body) {
        return error(
            StatusCode::BAD_REQUEST,
            "The address changed. Enter the key again, so the saved one goes nowhere new.",
        );
    }
    let outcome = {
        let mut store = crate::supervisor::lock_recovering(&app.store);
        let id = body
            .id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let key = match Some(new_key).filter(|key| !key.is_empty()) {
            Some(secret) => Some(openremote_core::EndpointSecret::new(secret)),
            None if body.auth_kind == openremote_core::EndpointAuthKind::None => None,
            None => store
                .model_endpoint(&id)
                .ok()
                .and_then(|existing| existing.key.clone()),
        };
        let created_at = store
            .model_endpoint(&id)
            .map(|e| e.created_at)
            .unwrap_or_else(|_| openremote_core::now_ms());
        let entry = openremote_core::ModelEndpoint {
            id,
            harness: body.harness.trim().to_string(),
            name: body.name.clone(),
            base_url: body.base_url.clone(),
            models_path: body.models_path.clone(),
            default_model: body.default_model.clone(),
            auth_kind: body.auth_kind,
            key,
            enabled: body.enabled,
            is_default: body.is_default,
            created_at,
            updated_at: openremote_core::now_ms(),
        };
        let goes_to = |store: &openremote_core::Store, id: &str| {
            let connection = store.connection(id).ok()?;
            Some((connection.base_url.clone(), connection.models_path.clone()))
        };
        let before = goes_to(&store, &entry.id);
        store.put_model_endpoint(entry).and_then(|saved| {
            // An address from another device is not tested for that device
            // before somebody tests it here (`models/routes.rs`, `begin`).
            if goes_to(&store, &saved.id) != before {
                store.hold_address(&saved.id, peer.is_some())?;
            }
            Ok(saved.view())
        })
    };
    match outcome {
        Ok(view) => {
            let receipt = Receipt {
                request_id: body.request_id.clone(),
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&view).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(view)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id.clone(),
                session_id: None,
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(store_error_message(&err)),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            store_http_error(err)
        }
    }
}

/// Whether an edit without a key would send the saved one to another server:
/// a new address, or a model list kept somewhere else.
fn saved_key_would_move(app: &App, body: &SaveEndpointBody) -> bool {
    if body.auth_kind == openremote_core::EndpointAuthKind::None {
        return false;
    }
    let saved = body.id.as_deref().and_then(|id| {
        crate::supervisor::lock_recovering(&app.store)
            .model_endpoint(id)
            .ok()
    });
    let Some(saved) = saved.filter(|saved| saved.key.is_some()) else {
        return false;
    };
    let reached = |base: &str, list: Option<&str>| -> Vec<String> {
        let list = openremote_core::endpoint_models_url(base, list).ok();
        [Some(base.to_string()), list]
            .into_iter()
            .flatten()
            .filter_map(|url| openremote_core::address::ApiRoot::saved(&url).ok())
            .map(|root| root.origin().to_string())
            .collect()
    };
    let before = reached(&saved.base_url, saved.models_path.as_deref());
    reached(&body.base_url, body.models_path.as_deref())
        .iter()
        .any(|origin| !before.contains(origin))
}

pub(super) async fn remove_model_endpoint(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let request_id = query
        .as_deref()
        .and_then(|q| {
            q.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                (k == "request_id").then(|| v.to_string())
            })
        })
        .unwrap_or_default();
    if !request_id.is_empty() {
        if let Some(receipt) = app.supervisor.receipt(&request_id) {
            return receipt_response(&receipt);
        }
    }
    match crate::supervisor::lock_recovering(&app.store).remove_model_endpoint(&id) {
        Ok(()) => {
            if !request_id.is_empty() {
                app.supervisor.record_receipt(Receipt {
                    request_id: request_id.clone(),
                    session_id: None,
                    status: ReceiptStatus::Completed,
                    result: Some(Value::Null),
                    error: None,
                    updated_at: openremote_core::now_ms(),
                });
            }
            (StatusCode::OK, Json(json!({"removed": id}))).into_response()
        }
        Err(err) => store_http_error(err),
    }
}

#[derive(Deserialize)]
pub(super) struct EndpointEnabledBody {
    request_id: String,
    enabled: bool,
}

pub(super) async fn set_model_endpoint_enabled(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EndpointEnabledBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match crate::supervisor::lock_recovering(&app.store)
        .set_model_endpoint_enabled(&id, body.enabled)
    {
        Ok(view) => {
            let view = view.view();
            app.supervisor.record_receipt(Receipt {
                request_id: body.request_id.clone(),
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&view).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            });
            Json(view).into_response()
        }
        Err(err) => store_http_error(err),
    }
}

#[derive(Deserialize)]
pub(super) struct EndpointDefaultBody {
    request_id: String,
    harness: String,
    #[serde(default)]
    id: Option<String>,
}

/// Name a harness's machine default endpoint, or clear it with no id.
pub(super) async fn set_default_model_endpoint(
    State(app): State<Arc<App>>,
    Json(body): Json<EndpointDefaultBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let cleaned = body.id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    match crate::supervisor::lock_recovering(&app.store)
        .set_model_endpoint_default(&body.harness, cleaned)
        .map(|saved| saved.map(|e| e.view()))
    {
        Ok(view) => {
            app.supervisor.record_receipt(Receipt {
                request_id: body.request_id.clone(),
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&view).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            });
            Json(view).into_response()
        }
        Err(err) => store_http_error(err),
    }
}

/// The models a custom endpoint lists today: fetched live from its
/// `/v1/models`-compatible listing with its own key, attached to the
/// endpoint so the console can group custom rows. A gateway that is
/// down, slow, or answers another shape is a 502 with its own words -
/// never an empty advertisement the picker could mistake for "none".
pub(super) async fn model_endpoint_models(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let entry = match crate::supervisor::lock_recovering(&app.store).model_endpoint(&id) {
        Ok(entry) => entry,
        Err(_) => return error(StatusCode::NOT_FOUND, "no such model endpoint"),
    };
    match fetch_endpoint_models(&entry).await {
        Ok(models) => Json(models).into_response(),
        Err(message) => error(StatusCode::BAD_GATEWAY, &message),
    }
}

pub(super) async fn fetch_endpoint_models(
    entry: &openremote_core::ModelEndpoint,
) -> Result<Vec<openremote_core::EndpointModel>, String> {
    let url =
        openremote_core::model::endpoint_models_url(&entry.base_url, entry.models_path.as_deref())
            .map_err(|e| format!("endpoint '{}' has a bad listing address: {e}", entry.name))?;
    let mut headers: Vec<(&str, &str)> = Vec::new();
    // Assigned once, at the point it is decided: the two arms below always set it, so a
    // declaration without a value only moved the reader's eye away from that.
    let secret: Option<String> = match entry.auth_kind {
        openremote_core::EndpointAuthKind::None => None,
        _ => {
            let Some(key) = entry.key.as_ref().filter(|k| !k.is_empty()) else {
                return Err(format!("endpoint '{}' needs a key", entry.name));
            };
            Some(key.expose_secret().to_string())
        }
    };
    let owned;
    match (&entry.auth_kind, secret.as_deref()) {
        (openremote_core::EndpointAuthKind::Bearer, Some(key)) => {
            owned = format!("Bearer {key}");
            headers.push(("authorization", owned.as_str()));
        }
        (openremote_core::EndpointAuthKind::ApiKey, Some(key)) => {
            owned = key.to_string();
            headers.push(("x-api-key", owned.as_str()));
        }
        _ => {}
    }
    let response = openremote_cloud::https::Http::new()
        .request("GET", &url, &headers, None)
        .await
        .map_err(|e| format!("could not reach endpoint '{}': {e}", entry.name))?;
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "endpoint '{}' answered {} - check its base URL and key",
            entry.name, response.status
        ));
    }
    parse_models_listing(&response.body, entry)
}

/// An OpenAI `/v1/models`-compatible listing: `{data: [{id}]}`. Also
/// tolerated: a bare array, `{models: [...]}`, and entries naming the id
/// `model` or `name` instead of `id`.
pub(super) fn parse_models_listing(
    body: &[u8],
    entry: &openremote_core::ModelEndpoint,
) -> Result<Vec<openremote_core::EndpointModel>, String> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| format!("endpoint '{}' answered no JSON listing", entry.name))?;
    let items: &Vec<Value> = if let Some(data) = value.get("data").and_then(Value::as_array) {
        data
    } else if let Some(models) = value.get("models").and_then(Value::as_array) {
        models
    } else if let Some(array) = value.as_array() {
        array
    } else {
        return Err(format!(
            "endpoint '{}' answered another shape - expected an OpenAI /v1/models-compatible listing",
            entry.name
        ));
    };
    let mut out = Vec::new();
    for item in items {
        let id = item
            .get("id")
            .or_else(|| item.get("model"))
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(id) = id else { continue };
        if openremote_core::model::validate_model_id(id).is_err() {
            continue;
        }
        out.push(openremote_core::EndpointModel {
            endpoint_id: entry.id.clone(),
            endpoint_name: entry.name.clone(),
            model: id.to_string(),
            display_name: item
                .get("display_name")
                .or_else(|| item.get("displayName"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        });
    }
    Ok(out)
}

pub(super) fn store_error_message(err: &openremote_core::store::StoreError) -> String {
    err.to_string()
}

pub(super) fn store_http_error(err: openremote_core::store::StoreError) -> Response {
    match &err {
        openremote_core::store::StoreError::NotFound(_) => {
            error(StatusCode::NOT_FOUND, &err.to_string())
        }
        openremote_core::store::StoreError::Conflict(_) => {
            error(StatusCode::CONFLICT, &err.to_string())
        }
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Deserialize)]
pub(super) struct SessionEndpointBody {
    request_id: String,
    #[serde(default)]
    endpoint_id: Option<String>,
    /// The model to run on it. None picks the source's own first choice.
    #[serde(default)]
    model: Option<String>,
}

/// Point a chat at another model source, and set its model with it. None and
/// `app` are the App's own provider. An idle chat's App is started again on
/// the new source; a chat with a turn under way refuses with 409.
pub(super) async fn post_session_endpoint(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SessionEndpointBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    // For another device, a ChatGPT connection does not exist.
    let hidden = peer.is_some()
        && body.endpoint_id.as_deref().is_some_and(|source| {
            crate::supervisor::lock_recovering(&app.store)
                .connection(source.trim())
                .is_ok_and(|connection| connection.kind == openremote_core::ConnectionKind::Chatgpt)
        });
    if hidden {
        return error(StatusCode::NOT_FOUND, "No such model connection.");
    }
    match app
        .supervisor
        .set_session_endpoint(
            &session_id,
            body.endpoint_id.as_deref(),
            body.model.as_deref(),
        )
        .await
    {
        Ok(session) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: Some(session_id),
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&session).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::OK, Json(session)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: Some(session_id),
                status: ReceiptStatus::Failed,
                result: None,
                error: Some(err.to_string()),
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            supervisor_error(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_address_is_held_only_when_another_device_changed_it() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::models::routes::tests::app(dir.path());
        let save = async |peer: bool, request: &str, address: &str, name: &str| {
            let body = json!({
                "request_id": request, "id": "e-1", "harness": "claude", "name": name,
                "base_url": address, "auth_kind": "none",
            });
            let peer = peer.then_some(axum::Extension(crate::http::PeerRequest));
            let body = Json(serde_json::from_value(body).unwrap());
            let answer = save_model_endpoint(State(Arc::clone(&app)), peer, body).await;
            assert_eq!(answer.status(), StatusCode::CREATED);
            crate::supervisor::lock_recovering(&app.store)
                .connection("e-1")
                .unwrap()
                .address_from_peer
        };
        assert!(!save(false, "1", "http://127.0.0.1:9", "One").await);
        assert!(!save(true, "2", "http://127.0.0.1:9", "Two").await);
        assert!(save(true, "3", "http://127.0.0.1:8", "Two").await);
        assert!(save(false, "4", "http://127.0.0.1:8", "Three").await);
        assert!(!save(false, "5", "http://127.0.0.1:7", "Three").await);
    }
}
