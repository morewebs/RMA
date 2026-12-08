use super::*;

// ---- projects ----

pub(super) async fn list_projects(State(app): State<Arc<App>>) -> Response {
    Json(app.supervisor.projects()).into_response()
}

#[derive(Deserialize)]
pub(super) struct SaveProjectBody {
    request_id: String,
    /// One folder this release; the array is the multi-folder future.
    folders: Vec<String>,
}

pub(super) async fn save_project(
    State(app): State<Arc<App>>,
    Json(body): Json<SaveProjectBody>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&body.request_id) {
        return receipt_response(&receipt);
    }
    let folders: Vec<std::path::PathBuf> =
        body.folders.iter().map(std::path::PathBuf::from).collect();
    match app.supervisor.save_project(folders) {
        Ok(project) => {
            let receipt = Receipt {
                request_id: body.request_id,
                session_id: None,
                status: ReceiptStatus::Completed,
                result: Some(serde_json::to_value(&project).unwrap_or(Value::Null)),
                error: None,
                updated_at: openremote_core::now_ms(),
            };
            app.supervisor.record_receipt(receipt.clone());
            (StatusCode::CREATED, Json(project)).into_response()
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

pub(super) async fn remove_project(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<MachineActionQuery>,
) -> Response {
    if let Some(receipt) = app.supervisor.receipt(&query.request_id) {
        return receipt_response(&receipt);
    }
    let Some(project_id) = openremote_core::ProjectId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad project id");
    };
    match app.supervisor.remove_project(&project_id) {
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
