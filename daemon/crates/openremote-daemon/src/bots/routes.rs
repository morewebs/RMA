//! Local-only Axum HTTP router for OpenRemote Bots (`/bots`, `/bots/{id}/...`).
//!
//! Uses OpenRemote's no-`/api/` Axum 0.8 `{id}` path convention and is intended
//! strictly for this device's console (never added to `PEER_ROUTES`).

use std::path::Path;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_bots::{
    AccessRequest, BotAcl, BotConfig, BotError, ConnectorKind, ConnectorsConfig, GuardAction,
    GuardRequest, GuardRule, ImportOptions, MemoryMode, PermissionMode, SafetyGuard,
    import_bot_folder, normalize_handle, scan_import_folder, starter_templates,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::{BotActivityEntry, BotsState};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_ACTIVITY_LIMIT: usize = 100;
const MAX_ACTIVITY_LIMIT: usize = 500;

/// Builds a self-contained local-only Axum [`Router`] exposing all `/bots`
/// management, memory-undo, ACL, connector, Safety Guard, import, and audit
/// endpoints.
pub fn router(state: BotsState) -> Router {
    Router::new()
        .route("/bots", get(list_bots).post(create_bot))
        .route("/bots/templates", get(list_templates))
        .route("/bots/import", post(import_bot))
        .route(
            "/bots/{id}",
            get(get_bot)
                .patch(update_bot)
                .put(update_bot)
                .delete(delete_bot),
        )
        .route("/bots/{id}/soul", get(get_soul).put(put_soul))
        .route("/bots/{id}/memory", get(get_memory).put(put_memory))
        .route("/bots/{id}/memory/history", get(list_memory_history))
        .route("/bots/{id}/memory/undo", post(undo_memory))
        .route("/bots/{id}/acl", get(get_acl).put(put_acl))
        .route("/bots/{id}/acl/check", post(check_acl))
        .route(
            "/bots/{id}/connectors",
            get(get_connectors).put(put_connectors),
        )
        .route("/bots/{id}/guard/check", post(check_guard))
        .route("/bots/{id}/activity", get(list_activity))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }
}

