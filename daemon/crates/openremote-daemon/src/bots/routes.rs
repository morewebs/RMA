//! Local-only Axum HTTP router for OpenRemote Bots (`/bots`, `/bots/{id}/...`).
//!
//! Uses OpenRemote's no-`/api/` Axum 0.8 `{id}` path convention and is intended
//! strictly for this device's console (never added to `PEER_ROUTES`).

use std::path::Path;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use openremote_bots::{
    AccessRequest, ArtifactError, BotAcl, BotBackend, BotConfig, BotError, BotJob, BotVisibility,
    ConnectorConfig, ConnectorKind, ConnectorsConfig, CronSchedule, GuardAction, GuardRequest,
    GuardRule, ImportOptions, MemoryMode, PermissionMode, PolicyError, RoutineError, SafetyGuard,
    TargetGuardError, import_bot_folder, normalize_handle, scan_import_folder, starter_templates,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::agui::AgUiError;
use super::parity_routes;
use super::secrets::SecretError;
use super::webhook::{
    QueuedWebhook, WebhookError, WebhookVerifyConfig, verify_raw_body, verify_timestamped,
};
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
        .route("/bots/{id}/webhooks/{webhook_id}", post(ingest_webhook))
        .route("/bots/{id}/webhooks/queue", get(list_webhook_queue))
        .route("/bots/{id}/webhooks/queue/drain", post(drain_webhook_queue))
        .merge(parity_routes::routes())
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

pub(super) struct ApiError {
    pub(super) status: StatusCode,
    pub(super) message: String,
}

impl ApiError {
    pub(super) fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    pub(super) fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            message: message.into(),
        }
    }

    pub(super) fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    pub(super) fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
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

