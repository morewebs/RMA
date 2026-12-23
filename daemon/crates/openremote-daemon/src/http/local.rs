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

fn bot_tool_gates_for(cfg: &openremote_bots::BotConfig) -> crate::bots::mcp::BotToolGates {
    crate::bots::mcp::BotToolGates {
        has_delegation: !cfg.delegation_bot_ids.is_empty(),
        enable_artifacts: true,
        enable_routines: true,
        enable_memory_v2: cfg.memory_mode == openremote_bots::MemoryMode::Openremote,
    }
}

pub(super) async fn get_session_bot_tools(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session_meta = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store
            .session(&chat)
            .ok()
            .and_then(|s| s.bot_id.clone().map(|bid| (bid, s.brief_mode.clone())))
    };
    let Some((bot_id, brief_mode)) = session_meta else {
        return Json(json!({"tools": []})).into_response();
    };
    let Ok(cfg) = app.bots.store.get_bot(&bot_id) else {
        return Json(json!({"tools": []})).into_response();
    };
    if cfg.is_deleted() {
        return Json(json!({"tools": []})).into_response();
    }
    let mode = crate::app::parse_brief_mode(brief_mode.as_deref());
    let constraints = openremote_bots::BriefConstraints::for_mode(mode, cfg.memory_mode);
    let gates = bot_tool_gates_for(&cfg);
    Json(json!({
        "tools": crate::bots::mcp::tool_schemas_for_bot(constraints, gates)
    }))
    .into_response()
}

#[derive(Deserialize)]
pub(super) struct BotToolCallBody {
    name: String,
    #[serde(default)]
    arguments: Value,
}

fn is_read_only_bot_tool(name: &str) -> bool {
    matches!(
        name,
        "bot_memory_search"
            | "bot_schedule_list"
            | "list_routines"
            | "artifact_read"
            | "artifact_list"
            | "search_tools"
    )
}