impl From<BotError> for ApiError {
    fn from(err: BotError) -> Self {
        let status = match &err {
            BotError::InvalidBotId(_)
            | BotError::InvalidHandle(_)
            | BotError::InvalidConnector(_)
            | BotError::RawSecretRejected { .. }
            | BotError::InvalidSnapshotId(_)
            | BotError::SelfHandoff(_)
            | BotError::ImportSource(_)
            | BotError::Json(_) => StatusCode::BAD_REQUEST,
            BotError::NotFound(_) => StatusCode::NOT_FOUND,
            BotError::AlreadyExists(_) | BotError::NoMemoryHistory(_) => StatusCode::CONFLICT,
            BotError::HandoffHopLimitExceeded { .. } => StatusCode::TOO_MANY_REQUESTS,
            BotError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

#[derive(Deserialize)]
struct CreateBotRequest {
    id: String,
    #[serde(default)]
    template_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
    #[serde(default)]
    machine_id: Option<String>,
    harness_id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    permission_mode: Option<PermissionMode>,
    #[serde(default)]
    memory_mode: Option<MemoryMode>,
    #[serde(default)]
    look_around_cron: Option<String>,
    #[serde(default)]
    memory_upkeep_cron: Option<String>,
    #[serde(default)]
    owner_name: Option<String>,
    #[serde(default)]
    soul_md: Option<String>,
    #[serde(default)]
    memory_md: Option<String>,
}

fn deserialize_explicit_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct UpdateBotRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    avatar: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    machine_id: Option<Option<String>>,
    #[serde(default)]
    harness_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    model: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    effort: Option<Option<String>>,
    #[serde(default)]
    permission_mode: Option<PermissionMode>,
    #[serde(default)]
    memory_mode: Option<MemoryMode>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    look_around_cron: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    memory_upkeep_cron: Option<Option<String>>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    paused: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    owner_name: Option<Option<String>>,
}

#[derive(Deserialize)]
struct MarkdownBody {
    content: String,
}

#[derive(Deserialize)]
struct UndoMemoryBody {
    #[serde(default)]
    snapshot_id: Option<String>,
}

#[derive(Deserialize)]
struct AclCheckBody {
    connector: ConnectorKind,
    requester_id: String,
    #[serde(default)]
    channel_id: Option<String>,
    #[serde(default)]
    event: Option<String>,
}

#[derive(Deserialize)]
struct GuardCheckBody {
    tool: String,
    command_or_target: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    lasting_only: bool,
    #[serde(default)]
    actor: Option<String>,
    #[serde(default)]
    connector: Option<ConnectorKind>,
    /// Optional inline rules combined after saved `guard.json` rules.
    #[serde(default)]
    rules: Vec<GuardRule>,
}

#[derive(Deserialize)]
struct ImportBotBody {
    source_dir: String,
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default = "default_app_id")]
    harness_id: String,
    #[serde(default)]
    machine_id: Option<String>,
    #[serde(default)]
    owner_name: Option<String>,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
struct ActivityQuery {
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct ListBotsQuery {
    #[serde(default)]
    include: Option<String>,
}

fn default_app_id() -> String {
    "claude".to_string()
}

fn external_exposure_warning(
    config: &BotConfig,
    connectors: &ConnectorsConfig,
) -> Option<&'static str> {
    if config.permission_mode.requires_external_exposure_warning()
        && connectors.has_enabled_connectors()
    {
        Some(
            "Full access is enabled on a bot with active external connectors. Review your ACL and Safety Guard rules carefully.",
        )
    } else {
        None
    }
}

async fn list_bots(
    State(state): State<BotsState>,
    Query(query): Query<ListBotsQuery>,
) -> ApiResult<Json<Value>> {
    let bots = state.store.list_bots()?;
    if query.include.as_deref() == Some("full") {
        let mut bundles = Vec::with_capacity(bots.len());
        for cfg in bots {
            let record = state.store.load_bot(&cfg.id)?;
            let automations = state.store.read_automations(&cfg.id)?;
            let memory_history = state.store.list_memory_history(&cfg.id)?;
            let warning = external_exposure_warning(&record.config, &record.connectors);
            bundles.push(json!({
                "config": &record.config,
                "bot": &record.config,
                "soul_md": record.soul_md,
                "memory_md": record.memory_md,
                "memory_history": memory_history,
                "connectors": record.connectors,
                "acl": record.acl,
                "automations": automations,
                "workspace_dir": record.workspace_dir,
                "external_exposure_warning": warning,
            }));
        }
        return Ok(Json(json!({ "bots": bundles })));
    }
    Ok(Json(json!({ "bots": bots })))
}

async fn list_templates() -> Json<Value> {
    Json(json!({ "templates": starter_templates() }))
}

async fn create_bot(
    State(state): State<BotsState>,
    Json(req): Json<CreateBotRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if req.harness_id.trim().is_empty() {
        return Err(ApiError::bad_request("selected App id cannot be empty"));
    }

    let record = if let Some(ref template_id) = req.template_id {
        let mut rec = state.store.create_from_template(
            template_id,
            &req.id,
            &req.harness_id,
            req.owner_name.clone(),
        )?;
        let mut updated = false;
        if let Some(name) = req.name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                rec.config.name = trimmed.to_string();
                updated = true;
            }
        }
        if let Some(handle) = req.handle {
            rec.config.handle = normalize_handle(&handle)?;
            updated = true;
        }
        if let Some(avatar) = req.avatar {
            rec.config.avatar = Some(avatar);
            updated = true;
        }
        if let Some(machine_id) = req.machine_id {
            rec.config.machine_id = Some(machine_id);
            updated = true;
        }
        if let Some(model) = req.model {
            rec.config.model = Some(model);
            updated = true;
        }
        if let Some(effort) = req.effort {
            rec.config.effort = Some(effort);
            updated = true;
        }
        if let Some(permission_mode) = req.permission_mode {
            rec.config.permission_mode = permission_mode;
            updated = true;
        }
        if let Some(memory_mode) = req.memory_mode {
            rec.config.memory_mode = memory_mode;
            updated = true;
        }
        if let Some(cron) = req.look_around_cron {
            rec.config.look_around_cron = Some(cron);
            updated = true;
        }
        if let Some(cron) = req.memory_upkeep_cron {
            rec.config.memory_upkeep_cron = Some(cron);
            updated = true;
        }
        if updated {
            state.store.save_bot(&rec.config)?;
        }
        if let Some(soul) = req.soul_md {
            state.store.write_soul(&rec.config.id, &soul)?;
            rec.soul_md = soul;
        }
        if let Some(memory) = req.memory_md {
            let _ = state.store.write_memory(&rec.config.id, &memory)?;
            rec.memory_md = memory;
        }
        rec
    } else {
        let name = req.name.unwrap_or_else(|| req.id.clone());
        let handle = req.handle.unwrap_or_else(|| req.id.clone());
        let mut config = BotConfig::new(req.id, name, handle, req.harness_id)?;
        config.avatar = req.avatar;
        config.machine_id = req.machine_id;
        config.model = req.model;
        config.effort = req.effort;
        if let Some(pm) = req.permission_mode {
            config.permission_mode = pm;
        }
        if let Some(mm) = req.memory_mode {
            config.memory_mode = mm;
        }
        config.look_around_cron = req.look_around_cron;
        config.memory_upkeep_cron = req.memory_upkeep_cron;
        config.owner_name = req.owner_name;
        let soul = req.soul_md.unwrap_or_default();
        let mem = req.memory_md.unwrap_or_default();
        state.store.create_bot(&config, &soul, &mem)?
    };

    state.record_activity(&BotActivityEntry::new(
        &record.config.id,
        "bot.created",
        format!("Created bot '{}'", record.config.name),
    ))?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "bot": record.config,
            "soul_md": record.soul_md,
            "memory_md": record.memory_md,
            "connectors": record.connectors,
            "acl": record.acl,
            "workspace_dir": record.workspace_dir,
        })),
    ))
}