impl From<SecretError> for ApiError {
    fn from(err: SecretError) -> Self {
        let status = match &err {
            SecretError::InvalidRef(_)
            | SecretError::EmptySecret
            | SecretError::InvalidInput(_)
            | SecretError::Json(_) => StatusCode::BAD_REQUEST,
            SecretError::LockPoisoned
            | SecretError::MasterKey(_)
            | SecretError::Crypto(_)
            | SecretError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

impl From<RoutineError> for ApiError {
    fn from(err: RoutineError) -> Self {
        match err {
            RoutineError::Bot(b) => b.into(),
            other => {
                let status = match &other {
                    RoutineError::InvalidCron(_, _)
                    | RoutineError::BelowMinInterval(_, _)
                    | RoutineError::ConflictingGoalMode
                    | RoutineError::InvalidInput(_)
                    | RoutineError::Json(_) => StatusCode::BAD_REQUEST,
                    RoutineError::NotFound(_) => StatusCode::NOT_FOUND,
                    RoutineError::EnabledCapReached(_) => StatusCode::CONFLICT,
                    RoutineError::Io(_) | RoutineError::Bot(_) => StatusCode::INTERNAL_SERVER_ERROR,
                };
                Self {
                    status,
                    message: other.to_string(),
                }
            }
        }
    }
}

impl From<PolicyError> for ApiError {
    fn from(err: PolicyError) -> Self {
        match err {
            PolicyError::Bot(b) => b.into(),
            other => {
                let status = match &other {
                    PolicyError::InvalidBoundary(_, _) | PolicyError::Json(_) => {
                        StatusCode::BAD_REQUEST
                    }
                    PolicyError::NotFound(_) => StatusCode::NOT_FOUND,
                    PolicyError::Io(_) | PolicyError::Bot(_) => StatusCode::INTERNAL_SERVER_ERROR,
                };
                Self {
                    status,
                    message: other.to_string(),
                }
            }
        }
    }
}

impl From<ArtifactError> for ApiError {
    fn from(err: ArtifactError) -> Self {
        let status = match &err {
            ArtifactError::Validation(_)
            | ArtifactError::EditMatchError { .. }
            | ArtifactError::PatchError { .. }
            | ArtifactError::Json(_) => StatusCode::BAD_REQUEST,
            ArtifactError::NotFound(_) => StatusCode::NOT_FOUND,
            ArtifactError::VersionConflict { .. } => StatusCode::CONFLICT,
            ArtifactError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

impl From<AgUiError> for ApiError {
    fn from(err: AgUiError) -> Self {
        let status = match &err {
            AgUiError::TargetGuard(TargetGuardError::BlockedHost(_)) => StatusCode::FORBIDDEN,
            AgUiError::TargetGuard(_) | AgUiError::InvalidSseJson(_) => StatusCode::BAD_REQUEST,
            AgUiError::DnsResolution { .. } => StatusCode::BAD_GATEWAY,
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

pub(super) type ApiResult<T> = Result<T, ApiError>;

#[derive(Deserialize)]
struct CreateBotRequest {
    id: String,
    #[serde(default)]
    template_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
    #[serde(default)]
    machine_id: Option<String>,
    harness_id: String,
    #[serde(default)]
    app_account_id: Option<String>,
    #[serde(default)]
    backend: Option<BotBackend>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    visibility: Option<BotVisibility>,
    #[serde(default)]
    isolated_computer: Option<bool>,
    #[serde(default)]
    folder_limit_answered: Option<bool>,
    #[serde(default)]
    permission_mode: Option<PermissionMode>,
    #[serde(default)]
    memory_mode: Option<MemoryMode>,
    #[serde(default)]
    delegation_bot_ids: Option<Vec<String>>,
    #[serde(default)]
    skill_slugs: Option<Vec<String>>,
    #[serde(default)]
    default_model_connection_id: Option<String>,
    #[serde(default)]
    look_around_cron: Option<String>,
    #[serde(default)]
    memory_upkeep_cron: Option<String>,
    #[serde(default)]
    works_in: Option<String>,
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    owner_name: Option<String>,
    #[serde(default)]
    soul_md: Option<String>,
    #[serde(default)]
    memory_md: Option<String>,
}

/// A field that was left out is None, one that is null is `Some(None)`.
pub(crate) fn deserialize_explicit_option<'de, T, D>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error>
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
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    title: Option<Option<String>>,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    avatar: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    machine_id: Option<Option<String>>,
    #[serde(default)]
    harness_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    app_account_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    backend: Option<Option<BotBackend>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    model: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    effort: Option<Option<String>>,
    #[serde(default)]
    visibility: Option<BotVisibility>,
    #[serde(default)]
    isolated_computer: Option<bool>,
    #[serde(default)]
    folder_limit_answered: Option<bool>,
    #[serde(default)]
    permission_mode: Option<PermissionMode>,
    #[serde(default)]
    memory_mode: Option<MemoryMode>,
    #[serde(default)]
    delegation_bot_ids: Option<Vec<String>>,
    #[serde(default)]
    skill_slugs: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    default_model_connection_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    look_around_cron: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    memory_upkeep_cron: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    works_in: Option<Option<String>>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    paused: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    owner_id: Option<Option<String>>,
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
    #[serde(default)]
    actor_id: Option<String>,
    #[serde(default)]
    include_deleted: bool,
}

#[derive(Deserialize)]
struct GetBotQuery {
    #[serde(default)]
    actor_id: Option<String>,
    #[serde(default)]
    include_deleted: bool,
}

#[derive(Deserialize)]
struct DeleteBotQuery {
    #[serde(default)]
    permanent: bool,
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
    let bots = if query.include_deleted {
        state.store.list_bots_including_deleted()?
    } else {
        state.store.list_bots()?
    };
    if query.include.as_deref() == Some("full") {
        let actor = query.actor_id.as_deref().unwrap_or("local");
        let prefs_map = state.preferences.list_for_actor(actor).unwrap_or_default();
        let groups = state.store.list_groups()?;
        let mut bundles = Vec::with_capacity(bots.len());
        for cfg in bots {
            let record = state.store.load_bot(&cfg.id)?;
            let automations = state.store.read_automations(&cfg.id)?;
            let memory_history = state.store.list_memory_history(&cfg.id)?;
            let guard_rules = state.read_guard_rules(&cfg.id)?;
            let questions = state.list_questions(&cfg.id)?;
            let preferences = prefs_map.get(&cfg.id).cloned().unwrap_or_default();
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
                "guard_rules": guard_rules,
                "questions": questions,
                "preferences": preferences,
                "delegation_bot_ids": &record.config.delegation_bot_ids,
                "workspace_dir": record.workspace_dir,
                "external_exposure_warning": warning,
            }));
        }
        return Ok(Json(json!({ "bots": bundles, "groups": groups })));
    }
    Ok(Json(json!({ "bots": bots })))
}

async fn list_templates() -> Json<Value> {
    Json(json!({ "templates": starter_templates() }))
}

/// The account a request names. A blank one is the App's existing sign-in.
fn named_account(account: Option<String>) -> Option<String> {
    let account = account?;
    let account = account.trim();
    (!account.is_empty()).then(|| account.to_owned())
}

/// The project folder a request names for a bot to work in. A blank one is the
/// bot's own workspace.
fn named_folder(folder: Option<String>) -> ApiResult<Option<String>> {
    let Some(folder) = folder else {
        return Ok(None);
    };
    let folder = folder.trim();
    if folder.is_empty() {
        return Ok(None);
    }
    let path = std::path::Path::new(folder);
    if !path.is_absolute() || !path.is_dir() {
        return Err(ApiError::bad_request(
            "works_in must be an absolute path to an existing directory",
        ));
    }
    Ok(Some(folder.to_owned()))
}

/// Refuses an account the App does not have here, before a bot is saved with
/// it. Later on its runs say what became of it.
fn check_account(
    state: &BotsState,
    harness: &str,
    account: &str,
    peer: bool,
) -> Result<(), ApiError> {
    let Some(bridge) = state.runtime_bridge() else {
        return Ok(());
    };
    bridge
        .check_account(harness, account, peer)
        .map_err(|message| ApiError {
            status: StatusCode::CONFLICT,
            message,
        })
}

/// An account and a custom endpoint are two answers to one question.
fn check_one_source(account: Option<&str>, connection: Option<&str>) -> Result<(), ApiError> {
    let custom = connection.is_some_and(|id| {
        let id = id.trim();
        !id.is_empty() && id != openremote_core::APP_SOURCE
    });
    if custom && account.is_some() {
        return Err(ApiError::bad_request(
            "choose an App account or a custom endpoint for this bot",
        ));
    }
    Ok(())
}

async fn create_bot(
    State(state): State<BotsState>,
    peer: Option<Extension<crate::http::PeerRequest>>,
    Json(req): Json<CreateBotRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if req.harness_id.trim().is_empty() {
        return Err(ApiError::bad_request("selected App id cannot be empty"));
    }
    let app_account_id = named_account(req.app_account_id);
    check_one_source(
        app_account_id.as_deref(),
        req.default_model_connection_id.as_deref(),
    )?;
    if let Some(account) = &app_account_id {
        check_account(&state, req.harness_id.trim(), account, peer.is_some())?;
    }
    let look_around = req.look_around_cron.as_deref();
    check_schedule("look_around_cron", look_around, &req.id, BotJob::LookAround)?;
    let upkeep = req.memory_upkeep_cron.as_deref();
    check_schedule("memory_upkeep_cron", upkeep, &req.id, BotJob::MemoryUpkeep)?;
    let works_in = named_folder(req.works_in.clone())?;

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
        if let Some(title) = req.title {
            rec.config.title = Some(title);
            updated = true;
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
        if app_account_id.is_some() {
            rec.config.app_account_id = app_account_id;
            updated = true;
        }
        if let Some(backend) = req.backend {
            rec.config.backend = Some(backend);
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
        if let Some(visibility) = req.visibility {
            rec.config.visibility = visibility;
            updated = true;
        }
        if let Some(isolated) = req.isolated_computer {
            rec.config.isolated_computer = isolated;
            updated = true;
        }
        if let Some(answered) = req.folder_limit_answered {
            rec.config.folder_limit_answered = answered;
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
        if let Some(delegation_bot_ids) = req.delegation_bot_ids {
            rec.config.delegation_bot_ids = delegation_bot_ids;
            updated = true;
        }
        if let Some(skill_slugs) = req.skill_slugs {
            rec.config.skill_slugs = skill_slugs;
            updated = true;
        }
        if let Some(conn_id) = req.default_model_connection_id {
            rec.config.default_model_connection_id = Some(conn_id);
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
        if works_in.is_some() {
            rec.config.works_in = works_in;
            updated = true;
        }
        if let Some(owner_id) = req.owner_id {
            rec.config.owner_id = Some(owner_id);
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
        config.title = req.title;
        config.avatar = req.avatar;
        config.machine_id = req.machine_id;
        config.app_account_id = app_account_id;
        config.backend = req.backend;
        config.model = req.model;
        config.effort = req.effort;
        if let Some(vis) = req.visibility {
            config.visibility = vis;
        }
        if let Some(isolated) = req.isolated_computer {
            config.isolated_computer = isolated;
        }
        config.folder_limit_answered = req.folder_limit_answered.unwrap_or(false);
        if let Some(pm) = req.permission_mode {
            config.permission_mode = pm;
        }
        if let Some(mm) = req.memory_mode {
            config.memory_mode = mm;
        }
        if let Some(del) = req.delegation_bot_ids {
            config.delegation_bot_ids = del;
        }
        if let Some(skills) = req.skill_slugs {
            config.skill_slugs = skills;
        }
        config.default_model_connection_id = req.default_model_connection_id;
        config.look_around_cron = req.look_around_cron;
        config.memory_upkeep_cron = req.memory_upkeep_cron;
        config.works_in = works_in;
        config.owner_id = req.owner_id;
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

/// A schedule that never fires, or fires too often, is refused when it is
/// saved: nobody hears of it later.
fn check_schedule(
    field: &str,
    cron: Option<&str>,
    bot_id: &str,
    job: BotJob,
) -> Result<(), ApiError> {
    match cron.map(|cron| CronSchedule::for_bot(cron, bot_id, job)) {
        Some(Err(e)) => Err(ApiError::bad_request(format!("{field}: {e}"))),
        _ => Ok(()),
    }
}

async fn get_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<GetBotQuery>,
) -> ApiResult<Json<Value>> {
    let record = state.store.load_bot(&id)?;
    if record.config.is_deleted() && !query.include_deleted {
        return Err(BotError::NotFound(id).into());
    }
    let actor = query.actor_id.as_deref().unwrap_or("local");
    let automations = state.store.read_automations(&id)?;
    let memory_history = state.store.list_memory_history(&id)?;
    let guard_rules = state.read_guard_rules(&id)?;
    let questions = state.list_questions(&id)?;
    let preferences = state.preferences.get(actor, &id).unwrap_or_default();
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
        "guard_rules": guard_rules,
        "questions": questions,
        "preferences": preferences,
        "delegation_bot_ids": &record.config.delegation_bot_ids,
        "workspace_dir": record.workspace_dir,
        "external_exposure_warning": warning,
    })))
}

async fn update_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    peer: Option<Extension<crate::http::PeerRequest>>,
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
    if let Some(title) = req.title {
        cfg.title = title;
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
        if cfg.harness_id != trimmed {
            // An account belongs to one App.
            cfg.app_account_id = None;
        }
        cfg.harness_id = trimmed.to_string();
    }
    if let Some(account) = req.app_account_id {
        let account = named_account(account);
        if let Some(chosen) = account
            .as_deref()
            .filter(|chosen| cfg.app_account_id.as_deref() != Some(*chosen))
        {
            check_account(&state, &cfg.harness_id, chosen, peer.is_some())?;
        }
        cfg.app_account_id = account;
    }
    if let Some(backend) = req.backend {
        cfg.backend = backend;
    }
    if let Some(model) = req.model {
        cfg.model = model;
    }
    if let Some(effort) = req.effort {
        cfg.effort = effort;
    }
    if let Some(visibility) = req.visibility {
        cfg.visibility = visibility;
    }
    if let Some(isolated) = req.isolated_computer {
        // Choosing either way is an answer, and an answer is never taken back.
        cfg.folder_limit_answered |= isolated != cfg.isolated_computer;
        cfg.isolated_computer = isolated;
    }
    cfg.folder_limit_answered |= req.folder_limit_answered.unwrap_or(false);
    if let Some(pm) = req.permission_mode {
        cfg.permission_mode = pm;
    }
    if let Some(mm) = req.memory_mode {
        cfg.memory_mode = mm;
    }
    if let Some(del) = req.delegation_bot_ids {
        cfg.delegation_bot_ids = del;
    }
    if let Some(skills) = req.skill_slugs {
        cfg.skill_slugs = skills;
    }
    if let Some(conn_id) = req.default_model_connection_id {
        cfg.default_model_connection_id = conn_id;
    }
    check_one_source(
        cfg.app_account_id.as_deref(),
        cfg.default_model_connection_id.as_deref(),
    )?;
    // One saved before they were checked may stay as it is.
    if let Some(cron) = req.look_around_cron {
        if cron != cfg.look_around_cron {
            check_schedule("look_around_cron", cron.as_deref(), &id, BotJob::LookAround)?;
        }
        cfg.look_around_cron = cron;
    }
    if let Some(cron) = req.memory_upkeep_cron {
        if cron != cfg.memory_upkeep_cron {
            let job = BotJob::MemoryUpkeep;
            check_schedule("memory_upkeep_cron", cron.as_deref(), &id, job)?;
        }
        cfg.memory_upkeep_cron = cron;
    }
    // One saved before its folder went away may stay as it is.
    if let Some(folder) = req.works_in {
        if folder != cfg.works_in {
            cfg.works_in = named_folder(folder)?;
        }
    }
    if let Some(enabled) = req.enabled {
        cfg.enabled = enabled;
    }
    if let Some(paused) = req.paused {
        cfg.paused = paused;
    }
    if let Some(owner_id) = req.owner_id {
        cfg.owner_id = owner_id;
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
    Query(query): Query<DeleteBotQuery>,
) -> ApiResult<Json<Value>> {
    if query.permanent {
        state.store.delete_bot(&id)?;
        state.forget_deleted_bots();
        if let Err(e) = state.webhook_queue.forget_bot(&id) {
            eprintln!("warning: bot {id}: its webhook deliveries stay: {e}");
        }
        return Ok(Json(json!({
            "deleted": true,
            "permanent": true,
            "id": id,
        })));
    }
    let cfg = state.store.soft_delete_bot(&id)?;
    if let Err(e) = state.routines.disable_bot(&id) {
        eprintln!("warning: bot {id}: its routines were not turned off: {e}");
    }
    let _ = state.record_activity(&BotActivityEntry::new(
        &id,
        "bot.soft_deleted",
        format!("Soft-deleted bot '{}'", cfg.name),
    ));
    Ok(Json(json!({
        "deleted": true,
        "soft_deleted": true,
        "id": id,
        "deleted_at": cfg.deleted_at,
    })))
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

impl From<WebhookError> for ApiError {
    fn from(err: WebhookError) -> Self {
        let status = match &err {
            WebhookError::EmptySecret
            | WebhookError::MalformedSignature
            | WebhookError::InvalidSignature
            | WebhookError::TimestampOutOfWindow { .. } => StatusCode::UNAUTHORIZED,
            WebhookError::ReplayDetected => StatusCode::CONFLICT,
            WebhookError::InvalidBotId(_) => StatusCode::BAD_REQUEST,
            WebhookError::PayloadTooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            WebhookError::QueueFull { .. } => StatusCode::TOO_MANY_REQUESTS,
            WebhookError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

fn header_str<'a>(headers: &'a HeaderMap, names: &[&str]) -> Option<&'a str> {
    for name in names {
        if let Some(val) = headers.get(*name).and_then(|v| v.to_str().ok()) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

/// Ingests an HMAC-SHA256 verified webhook delivery for one bot connector,
/// enforcing replay protection and writing it to the durable 24h offline queue.
async fn ingest_webhook(
    State(state): State<BotsState>,
    AxumPath((id, webhook_id)): AxumPath<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let record = state.store.load_bot(&id)?;
    let connector = record
        .connectors
        .connectors
        .iter()
        .find_map(|c| match c {
            ConnectorConfig::Webhook(w) if w.id == webhook_id => Some(w),
            _ => None,
        })
        .ok_or_else(|| ApiError {
            status: StatusCode::NOT_FOUND,
            message: format!("webhook '{webhook_id}' not found on bot '{id}'"),
        })?;
    if !connector.enabled {
        return Err(ApiError {
            status: StatusCode::CONFLICT,
            message: format!("webhook '{webhook_id}' is disabled"),
        });
    }
    let secret = state
        .secrets
        .get_secret(&connector.signing_secret_ref)
        .map_err(|e| ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: e.to_string(),
        })?
        .ok_or_else(|| ApiError {
            status: StatusCode::UNAUTHORIZED,
            message: "webhook signing secret is not configured".to_string(),
        })?;

    let sig = header_str(
        &headers,
        &[
            "x-openremote-signature",
            "x-hub-signature-256",
            "x-signature-256",
        ],
    )
    .ok_or(WebhookError::MalformedSignature)?;

    let now_secs = openremote_core::now_ms() / 1000;
    let timestamp_header = header_str(&headers, &["x-openremote-timestamp"]);
    if let Some(ts_raw) = timestamp_header {
        let ts: i64 = ts_raw
            .parse()
            .map_err(|_| WebhookError::MalformedSignature)?;
        verify_timestamped(
            secret.as_bytes(),
            sig,
            ts,
            &body,
            now_secs,
            WebhookVerifyConfig::default(),
        )?;
    } else {
        verify_raw_body(secret.as_bytes(), sig, &body)?;
    }

    let delivery_id = header_str(
        &headers,
        &["x-openremote-delivery", "x-github-delivery", "x-request-id"],
    )
    .map(str::to_string)
    .unwrap_or_else(|| {
        let mut hasher = Sha256::new();
        if let Some(ts) = timestamp_header {
            hasher.update(ts.as_bytes());
            hasher.update(b".");
        }
        hasher.update(&body);
        format!("sha256-{:x}", hasher.finalize())
    });
    let replay_key = format!("{id}:{webhook_id}:{delivery_id}");
    state.replay_guard.check_and_record(&replay_key, now_secs)?;

    let event = header_str(&headers, &["x-openremote-event", "x-github-event"]).map(str::to_string);
    if !connector.event_filters.is_empty() {
        let matched = event
            .as_deref()
            .is_some_and(|ev| connector.event_filters.iter().any(|f| f == "*" || f == ev));
        if !matched {
            return Ok((
                StatusCode::OK,
                Json(json!({
                    "queued": false,
                    "filtered": true,
                    "bot_id": id,
                    "webhook_id": webhook_id,
                    "event": event,
                })),
            ));
        }
    }
    let body_text = String::from_utf8(body.to_vec())
        .map_err(|_| ApiError::bad_request("webhook body must be valid UTF-8"))?;
    let item = QueuedWebhook {
        delivery_id: delivery_id.clone(),
        bot_id: id.clone(),
        webhook_id: webhook_id.clone(),
        event: event.clone(),
        received_at_secs: now_secs,
        body: body_text,
        attempts: 0,
        not_before_secs: 0,
    };
    if let Err(e) = state.webhook_queue.enqueue(&item, now_secs) {
        // It was not taken: the sender may bring it again.
        state.replay_guard.forget(&replay_key);
        return Err(e.into());
    }

    let mut activity = BotActivityEntry::new(
        &id,
        "webhook.received",
        format!("Queued verified webhook '{webhook_id}' delivery {delivery_id}"),
    );
    activity.connector = Some(ConnectorKind::Webhook);
    let _ = state.record_activity(&activity);

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "queued": true,
            "bot_id": id,
            "webhook_id": webhook_id,
            "delivery_id": delivery_id,
            "event": event,
        })),
    ))
}

async fn list_webhook_queue(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let now_secs = openremote_core::now_ms() / 1000;
    let items = state.webhook_queue.peek_pending(&id, now_secs)?;
    Ok(Json(json!({
        "bot_id": id,
        "items": items,
    })))
}

async fn drain_webhook_queue(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let now_secs = openremote_core::now_ms() / 1000;
    let items = state.webhook_queue.drain_pending(&id, now_secs)?;
    Ok(Json(json!({
        "bot_id": id,
        "drained": items.len(),
        "items": items,
    })))
}

#[cfg(test)]
mod webhook_route_tests {
    use super::*;
    use crate::bots::webhook::sign_timestamped;
    use axum::body::Body;
    use axum::http::Request;
    use openremote_bots::WebhookConnector;
    use tower::ServiceExt;

    #[tokio::test]
    async fn hmac_webhook_route_verifies_dedups_and_queues_deliveries() {
        let dir = tempfile::tempdir().unwrap();
        let state = BotsState::new(dir.path());
        let bot_id = "ci-bot";
        let secret_ref = "webhook-ci-secret";
        let secret = "super-secret-signing-key";

        let config = BotConfig::new(bot_id, "CI Bot", "ci-bot", "claude").unwrap();
        state.store.create_bot(&config, "# CI\n", "").unwrap();
        state
            .store
            .write_connectors(
                bot_id,
                &ConnectorsConfig {
                    version: 1,
                    connectors: vec![ConnectorConfig::Webhook(WebhookConnector {
                        id: "github-ci".into(),
                        enabled: true,
                        signing_secret_ref: secret_ref.into(),
                        label: Some("GitHub CI".into()),
                        relay_path: None,
                        event_filters: Vec::new(),
                    })],
                },
            )
            .unwrap();
        state.secrets.set_secret(secret_ref, secret).unwrap();

        let app = router(state.clone());
        let now_secs = openremote_core::now_ms() / 1000;
        let payload = br#"{"event":"check_run","conclusion":"failure"}"#;
        let sig = sign_timestamped(secret.as_bytes(), now_secs, payload);

        // 1. Valid signed delivery is accepted and queued.
        let req = Request::builder()
            .method("POST")
            .uri("/bots/ci-bot/webhooks/github-ci")
            .header("x-openremote-timestamp", now_secs.to_string())
            .header("x-openremote-signature", sig.clone())
            .header("x-openremote-delivery", "deliv-1")
            .header("x-openremote-event", "check_run")
            .body(Body::from(payload.as_slice()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);

        // 2. Duplicate replay returns 409 Conflict.
        let replay = Request::builder()
            .method("POST")
            .uri("/bots/ci-bot/webhooks/github-ci")
            .header("x-openremote-timestamp", now_secs.to_string())
            .header("x-openremote-signature", sig)
            .header("x-openremote-delivery", "deliv-1")
            .body(Body::from(payload.as_slice()))
            .unwrap();
        let resp = app.clone().oneshot(replay).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);

        // 3. Invalid signature returns 401 Unauthorized.
        let bad = Request::builder()
            .method("POST")
            .uri("/bots/ci-bot/webhooks/github-ci")
            .header("x-openremote-timestamp", now_secs.to_string())
            .header(
                "x-openremote-signature",
                "sha256=0000000000000000000000000000000000000000000000000000000000000000",
            )
            .header("x-openremote-delivery", "deliv-2")
            .body(Body::from(payload.as_slice()))
            .unwrap();
        let resp = app.clone().oneshot(bad).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 4. Stale timestamp returns 401 Unauthorized.
        let stale_ts = now_secs - 600;
        let stale_sig = sign_timestamped(secret.as_bytes(), stale_ts, payload);
        let stale = Request::builder()
            .method("POST")
            .uri("/bots/ci-bot/webhooks/github-ci")
            .header("x-openremote-timestamp", stale_ts.to_string())
            .header("x-openremote-signature", stale_sig)
            .header("x-openremote-delivery", "deliv-3")
            .body(Body::from(payload.as_slice()))
            .unwrap();
        let resp = app.clone().oneshot(stale).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 5. Queue inspection and drain return the single verified delivery.
        let list_req = Request::builder()
            .method("GET")
            .uri("/bots/ci-bot/webhooks/queue")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(list_req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let listed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(listed["items"].as_array().unwrap().len(), 1);
        assert_eq!(listed["items"][0]["delivery_id"], "deliv-1");

        let drain_req = Request::builder()
            .method("POST")
            .uri("/bots/ci-bot/webhooks/queue/drain")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(drain_req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let drained: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(drained["drained"], 1);
    }
}
