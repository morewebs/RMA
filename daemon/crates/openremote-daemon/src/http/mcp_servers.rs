use super::*;

// ---- MCP servers ----

pub(super) async fn list_mcp_servers(State(app): State<Arc<App>>) -> Response {
    Json(app.supervisor.mcp_server_entries()).into_response()
}

#[derive(Deserialize)]
pub(super) struct CreateMcpServerBody {
    request_id: String,
    machine: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    needs_key: bool,
    connection: Option<crate::mcp_bridge::Config>,
}

pub(super) async fn create_mcp_server(
    State(app): State<Arc<App>>,
    Json(body): Json<CreateMcpServerBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let Some(machine_id) = MachineId::parse(&body.machine) else {
        return error(StatusCode::BAD_REQUEST, "bad machine id");
    };
    // An MCP server is written by hand: its name, detail and launch command.
    let (Some(name), Some(detail), Some(command)) = (&body.name, &body.detail, &body.command)
    else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "an MCP server needs a name, a detail, and a launch command",
        );
    };
    if name.trim().is_empty() || command.trim().is_empty() {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "an MCP server needs a name and a launch command",
        );
    }
    if let Some(config) = &body.connection {
        if let Err(reason) = config.validate(command.trim()) {
            return error(StatusCode::UNPROCESSABLE_ENTITY, reason);
        }
    }
    match app.supervisor.add_mcp_server(
        &machine_id,
        name.trim(),
        detail.trim(),
        command.trim(),
        body.needs_key,
        body.connection,
    ) {
        Ok(plugin) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&plugin).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(plugin)).into_response()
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

pub(super) async fn remove_mcp_server(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<MachineActionQuery>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&query.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.remove_mcp_server(&id) {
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

#[derive(Deserialize)]
pub(super) struct EnabledBody {
    pub(super) request_id: String,
    pub(super) enabled: bool,
}

pub(super) async fn set_mcp_server_enabled(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EnabledBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.set_mcp_server_enabled(&id, body.enabled) {
        Ok(plugin) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&plugin).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::OK, Json(plugin)).into_response()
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

#[derive(Deserialize)]
pub(super) struct RequestIdBody {
    pub(super) request_id: String,
}

pub(super) async fn acknowledge_mcp_server_key(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RequestIdBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    match app.supervisor.acknowledge_mcp_server_key(&id) {
        Ok(plugin) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&plugin).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::OK, Json(plugin)).into_response()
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