async fn import_bot(
    State(state): State<BotsState>,
    Json(req): Json<ImportBotBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let source = Path::new(req.source_dir.trim());
    if req.source_dir.trim().is_empty() {
        return Err(ApiError::bad_request("source_dir cannot be empty"));
    }

    if req.dry_run {
        let scan = scan_import_folder(source)?;
        return Ok((
            StatusCode::OK,
            Json(json!({
                "dry_run": true,
                "detected_layout": scan.detected_layout,
                "soul_path": scan.soul_path,
                "memory_path": scan.memory_path,
                "manifest_path": scan.manifest_path,
                "suggested_id": scan.suggested_id,
                "suggested_name": scan.suggested_name,
                "suggested_handle": scan.suggested_handle,
                "memory_mode": scan.memory_mode,
                "automations": scan.automations,
                "skipped": scan.skipped,
                "permission_downgraded": scan.permission_downgraded,
                "warnings": scan.warnings,
            })),
        ));
    }

    let options = ImportOptions {
        bot_id: req.bot_id,
        name: req.name,
        handle: req.handle,
        harness_id: req.harness_id,
        machine_id: req.machine_id,
        owner_name: req.owner_name,
    };
    let report = import_bot_folder(&state.store, source, &options)?;
    state.record_activity(&BotActivityEntry::new(
        &report.bot.id,
        "bot.imported",
        format!(
            "Imported bot '{}' ({} skipped item(s), {} paused automation(s))",
            report.bot.name,
            report.skipped.len(),
            report.automations.len()
        ),
    ))?;
    Ok((StatusCode::CREATED, Json(json!(report))))
}

async fn get_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let record = state.store.load_bot(&id)?;
    let automations = state.store.read_automations(&id)?;
    let memory_history = state.store.list_memory_history(&id)?;
    let warning = external_exposure_warning(&record.config, &record.connectors);
    Ok(Json(json!({
        "config": &record.config,
        "bot": &record.config,
        "soul_md": record.soul_md,
        "memory_md": record.memory_md,
        "memory_history": memory_history,
        "connectors": record.connectors,
        "acl": record.acl,
        "automations": automations,
        "workspace_dir": record.workspace_dir,
        "external_exposure_warning": warning,
    })))
}

