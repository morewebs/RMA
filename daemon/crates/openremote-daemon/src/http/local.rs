use super::*;

// ---- Local daemon lifecycle status & graceful shutdown (local only) ----

pub(super) async fn get_daemon_status(State(app): State<Arc<App>>) -> Response {
    let now_ms = openremote_core::now_ms();
    let mode = app
        .mode
        .get()
        .copied()
        .unwrap_or(crate::instance::DaemonMode::Desktop);
    Json(json!({
        "pid": std::process::id(),
        "mode": mode,
        "port": app.port.get().copied(),
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": app.data_dir.display().to_string(),
        "browser_hosted": app.browser.is_hosted(),
        "started_at_ms": app.started_at_ms,
        "uptime_ms": now_ms.saturating_sub(app.started_at_ms),
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
pub(super) struct ShutdownBody {
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    force: bool,
}

pub(super) async fn post_daemon_shutdown(
    State(app): State<Arc<App>>,
    body: axum::body::Bytes,
) -> Response {
    let parsed: ShutdownBody = if body.is_empty() {
        ShutdownBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(val) => val,
            Err(_) => return error(StatusCode::BAD_REQUEST, "invalid shutdown body"),
        }
    };
    let mode = app
        .mode
        .get()
        .copied()
        .unwrap_or(crate::instance::DaemonMode::Desktop);
    if mode != crate::instance::DaemonMode::Serve && !parsed.force {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "daemon is running in '{}' mode; pass force=true to stop it",
                    mode.as_str()
                ),
                "code": "managed_daemon",
                "mode": mode,
            })),
        )
            .into_response();
    }
    let reason = parsed
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("cli_shutdown")
        .to_string();
    let _ = app.shutdown_tx.send_replace(Some(reason.clone()));
    (
        StatusCode::ACCEPTED,
        Json(json!({
            "ok": true,
            "stopping": true,
            "mode": mode,
            "reason": reason,
        })),
    )
        .into_response()
}

// ---- Local bounded chat history read (works for both private and synced chats) ----

const LOCAL_HISTORY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Deserialize, Default)]
pub(super) struct HistoryQuery {
    #[serde(default)]
    from: u64,
    #[serde(default)]
    limit: Option<usize>,
}

pub(super) async fn get_session_history(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<HistoryQuery>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };
    let (lines, head) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store
            .raw_range(&session_id, query.from, LOCAL_HISTORY_BYTES)
            .unwrap_or_default()
    };
    let mut events: Vec<Value> = lines
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    if let Some(limit) = query.limit {
        let capped = limit.clamp(1, 2000);
        if events.len() > capped {
            let drain_end = events.len() - capped;
            events.drain(..drain_end);
        }
    }
    let decisions = app.supervisor.decisions(&session_id);
    Json(json!({
        "session": session,
        "head": head,
        "events": events,
        "decisions": decisions,
    }))
    .into_response()
}

// ---- Local redacted diagnostics & state backup (local only) ----

pub(super) async fn get_diagnostics(State(app): State<Arc<App>>) -> Response {
    let (
        schema_version,
        session_count,
        synced_session_count,
        project_count,
        plugin_count,
        mcp_server_count,
        rule_count,
    ) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let sessions = store.sessions();
        let synced = sessions.iter().filter(|s| s.executor.is_some()).count();
        (
            store.schema_version(),
            sessions.len(),
            synced,
            store.projects().len(),
            store.installed_plugins().len(),
            store.mcp_servers().len(),
            store.rules().len(),
        )
    };
    let bot_count = app.bots.store.list_bots().map(|b| b.len()).unwrap_or(0);
    let uncertain_receipt_count = app.supervisor.uncertain_receipts().len();
    let (active_processes, sleeping_sessions) = {
        let tracker = crate::supervisor::lock_recovering(&app.lifecycle);
        (tracker.active_process_count(), tracker.sleeping_count())
    };
    let harnesses: Vec<Value> = app
        .supervisor
        .harnesses()
        .into_iter()
        .map(|h| {
            json!({
                "id": h.id,
                "name": h.name,
                "available": h.available,
                "enabled": h.enabled,
                "version": h.version,
                "signed_in": h.signed_in,
                "plugin": h.plugin.is_some(),
                "honors": h.honors,
            })
        })
        .collect();
    let cloud_signed_in = app.cloud.device_id().is_some();
    let cloud_kind = app.cloud.mesh().map(|m| m.kind().to_string());
    Json(json!({
        "generated_at_ms": openremote_core::now_ms(),
        "daemon_version": env!("CARGO_PKG_VERSION"),
        "state_schema_version": schema_version,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "counts": {
            "sessions": session_count,
            "synced_sessions": synced_session_count,
            "projects": project_count,
            "plugins": plugin_count,
            "mcp_servers": mcp_server_count,
            "automations": rule_count,
            "bots": bot_count,
            "uncertain_receipts": uncertain_receipt_count,
            "active_processes": active_processes,
            "sleeping_sessions": sleeping_sessions,
        },
        "cloud": {
            "signed_in": cloud_signed_in,
            "device_kind": cloud_kind,
        },
        "harnesses": harnesses,
    }))
    .into_response()
}