fn extract_host_from_url(url: &str) -> Option<String> {
    let after = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn build_bot_tool_policy_context(
    chat: &SessionId,
    bot_id: &str,
    owner_id: &str,
    mode: openremote_bots::BriefMode,
    tool_name: &str,
    arguments: &Value,
) -> openremote_bots::PolicyEvalContext {
    let read_only_hint = is_read_only_bot_tool(tool_name);
    let action = if read_only_hint {
        "mcp_read"
    } else {
        "mcp_write"
    };
    let url = arguments
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let host = url.as_deref().and_then(extract_host_from_url);
    let file_path = arguments
        .get("path")
        .or_else(|| arguments.get("file_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let resource_id = arguments
        .get("artifact_id")
        .or_else(|| arguments.get("resource_id"))
        .or_else(|| arguments.get("goal_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let app_id = if tool_name.starts_with("artifact_") {
        Some("artifacts".to_string())
    } else {
        arguments
            .get("app_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let command_or_target = arguments
        .get("command")
        .or_else(|| arguments.get("target_bot_id"))
        .or_else(|| arguments.get("target_bot_handle"))
        .or_else(|| arguments.get("artifact_id"))
        .or_else(|| arguments.get("goal_id"))
        .or_else(|| arguments.get("url"))
        .or_else(|| arguments.get("path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| tool_name.to_string());
    let initiator_kind = match mode {
        openremote_bots::BriefMode::Interactive => openremote_bots::InitiatorKind::Person,
        openremote_bots::BriefMode::LookAround => openremote_bots::InitiatorKind::Responsibility,
        openremote_bots::BriefMode::MemoryUpkeep => openremote_bots::InitiatorKind::Memory,
    };
    let destructive_hint = arguments
        .get("destructive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    openremote_bots::PolicyEvalContext {
        session_id: chat.to_string(),
        bot_id: bot_id.to_string(),
        actor_id: owner_id.to_string(),
        action: action.to_string(),
        tool_name: tool_name.to_string(),
        command_or_target,
        args: vec![arguments.to_string()],
        app_id,
        resource_id,
        host,
        file_path,
        url,
        element_role: arguments
            .get("element_role")
            .and_then(Value::as_str)
            .map(str::to_string),
        element_name: arguments
            .get("element_name")
            .and_then(Value::as_str)
            .map(str::to_string),
        input_type: arguments
            .get("input_type")
            .and_then(Value::as_str)
            .map(str::to_string),
        destructive_hint,
        read_only_hint,
        lasting_only: false,
        initiator_kind,
        proactive_origin: mode == openremote_bots::BriefMode::LookAround,
        host_folder_write: false,
        connector: None,
    }
}

fn record_tool_audit(
    app: &App,
    outcome: &str,
    dry_run: bool,
    ctx: &openremote_bots::PolicyEvalContext,
    surface: &str,
    target_summary: String,
    matched_rule_id: Option<String>,
) {
    let _ = app.bots.policy.record_audit(&openremote_bots::AuditEvent {
        id: format!("aud-{}", uuid::Uuid::new_v4().simple()),
        timestamp_ms: openremote_bots::now_ms(),
        outcome: outcome.to_string(),
        dry_run,
        actor_id: ctx.actor_id.clone(),
        bot_id: Some(ctx.bot_id.clone()),
        session_id: Some(ctx.session_id.clone()),
        run_id: None,
        initiator_kind: ctx.initiator_kind,
        initiator_id: Some(ctx.bot_id.clone()),
        credential_kind: openremote_bots::CredentialKind::Session,
        surface: surface.to_string(),
        action: format!("mcp.{}", ctx.tool_name),
        target_summary,
        matched_rule_id,
    });
}

/// The answer to a call a person decides first: the approval that waits for
/// them, and what the agent does meanwhile. A call repeated while it waits is
/// answered the same, and the person is not told of it again.
fn ask_person_first(
    app: &App,
    ctx: &openremote_bots::PolicyEvalContext,
    tool: &str,
    approval: Option<openremote_bots::PendingApproval>,
    reason: &str,
    newly_asked: bool,
) -> Response {
    let Some(approval) = approval else {
        return Json(json!({
            "content": [{"type": "text", "text": "The approval request could not be made, so this call did not run."}],
            "isError": true
        }))
        .into_response();
    };
    let handoff = approval.handoff_only;
    if newly_asked {
        let (kind, answer, audited, said) = if handoff {
            (
                "policy.handoff",
                "handoff",
                format!("Human handoff {} required: {reason}", approval.id),
                format!(
                    "Human handoff {} required for {tool}: {reason}",
                    approval.id
                ),
            )
        } else {
            (
                "policy.asked",
                "ask",
                format!("Waiting on approval {}: {reason}", approval.id),
                format!("Approval {} required for {tool}: {reason}", approval.id),
            )
        };
        record_tool_audit(app, "asked", false, ctx, "governance", audited, None);
        let mut entry = crate::bots::BotActivityEntry::new(&ctx.bot_id, kind, said);
        entry.approval_decision = Some(answer.into());
        let _ = app.bots.record_activity(&entry);
        app.notify_data_changed("approvals", Some(ctx.bot_id.clone()));
    }
    let next = if handoff {
        "The owner does this step themselves, so do not call it again. End your turn and say what you need from them."
    } else {
        "Nothing has run. End your turn and say what you wait for. RMA does not tell you when it is decided: once the owner says it is allowed, call this tool again with exactly the same arguments."
    };
    let payload = json!({
        "status": if handoff { "human_handoff_required" } else { "approval_required" },
        "approval_id": approval.id,
        "handoff_only": handoff,
        "action_kind": approval.action_kind,
        "reason": reason,
        "message": format!("'{tool}' waits for the owner: {reason}. {next}"),
    });
    Json(json!({
        "content": [{"type": "text", "text": payload.to_string()}],
        "approval": approval,
        "isError": false
    }))
    .into_response()
}

pub(super) async fn call_session_bot_tool(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<BotToolCallBody>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session_meta = {
        let store = crate::supervisor::lock_recovering(&app.store);
        store
            .session(&chat)
            .ok()
            .and_then(|s| s.bot_id.clone().map(|bid| (bid, s.brief_mode.clone())))
    };
    let Some((bot_id, brief_mode)) = session_meta else {
        return Json(json!({
            "content": [{"type": "text", "text": "this chat is not bound to a bot"}],
            "isError": true
        }))
        .into_response();
    };
    let cfg = match app.bots.store.get_bot(&bot_id) {
        Ok(c) if !c.is_deleted() => c,
        _ => {
            return Json(json!({
                "content": [{"type": "text", "text": format!("bot '{bot_id}' is unavailable or deleted")}],
                "isError": true
            }))
            .into_response();
        }
    };
    let mode = crate::app::parse_brief_mode(brief_mode.as_deref());
    let owner_id = cfg.owner_id.as_deref().unwrap_or("local").to_string();
    let policy_ctx =
        build_bot_tool_policy_context(&chat, &bot_id, &owner_id, mode, &body.name, &body.arguments);
    let rules = app.bots.read_guard_rules(&bot_id).unwrap_or_default();
    // What this kind of turn never runs is refused before the policy is asked:
    // an approval must not be asked for, or spent, on a call that cannot run.
    let constraints = openremote_bots::BriefConstraints::for_mode(mode, cfg.memory_mode);
    if !constraints.allow_tools || (constraints.read_only && !is_read_only_bot_tool(&body.name)) {
        let why = if constraints.allow_tools {
            format!("'{}' is refused: this turn only reads", body.name)
        } else {
            "tools are disabled in memory_upkeep mode".to_string()
        };
        record_tool_audit(
            &app,
            "refused",
            false,
            &policy_ctx,
            "app",
            why.clone(),
            None,
        );
        return Json(json!({
            "content": [{"type": "text", "text": why}],
            "isError": true
        }))
        .into_response();
    }
    // The card and the stored approval name the call without the secrets in it.
    let shown = app.bots.redactor.redact_value(&body.arguments);
    let decided = match app.bots.policy.authorize_call_shown_as(
        &policy_ctx,
        &body.arguments,
        &shown,
        &rules,
    ) {
        Ok(res) => res,
        Err(err) => {
            record_tool_audit(
                &app,
                "refused",
                false,
                &policy_ctx,
                "governance",
                format!("policy evaluation error: {err}"),
                None,
            );
            return Json(json!({
                "content": [{"type": "text", "text": format!("Policy evaluation failed (fail-closed): {err}")}],
                "isError": true
            }))
            .into_response();
        }
    };

    let approval = decided.approval;
    match decided.verdict {
        openremote_bots::PolicyVerdict::Deny {
            reason,
            matched_rule_id,
        } => {
            record_tool_audit(
                &app,
                "refused",
                false,
                &policy_ctx,
                "governance",
                reason.clone(),
                matched_rule_id,
            );
            let mut entry = crate::bots::BotActivityEntry::new(
                &bot_id,
                "policy.denied",
                format!("Denied tool {}: {reason}", body.name),
            );
            entry.approval_decision = Some("deny".into());
            let _ = app.bots.record_activity(&entry);
            Json(json!({
                "content": [{"type": "text", "text": format!("Blocked by policy: {reason}")}],
                "isError": true
            }))
            .into_response()
        }
        openremote_bots::PolicyVerdict::Ask { reason, .. } => ask_person_first(
            &app,
            &policy_ctx,
            &body.name,
            approval,
            &reason,
            decided.newly_asked,
        ),
        openremote_bots::PolicyVerdict::Handoff { reason, .. } => ask_person_first(
            &app,
            &policy_ctx,
            &body.name,
            approval,
            &reason,
            decided.newly_asked,
        ),
        openremote_bots::PolicyVerdict::Allow {
            dry_run_forbid_rule,
            ..
        } => {
            if body.name == "search_tools" {
                let query = body
                    .arguments
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let limit = body
                    .arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|n| (n as usize).clamp(1, 50))
                    .unwrap_or(15);
                let schemas =
                    crate::bots::mcp::tool_schemas_for_bot(constraints, bot_tool_gates_for(&cfg));
                let mut catalog = Vec::with_capacity(schemas.len());
                let mut all_names = std::collections::BTreeSet::new();
                for schema in &schemas {
                    if let Some(name) = schema.get("name").and_then(Value::as_str) {
                        let summary = schema
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        all_names.insert(name.to_string());
                        catalog.push(openremote_bots::ToolDescriptor {
                            name: name.to_string(),
                            app: "bot".to_string(),
                            summary,
                            read_only: is_read_only_bot_tool(name),
                            core: false,
                        });
                    }
                }
                let matches =
                    openremote_bots::search_deferred_tools(&catalog, &all_names, query, limit);
                record_tool_audit(
                    &app,
                    "allowed",
                    dry_run_forbid_rule.is_some(),
                    &policy_ctx,
                    "app",
                    format!("search_tools query='{query}' ({} match(es))", matches.len()),
                    dry_run_forbid_rule,
                );
                let out = json!({ "query": query, "tools": matches });
                return Json(json!({
                    "content": [{"type": "text", "text": out.to_string()}]
                }))
                .into_response();
            }

            let mut args = body.arguments;
            if let Some(obj) = args.as_object_mut() {
                if matches!(body.name.as_str(), "message_bot" | "bot_handoff")
                    && !obj.contains_key("parent_session_id")
                {
                    obj.insert("parent_session_id".to_string(), json!(chat.to_string()));
                }
                if body.name == "artifact_create" && !obj.contains_key("session_id") {
                    obj.insert("session_id".to_string(), json!(chat.to_string()));
                }
            }

            let mut mcp_ctx = crate::bots::mcp::BotMcpContext::with_mode(&bot_id, mode);
            mcp_ctx.actor = Some(owner_id);

            match crate::bots::mcp::dispatch_tool_async(&app.bots, &mcp_ctx, &body.name, args).await
            {
                Ok(result) => {
                    record_tool_audit(
                        &app,
                        "allowed",
                        dry_run_forbid_rule.is_some(),
                        &policy_ctx,
                        "app",
                        policy_ctx.command_or_target.clone(),
                        dry_run_forbid_rule,
                    );
                    if body.name == "artifact_create" {
                        if let Some(artifact_id) =
                            result.pointer("/artifact/meta/id").and_then(Value::as_str)
                        {
                            let _ = app.bots.policy.record_session_creation(
                                chat.to_string(),
                                "artifacts",
                                artifact_id,
                            );
                        }
                    }
                    match body.name.as_str() {
                        "manage_memory" | "bot_memory_append" | "bot_memory_update" => {
                            app.notify_data_changed("memories", Some(bot_id.clone()));
                        }
                        "create_routine" | "complete_goal" => {
                            app.notify_data_changed("routines", Some(bot_id.clone()));
                        }
                        "artifact_create" | "artifact_edit" | "artifact_patch" => {
                            app.notify_data_changed("artifacts", Some(bot_id.clone()));
                        }
                        "ask_person" | "bot_ask_user" => {
                            app.notify_data_changed("attention", Some(bot_id.clone()));
                        }
                        _ => {}
                    }
                    Json(json!({
                        "content": [{"type": "text", "text": result.to_string()}]
                    }))
                    .into_response()
                }
                Err(err) => {
                    record_tool_audit(
                        &app,
                        "failed",
                        dry_run_forbid_rule.is_some(),
                        &policy_ctx,
                        "app",
                        err.to_string(),
                        dry_run_forbid_rule,
                    );
                    Json(json!({
                        "content": [{"type": "text", "text": err.to_string()}],
                        "isError": true
                    }))
                    .into_response()
                }
            }
        }
    }
}

#[cfg(test)]
mod bot_mcp_policy_tests {
    use super::*;
    use axum::body::to_bytes;
    use tower::ServiceExt;

    fn test_app(dir: &std::path::Path) -> Arc<App> {
        let store = Arc::new(std::sync::Mutex::new(
            openremote_core::Store::open(dir.to_path_buf()).expect("store"),
        ));
        let supervisor = crate::supervisor::Supervisor::new(
            Arc::clone(&store),
            crate::registry::HarnessRegistry::none(),
        );
        App::assemble(
            crate::app::AppOptions {
                data_dir: dir.to_path_buf(),
                token: "local-test-token".into(),
                cloud: openremote_cloud::CloudConfig::from_env(),
            },
            store,
            supervisor,
        )
    }

    fn insert_bot_session(app: &App, bot_id: &str, brief_mode: Option<&str>) -> SessionId {
        let sid = SessionId::new();
        let mut store = crate::supervisor::lock_recovering(&app.store);
        let session = openremote_core::Session {
            id: sid,
            harness: "claude".into(),
            app_account_id: None,
            workspace: None,
            status: openremote_core::SessionStatus::Idle,
            model: None,
            endpoint_id: None,
            effort: None,
            permission_mode: None,
            harness_session_ref: None,
            created_at: 1,
            updated_at: 1,
            last_error: None,
            next_turn: 0,
            fast: false,
            approved_tools: Vec::new(),
            executor: None,
            title: Some("Bot chat".into()),
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: None,
            bot_id: Some(bot_id.to_string()),
            participant_bot_ids: Vec::new(),
            brief_mode: brief_mode.map(str::to_string),
            imported_from: None,
            pinned: false,
        };
        store
            .append(
                sid,
                openremote_core::EventPayload::SessionCreated { session },
            )
            .unwrap();
        sid
    }

    #[tokio::test]
    async fn bot_tools_and_policy_enforce_modes_boundaries_approvals_and_session_creations() {
        let dir = tempfile::TempDir::new().unwrap();
        let app = test_app(dir.path());
        let mut cfg = openremote_bots::BotConfig::new("ops-bot", "Ops", "ops", "claude").unwrap();
        cfg.delegation_bot_ids = vec!["peer-bot".into()];
        app.bots.store.create_bot(&cfg, "# Ops", "").unwrap();

        let interactive_sid = insert_bot_session(&app, "ops-bot", Some("interactive"));
        let look_around_sid = insert_bot_session(&app, "ops-bot", Some("look_around"));
        let upkeep_sid = insert_bot_session(&app, "ops-bot", Some("memory_upkeep"));

        let console = crate::http::router(Arc::clone(&app));
        let auth = "Bearer local-test-token";

        // 1. Interactive session exposes extended gated tools (including message_bot).
        let resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/sessions/{interactive_sid}/bots/tools"))
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let tools_json: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let names: Vec<&str> = tools_json["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(names.contains(&"message_bot"), "{names:?}");
        assert!(names.contains(&"artifact_create"), "{names:?}");
        assert!(names.contains(&"manage_memory"), "{names:?}");

        // 2. LookAround omits write/send tools; MemoryUpkeep exposes zero tools.
        let la_resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/sessions/{look_around_sid}/bots/tools"))
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let la_json: Value =
            serde_json::from_slice(&to_bytes(la_resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let la_names: Vec<&str> = la_json["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(!la_names.contains(&"artifact_create"), "{la_names:?}");
        assert!(!la_names.contains(&"message_bot"), "{la_names:?}");
        assert!(la_names.contains(&"artifact_list"), "{la_names:?}");

        let mu_resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/sessions/{upkeep_sid}/bots/tools"))
                    .header(header::AUTHORIZATION, auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let mu_json: Value =
            serde_json::from_slice(&to_bytes(mu_resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert!(mu_json["tools"].as_array().unwrap().is_empty());

        // 3. Allowed `artifact_create` executes, audits, and records session creation.
        let art_body = json!({
            "name": "artifact_create",
            "arguments": {
                "kind": "document",
                "title": "Status Report",
                "content": { "markdown": "# All green" }
            }
        });
        let art_resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/sessions/{interactive_sid}/bots/call"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(art_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let art_json: Value =
            serde_json::from_slice(&to_bytes(art_resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert!(
            art_json.get("isError").and_then(Value::as_bool) != Some(true),
            "{art_json}"
        );
        let inner: Value =
            serde_json::from_str(art_json["content"][0]["text"].as_str().unwrap()).unwrap();
        let artifact_id = inner["artifact"]["meta"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Confirm session-created exemption works for DeleteOrArchive on this artifact.
        let del_eval = app
            .bots
            .policy
            .evaluate_what_if(
                &openremote_bots::PolicyEvalContext {
                    session_id: interactive_sid.to_string(),
                    bot_id: "ops-bot".into(),
                    actor_id: "local".into(),
                    action: "mcp_write".into(),
                    tool_name: "delete_artifact".into(),
                    command_or_target: artifact_id.clone(),
                    app_id: Some("artifacts".into()),
                    resource_id: Some(artifact_id),
                    ..Default::default()
                },
                &[],
            )
            .unwrap();
        assert!(matches!(
            del_eval.final_verdict,
            openremote_bots::PolicyVerdict::Allow { .. }
        ));

        // 4. Cedar Boundary `Forbid` blocks `bot_memory_append` and audits `refused`.
        app.bots
            .policy
            .save_boundaries(vec![openremote_bots::BoundaryRule {
                id: "forbid-mem".into(),
                name: "Block bot_memory_append".into(),
                effect: openremote_bots::BoundaryEffect::Forbid,
                action: "mcp_write".into(),
                bot_id: Some("ops-bot".into()),
                tool_pattern: Some("bot_memory_*".into()),
                host_pattern: None,
                path_pattern: None,
                initiator_not_person: None,
                dry_run: false,
                enabled: true,
                cedar_text: None,
            }])
            .unwrap();
        let deny_resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/sessions/{interactive_sid}/bots/call"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "name": "bot_memory_append",
                            "arguments": { "entry": "- should fail" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let deny_json: Value =
            serde_json::from_slice(&to_bytes(deny_resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(deny_json["isError"], true, "{deny_json}");

        // 5. ExtraVigilant triggers real PendingApproval on write calls + audit `asked`.
        app.bots.policy.save_boundaries(vec![]).unwrap();
        app.bots
            .policy
            .update_preferences(openremote_bots::ApprovalPreferences {
                extra_vigilant: true,
                reviewer_guidance: None,
            })
            .unwrap();
        let ask_resp = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/sessions/{interactive_sid}/bots/call"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "name": "bot_memory_append",
                            "arguments": { "entry": "- needs approval" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let ask_json: Value =
            serde_json::from_slice(&to_bytes(ask_resp.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert!(ask_json["approval"]["id"].as_str().is_some(), "{ask_json}");
        assert_eq!(
            app.bots
                .policy
                .list_pending_approvals(Some("ops-bot"))
                .unwrap()
                .len(),
            1
        );

        // The same call again waits on the same approval. Once it is allowed
        // it goes through one time, and any other call still asks.
        let call = |entry: &str| {
            let console = console.clone();
            let body = json!({"name": "bot_memory_append", "arguments": {"entry": entry}});
            async move {
                let resp = console
                    .oneshot(
                        Request::builder()
                            .method(Method::POST)
                            .uri(format!("/sessions/{interactive_sid}/bots/call"))
                            .header(header::AUTHORIZATION, auth)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(body.to_string()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
                serde_json::from_slice::<Value>(&bytes).unwrap()
            }
        };
        let asked = |app: &App| {
            app.bots
                .policy
                .query_audit(&openremote_bots::AuditQuery::default())
                .unwrap()
                .iter()
                .filter(|a| a.outcome == "asked")
                .count()
        };
        let asked_once = asked(&app);
        let approval_id = ask_json["approval"]["id"].as_str().unwrap();
        let again = call("- needs approval").await;
        assert_eq!(again["approval"]["id"], approval_id, "{again}");
        assert_eq!(asked(&app), asked_once, "the owner is told once");
        app.bots
            .policy
            .decide_approval(
                approval_id,
                openremote_bots::ApprovalDecisionKind::AllowOnce,
            )
            .unwrap();
        let other = call("- something else").await;
        assert!(other["approval"]["id"].is_string(), "{other}");
        let ran = call("- needs approval").await;
        assert!(ran.get("approval").is_none(), "{ran}");
        assert_ne!(ran["isError"], true, "{ran}");
        let memory = app.bots.store.load_bot("ops-bot").unwrap().memory_md;
        assert_eq!(memory.matches("- needs approval").count(), 1, "{memory}");
        let spent = call("- needs approval").await;
        assert!(spent["approval"]["id"].is_string(), "{spent}");
        assert_ne!(spent["approval"]["id"], approval_id);

        // 6. `search_tools` (read-only) still succeeds under ExtraVigilant.
        let search_resp = console
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/sessions/{interactive_sid}/bots/call"))
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "name": "search_tools",
                            "arguments": { "query": "artifact" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let search_json: Value = serde_json::from_slice(
            &to_bytes(search_resp.into_body(), 1024 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        let search_inner: Value =
            serde_json::from_str(search_json["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(
            !search_inner["tools"].as_array().unwrap().is_empty(),
            "{search_inner}"
        );

        let audits = app
            .bots
            .policy
            .query_audit(&openremote_bots::AuditQuery::default())
            .unwrap();
        assert!(audits.iter().any(|a| a.outcome == "allowed"));
        assert!(audits.iter().any(|a| a.outcome == "refused"));
        assert!(audits.iter().any(|a| a.outcome == "asked"));
    }
}