async fn update_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateBotRequest>,
) -> ApiResult<Json<Value>> {
    let mut cfg = state.store.get_bot(&id)?;
    if let Some(name) = req.name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ApiError::bad_request("name cannot be empty"));
        }
        cfg.name = trimmed.to_string();
    }
    if let Some(handle) = req.handle {
        cfg.handle = normalize_handle(&handle)?;
    }
    if let Some(avatar) = req.avatar {
        cfg.avatar = avatar;
    }
    if let Some(machine_id) = req.machine_id {
        cfg.machine_id = machine_id;
    }
    if let Some(harness_id) = req.harness_id {
        let trimmed = harness_id.trim();
        if trimmed.is_empty() {
            return Err(ApiError::bad_request("selected App id cannot be empty"));
        }
        cfg.harness_id = trimmed.to_string();
    }
    if let Some(model) = req.model {
        cfg.model = model;
    }
    if let Some(effort) = req.effort {
        cfg.effort = effort;
    }
    if let Some(pm) = req.permission_mode {
        cfg.permission_mode = pm;
    }
    if let Some(mm) = req.memory_mode {
        cfg.memory_mode = mm;
    }
    if let Some(cron) = req.look_around_cron {
        cfg.look_around_cron = cron;
    }
    if let Some(cron) = req.memory_upkeep_cron {
        cfg.memory_upkeep_cron = cron;
    }
    if let Some(enabled) = req.enabled {
        cfg.enabled = enabled;
    }
    if let Some(paused) = req.paused {
        cfg.paused = paused;
    }
    if let Some(owner_name) = req.owner_name {
        cfg.owner_name = owner_name;
    }

    state.store.save_bot(&cfg)?;
    let connectors = state.store.read_connectors(&id)?;
    let warning = external_exposure_warning(&cfg, &connectors);
    state.record_activity(&BotActivityEntry::new(
        &id,
        "bot.updated",
        format!("Updated configuration for '{}'", cfg.name),
    ))?;
    Ok(Json(json!({
        "bot": cfg,
        "external_exposure_warning": warning,
    })))
}

async fn delete_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    state.store.delete_bot(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

async fn get_soul(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let content = state.store.read_soul(&id)?;
    Ok(Json(json!({ "bot_id": id, "content": content })))
}

async fn put_soul(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<MarkdownBody>,
) -> ApiResult<Json<Value>> {
    state.store.write_soul(&id, &body.content)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "soul.updated",
        format!("Updated SOUL.md ({} bytes)", body.content.len()),
    ))?;
    Ok(Json(json!({ "bot_id": id, "content": body.content })))
}

async fn get_memory(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let cfg = state.store.get_bot(&id)?;
    let content = state.store.read_memory(&id)?;
    Ok(Json(json!({
        "bot_id": id,
        "memory_mode": cfg.memory_mode,
        "content": content,
    })))
}

async fn put_memory(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<MarkdownBody>,
) -> ApiResult<Json<Value>> {
    let snapshot = state.store.write_memory(&id, &body.content)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "memory.updated",
        format!(
            "Updated MEMORY.md ({} bytes; snapshot {})",
            body.content.len(),
            snapshot.id
        ),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "snapshot": snapshot,
        "content": body.content,
    })))
}

async fn list_memory_history(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let snapshots = state.store.list_memory_history(&id)?;
    Ok(Json(json!({
        "bot_id": id,
        "snapshots": snapshots,
    })))
}

async fn undo_memory(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let requested_snapshot = if body.trim_ascii().is_empty() {
        None
    } else {
        let parsed: UndoMemoryBody = serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?;
        parsed.snapshot_id
    };

    if let Some(snapshot_id) = requested_snapshot {
        let backup = state.store.restore_memory_snapshot(&id, &snapshot_id)?;
        let content = state.store.read_memory(&id)?;
        state.record_activity(&BotActivityEntry::new(
            &id,
            "memory.restored",
            format!("Restored snapshot {snapshot_id} (backup {})", backup.id),
        ))?;
        return Ok(Json(json!({
            "bot_id": id,
            "restored_snapshot_id": snapshot_id,
            "backup_snapshot": backup,
            "content": content,
        })));
    }

    let undone = state.store.undo_memory(&id)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "memory.undone",
        format!("Restored MEMORY.md from {}", undone.restored_snapshot.id),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "restored_snapshot": undone.restored_snapshot,
        "content": undone.restored_content,
        "previous_content": undone.previous_content,
    })))
}

