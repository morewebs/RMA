use super::*;

// ---- automations ----

pub(super) async fn list_rules(State(app): State<Arc<App>>) -> Response {
    Json(app.supervisor.rules()).into_response()
}

#[derive(Deserialize)]
pub(super) struct SaveRuleBody {
    request_id: String,
    #[serde(default)]
    id: Option<String>,
    name: String,
    trigger: openremote_core::Trigger,
    harness: String,
    /// Left out, an edit keeps the account the rule has, so a console that
    /// does not know of accounts never drops it. Null is the existing sign-in.
    #[serde(
        default,
        deserialize_with = "crate::bots::routes::deserialize_explicit_option"
    )]
    app_account_id: Option<Option<String>>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    workspace: String,
    machine: String,
    task: String,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    priority: Option<openremote_core::AutomationPriority>,
    #[serde(default)]
    pause_on_failures: bool,
    /// Left out, an edit keeps what the rule has. Null is RMA's own time.
    #[serde(
        default,
        deserialize_with = "crate::bots::routes::deserialize_explicit_option"
    )]
    quiet_minutes: Option<Option<u32>>,
}

pub(super) async fn save_rule(
    State(app): State<Arc<App>>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SaveRuleBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let (Some(machine_id), existing) = (
        openremote_core::MachineId::parse(&body.machine),
        body.id.as_deref().and_then(openremote_core::RuleId::parse),
    ) else {
        return error(StatusCode::BAD_REQUEST, "bad machine id");
    };
    let saved = existing.and_then(|id| {
        app.supervisor
            .rules()
            .into_iter()
            .find(|rule| rule.id == id)
    });
    let quiet_minutes = match body.quiet_minutes {
        Some(minutes) => minutes,
        None => saved.as_ref().and_then(|rule| rule.quiet_minutes),
    };
    let saved_account = saved
        .filter(|rule| rule.harness == body.harness && rule.machine == machine_id)
        .and_then(|rule| rule.app_account_id);
    let app_account_id = match body.app_account_id {
        Some(account) => given(account),
        None => saved_account.clone(),
    };
    // A ChatGPT plan stays with the person at this machine.
    if peer.is_some()
        && app_account_id != saved_account
        && app_account_id
            .as_deref()
            .is_some_and(|account| app.supervisor.is_plan_account(account))
    {
        return error(StatusCode::NOT_FOUND, "App account does not exist.");
    }
    let rule = openremote_core::AutomationRule {
        id: existing.unwrap_or_default(),
        name: body.name,
        trigger: body.trigger,
        harness: body.harness,
        app_account_id,
        model: body.model,
        effort: body.effort,
        permission_mode: body.permission_mode,
        workspace: std::path::PathBuf::from(&body.workspace),
        machine: machine_id,
        task: body.task,
        // The supervisor applies an explicit enabled change on edit.
        enabled: true,
        priority: body.priority,
        pause_on_failures: body.pause_on_failures,
        quiet_minutes,
        consecutive_failures: 0,
        runs: Vec::new(),
        last_chat: None,
        last_run: None,
        created_at: openremote_core::now_ms(),
        updated_at: openremote_core::now_ms(),
    };
    match app.supervisor.save_rule(rule, existing, body.enabled) {
        Ok(rule) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&rule).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(rule)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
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

pub(super) async fn remove_rule(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<MachineActionQuery>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&query.request_id) {
        return receipt_response(&receipt);
    }
    let Some(rule_id) = openremote_core::RuleId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad rule id");
    };
    match app.supervisor.remove_rule(&rule_id) {
        Ok(()) => {
            let receipt = Receipt {
                request_id: query.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(json!({"removed": true})),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            receipt_response(&receipt)
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: query.request_id,
                session_id: None,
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

pub(super) async fn set_rule_enabled(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EnabledBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(rule_id) = openremote_core::RuleId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad rule id");
    };
    match app.supervisor.set_rule_enabled(&rule_id, body.enabled) {
        Ok(rule) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&rule).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::OK, Json(rule)).into_response()
        }
        Err(err) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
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

pub(super) async fn run_rule(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestIdBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(rule_id) = openremote_core::RuleId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad rule id");
    };
    match app.supervisor.run_rule(&rule_id).await {
        Ok(session) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: Some(session.id),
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
                session_id: None,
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

/// A webhook arriving for a rule - open route, the rule's key is the
/// credential: `/hooks/{rule-id}?key=…`. The raw body is the delivery's
/// identity (hook senders bring no request_id), so it is read whole and
/// hashed for the dedup window. A refused delivery - a replay, a
/// cooldown - answers 200 with `fired: false`, never an error status:
/// an error is what sends a retrying sender around again, and the retry
/// is exactly what the refusal exists to stop.
pub(super) async fn incoming_webhook(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<WebhookQuery>,
    body: axum::body::Bytes,
) -> Response {
    let Some(rule_id) = openremote_core::RuleId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad rule id");
    };
    match app
        .supervisor
        .fire_webhook(&rule_id, query.key.as_deref(), &body)
        .await
    {
        Ok(crate::supervisor::WebhookFire::Fired(session)) => (
            StatusCode::OK,
            Json(json!({"fired": true, "chat": session.id.to_string()})),
        )
            .into_response(),
        Ok(crate::supervisor::WebhookFire::Refused(reason)) => (
            StatusCode::OK,
            Json(json!({"fired": false, "reason": reason})),
        )
            .into_response(),
        Err(err) => supervisor_error(err),
    }
}

#[derive(Deserialize)]
pub(super) struct WebhookQuery {
    #[serde(default)]
    key: Option<String>,
}