pub(super) async fn post_state_backup(State(app): State<Arc<App>>) -> Response {
    let store = crate::supervisor::lock_recovering(&app.store);
    match store.backup_state() {
        Ok(_) => Json(json!({
            "ok": true,
            "schema_version": store.schema_version(),
        }))
        .into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

// ---- Local trust policy (console only, never exposed to peers) ----

pub(super) async fn get_trust_policy(State(app): State<Arc<App>>) -> Response {
    let policy = crate::supervisor::lock_recovering(&app.store)
        .trust_policy()
        .clone();
    Json(policy).into_response()
}

pub(super) async fn put_trust_policy(
    State(app): State<Arc<App>>,
    Json(policy): Json<openremote_core::TrustPolicy>,
) -> Response {
    let mut store = crate::supervisor::lock_recovering(&app.store);
    match store.set_trust_policy(policy) {
        Ok(()) => Json(store.trust_policy().clone()).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

// ---- Declarative ACP harnesses (local only) ----

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum PutAcpHarnessesBody {
    List(Vec<openremote_acp::AcpHarnessConfig>),
    Wrapped {
        harnesses: Vec<openremote_acp::AcpHarnessConfig>,
    },
}

pub(super) async fn get_acp_harnesses(State(app): State<Arc<App>>) -> Response {
    match openremote_acp::load_from_data_dir(&app.data_dir) {
        Ok(harnesses) => Json(json!({"harnesses": harnesses})).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub(super) async fn put_acp_harnesses(
    State(app): State<Arc<App>>,
    Json(body): Json<PutAcpHarnessesBody>,
) -> Response {
    let harnesses = match body {
        PutAcpHarnessesBody::List(list) => list,
        PutAcpHarnessesBody::Wrapped { harnesses } => harnesses,
    };
    if let Err(err) = openremote_acp::config::validate_all(&harnesses) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string());
    }
    let payload = match serde_json::to_vec_pretty(&json!({"harnesses": harnesses})) {
        Ok(bytes) => bytes,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let path = openremote_acp::config_path(&app.data_dir);
    if let Err(err) = openremote_core::fsx::write_private(&path, &payload) {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("could not save acp-harnesses.json: {err}"),
        );
    }
    app.supervisor.reprobe_harnesses().await;
    Json(json!({"harnesses": harnesses})).into_response()
}

// ---- Per-session Bot MCP tools (local only, empty for non-bot chats) ----

pub(super) async fn get_session_bot_tools(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let bot_id = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store.session(&chat).ok().and_then(|s| s.bot_id.clone())
    };
    let Some(bot_id) = bot_id else {
        return Json(json!({"tools": []})).into_response();
    };
    let Ok(cfg) = app.bots.store.get_bot(&bot_id) else {
        return Json(json!({"tools": []})).into_response();
    };
    let constraints = openremote_bots::BriefConstraints::for_mode(
        openremote_bots::BriefMode::Interactive,
        cfg.memory_mode,
    );
    Json(json!({"tools": crate::bots::mcp::tool_schemas(constraints)})).into_response()
}

#[derive(Deserialize)]
pub(super) struct BotToolCallBody {
    name: String,
    #[serde(default)]
    arguments: Value,
}

pub(super) async fn call_session_bot_tool(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<BotToolCallBody>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let bot_id = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store.session(&chat).ok().and_then(|s| s.bot_id.clone())
    };
    let Some(bot_id) = bot_id else {
        return Json(json!({
            "content": [{"type": "text", "text": "this chat is not bound to a bot"}],
            "isError": true
        }))
        .into_response();
    };
    // Evaluate bot SafetyGuard rules before executing any bot MCP tool.
    if let Ok(rules) = app.bots.read_guard_rules(&bot_id) {
        let guard = openremote_bots::SafetyGuard::new(rules);
        let guard_req = openremote_bots::GuardRequest {
            bot_id: bot_id.clone(),
            tool: body.name.clone(),
            command_or_target: body.name.clone(),
            args: vec![body.arguments.to_string()],
            lasting_only: false,
            actor: Some(format!("session:{chat}")),
            connector: None,
        };
        let (decision, _audit) = guard.evaluate_with_audit(&guard_req);
        if decision.action.is_denied() {
            let mut entry = crate::bots::BotActivityEntry::new(
                &bot_id,
                "guard.denied",
                format!("Denied tool {}: {}", body.name, decision.reason),
            );
            entry.approval_decision = Some("deny".into());
            let _ = app.bots.record_activity(&entry);
            return Json(json!({
                "content": [{"type": "text", "text": format!("Blocked by Safety Guard: {}", decision.reason)}],
                "isError": true
            }))
            .into_response();
        }
    }
    let ctx = crate::bots::mcp::BotMcpContext::interactive(&bot_id);
    match crate::bots::mcp::dispatch_tool(&app.bots, &ctx, &body.name, body.arguments) {
        Ok(result) => Json(json!({
            "content": [{"type": "text", "text": result.to_string()}]
        }))
        .into_response(),
        Err(err) => Json(json!({
            "content": [{"type": "text", "text": err.to_string()}],
            "isError": true
        }))
        .into_response(),
    }
}