async fn get_acl(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<BotAcl>> {
    let acl = state.store.read_acl(&id)?;
    Ok(Json(acl))
}

async fn put_acl(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(acl): Json<BotAcl>,
) -> ApiResult<Json<BotAcl>> {
    state.store.write_acl(&id, &acl)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "acl.updated",
        format!("Updated ACL ({} connector rule(s))", acl.rules.len()),
    ))?;
    Ok(Json(acl))
}

async fn check_acl(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AclCheckBody>,
) -> ApiResult<Json<Value>> {
    let acl = state.store.read_acl(&id)?;
    let access_req = AccessRequest {
        connector: req.connector,
        requester_id: &req.requester_id,
        channel_id: req.channel_id.as_deref(),
        event: req.event.as_deref(),
    };
    let (decision, reason) = acl.check_access_detailed(&access_req);
    let is_owner = acl.is_owner(req.connector, &req.requester_id);
    Ok(Json(json!({
        "bot_id": id,
        "decision": decision,
        "reason": reason,
        "is_owner": is_owner,
    })))
}

async fn get_connectors(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let cfg = state.store.get_bot(&id)?;
    let connectors = state.store.read_connectors(&id)?;
    let warning = external_exposure_warning(&cfg, &connectors);
    Ok(Json(json!({
        "bot_id": id,
        "version": connectors.version,
        "connectors": connectors.connectors,
        "external_exposure_warning": warning,
    })))
}

async fn put_connectors(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let connectors: ConnectorsConfig = serde_json::from_slice(&body)
        .map_err(|err| ApiError::bad_request(format!("invalid connectors payload: {err}")))?;
    state.store.write_connectors(&id, &connectors)?;
    let cfg = state.store.get_bot(&id)?;
    let warning = external_exposure_warning(&cfg, &connectors);
    state.record_activity(&BotActivityEntry::new(
        &id,
        "connectors.updated",
        format!(
            "Updated connectors ({} configured, {} enabled)",
            connectors.connectors.len(),
            connectors.enabled_kinds().len()
        ),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "version": connectors.version,
        "connectors": connectors.connectors,
        "external_exposure_warning": warning,
    })))
}

async fn check_guard(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<GuardCheckBody>,
) -> ApiResult<Json<Value>> {
    let mut rules = state.read_guard_rules(&id)?;
    rules.extend(req.rules);
    let guard = SafetyGuard::new(rules);

    let guard_req = GuardRequest {
        bot_id: id.clone(),
        tool: req.tool,
        command_or_target: req.command_or_target,
        args: req.args,
        lasting_only: req.lasting_only,
        actor: req.actor,
        connector: req.connector,
    };
    let (decision, audit) = guard.evaluate_with_audit(&guard_req);

    let mut activity = BotActivityEntry::new(&id, "guard.checked", decision.reason.clone());
    activity.timestamp_ms = audit.timestamp_ms;
    activity.actor = audit.actor.clone();
    activity.connector = audit.connector;
    let decision_label = match decision.action {
        GuardAction::Deny => "deny",
        GuardAction::AlwaysAsk => "always_ask",
        GuardAction::Allow => "allow",
        GuardAction::Ask => "ask",
    };
    activity.approval_decision = Some(decision_label.to_string());
    state.record_activity(&activity)?;

    Ok(Json(json!({
        "decision": decision,
        "audit": audit,
    })))
}

async fn list_activity(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ActivityQuery>,
) -> ApiResult<Json<Value>> {
    let limit = query
        .limit
        .unwrap_or(DEFAULT_ACTIVITY_LIMIT)
        .clamp(1, MAX_ACTIVITY_LIMIT);
    let entries = state.list_activity(&id, limit)?;
    Ok(Json(json!({
        "bot_id": id,
        "entries": entries,
    })))
}
