//! Extended parity HTTP routes merged into the local-only Bots Axum router:
//! automations, Safety Guard rules, Needs You questions & attention inbox,
//! groups, duplicate, preferences, reset, delegation, SSRF-checked connection
//! tests, callback tokens, stop-handoff, write-only secrets, Vault credentials
//! & encrypted saved logins, Routines / Goals / Check-ins / Chief of Staff,
//! reviewed Memories / Sources / Imports, Approvals / Boundaries / What-If /
//! Formula-Safe CSV Audit export, Typed Versioned Artifacts + OOXML ZIP export,
//! and Teach-a-Bot recordings + Automatic Learning.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write as _};

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openremote_bots::{
    ApprovalDecisionKind, ApprovalPreferences, ArtifactKind, ArtifactVisibility, AuditEvent,
    AuditQuery, BotAutomationSpec, BotError, BotGroup, BotPreferencePatch, BoundaryRule,
    CheckInCadence, CheckInFeedback, CoverageMode, CredentialKind, CronSchedule, DemonstrationStep,
    ExactEditOp, FatigueAlert, GoalStatus, GuardRule, InitiatorKind, JsonPatchOp,
    MemoryReviewState, MemoryScope, MemorySourceKind, PolicyEvalContext, RoutineBand, RoutineEdit,
    RoutineEvent, SemanticActionKind, build_ooxml_entries, constant_time_eq,
    cross_assistant_import_prompt, curated_memory_source_options, local_zone, now_ms,
    parse_routine_sentence, sha256_hex, slugify_bot_id, translate_boundary, validate_bot_id,
};
use openremote_core::SessionId;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;
use zip::write::SimpleFileOptions;

use super::agui::{allowed_hosts_from_env, test_remote_agui_connection_with_allowed};
use super::loops::{On, Wait};
use super::routes::{ApiError, ApiResult, deserialize_explicit_option};
use super::scheduler;
use super::{BotActivityEntry, BotQuestion, BotsState, LearningSettingsPatch, RunOf};

const DEFAULT_ACTOR: &str = "local";

/// Builds the stateless parity sub-router merged by `routes::router`.
pub(super) fn routes() -> Router<BotsState> {
    Router::new()
        // Bot sub-resources & lifecycle parity
        .route(
            "/bots/{id}/automations",
            get(get_automations).put(put_automations),
        )
        .route("/bots/{id}/guard", get(get_guard).put(put_guard))
        .route("/bots/{id}/questions", get(list_questions))
        .route("/bots/{id}/questions/{qid}/respond", post(respond_question))
        .route("/bots/{id}/questions/{qid}/dismiss", post(dismiss_question))
        .route("/bots/attention", get(get_attention))
        .route("/bots/groups", get(list_groups).post(save_group))
        .route("/bots/groups/{group_id}", delete(delete_group))
        .route("/bots/{id}/duplicate", post(duplicate_bot))
        .route(
            "/bots/{id}/preferences",
            get(get_preferences).post(update_preferences),
        )
        .route("/bots/{id}/reset", post(reset_bot))
        .route(
            "/bots/{id}/delegation",
            get(get_delegation).put(put_delegation),
        )
        .route("/bots/test-connection", post(test_connection))
        .route(
            "/bots/{id}/callback-token",
            post(create_callback_token).delete(delete_callback_token),
        )
        .route("/bots/callbacks/{id}", post(ingest_callback))
        .route("/bots/{id}/stop-handoff", post(stop_handoff))
        .route("/bots/secrets", get(list_secret_refs).post(set_secret_ref))
        .route("/bots/secrets/delete", post(delete_secret_ref))
        // Vault credentials & encrypted saved logins
        .route(
            "/vault/credentials",
            get(list_vault_credentials).post(create_vault_credential),
        )
        .route("/vault/credentials/revoke", post(revoke_vault_credential))
        .route(
            "/vault/saved-logins",
            get(list_saved_logins).post(create_saved_login),
        )
        .route("/vault/saved-logins/{id}", delete(delete_saved_login))
        // Routines, Goals, Proactive Checks, Chief of Staff
        .route("/routines", get(list_routines).post(create_routine))
        .route("/routines/read", post(read_routine_nl))
        .route("/routines/{id}", patch(edit_routine).delete(delete_routine))
        .route("/routines/{id}/pause", post(pause_routine))
        .route("/routines/{id}/resume", post(resume_routine))
        .route("/routines/{id}/run", post(run_routine_now))
        .route("/routines/{id}/runs", get(list_routine_runs))
        .merge(super::events::routes())
        .route("/goals", get(list_goals).post(create_goal))
        .route("/goals/{id}/pause", post(pause_goal))
        .route("/goals/{id}/resume", post(resume_goal))
        .route("/goals/{id}/complete", post(complete_goal))
        .route("/goals/{id}/progress", post(report_goal_progress))
        .route("/goals/{id}/triggers", post(add_goal_trigger))
        .route("/check-ins", get(list_check_ins).post(create_check_in))
        .route("/check-in-items", get(list_check_in_items))
        .route("/check-in-items/{id}/dismiss", post(dismiss_check_in_item))
        .route(
            "/check-in-items/{id}/feedback",
            post(feedback_check_in_item),
        )
        .route(
            "/bots/{id}/check-in-note",
            get(get_check_in_note).put(put_check_in_note),
        )
        .route("/chief-of-staff", get(get_chief_of_staff))
        .route("/chief-of-staff/set-up", post(setup_chief_of_staff))
        .route(
            "/chief-of-staff/instructions",
            put(update_chief_instructions),
        )
        .route(
            "/chief-of-staff/instructions/reset",
            post(reset_chief_instructions),
        )
        .route("/chief-of-staff/closed-items", get(list_chief_closed_items))
        .route("/chief-of-staff/sweep", post(run_chief_sweep))
        // Reviewed Memories, Sources, Cross-Assistant Import
        .route("/memories", get(list_memories).post(create_memory))
        .route("/memories/batch-decide", post(batch_decide_memories))
        .route("/memories/{id}", patch(update_memory).delete(delete_memory))
        .route(
            "/memory-sources",
            get(list_memory_sources).post(create_memory_source),
        )
        .route("/memory-sources/{id}", delete(delete_memory_source))
        .route("/memory-imports/prompt", get(get_memory_import_prompt))
        .route("/memory-imports", post(run_memory_import))
        // Approvals, Boundaries, What-If, Formula-Safe CSV Audit
        .route("/approvals", get(list_approvals).post(create_approval))
        .route("/approvals/{id}/decide", post(decide_approval))
        .route(
            "/approval-preferences",
            get(get_approval_preferences)
                .patch(update_approval_preferences)
                .put(update_approval_preferences),
        )
        .route("/conversation-grants", get(list_conversation_grants))
        .route(
            "/conversation-grants/{id}",
            delete(revoke_conversation_grant),
        )
        .route("/boundaries", get(list_boundaries).put(save_boundaries))
        .route("/boundaries/translate", post(translate_boundary_route))
        .route("/boundaries/replay", post(replay_boundary_route))
        .route("/what-if/check", post(what_if_check))
        .route("/what-if/explanations/{id}", get(what_if_explanation))
        .route("/audit-events", get(list_audit_events))
        .route("/audit-events/export", get(export_audit_events_csv))
        // Typed Versioned Artifacts & Real OOXML ZIP Export
        .route("/artifacts", get(list_artifacts).post(create_artifact))
        .route(
            "/artifacts/{id}",
            get(get_artifact)
                .patch(patch_artifact_meta)
                .delete(delete_artifact),
        )
        .route("/artifacts/{id}/content", put(put_artifact_content))
        .route("/artifacts/{id}/edits", post(edit_artifact))
        .route("/artifacts/{id}/patches", post(patch_artifact))
        .route("/artifacts/{id}/versions", get(list_artifact_versions))
        .route(
            "/artifacts/{id}/versions/{v}/restore",
            post(restore_artifact_version),
        )
        .route(
            "/artifacts/{id}/comment-threads",
            post(add_artifact_comment_thread),
        )
        .route("/artifacts/{id}/sharing", put(update_artifact_sharing))
        .route("/artifacts/{id}/export", get(export_artifact))
        // Teach-a-Bot Recordings & Automatic Learning
        .route("/recordings", get(list_recordings).post(create_recording))
        .route(
            "/learning/settings",
            get(get_learning_settings).patch(update_learning_settings),
        )
        .route(
            "/learning/proposals",
            get(list_learning_proposals).post(create_learning_proposal),
        )
        .route(
            "/learning/proposals/{id}/approve",
            post(approve_learning_proposal),
        )
        .route(
            "/learning/proposals/{id}/reject",
            post(reject_learning_proposal),
        )
        .route("/learning/runs", post(run_learning_pass))
}

// ============================================================================
// 1. Automations, Guard Rules, Questions, Attention
// ============================================================================

async fn get_automations(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let automations = state.store.read_automations(&id)?;
    Ok(Json(json!({ "bot_id": id, "automations": automations })))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AutomationsPayload {
    List(Vec<BotAutomationSpec>),
    Wrapped { automations: Vec<BotAutomationSpec> },
}

async fn put_automations(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AutomationsPayload>,
) -> ApiResult<Json<Value>> {
    let automations = match body {
        AutomationsPayload::List(v) => v,
        AutomationsPayload::Wrapped { automations } => automations,
    };
    let before = state.store.read_automations(&id).unwrap_or_default();
    for auto in &automations {
        // One saved before they were checked may stay as it is.
        if auto.paused || before.contains(auto) || !auto.trigger_type.eq_ignore_ascii_case("cron") {
            continue;
        }
        CronSchedule::parse(&auto.schedule_or_event)
            .and_then(|schedule| schedule.validate_min_cadence())
            .map_err(|e| ApiError::bad_request(format!("automation '{}': {e}", auto.name)))?;
    }
    state.store.write_automations(&id, &automations)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "automations.updated",
        format!("Updated {} automation(s)", automations.len()),
    ))?;
    Ok(Json(json!({ "bot_id": id, "automations": automations })))
}

async fn get_guard(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let rules = state.read_guard_rules(&id)?;
    Ok(Json(json!({ "bot_id": id, "rules": rules })))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum GuardRulesPayload {
    List(Vec<GuardRule>),
    Wrapped { rules: Vec<GuardRule> },
}

async fn put_guard(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<GuardRulesPayload>,
) -> ApiResult<Json<Value>> {
    let rules = match body {
        GuardRulesPayload::List(v) => v,
        GuardRulesPayload::Wrapped { rules } => rules,
    };
    state.write_guard_rules(&id, &rules)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "guard.updated",
        format!("Updated {} Safety Guard rule(s)", rules.len()),
    ))?;
    Ok(Json(json!({ "bot_id": id, "rules": rules })))
}

#[derive(Deserialize)]
struct QuestionsQuery {
    #[serde(default)]
    status: Option<String>,
}

async fn list_questions(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<QuestionsQuery>,
) -> ApiResult<Json<Value>> {
    let mut questions = state.list_questions(&id)?;
    if let Some(status) = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        questions.retain(|q| q.status.eq_ignore_ascii_case(status));
    }
    Ok(Json(json!({ "bot_id": id, "questions": questions })))
}

#[derive(Deserialize)]
struct RespondQuestionBody {
    reply: String,
}

async fn respond_question(
    State(state): State<BotsState>,
    AxumPath((id, qid)): AxumPath<(String, String)>,
    Json(body): Json<RespondQuestionBody>,
) -> ApiResult<Json<Value>> {
    if body.reply.trim().is_empty() {
        return Err(ApiError::bad_request("reply cannot be empty"));
    }
    let updated = state.respond_question(&id, &qid, &body.reply)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "question.answered",
        format!("Answered question {qid}"),
    ))?;
    state.settle_waits();
    Ok(Json(json!({ "question": updated })))
}

async fn dismiss_question(
    State(state): State<BotsState>,
    AxumPath((id, qid)): AxumPath<(String, String)>,
) -> ApiResult<Json<Value>> {
    let updated = state.dismiss_question(&id, &qid)?;
    if updated.status == "dismissed" {
        state.record_activity(&BotActivityEntry::new(
            &id,
            "question.dismissed",
            format!("Dismissed question {qid}"),
        ))?;
        // Work that waited for it goes on without.
        state.settle_waits();
    }
    Ok(Json(json!({ "question": updated })))
}

async fn get_attention(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let bots = state.store.list_bots()?;
    let mut questions = Vec::new();
    for bot in &bots {
        if let Ok(open) = state.list_open_questions(&bot.id) {
            questions.extend(open);
        }
    }
    let approvals = state.policy.list_pending_approvals(None)?;
    let check_in_items: Vec<_> = state
        .routines
        .list_check_in_items(None)?
        .into_iter()
        .filter(|it| it.status == "open")
        .collect();
    let warning_routines: Vec<_> = state
        .routines
        .list_routines()?
        .into_iter()
        .filter(|r| r.band() == RoutineBand::Warning)
        .collect();
    let total_count =
        questions.len() + approvals.len() + check_in_items.len() + warning_routines.len();
    Ok(Json(json!({
        "total_count": total_count,
        "questions": questions,
        "approvals": approvals,
        "check_in_items": check_in_items,
        "warning_routines": warning_routines,
    })))
}

// ============================================================================
// 2. Groups, Duplicate, Preferences, Reset, Delegation, Test Connection,
//    Callback Tokens, Stop Handoff, Secrets
// ============================================================================

async fn list_groups(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let groups = state.store.list_groups()?;
    Ok(Json(json!({ "groups": groups })))
}

#[derive(Deserialize)]
struct SaveGroupBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    bot_ids: Vec<String>,
    #[serde(default)]
    note: String,
}

async fn save_group(
    State(state): State<BotsState>,
    Json(body): Json<SaveGroupBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("group name cannot be empty"));
    }
    let id = body
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slugify_bot_id(name));
    validate_bot_id(&id)?;
    for bid in &body.bot_ids {
        validate_bot_id(bid)?;
    }
    let group = state.store.save_group(BotGroup {
        id,
        name: name.to_string(),
        bot_ids: body.bot_ids,
        note: body.note,
        created_at: now_ms(),
    })?;
    Ok((StatusCode::CREATED, Json(json!({ "group": group }))))
}

async fn delete_group(
    State(state): State<BotsState>,
    AxumPath(group_id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let removed = state.store.delete_group(&group_id)?;
    if !removed {
        return Err(BotError::NotFound(format!("group '{group_id}'")).into());
    }
    Ok(Json(json!({ "deleted": true, "id": group_id })))
}

#[derive(Default, Deserialize)]
struct DuplicateBotBody {
    #[serde(default)]
    new_id: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    handle: Option<String>,
}

async fn duplicate_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let req: DuplicateBotBody = if body.trim_ascii().is_empty() {
        DuplicateBotBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };
    let target_id = req
        .new_id
        .or(req.id)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let suffix = &Uuid::new_v4().simple().to_string()[..6];
            let base = slugify_bot_id(&format!("{id}-copy"));
            let trimmed: String = base.chars().take(54).collect();
            format!("{trimmed}-{suffix}")
        });
    let record =
        state
            .store
            .duplicate_bot(&id, &target_id, req.name.as_deref(), req.handle.as_deref())?;
    state.record_activity(&BotActivityEntry::new(
        &record.config.id,
        "bot.duplicated",
        format!("Duplicated from bot '{id}'"),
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

#[derive(Deserialize)]
struct ActorQuery {
    #[serde(default)]
    actor_id: Option<String>,
}

async fn get_preferences(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ActorQuery>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let actor = query.actor_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let preferences = state.preferences.get(actor, &id)?;
    Ok(Json(json!({
        "bot_id": id,
        "actor_id": actor,
        "preferences": preferences,
    })))
}

#[derive(Deserialize)]
struct UpdatePreferencesBody {
    #[serde(default)]
    actor_id: Option<String>,
    #[serde(flatten)]
    patch: BotPreferencePatch,
}

async fn update_preferences(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdatePreferencesBody>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let actor = body.actor_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let updated = state.preferences.update(actor, &id, &body.patch)?;
    Ok(Json(json!({
        "bot_id": id,
        "actor_id": actor,
        "preferences": updated,
    })))
}

#[derive(Default, Deserialize)]
struct ResetBotBody {
    #[serde(default)]
    actor_id: Option<String>,
}

async fn reset_bot(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let req: ResetBotBody = if body.trim_ascii().is_empty() {
        ResetBotBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };
    let actor = req.actor_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let snapshot = state.store.reset_bot_memory(&id)?;
    let cleared_memories = state.memory.clear_bot_memories(actor, &id)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "bot.reset",
        format!(
            "Reset bot memory (snapshot {}, cleared {cleared_memories} structured record(s))",
            snapshot.id
        ),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "reset": true,
        "snapshot": snapshot,
        "cleared_memories": cleared_memories,
    })))
}

async fn get_delegation(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let cfg = state.store.get_bot(&id)?;
    Ok(Json(json!({
        "bot_id": id,
        "delegation_bot_ids": cfg.delegation_bot_ids,
    })))
}

#[derive(Deserialize)]
struct PutDelegationBody {
    delegation_bot_ids: Vec<String>,
}

async fn put_delegation(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PutDelegationBody>,
) -> ApiResult<Json<Value>> {
    let mut cfg = state.store.get_bot(&id)?;
    let mut cleaned = Vec::new();
    let mut seen = BTreeSet::new();
    for target_id in body.delegation_bot_ids {
        let trimmed = target_id.trim();
        validate_bot_id(trimmed)?;
        if trimmed == id {
            return Err(BotError::SelfHandoff(id).into());
        }
        if seen.insert(trimmed.to_string()) {
            cleaned.push(trimmed.to_string());
        }
    }
    cfg.delegation_bot_ids = cleaned;
    state.store.save_bot(&cfg)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "delegation.updated",
        format!(
            "Updated delegation allowlist ({} target bot(s))",
            cfg.delegation_bot_ids.len()
        ),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "delegation_bot_ids": cfg.delegation_bot_ids,
    })))
}

#[derive(Deserialize)]
struct TestConnectionBody {
    endpoint: String,
    #[serde(default)]
    framework: Option<String>,
    #[serde(default)]
    auth_header_secret_ref: Option<String>,
}

async fn test_connection(
    State(state): State<BotsState>,
    Json(body): Json<TestConnectionBody>,
) -> ApiResult<Json<Value>> {
    if body.endpoint.trim().is_empty() {
        return Err(ApiError::bad_request("endpoint cannot be empty"));
    }
    let auth_header = match body.auth_header_secret_ref.as_deref() {
        Some(secret_ref) if !secret_ref.trim().is_empty() => {
            state.secrets.get_secret(secret_ref.trim())?
        }
        _ => None,
    };
    let allowed = allowed_hosts_from_env();
    let result = test_remote_agui_connection_with_allowed(
        body.endpoint.trim(),
        body.framework.as_deref(),
        auth_header.as_deref(),
        &allowed,
        std::time::Duration::from_secs(10),
    )
    .await?;
    Ok(Json(json!(result)))
}

async fn create_callback_token(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&id)?;
    let rng = SystemRandom::new();
    let mut raw = [0u8; 32];
    rng.fill(&mut raw)
        .map_err(|_| ApiError::internal("failed to generate random callback token"))?;
    let token = format!("orcb_{}", URL_SAFE_NO_PAD.encode(raw));
    let token_sha256 = sha256_hex(token.as_bytes());
    state.write_callback_token_hash(&id, &token_sha256)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "callback_token.created",
        "Rotated remote agent callback bearer token (stored as SHA-256 hash only)",
    ))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "bot_id": id,
            "token": token,
            "token_sha256": token_sha256,
        })),
    ))
}

async fn delete_callback_token(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let revoked = state.delete_callback_token_hash(&id)?;
    state.record_activity(&BotActivityEntry::new(
        &id,
        "callback_token.revoked",
        "Revoked remote agent callback bearer token",
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "revoked": revoked,
    })))
}

async fn ingest_callback(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let expected_hash = state
        .read_callback_token_hash(&id)?
        .ok_or_else(|| ApiError::unauthorized("callback token is not configured for this bot"))?;

    let presented = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.strip_prefix("Bearer ")
                .or_else(|| s.strip_prefix("bearer "))
        })
        .or_else(|| {
            headers
                .get("x-openremote-callback-token")
                .and_then(|v| v.to_str().ok())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::unauthorized("missing callback bearer token"))?;

    let presented_hash = sha256_hex(presented.as_bytes());
    if !constant_time_eq(expected_hash.as_bytes(), presented_hash.as_bytes()) {
        return Err(ApiError::unauthorized("invalid callback bearer token"));
    }

    let payload: Value = if body.trim_ascii().is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON callback payload: {err}")))?
    };

    let event = payload
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("callback");
    if let Some(question_text) = payload
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let suggested = payload
            .get("suggested_replies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let _ = state.record_question(&BotQuestion {
            id: format!("q-{}", Uuid::new_v4().simple()),
            bot_id: id.clone(),
            question: question_text.to_string(),
            session_id: None,
            suggested_replies: suggested,
            created_at: now_ms(),
            status: "open".to_string(),
            reply: None,
            action: None,
        });
    }

    state.record_activity(&BotActivityEntry::new(
        &id,
        "callback.received",
        format!("Accepted authenticated remote callback '{event}'"),
    ))?;
    let _ = state.policy.record_audit(&AuditEvent {
        id: format!("aud-{}", Uuid::new_v4().simple()),
        timestamp_ms: now_ms(),
        outcome: "allowed".to_string(),
        dry_run: false,
        actor_id: format!("remote-bot:{id}"),
        bot_id: Some(id.clone()),
        session_id: payload
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        run_id: payload
            .get("run_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        initiator_kind: InitiatorKind::Deployment,
        initiator_id: Some(id.clone()),
        credential_kind: CredentialKind::AppToken,
        surface: "app".to_string(),
        action: format!("callback.{event}"),
        target_summary: format!("Remote callback on bot '{id}'"),
        matched_rule_id: None,
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "accepted": true,
            "bot_id": id,
            "event": event,
        })),
    ))
}

async fn stop_handoff(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let (cancelled, bridge_attached) = if let Some(bridge) = state.runtime_bridge() {
        let ok = bridge
            .cancel_handoff(&id)
            .await
            .map_err(ApiError::internal)?;
        (ok, true)
    } else {
        (false, false)
    };
    state.record_activity(&BotActivityEntry::new(
        &id,
        "handoff.stopped",
        format!("Stop handoff requested (cancelled={cancelled})"),
    ))?;
    Ok(Json(json!({
        "bot_id": id,
        "cancelled": cancelled,
        "bridge_attached": bridge_attached,
    })))
}

async fn list_secret_refs(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let refs = state.secrets.list_refs()?;
    Ok(Json(json!({ "refs": refs })))
}

#[derive(Deserialize)]
struct SetSecretBody {
    #[serde(alias = "ref", alias = "id")]
    key_ref: String,
    #[serde(alias = "secret", alias = "token")]
    value: String,
}

async fn set_secret_ref(
    State(state): State<BotsState>,
    Json(body): Json<SetSecretBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    state.secrets.set_secret(&body.key_ref, &body.value)?;
    state.redactor.register(&body.value);
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "stored": true,
            "key_ref": body.key_ref,
        })),
    ))
}

#[derive(Deserialize)]
struct DeleteSecretBody {
    #[serde(alias = "ref", alias = "id")]
    key_ref: String,
}

async fn delete_secret_ref(
    State(state): State<BotsState>,
    Json(body): Json<DeleteSecretBody>,
) -> ApiResult<Json<Value>> {
    let deleted = state.secrets.delete_secret(&body.key_ref)?;
    Ok(Json(json!({
        "deleted": deleted,
        "key_ref": body.key_ref,
    })))
}

// ============================================================================
// 3. Vault Credentials & Saved Logins
// ============================================================================

async fn list_vault_credentials(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let stored_refs: BTreeSet<String> = state.secrets.list_refs()?.into_iter().collect();
    let metas = state.vault_credentials.list()?;
    let mut by_ref: BTreeMap<String, Value> = BTreeMap::new();
    for m in metas {
        let active = stored_refs.contains(&m.key_ref) && m.revoked_at_ms.is_none();
        by_ref.insert(
            m.key_ref.clone(),
            json!({
                "key_ref": m.key_ref,
                "label": m.label,
                "provider": m.provider,
                "bot_id": m.bot_id,
                "active": active,
                "created_at_ms": m.created_at_ms,
                "updated_at_ms": m.updated_at_ms,
                "revoked_at_ms": m.revoked_at_ms,
            }),
        );
    }
    for key_ref in stored_refs {
        by_ref.entry(key_ref.clone()).or_insert_with(|| {
            json!({
                "key_ref": key_ref,
                "active": true,
            })
        });
    }
    let credentials: Vec<Value> = by_ref.into_values().collect();
    Ok(Json(json!({ "credentials": credentials })))
}

#[derive(Deserialize)]
struct CreateVaultCredentialBody {
    #[serde(alias = "ref", alias = "id")]
    key_ref: String,
    #[serde(alias = "secret", alias = "token")]
    value: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
}

async fn create_vault_credential(
    State(state): State<BotsState>,
    Json(body): Json<CreateVaultCredentialBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    state.secrets.set_secret(&body.key_ref, &body.value)?;
    state.redactor.register(&body.value);
    let meta =
        state
            .vault_credentials
            .upsert(&body.key_ref, body.label, body.provider, body.bot_id)?;
    Ok((StatusCode::CREATED, Json(json!({ "credential": meta }))))
}

#[derive(Deserialize)]
struct RevokeVaultCredentialBody {
    #[serde(alias = "ref", alias = "id")]
    key_ref: String,
}

async fn revoke_vault_credential(
    State(state): State<BotsState>,
    Json(body): Json<RevokeVaultCredentialBody>,
) -> ApiResult<Json<Value>> {
    let deleted = state.secrets.delete_secret(&body.key_ref)?;
    let marked = state.vault_credentials.mark_revoked(&body.key_ref)?;
    let _ = state.policy.record_audit(&AuditEvent {
        id: format!("aud-{}", Uuid::new_v4().simple()),
        timestamp_ms: now_ms(),
        outcome: "allowed".to_string(),
        dry_run: false,
        actor_id: DEFAULT_ACTOR.to_string(),
        bot_id: None,
        session_id: None,
        run_id: None,
        initiator_kind: InitiatorKind::Person,
        initiator_id: None,
        credential_kind: CredentialKind::Session,
        surface: "auth".to_string(),
        action: "vault.credential_revoked".to_string(),
        target_summary: body.key_ref.clone(),
        matched_rule_id: None,
    });
    Ok(Json(json!({
        "revoked": deleted || marked,
        "key_ref": body.key_ref,
    })))
}

async fn list_saved_logins(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let logins = state.saved_logins.list()?;
    Ok(Json(json!({ "saved_logins": logins })))
}

#[derive(Deserialize)]
struct CreateSavedLoginBody {
    origin: String,
    username: String,
    password: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
}

async fn create_saved_login(
    State(state): State<BotsState>,
    Json(body): Json<CreateSavedLoginBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let summary = state.saved_logins.save_login(
        &body.origin,
        &body.username,
        &body.password,
        body.label,
        body.bot_id,
    )?;
    state.redactor.register(&body.password);
    Ok((StatusCode::CREATED, Json(json!({ "saved_login": summary }))))
}

async fn delete_saved_login(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let deleted = state.saved_logins.delete(&id)?;
    if !deleted {
        return Err(ApiError::not_found(format!("saved login '{id}' not found")));
    }
    Ok(Json(json!({ "deleted": true, "id": id })))
}

// ============================================================================
// 4. Routines, Goals, Check-ins, Chief of Staff
// ============================================================================

#[derive(Deserialize)]
struct BotFilterQuery {
    #[serde(default)]
    bot_id: Option<String>,
}

async fn list_routines(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let mut routines = state.routines.list_routines()?;
    let mut rows = state.routines.list_merged()?;
    if let Some(ref bid) = query.bot_id {
        routines.retain(|r| r.bot_id == *bid);
        rows.retain(|r| r.bot_id == *bid);
    }
    let rows = super::events::with_watch(&state, rows);
    Ok(Json(json!({ "routines": routines, "rows": rows })))
}

#[derive(Deserialize)]
struct CreateRoutineBody {
    bot_id: String,
    #[serde(default)]
    owner_id: Option<String>,
    name: String,
    instruction: String,
    cron_5: String,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    target_session_id: Option<String>,
    #[serde(default)]
    goal_id: Option<String>,
    #[serde(default = "default_true_val")]
    enabled: bool,
}

fn default_true_val() -> bool {
    true
}

async fn create_routine(
    State(state): State<BotsState>,
    Json(body): Json<CreateRoutineBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let routine = state.routines.create_routine(
        body.bot_id,
        body.owner_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        body.name,
        body.instruction,
        &body.cron_5,
        body.timezone
            .unwrap_or_else(|| local_zone().name().to_string()),
        body.target_session_id,
        body.goal_id,
        body.enabled,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "routine": routine }))))
}

#[derive(Deserialize)]
struct ReadRoutineNlBody {
    sentence: String,
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    bot_apps: Vec<String>,
}

async fn read_routine_nl(
    State(state): State<BotsState>,
    Json(body): Json<ReadRoutineNlBody>,
) -> ApiResult<Json<Value>> {
    let tz = body.timezone.as_deref().unwrap_or(local_zone().name());
    let mut bot_apps = body.bot_apps;
    let mut existing_subjects = Vec::new();
    if let Some(ref bid) = body.bot_id {
        if bot_apps.is_empty() {
            if let Ok(conns) = state.store.read_connectors(bid) {
                bot_apps = conns
                    .enabled_kinds()
                    .into_iter()
                    .map(|k| k.as_str().to_string())
                    .collect();
            }
        }
        if let Ok(cis) = state.routines.list_check_ins() {
            existing_subjects = cis
                .into_iter()
                .filter(|c| c.bot_id == *bid)
                .map(|c| c.subject)
                .collect();
        }
    }
    let outcome = parse_routine_sentence(
        &body.sentence,
        body.bot_id.as_deref(),
        tz,
        &bot_apps,
        &existing_subjects,
    );
    Ok(Json(json!(outcome)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditRoutineBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    instruction: Option<String>,
    #[serde(default)]
    cron_5: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default, deserialize_with = "deserialize_some_cadence")]
    cadence: Option<CheckInCadence>,
    #[serde(default, deserialize_with = "deserialize_explicit_option")]
    success_criteria: Option<Option<String>>,
    #[serde(default)]
    trigger: Option<EditTriggerBody>,
    #[serde(default)]
    event: Option<RoutineEvent>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct EditTriggerBody {
    source: String,
    event: String,
}

/// Changes any row that `GET /routines` lists: a routine, goal, or check.
async fn edit_routine(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EditRoutineBody>,
) -> ApiResult<Json<Value>> {
    state.routines.edit_row(
        &id,
        &RoutineEdit {
            name: body.name,
            instruction: body.instruction,
            cron_5: body.cron_5,
            timezone: body.timezone,
            cadence: body.cadence,
            success_criteria: body.success_criteria,
            trigger: body.trigger.map(|t| (t.source, t.event)),
            event: body.event,
            enabled: body.enabled,
        },
    )?;
    let row = state
        .routines
        .list_merged()?
        .into_iter()
        .find(|row| row.id == id);
    state.events.wake();
    let row = super::events::with_watch(&state, row.into_iter().collect()).pop();
    Ok(Json(json!({ "row": row })))
}

async fn delete_routine(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let removed = state.routines.delete_row(&id)?;
    if !removed {
        return Err(ApiError::not_found(format!("routine '{id}' not found")));
    }
    super::address::forget_key(&state, &id);
    state.events.wake();
    Ok(Json(json!({ "deleted": true, "id": id })))
}

async fn pause_routine(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let routine = state.routines.pause_routine(&id)?;
    state.events.wake();
    Ok(Json(json!({ "routine": routine })))
}

async fn resume_routine(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let routine = state.routines.resume_routine(&id)?;
    state.events.wake();
    Ok(Json(json!({ "routine": routine })))
}

async fn run_routine_now(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let routine = state
        .routines
        .list_routines()?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| ApiError::not_found(format!("routine '{id}' not found")))?;

    if state.is_running(&routine.bot_id, &RunOf::Routine(id.clone())) {
        return Err(ApiError {
            status: StatusCode::CONFLICT,
            message: format!("'{}' is still running", routine.name),
        });
    }
    let Some(bridge) = state.runtime_bridge() else {
        return Err(ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: "RMA is still starting. Try again in a moment.".to_string(),
        });
    };
    let started = scheduler::start_routine(&state, bridge.as_ref(), &routine).await;
    let routines = state.routines.list_routines()?;
    let routine = routines.into_iter().find(|r| r.id == id).unwrap_or(routine);
    Ok(Json(match started {
        Ok(session_id) => json!({
            "dispatched": true,
            "session_id": session_id,
            "routine": routine,
            "fatigue_alert": FatigueAlert::None,
        }),
        Err((error, alert)) => json!({
            "dispatched": false,
            "error": error,
            "routine": routine,
            "fatigue_alert": alert,
        }),
    }))
}

async fn list_routine_runs(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let runs = state.routines.list_runs(&id)?;
    Ok(Json(json!({ "routine_id": id, "runs": runs })))
}

async fn list_goals(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let mut goals = state.routines.list_goals()?;
    if let Some(ref bid) = query.bot_id {
        goals.retain(|g| g.bot_id == *bid);
    }
    Ok(Json(json!({ "goals": goals })))
}

#[derive(Deserialize)]
struct CreateGoalBody {
    bot_id: String,
    #[serde(default)]
    owner_id: Option<String>,
    title: String,
    instruction: String,
    #[serde(default)]
    success_criteria: Option<String>,
    #[serde(default)]
    ends_when_met: bool,
    #[serde(default)]
    recurring: bool,
    #[serde(default)]
    target_session_id: Option<String>,
}

async fn create_goal(
    State(state): State<BotsState>,
    Json(body): Json<CreateGoalBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let goal = state.routines.create_goal(
        body.bot_id,
        body.owner_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        body.title,
        body.instruction,
        body.success_criteria,
        body.ends_when_met,
        body.recurring,
        body.target_session_id,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "goal": goal }))))
}

async fn pause_goal(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let goal = state.routines.set_goal_status(&id, GoalStatus::Paused)?;
    Ok(Json(json!({ "goal": goal })))
}

async fn resume_goal(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let goal = state.routines.set_goal_status(&id, GoalStatus::Active)?;
    Ok(Json(json!({ "goal": goal })))
}

async fn complete_goal(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let (goal, disabled_routines) = state.routines.complete_goal(&id)?;
    Ok(Json(json!({
        "goal": goal,
        "disabled_routines": disabled_routines,
    })))
}

#[derive(Deserialize)]
struct GoalProgressBody {
    note: String,
}

async fn report_goal_progress(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<GoalProgressBody>,
) -> ApiResult<Json<Value>> {
    let goal = state.routines.report_goal_progress(&id, body.note)?;
    Ok(Json(json!({ "goal": goal })))
}

#[derive(Deserialize)]
struct AddGoalTriggerBody {
    source: String,
    event: String,
    #[serde(default)]
    filter: Option<String>,
}

async fn add_goal_trigger(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AddGoalTriggerBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let goal = state
        .routines
        .add_goal_trigger(&id, body.source, body.event, body.filter)?;
    Ok((StatusCode::CREATED, Json(json!({ "goal": goal }))))
}

async fn list_check_ins(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let mut check_ins = state.routines.list_check_ins()?;
    if let Some(ref bid) = query.bot_id {
        check_ins.retain(|c| c.bot_id == *bid);
    }
    Ok(Json(json!({ "check_ins": check_ins })))
}

fn deserialize_check_in_cadence<'de, D>(deserializer: D) -> Result<CheckInCadence, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "every_hour" | "hourly" => Ok(CheckInCadence::EveryHour),
        "every4_hours" | "every_4_hours" => Ok(CheckInCadence::Every4Hours),
        "twice_daily" => Ok(CheckInCadence::TwiceDaily),
        "once_daily" | "daily" => Ok(CheckInCadence::OnceDaily),
        "chief_of_staff_schedule" => Ok(CheckInCadence::ChiefOfStaffSchedule),
        other => Err(serde::de::Error::unknown_variant(
            other,
            &[
                "every_hour",
                "every4_hours",
                "every_4_hours",
                "twice_daily",
                "once_daily",
                "chief_of_staff_schedule",
            ],
        )),
    }
}

fn deserialize_some_cadence<'de, D>(deserializer: D) -> Result<Option<CheckInCadence>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_check_in_cadence(deserializer).map(Some)
}

#[derive(Deserialize)]
struct CreateCheckInBody {
    bot_id: String,
    #[serde(default)]
    owner_id: Option<String>,
    subject: String,
    instruction: String,
    #[serde(deserialize_with = "deserialize_check_in_cadence")]
    cadence: CheckInCadence,
}

async fn create_check_in(
    State(state): State<BotsState>,
    Json(body): Json<CreateCheckInBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let ci = state.routines.create_check_in(
        body.bot_id,
        body.owner_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        body.subject,
        body.instruction,
        body.cadence,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "check_in": ci }))))
}

async fn list_check_in_items(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let items = state
        .routines
        .list_check_in_items(query.bot_id.as_deref())?;
    Ok(Json(json!({ "items": items })))
}

async fn dismiss_check_in_item(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let item = state.routines.dismiss_check_in_item(&id)?;
    Ok(Json(json!({ "item": item })))
}

#[derive(Deserialize)]
struct CheckInFeedbackBody {
    feedback: CheckInFeedback,
}

async fn feedback_check_in_item(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CheckInFeedbackBody>,
) -> ApiResult<Json<Value>> {
    let item = state
        .routines
        .submit_check_in_feedback(&id, body.feedback)?;
    Ok(Json(json!({ "item": item })))
}

async fn get_check_in_note(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    let content = state.routines.read_check_in_note(&id)?;
    Ok(Json(json!({ "bot_id": id, "content": content })))
}

#[derive(Deserialize)]
struct CheckInNoteBody {
    content: String,
}

async fn put_check_in_note(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CheckInNoteBody>,
) -> ApiResult<Json<Value>> {
    let _ = state.store.get_bot(&id)?;
    state.routines.write_check_in_note(&id, &body.content)?;
    Ok(Json(json!({ "bot_id": id, "content": body.content })))
}

async fn get_chief_of_staff(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let config = state.routines.get_chief_of_staff()?;
    Ok(Json(json!({ "chief_of_staff": config })))
}

#[derive(Deserialize)]
struct SetupChiefBody {
    #[serde(
        default = "default_chief_cadence",
        deserialize_with = "deserialize_check_in_cadence"
    )]
    cadence: CheckInCadence,
    #[serde(default)]
    coverage: BTreeMap<String, CoverageMode>,
    /// False keeps the rest and stops the sweeps.
    #[serde(default = "default_true_val")]
    enabled: bool,
}

fn default_chief_cadence() -> CheckInCadence {
    CheckInCadence::Every4Hours
}

async fn setup_chief_of_staff(
    State(state): State<BotsState>,
    Json(body): Json<SetupChiefBody>,
) -> ApiResult<Json<Value>> {
    let mut config = state
        .routines
        .setup_chief_of_staff(body.cadence, body.coverage)?;
    if !body.enabled {
        config = state.routines.stop_chief_of_staff()?;
    }
    Ok(Json(json!({ "chief_of_staff": config })))
}

#[derive(Deserialize)]
struct ChiefInstructionsBody {
    instructions: String,
}

async fn update_chief_instructions(
    State(state): State<BotsState>,
    Json(body): Json<ChiefInstructionsBody>,
) -> ApiResult<Json<Value>> {
    let config = state
        .routines
        .update_chief_instructions(&body.instructions)?;
    Ok(Json(json!({ "chief_of_staff": config })))
}

async fn reset_chief_instructions(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let config = state.routines.reset_chief_instructions()?;
    Ok(Json(json!({ "chief_of_staff": config })))
}

async fn list_chief_closed_items(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let config = state.routines.get_chief_of_staff()?;
    Ok(Json(json!({ "closed_items": config.closed_items })))
}

async fn run_chief_sweep(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let sweep = scheduler::sweep_for_chief(&state).await?;
    let triggered_sessions: Vec<Value> = sweep
        .started
        .iter()
        .map(|(bot_id, session_id)| json!({ "bot_id": bot_id, "session_id": session_id }))
        .collect();

    let updated = state.routines.get_chief_of_staff()?;
    Ok(Json(json!({
        "swept_bot_ids": sweep.bots,
        "triggered_sessions": triggered_sessions,
        "chief_of_staff": updated,
    })))
}

// ============================================================================
// 5. Memories, Sources, Cross-Assistant Import
// ============================================================================

#[derive(Deserialize)]
struct ListMemoriesQuery {
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    review_state: Option<MemoryReviewState>,
    #[serde(default)]
    query: Option<String>,
}

async fn list_memories(
    State(state): State<BotsState>,
    Query(query): Query<ListMemoriesQuery>,
) -> ApiResult<Json<Value>> {
    let owner = query.owner_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let memories = state.memory.list_memories(
        owner,
        query.bot_id.as_deref(),
        query.review_state,
        query.query.as_deref(),
    )?;
    Ok(Json(json!({ "memories": memories })))
}

#[derive(Deserialize)]
struct CreateMemoryBody {
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    scope: Option<MemoryScope>,
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    source_kind: Option<MemorySourceKind>,
    #[serde(default)]
    source_id: Option<String>,
    #[serde(default)]
    source_app_id: Option<String>,
    #[serde(default)]
    review_state: Option<MemoryReviewState>,
    content: String,
    #[serde(default)]
    from_bot: bool,
    #[serde(default)]
    user_message: Option<String>,
}

async fn create_memory(
    State(state): State<BotsState>,
    Json(body): Json<CreateMemoryBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if body.content.trim().is_empty() {
        return Err(ApiError::bad_request("memory content cannot be empty"));
    }
    let owner = body.owner_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let record = if body.from_bot {
        let bid = body
            .bot_id
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("bot_id is required when from_bot=true"))?;
        state.memory.propose_from_bot(
            owner,
            bid,
            &body.content,
            true,
            body.user_message.as_deref(),
            body.source_app_id,
        )?
    } else {
        let scope = body.scope.unwrap_or_else(|| {
            if body.bot_id.is_some() {
                MemoryScope::Bot
            } else {
                MemoryScope::Personal
            }
        });
        state.memory.add_memory(
            owner,
            scope,
            body.bot_id,
            body.source_kind.unwrap_or(MemorySourceKind::UserDirect),
            body.source_id,
            body.source_app_id,
            body.review_state.unwrap_or(MemoryReviewState::Confirmed),
            body.content,
            None,
        )?
    };
    Ok((StatusCode::CREATED, Json(json!({ "memory": record }))))
}

#[derive(Deserialize)]
struct UpdateMemoryBody {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    review_state: Option<MemoryReviewState>,
}

async fn update_memory(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateMemoryBody>,
) -> ApiResult<Json<Value>> {
    let record = state
        .memory
        .update_memory(&id, body.content, body.review_state)?;
    Ok(Json(json!({ "memory": record })))
}

async fn delete_memory(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let deleted = state.memory.delete_memory(&id)?;
    if !deleted {
        return Err(BotError::NotFound(format!("memory '{id}'")).into());
    }
    Ok(Json(json!({ "deleted": true, "id": id })))
}

#[derive(Deserialize)]
struct BatchDecideMemoryBody {
    ids: Vec<String>,
    decision: MemoryReviewState,
}

async fn batch_decide_memories(
    State(state): State<BotsState>,
    Json(body): Json<BatchDecideMemoryBody>,
) -> ApiResult<Json<Value>> {
    let updated = state.memory.batch_decide(&body.ids, body.decision)?;
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
struct ListMemorySourcesQuery {
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
}

async fn list_memory_sources(
    State(state): State<BotsState>,
    Query(query): Query<ListMemorySourcesQuery>,
) -> ApiResult<Json<Value>> {
    let owner = query.owner_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let sources = state.memory.list_sources(owner, query.bot_id.as_deref())?;
    let curated = curated_memory_source_options(&[
        "gmail".to_string(),
        "slack".to_string(),
        "linear".to_string(),
        "github".to_string(),
        "notion".to_string(),
        "sheets".to_string(),
    ]);
    Ok(Json(json!({
        "sources": sources,
        "curated_options": curated,
    })))
}

#[derive(Deserialize)]
struct CreateMemorySourceBody {
    #[serde(default)]
    owner_id: Option<String>,
    bot_id: String,
    app_id: String,
    record_kind: String,
    label: String,
    #[serde(default)]
    filter_json: String,
}

async fn create_memory_source(
    State(state): State<BotsState>,
    Json(body): Json<CreateMemorySourceBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let source = state.memory.create_source(
        body.owner_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        body.bot_id,
        body.app_id,
        body.record_kind,
        body.label,
        body.filter_json,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "source": source }))))
}

async fn delete_memory_source(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let deleted = state.memory.delete_source(&id)?;
    if !deleted {
        return Err(BotError::NotFound(format!("memory source '{id}'")).into());
    }
    Ok(Json(json!({ "deleted": true, "id": id })))
}

async fn get_memory_import_prompt() -> Json<Value> {
    Json(json!({ "prompt": cross_assistant_import_prompt() }))
}

#[derive(Deserialize)]
struct MemoryImportBody {
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    raw_text: Option<String>,
    #[serde(default)]
    facts: Option<Vec<String>>,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    batch_id: Option<String>,
}

async fn run_memory_import(
    State(state): State<BotsState>,
    Json(body): Json<MemoryImportBody>,
) -> ApiResult<Json<Value>> {
    let owner = body.owner_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    if body.dry_run || (body.facts.is_none() && body.raw_text.is_some()) {
        let text = body.raw_text.as_deref().unwrap_or("");
        let candidates = state.memory.preview_cross_assistant_import(owner, text)?;
        if body.dry_run {
            return Ok(Json(json!({
                "dry_run": true,
                "candidates": candidates,
            })));
        }
        let non_dup: Vec<String> = candidates
            .into_iter()
            .filter(|c| !c.duplicate)
            .map(|c| c.content)
            .collect();
        let inserted = state
            .memory
            .apply_cross_assistant_import(owner, &non_dup, body.batch_id)?;
        return Ok(Json(json!({
            "dry_run": false,
            "inserted": inserted,
        })));
    }
    let facts = body.facts.unwrap_or_default();
    let inserted = state
        .memory
        .apply_cross_assistant_import(owner, &facts, body.batch_id)?;
    Ok(Json(json!({
        "dry_run": false,
        "inserted": inserted,
    })))
}

// ============================================================================
// 6. Approvals, Conversation Grants, Boundaries, What-If, Audit CSV Export
// ============================================================================

async fn list_approvals(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let approvals = state
        .policy
        .list_pending_approvals(query.bot_id.as_deref())?;
    Ok(Json(json!({ "approvals": approvals })))
}

#[derive(Deserialize)]
struct CreateApprovalBody {
    session_id: String,
    bot_id: String,
    tool_name: String,
    summary: String,
    #[serde(default)]
    action_kind: Option<SemanticActionKind>,
    #[serde(default)]
    handoff_only: bool,
}

async fn create_approval(
    State(state): State<BotsState>,
    Json(body): Json<CreateApprovalBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let approval = state.policy.create_pending_approval(
        body.session_id,
        body.bot_id,
        body.tool_name,
        body.summary,
        body.action_kind,
        body.handoff_only,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "approval": approval }))))
}

#[derive(Deserialize)]
struct DecideApprovalBody {
    decision: ApprovalDecisionKind,
}

async fn decide_approval(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DecideApprovalBody>,
) -> ApiResult<Json<Value>> {
    // An approval that lets nothing through was made by an older version,
    // for a call nobody can make again.
    let before = state.policy.approval(&id)?;
    let asker = before
        .filter(|a| a.arguments_sha256.is_some())
        .filter(|a| {
            a.status == "pending"
                || (a.status == "allowed" && body.decision == ApprovalDecisionKind::Deny)
        })
        .and_then(|a| Some((SessionId::parse(&a.session_id)?, a.bot_id)));
    // Nobody tells the chat of it before it is decided.
    let deciding = state.loops.reserve(&id);
    if let Some((chat, bot_id)) = &asker {
        // First, so a decision that was saved is always brought.
        let wait = Wait::new(&id, bot_id, Some(*chat), On::Approval);
        state.loops.wait_for(wait)?;
    }
    let approval = state.policy.decide_approval(&id, body.decision)?;
    drop(deciding);
    state.settle_waits();
    // The console offers to carry on in the chat only when RMA does not.
    let tells_chat = asker.is_some()
        && state.runtime_bridge().is_some()
        && super::loops::decision_text(&approval).is_some();
    Ok(Json(
        json!({ "approval": approval, "tells_chat": tells_chat }),
    ))
}

async fn get_approval_preferences(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let preferences = state.policy.get_preferences()?;
    Ok(Json(json!({ "preferences": preferences })))
}

#[derive(Deserialize)]
struct PatchApprovalPrefsBody {
    #[serde(default)]
    extra_vigilant: Option<bool>,
    #[serde(default)]
    reviewer_guidance: Option<Option<String>>,
}

async fn update_approval_preferences(
    State(state): State<BotsState>,
    Json(body): Json<PatchApprovalPrefsBody>,
) -> ApiResult<Json<Value>> {
    let mut current: ApprovalPreferences = state.policy.get_preferences()?;
    if let Some(ev) = body.extra_vigilant {
        current.extra_vigilant = ev;
    }
    if let Some(guidance) = body.reviewer_guidance {
        current.reviewer_guidance = guidance;
    }
    let updated = state.policy.update_preferences(current)?;
    Ok(Json(json!({ "preferences": updated })))
}

#[derive(Deserialize)]
struct GrantsQuery {
    #[serde(default)]
    session_id: Option<String>,
}

async fn list_conversation_grants(
    State(state): State<BotsState>,
    Query(query): Query<GrantsQuery>,
) -> ApiResult<Json<Value>> {
    let grants = state
        .policy
        .list_conversation_grants(query.session_id.as_deref())?;
    Ok(Json(json!({ "grants": grants })))
}

async fn revoke_conversation_grant(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let revoked = state.policy.revoke_conversation_grant(&id)?;
    if !revoked {
        return Err(ApiError::not_found(format!(
            "conversation grant '{id}' not found"
        )));
    }
    Ok(Json(json!({ "deleted": true, "id": id })))
}

async fn list_boundaries(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let boundaries = state.policy.list_boundaries()?;
    Ok(Json(json!({ "boundaries": boundaries })))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SaveBoundariesPayload {
    List(Vec<BoundaryRule>),
    WrappedBoundaries { boundaries: Vec<BoundaryRule> },
    WrappedRules { rules: Vec<BoundaryRule> },
}

async fn save_boundaries(
    State(state): State<BotsState>,
    Json(body): Json<SaveBoundariesPayload>,
) -> ApiResult<Json<Value>> {
    let rules = match body {
        SaveBoundariesPayload::List(r)
        | SaveBoundariesPayload::WrappedBoundaries { boundaries: r }
        | SaveBoundariesPayload::WrappedRules { rules: r } => r,
    };
    let saved = state.policy.save_boundaries(rules)?;
    Ok(Json(json!({ "boundaries": saved })))
}

#[derive(Deserialize)]
struct TranslateBoundaryBody {
    #[serde(alias = "description", alias = "text")]
    english: String,
}

async fn translate_boundary_route(
    Json(body): Json<TranslateBoundaryBody>,
) -> ApiResult<Json<Value>> {
    let rule = translate_boundary(&body.english)?;
    Ok(Json(json!({ "rule": rule })))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ReplayBoundaryPayload {
    Wrapped { rule: BoundaryRule },
    Direct(BoundaryRule),
}

async fn replay_boundary_route(
    State(state): State<BotsState>,
    Json(body): Json<ReplayBoundaryPayload>,
) -> ApiResult<Json<Value>> {
    let candidate = match body {
        ReplayBoundaryPayload::Wrapped { rule } | ReplayBoundaryPayload::Direct(rule) => rule,
    };
    let flips = state.policy.replay_boundary(&candidate)?;
    Ok(Json(json!({ "flips": flips })))
}

async fn what_if_check(
    State(state): State<BotsState>,
    Json(ctx): Json<PolicyEvalContext>,
) -> ApiResult<Json<Value>> {
    let guard_rules = state.read_guard_rules(&ctx.bot_id).unwrap_or_default();
    let result = state.policy.evaluate_what_if(&ctx, &guard_rules)?;
    Ok(Json(json!(result)))
}

async fn what_if_explanation(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let Some(explanation) = state.policy.explain_audit_event(&id)? else {
        return Err(ApiError::not_found(format!("audit event '{id}' not found")));
    };
    Ok(Json(json!({
        "id": id,
        "explanation": explanation,
    })))
}

async fn list_audit_events(
    State(state): State<BotsState>,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    let events = state.policy.query_audit(&query)?;
    Ok(Json(json!({ "events": events })))
}

async fn export_audit_events_csv(
    State(state): State<BotsState>,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Response> {
    let actor = query.actor_id.as_deref().unwrap_or(DEFAULT_ACTOR);
    let (csv, truncated_total) = state.policy.export_audit_csv(&query, actor)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"audit-events.csv\""),
    );
    if let Some(total) = truncated_total {
        headers.insert(
            HeaderName::from_static("openremote-export-truncated"),
            HeaderValue::from_static("true"),
        );
        if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
            headers.insert(HeaderName::from_static("openremote-export-total"), val);
        }
    }
    Ok((StatusCode::OK, headers, csv).into_response())
}

// ============================================================================
// 7. Typed Versioned Artifacts & Real OOXML ZIP Export
// ============================================================================

async fn list_artifacts(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let mut items = state.artifacts.list()?;
    if let Some(ref bid) = query.bot_id {
        items.retain(|a| a.bot_id.as_deref() == Some(bid.as_str()));
    }
    Ok(Json(json!({ "artifacts": items })))
}

#[derive(Deserialize)]
struct CreateArtifactBody {
    kind: ArtifactKind,
    title: String,
    #[serde(default)]
    owner_id: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    content: Value,
}

async fn create_artifact(
    State(state): State<BotsState>,
    Json(body): Json<CreateArtifactBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let bundle = state.artifacts.create(
        body.kind,
        body.title,
        body.owner_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        body.bot_id,
        body.session_id,
        body.content,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "artifact": bundle }))))
}

#[derive(Deserialize)]
struct ArtifactQuery {
    /// The chat that shows it.
    chat: Option<String>,
}

async fn get_artifact(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ArtifactQuery>,
) -> ApiResult<Json<Value>> {
    let bundle = state.artifacts.get(&id)?;
    // A page reaches the web once it is drawn, whatever its sandbox: a hint
    // to look a name up is enough. So one from a bot without internet waits
    // for a click, wherever it is shown.
    let bridge = state.runtime_bridge();
    let quiet = |chat: &String| bridge.as_ref().is_none_or(|b| b.keeps_off_the_web(chat));
    let limited = |bot: &String| {
        let bot = state.store.get_bot(bot);
        bot.map_or(true, |bot| bot.isolated_computer)
    };
    let on_click = query.chat.as_ref().is_some_and(quiet)
        || bundle.meta.session_id.as_ref().is_some_and(quiet)
        || bundle.meta.bot_id.as_ref().is_some_and(limited);
    Ok(Json(
        json!({ "artifact": bundle, "page_on_click": on_click }),
    ))
}

#[derive(Deserialize)]
struct PatchArtifactMetaBody {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
}

async fn patch_artifact_meta(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PatchArtifactMetaBody>,
) -> ApiResult<Json<Value>> {
    let meta = state
        .artifacts
        .rename(&id, body.title.as_deref().unwrap_or(""), body.pinned)?;
    Ok(Json(json!({ "meta": meta })))
}

async fn delete_artifact(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let deleted = state.artifacts.delete(&id)?;
    if !deleted {
        return Err(ApiError::not_found(format!("artifact '{id}' not found")));
    }
    Ok(Json(json!({ "deleted": true, "id": id })))
}

#[derive(Deserialize)]
struct PutArtifactContentBody {
    if_version: u32,
    #[serde(default)]
    author_id: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    content: Value,
}

async fn put_artifact_content(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PutArtifactContentBody>,
) -> ApiResult<Json<Value>> {
    let bundle = state.artifacts.rewrite(
        &id,
        body.if_version,
        body.author_id.as_deref().unwrap_or(DEFAULT_ACTOR),
        body.summary.as_deref().unwrap_or("Updated content"),
        body.content,
    )?;
    Ok(Json(json!({ "artifact": bundle })))
}

#[derive(Deserialize)]
struct EditArtifactBody {
    if_version: u32,
    #[serde(default)]
    author_id: Option<String>,
    edits: Vec<ExactEditOp>,
}

async fn edit_artifact(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EditArtifactBody>,
) -> ApiResult<Json<Value>> {
    let bundle = state.artifacts.edit(
        &id,
        body.if_version,
        body.author_id.as_deref().unwrap_or(DEFAULT_ACTOR),
        &body.edits,
    )?;
    Ok(Json(json!({ "artifact": bundle })))
}

#[derive(Deserialize)]
struct PatchArtifactBody {
    if_version: u32,
    #[serde(default)]
    author_id: Option<String>,
    ops: Vec<JsonPatchOp>,
}

async fn patch_artifact(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PatchArtifactBody>,
) -> ApiResult<Json<Value>> {
    let bundle = state.artifacts.patch(
        &id,
        body.if_version,
        body.author_id.as_deref().unwrap_or(DEFAULT_ACTOR),
        &body.ops,
    )?;
    Ok(Json(json!({ "artifact": bundle })))
}

async fn list_artifact_versions(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let bundle = state.artifacts.get(&id)?;
    Ok(Json(json!({
        "artifact_id": id,
        "current_version": bundle.meta.current_version,
        "versions": bundle.versions,
    })))
}

#[derive(Default, Deserialize)]
struct RestoreVersionBody {
    #[serde(default)]
    if_version: Option<u32>,
    #[serde(default)]
    author_id: Option<String>,
}

async fn restore_artifact_version(
    State(state): State<BotsState>,
    AxumPath((id, target_v)): AxumPath<(String, u32)>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let req: RestoreVersionBody = if body.trim_ascii().is_empty() {
        RestoreVersionBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };
    let if_version = match req.if_version {
        Some(v) => v,
        None => state.artifacts.get(&id)?.meta.current_version,
    };
    let bundle = state.artifacts.restore(
        &id,
        if_version,
        target_v,
        req.author_id.as_deref().unwrap_or(DEFAULT_ACTOR),
    )?;
    Ok(Json(json!({ "artifact": bundle })))
}

#[derive(Deserialize)]
struct AddCommentThreadBody {
    anchor: String,
    #[serde(default)]
    author_id: Option<String>,
    body: String,
}

async fn add_artifact_comment_thread(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AddCommentThreadBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let thread = state.artifacts.add_comment_thread(
        &id,
        req.anchor,
        req.author_id.unwrap_or_else(|| DEFAULT_ACTOR.to_string()),
        req.body,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "thread": thread }))))
}

#[derive(Deserialize)]
struct UpdateSharingBody {
    visibility: ArtifactVisibility,
    #[serde(default)]
    shared_people: Option<Vec<String>>,
}

async fn update_artifact_sharing(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSharingBody>,
) -> ApiResult<Json<Value>> {
    let meta = state
        .artifacts
        .update_sharing(&id, body.visibility, body.shared_people)?;
    Ok(Json(json!({ "meta": meta })))
}

#[derive(Deserialize)]
struct ExportArtifactQuery {
    #[serde(default)]
    format: Option<String>,
}

async fn export_artifact(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ExportArtifactQuery>,
) -> ApiResult<Response> {
    let bundle = state.artifacts.get(&id)?;
    let fmt = query
        .format
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match bundle.meta.kind {
            ArtifactKind::Sheet => "xlsx".to_string(),
            ArtifactKind::Document => "docx".to_string(),
            ArtifactKind::Slides => "pptx".to_string(),
            ArtifactKind::Dashboard | ArtifactKind::Diagram | ArtifactKind::Page => {
                "html".to_string()
            }
        });
    let file_slug = slugify_bot_id(&bundle.meta.title);

    match fmt.as_str() {
        "xlsx" | "docx" | "pptx" => {
            let entries = build_ooxml_entries(&bundle, &fmt)?;
            let mut zip_bytes: Vec<u8> = Vec::new();
            {
                let mut writer = zip::ZipWriter::new(Cursor::new(&mut zip_bytes));
                let options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                for (path, content) in entries {
                    writer.start_file(&path, options).map_err(|err| {
                        ApiError::internal(format!("failed to pack OOXML entry '{path}': {err}"))
                    })?;
                    writer.write_all(&content).map_err(|err| {
                        ApiError::internal(format!("failed to write OOXML entry '{path}': {err}"))
                    })?;
                }
                writer.finish().map_err(|err| {
                    ApiError::internal(format!("failed to finish OOXML zip: {err}"))
                })?;
            }
            let mime = match fmt.as_str() {
                "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "pptx" => {
                    "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                }
                _ => "application/octet-stream",
            };
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
            if let Ok(disp) =
                HeaderValue::from_str(&format!("attachment; filename=\"{file_slug}.{fmt}\""))
            {
                headers.insert(CONTENT_DISPOSITION, disp);
            }
            Ok((StatusCode::OK, headers, zip_bytes).into_response())
        }
        "markdown" | "md" => {
            let md = bundle
                .content
                .get("markdown")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!(
                        "# {}\n\n```json\n{}\n```\n",
                        bundle.meta.title,
                        serde_json::to_string_pretty(&bundle.content).unwrap_or_default()
                    )
                });
            let mut headers = HeaderMap::new();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/markdown; charset=utf-8"),
            );
            if let Ok(disp) =
                HeaderValue::from_str(&format!("attachment; filename=\"{file_slug}.md\""))
            {
                headers.insert(CONTENT_DISPOSITION, disp);
            }
            Ok((StatusCode::OK, headers, md).into_response())
        }
        "html" => {
            let escaped_title = html_escape(&bundle.meta.title);
            let body_text = bundle
                .content
                .get("markdown")
                .and_then(Value::as_str)
                .map(html_escape)
                .unwrap_or_else(|| {
                    html_escape(&serde_json::to_string_pretty(&bundle.content).unwrap_or_default())
                });
            let html = format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title></head><body><h1>{escaped_title}</h1><pre>{body_text}</pre></body></html>"
            );
            let mut headers = HeaderMap::new();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            Ok((StatusCode::OK, headers, html).into_response())
        }
        "json" => Ok(Json(json!(bundle)).into_response()),
        other => Err(ApiError::bad_request(format!(
            "unsupported export format '{other}'"
        ))),
    }
}

fn html_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

// ============================================================================
// 8. Teach-a-Bot Recordings & Automatic Learning
// ============================================================================

async fn list_recordings(
    State(state): State<BotsState>,
    Query(query): Query<BotFilterQuery>,
) -> ApiResult<Json<Value>> {
    let recordings = state.learning.list_recordings(query.bot_id.as_deref())?;
    Ok(Json(json!({ "recordings": recordings })))
}

#[derive(Deserialize)]
struct CreateRecordingBody {
    bot_id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    steps: Vec<DemonstrationStep>,
    #[serde(default)]
    generated_skill_slug: Option<String>,
}

async fn create_recording(
    State(state): State<BotsState>,
    Json(body): Json<CreateRecordingBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    if body.title.trim().is_empty() {
        return Err(ApiError::bad_request("recording title cannot be empty"));
    }
    let recording = state.learning.create_recording(
        &body.bot_id,
        &body.title,
        body.description,
        body.steps,
        body.generated_skill_slug,
    )?;
    state.record_activity(&BotActivityEntry::new(
        &body.bot_id,
        "learning.recording_saved",
        format!(
            "Saved sanitized Teach-a-Bot recording '{}' ({} step(s))",
            recording.title,
            recording.steps.len()
        ),
    ))?;
    Ok((StatusCode::CREATED, Json(json!({ "recording": recording }))))
}

async fn get_learning_settings(State(state): State<BotsState>) -> ApiResult<Json<Value>> {
    let settings = state.learning.get_settings()?;
    Ok(Json(json!({ "settings": settings })))
}

async fn update_learning_settings(
    State(state): State<BotsState>,
    Json(patch): Json<LearningSettingsPatch>,
) -> ApiResult<Json<Value>> {
    let settings = state.learning.update_settings(&patch)?;
    Ok(Json(json!({ "settings": settings })))
}

#[derive(Deserialize)]
struct ListProposalsQuery {
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

async fn list_learning_proposals(
    State(state): State<BotsState>,
    Query(query): Query<ListProposalsQuery>,
) -> ApiResult<Json<Value>> {
    let proposals = state
        .learning
        .list_proposals(query.bot_id.as_deref(), query.status.as_deref())?;
    Ok(Json(json!({ "proposals": proposals })))
}

#[derive(Deserialize)]
struct CreateLearningProposalBody {
    bot_id: String,
    kind: String,
    title: String,
    summary: String,
    #[serde(default)]
    payload: Value,
}

async fn create_learning_proposal(
    State(state): State<BotsState>,
    Json(body): Json<CreateLearningProposalBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let proposal = state.learning.create_proposal(
        body.bot_id,
        body.kind,
        body.title,
        body.summary,
        body.payload,
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "proposal": proposal }))))
}

async fn approve_learning_proposal(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let proposal = state.learning.decide_proposal(&id, true)?;
    let _ = state.record_activity(&BotActivityEntry::new(
        &proposal.bot_id,
        "learning.proposal_approved",
        format!("Approved learning proposal '{}'", proposal.title),
    ));
    Ok(Json(json!({ "proposal": proposal })))
}

async fn reject_learning_proposal(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let proposal = state.learning.decide_proposal(&id, false)?;
    let _ = state.record_activity(&BotActivityEntry::new(
        &proposal.bot_id,
        "learning.proposal_rejected",
        format!("Rejected learning proposal '{}'", proposal.title),
    ));
    Ok(Json(json!({ "proposal": proposal })))
}

#[derive(Default, Deserialize)]
struct RunLearningBody {
    #[serde(default)]
    bot_id: Option<String>,
}

async fn run_learning_pass(State(state): State<BotsState>, body: Bytes) -> ApiResult<Json<Value>> {
    let req: RunLearningBody = if body.trim_ascii().is_empty() {
        RunLearningBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };
    let settings = state.learning.get_settings()?;
    let recordings = state.learning.list_recordings(req.bot_id.as_deref())?;
    let existing = state.learning.list_proposals(req.bot_id.as_deref(), None)?;

    let mut created = Vec::new();
    if settings.auto_propose_skills {
        for rec in recordings {
            if settings.excluded_bot_ids.iter().any(|b| b == &rec.bot_id) {
                continue;
            }
            let already = existing.iter().any(|p| {
                p.payload.get("recording_id").and_then(Value::as_str) == Some(rec.id.as_str())
            });
            if already || rec.steps.is_empty() {
                continue;
            }
            let prop = state.learning.create_proposal(
                &rec.bot_id,
                "skill",
                format!("Turn '{}' into a reusable skill", rec.title),
                format!(
                    "Drafted from {} sanitized Teach-a-Bot step(s).",
                    rec.steps.len()
                ),
                json!({
                    "recording_id": rec.id,
                    "step_count": rec.steps.len(),
                }),
            )?;
            created.push(prop);
        }
    }

    let run = state
        .learning
        .record_run(req.bot_id, created.len(), "completed")?;
    Ok(Json(json!({
        "run": run,
        "proposals": created,
    })))
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request, StatusCode, header};
    use futures_util::future::BoxFuture;
    use openremote_bots::{
        AuditEvent, CredentialKind, InitiatorKind, MAX_CSV_EXPORT_ROWS, RunOutcome, now_ms,
    };
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use crate::bots::{
        BotQuestion, BotRuntimeBridge, BotsState, HandoffDispatchRequest, HandoffDispatchResult,
        RoutineEnd, ScheduledTurnRequest, WebhookTurnRequest, router,
    };

    struct TestBridge {
        cancelled: Mutex<Vec<String>>,
        scheduled: Mutex<Vec<ScheduledTurnRequest>>,
    }

    impl TestBridge {
        fn new() -> Self {
            Self {
                cancelled: Mutex::new(Vec::new()),
                scheduled: Mutex::new(Vec::new()),
            }
        }
    }

    impl BotRuntimeBridge for TestBridge {
        fn execute_bot_handoff<'a>(
            &'a self,
            _req: HandoffDispatchRequest,
        ) -> BoxFuture<'a, Result<HandoffDispatchResult, String>> {
            Box::pin(async move {
                Ok(HandoffDispatchResult {
                    session_id: "sess-h".to_string(),
                    reply: "ok".to_string(),
                    status: "completed".to_string(),
                })
            })
        }

        fn trigger_scheduled_turn<'a>(
            &'a self,
            req: ScheduledTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.scheduled.lock().unwrap().push(req.clone());
                Ok(format!("sess-{}", req.bot_id))
            })
        }

        fn trigger_webhook_turn<'a>(
            &'a self,
            _req: WebhookTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move { Ok("sess-hook".to_string()) })
        }

        fn cancel_handoff<'a>(&'a self, bot_id: &'a str) -> BoxFuture<'a, Result<bool, String>> {
            let id = bot_id.to_string();
            Box::pin(async move {
                self.cancelled.lock().unwrap().push(id);
                Ok(true)
            })
        }
    }

    async fn req_json(
        app: &Router,
        method: Method,
        uri: &str,
        payload: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let body = match payload {
            Some(v) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let resp = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 8 * 1024 * 1024).await.unwrap();
        let val = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, val)
    }

    #[tokio::test]
    async fn bot_lifecycle_groups_preferences_questions_callbacks_secrets_and_vault() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(TestBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);
        let app = router(state.clone());

        // Create two bots.
        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots",
            Some(json!({ "id": "alpha", "name": "Alpha", "harness_id": "claude", "memory_md": "initial" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots",
            Some(json!({ "id": "beta", "name": "Beta", "harness_id": "codex" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        // Automations & Guard rules CRUD.
        let (st, _) = req_json(
            &app,
            Method::PUT,
            "/bots/alpha/automations",
            Some(json!([{
                "id": "a1",
                "name": "Daily sweep",
                "trigger_type": "cron",
                "schedule_or_event": "0 9 * * *",
                "prompt": "Check inbox",
                "paused": false
            }])),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, autos) = req_json(&app, Method::GET, "/bots/alpha/automations", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(autos["automations"].as_array().unwrap().len(), 1);

        let (st, _) = req_json(
            &app,
            Method::PUT,
            "/bots/alpha/guard",
            Some(json!({ "rules": [{ "id": "d1", "kind": "deny", "pattern": "rm *", "match_mode": "glob" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, guard) = req_json(&app, Method::GET, "/bots/alpha/guard", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(guard["rules"].as_array().unwrap().len(), 1);

        // Groups, preferences, delegation, and full include response.
        let (st, grp) = req_json(
            &app,
            Method::POST,
            "/bots/groups",
            Some(json!({ "name": "Release Team", "bot_ids": ["alpha", "beta"] })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let grp_id = grp["group"]["id"].as_str().unwrap().to_string();

        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots/alpha/preferences",
            Some(json!({ "pinned": true, "notify_level": "needs_you_only" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = req_json(
            &app,
            Method::PUT,
            "/bots/alpha/delegation",
            Some(json!({ "delegation_bot_ids": ["beta"] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        // Self-delegation rejected.
        let (st, _) = req_json(
            &app,
            Method::PUT,
            "/bots/alpha/delegation",
            Some(json!({ "delegation_bot_ids": ["alpha"] })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        // Questions + attention aggregation + respond & dismiss.
        state
            .record_question(&BotQuestion {
                id: "q-1".to_string(),
                bot_id: "alpha".to_string(),
                question: "Ship now?".to_string(),
                session_id: None,
                suggested_replies: vec!["Yes".to_string()],
                created_at: now_ms(),
                status: "open".to_string(),
                reply: None,
                action: None,
            })
            .unwrap();
        state
            .record_question(&BotQuestion {
                id: "q-2".to_string(),
                bot_id: "alpha".to_string(),
                question: "Archive old branch?".to_string(),
                session_id: None,
                suggested_replies: vec![],
                created_at: now_ms(),
                status: "open".to_string(),
                reply: None,
                action: None,
            })
            .unwrap();

        let (st, full) = req_json(&app, Method::GET, "/bots?include=full", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(full["groups"].as_array().unwrap().len(), 1);
        let alpha_bundle = full["bots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["config"]["id"] == "alpha")
            .unwrap();
        assert_eq!(alpha_bundle["preferences"]["pinned"], true);
        assert_eq!(alpha_bundle["guard_rules"].as_array().unwrap().len(), 1);
        assert_eq!(alpha_bundle["questions"].as_array().unwrap().len(), 2);
        assert_eq!(alpha_bundle["delegation_bot_ids"], json!(["beta"]));

        let (st, att) = req_json(&app, Method::GET, "/bots/attention", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(att["questions"].as_array().unwrap().len(), 2);

        let (st, ans) = req_json(
            &app,
            Method::POST,
            "/bots/alpha/questions/q-1/respond",
            Some(json!({ "reply": "Yes, go ahead" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ans["question"]["status"], "answered");
        assert_eq!(ans["question"]["reply"], "Yes, go ahead");

        let (st, dis) = req_json(
            &app,
            Method::POST,
            "/bots/alpha/questions/q-2/dismiss",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(dis["question"]["status"], "dismissed");

        // An answer on its way to the chat that asked is not lost to another
        // window's Dismiss.
        let chat = openremote_core::SessionId::new().to_string();
        state
            .record_question(&BotQuestion {
                id: "q-3".to_string(),
                bot_id: "alpha".to_string(),
                question: "Which region?".to_string(),
                session_id: Some(chat),
                suggested_replies: vec![],
                created_at: now_ms(),
                status: "open".to_string(),
                reply: None,
                action: None,
            })
            .unwrap();
        for (what, body) in [
            ("respond", Some(json!({ "reply": "Frankfurt" }))),
            ("dismiss", None),
        ] {
            let path = format!("/bots/alpha/questions/q-3/{what}");
            let (st, kept) = req_json(&app, Method::POST, &path, body).await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(kept["question"]["status"], "answered", "{what}");
            assert_eq!(kept["question"]["reply"], "Frankfurt");
        }
        assert!(state.loops.waits().iter().any(|wait| wait.id == "q-3"));

        // Duplicate + Reset + Stop Handoff.
        let (st, dup) = req_json(
            &app,
            Method::POST,
            "/bots/alpha/duplicate",
            Some(json!({ "new_id": "alpha-2" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(dup["bot"]["id"], "alpha-2");

        let (st, reset) = req_json(&app, Method::POST, "/bots/alpha/reset", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(reset["reset"], true);

        let (st, stop) = req_json(&app, Method::POST, "/bots/alpha/stop-handoff", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(stop["cancelled"], true);

        // Callback token rotation + authenticated callback + revocation.
        let (st, tok_res) = req_json(&app, Method::POST, "/bots/alpha/callback-token", None).await;
        assert_eq!(st, StatusCode::CREATED);
        let token = tok_res["token"].as_str().unwrap().to_string();

        // Missing/bad token returns 401.
        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots/callbacks/alpha",
            Some(json!({ "event": "done" })),
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // Valid bearer token accepted.
        let cb_req = Request::builder()
            .method(Method::POST)
            .uri("/bots/callbacks/alpha")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "event": "progress" }).to_string()))
            .unwrap();
        let cb_resp = app.clone().oneshot(cb_req).await.unwrap();
        assert_eq!(cb_resp.status(), StatusCode::ACCEPTED);

        let (st, _) = req_json(&app, Method::DELETE, "/bots/alpha/callback-token", None).await;
        assert_eq!(st, StatusCode::OK);

        // SSRF check on /bots/test-connection blocks cloud metadata.
        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots/test-connection",
            Some(json!({ "endpoint": "http://169.254.169.254/latest/meta-data" })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);

        // Write-only secrets & Vault credentials + Saved Logins (never return plaintext!).
        let (st, s_set) = req_json(
            &app,
            Method::POST,
            "/bots/secrets",
            Some(json!({ "key_ref": "keychain:bot-tok", "value": "top-secret-bot-token" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(!s_set.to_string().contains("top-secret-bot-token"));

        let (st, s_list) = req_json(&app, Method::GET, "/bots/secrets", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!s_list.to_string().contains("top-secret-bot-token"));
        assert!(
            s_list["refs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "keychain:bot-tok")
        );

        let (st, vc) = req_json(
            &app,
            Method::POST,
            "/vault/credentials",
            Some(json!({
                "key_ref": "keychain:linear-oauth",
                "value": "lin_api_secret_xyz",
                "label": "Linear",
                "provider": "linear"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(!vc.to_string().contains("lin_api_secret_xyz"));

        let (st, vc_list) = req_json(&app, Method::GET, "/vault/credentials", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!vc_list.to_string().contains("lin_api_secret_xyz"));

        let (st, _) = req_json(
            &app,
            Method::POST,
            "/vault/credentials/revoke",
            Some(json!({ "key_ref": "keychain:linear-oauth" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, sl) = req_json(
            &app,
            Method::POST,
            "/vault/saved-logins",
            Some(json!({
                "origin": "https://app.example.com",
                "username": "alice@example.com",
                "password": "my-vault-password-123"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(!sl.to_string().contains("my-vault-password-123"));
        let login_id = sl["saved_login"]["id"].as_str().unwrap().to_string();

        let (st, sl_list) = req_json(&app, Method::GET, "/vault/saved-logins", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!sl_list.to_string().contains("my-vault-password-123"));

        let (st, _) = req_json(
            &app,
            Method::DELETE,
            &format!("/vault/saved-logins/{login_id}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots/secrets/delete",
            Some(json!({ "key_ref": "keychain:bot-tok" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Soft delete hides bot on GET, visible with include_deleted=true, permanent deletes dir.
        let (st, del) = req_json(&app, Method::DELETE, "/bots/alpha-2", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(del["soft_deleted"], true);
        let (st, _) = req_json(&app, Method::GET, "/bots/alpha-2", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, tomb) = req_json(
            &app,
            Method::GET,
            "/bots/alpha-2?include_deleted=true",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(tomb["bot"]["deleted_at"].is_number());
        let (st, _) = req_json(&app, Method::DELETE, "/bots/alpha-2?permanent=true", None).await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = req_json(
            &app,
            Method::DELETE,
            &format!("/bots/groups/{grp_id}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    #[tokio::test]
    async fn routines_goals_check_ins_chief_memories_policy_audit_artifacts_and_learning_routes() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(TestBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);
        let app = router(state.clone());

        let (st, _) = req_json(
            &app,
            Method::POST,
            "/bots",
            Some(json!({ "id": "ops", "name": "Ops", "harness_id": "claude" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        // Routines + NL read + Goals + Check-ins + Chief of Staff.
        let (st, nl) = req_json(
            &app,
            Method::POST,
            "/routines/read",
            Some(json!({ "sentence": "Every weekday at 9am check open PRs", "bot_id": "ops" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(nl["status"], "ready");

        let (st, goal_res) = req_json(
            &app,
            Method::POST,
            "/goals",
            Some(json!({
                "bot_id": "ops",
                "title": "Cut build time",
                "instruction": "Monitor build duration",
                "ends_when_met": true
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let goal_id = goal_res["goal"]["id"].as_str().unwrap().to_string();

        let (st, rt_res) = req_json(
            &app,
            Method::POST,
            "/routines",
            Some(json!({
                "bot_id": "ops",
                "name": "Build watch",
                "instruction": "Check CI build time",
                "cron_5": "0 * * * *",
                "goal_id": goal_id
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let rt_id = rt_res["routine"]["id"].as_str().unwrap().to_string();

        let (st, run_res) =
            req_json(&app, Method::POST, &format!("/routines/{rt_id}/run"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(run_res["dispatched"], true);

        // A run is recorded when its work ends, which the app hears of.
        state
            .finish_routine_run(
                &rt_id,
                RoutineEnd {
                    outcome: RunOutcome::Succeeded,
                    steps: 1,
                    session_id: Some("sess-ops".to_string()),
                    error: None,
                    started_at: now_ms(),
                },
            )
            .unwrap();
        let (st, runs) =
            req_json(&app, Method::GET, &format!("/routines/{rt_id}/runs"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(runs["runs"].as_array().unwrap().len(), 1);

        let (st, edited) = req_json(
            &app,
            Method::PATCH,
            &format!("/routines/{rt_id}"),
            Some(json!({ "name": "Build time", "cron_5": "0 9 * * 1-5", "timezone": "UTC" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(edited["row"]["name"], "Build time");
        assert_eq!(edited["row"]["what"], "Check CI build time");
        assert_eq!(edited["row"]["starts"], "0 9 * * 1-5 (UTC)");
        let (st, edited) = req_json(
            &app,
            Method::PATCH,
            &format!("/routines/{goal_id}"),
            Some(json!({ "success_criteria": null })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(edited["row"]["until"], Value::Null);
        let (st, _) = req_json(
            &app,
            Method::PATCH,
            &format!("/routines/{rt_id}"),
            Some(json!({ "cron_5": "*/5 * * * *" })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/routines/{rt_id}/pause"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/routines/{rt_id}/resume"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/goals/{goal_id}/progress"),
            Some(json!({ "note": "Down to 3m" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/goals/{goal_id}/triggers"),
            Some(json!({ "source": "github", "event": "workflow_run.completed" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let (st, comp) = req_json(
            &app,
            Method::POST,
            &format!("/goals/{goal_id}/complete"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(comp["disabled_routines"], json!([rt_id]));

        // Check-ins & Chief of Staff.
        let (st, _) = req_json(
            &app,
            Method::POST,
            "/check-ins",
            Some(json!({
                "bot_id": "ops",
                "subject": "CI queue",
                "instruction": "Watch for stuck runners",
                "cadence": "every_4_hours"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let ci_item = state
            .routines
            .record_check_in_item("ops", None, "local", "Runner stuck", "Runner 3 idle")
            .unwrap();
        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/check-in-items/{}/feedback", ci_item.id),
            Some(json!({ "feedback": "useful" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, note) = req_json(&app, Method::GET, "/bots/ops/check-in-note", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(note["content"].as_str().unwrap().contains("Runner stuck"));

        let (st, _) = req_json(
            &app,
            Method::POST,
            "/chief-of-staff/set-up",
            Some(json!({
                "cadence": "every_4_hours",
                "coverage": { "ops": "report_to_chief" }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, sweep) = req_json(&app, Method::POST, "/chief-of-staff/sweep", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(sweep["swept_bot_ids"], json!(["ops"]));
        let (st, off) = req_json(
            &app,
            Method::POST,
            "/chief-of-staff/set-up",
            Some(json!({
                "cadence": "every_4_hours",
                "coverage": { "ops": "report_to_chief" },
                "enabled": false
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(off["chief_of_staff"]["enabled"], false);
        assert_eq!(off["chief_of_staff"]["coverage"]["ops"], "report_to_chief");

        // Memories, Sources, Cross-Assistant Import.
        let (st, prompt) = req_json(&app, Method::GET, "/memory-imports/prompt", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(prompt["prompt"].is_string());

        let (st, imp) = req_json(
            &app,
            Method::POST,
            "/memory-imports",
            Some(json!({ "raw_text": "- Uses Rust 2024\n- Prefers concise PR reviews" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(imp["inserted"].as_array().unwrap().len(), 2);

        let (st, src) = req_json(
            &app,
            Method::POST,
            "/memory-sources",
            Some(json!({
                "bot_id": "ops",
                "app_id": "github",
                "record_kind": "assigned_issues",
                "label": "My GitHub issues"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let src_id = src["source"]["id"].as_str().unwrap().to_string();
        let (st, _) = req_json(
            &app,
            Method::DELETE,
            &format!("/memory-sources/{src_id}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Approvals, Boundaries, What-If, Formula-Safe CSV Export (including truncation check!).
        let (st, tr) = req_json(
            &app,
            Method::POST,
            "/boundaries/translate",
            Some(json!({ "english": "Forbid shell commands during unattended routines" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let rule = tr["rule"].clone();
        let (st, _) = req_json(&app, Method::PUT, "/boundaries", Some(json!([rule]))).await;
        assert_eq!(st, StatusCode::OK);

        let (st, wi) = req_json(
            &app,
            Method::POST,
            "/what-if/check",
            Some(json!({
                "session_id": "s1",
                "bot_id": "ops",
                "actor_id": "local",
                "action": "run_command",
                "tool_name": "bash",
                "command_or_target": "echo hi",
                "initiator_kind": "routine"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(wi["final_verdict"]["verdict"], "deny");

        // Record a formula-injection audit event and verify RFC 4180 CSV escaping.
        state
            .policy
            .record_audit(&AuditEvent {
                id: "aud-formula".to_string(),
                timestamp_ms: now_ms(),
                outcome: "refused".to_string(),
                dry_run: false,
                actor_id: "local".to_string(),
                bot_id: Some("ops".to_string()),
                session_id: None,
                run_id: None,
                initiator_kind: InitiatorKind::Routine,
                initiator_id: None,
                credential_kind: CredentialKind::Session,
                surface: "governance".to_string(),
                action: "run_command".to_string(),
                target_summary: "=CMD|' /C calc'!A0".to_string(),
                matched_rule_id: None,
            })
            .unwrap();

        let (st, expl) =
            req_json(&app, Method::GET, "/what-if/explanations/aud-formula", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(
            expl["explanation"]
                .as_str()
                .unwrap()
                .contains("run_command")
        );

        let csv_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/audit-events/export")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(csv_resp.status(), StatusCode::OK);
        assert!(
            csv_resp
                .headers()
                .get("openremote-export-truncated")
                .is_none()
        );
        let csv_bytes = to_bytes(csv_resp.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let csv_text = String::from_utf8(csv_bytes.to_vec()).unwrap();
        assert!(csv_text.contains("'=CMD|"));

        // Verify OpenRemote-Export-Truncated header when > MAX_CSV_EXPORT_ROWS exist.
        {
            use std::io::Write as _;
            let audit_file = tmp.path().join("audit-events.jsonl");
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&audit_file)
                .unwrap();
            let ev = AuditEvent {
                id: "aud-bulk".to_string(),
                timestamp_ms: now_ms(),
                outcome: "allowed".to_string(),
                dry_run: false,
                actor_id: "local".to_string(),
                bot_id: Some("ops".to_string()),
                session_id: None,
                run_id: None,
                initiator_kind: InitiatorKind::Person,
                initiator_id: None,
                credential_kind: CredentialKind::Session,
                surface: "app".to_string(),
                action: "read".to_string(),
                target_summary: "ok".to_string(),
                matched_rule_id: None,
            };
            let line = format!("{}\n", serde_json::to_string(&ev).unwrap());
            for _ in 0..(MAX_CSV_EXPORT_ROWS + 2) {
                f.write_all(line.as_bytes()).unwrap();
            }
        }
        let trunc_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/audit-events/export")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            trunc_resp
                .headers()
                .get("openremote-export-truncated")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );

        // Artifacts CRUD + OOXML real ZIP (.xlsx) export with formula preservation!
        let (st, art) = req_json(
            &app,
            Method::POST,
            "/artifacts",
            Some(json!({
                "kind": "sheet",
                "title": "Q4 Budget",
                "bot_id": "ops",
                "content": {
                    "sheets": [{
                        "name": "Summary",
                        "columns": ["Item", "Cost"],
                        "rows": [
                            ["Servers", 1200],
                            ["Storage", 300],
                            ["Total", "=SUM(B2:B3)"]
                        ]
                    }]
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let art_id = art["artifact"]["meta"]["id"].as_str().unwrap().to_string();

        let (st, _) = req_json(
            &app,
            Method::POST,
            &format!("/artifacts/{art_id}/comment-threads"),
            Some(json!({ "anchor": "cell:B4", "body": "Verify total" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        let (st, _) = req_json(
            &app,
            Method::PUT,
            &format!("/artifacts/{art_id}/sharing"),
            Some(json!({ "visibility": "org" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let xlsx_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(format!("/artifacts/{art_id}/export?format=xlsx"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(xlsx_resp.status(), StatusCode::OK);
        assert_eq!(
            xlsx_resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
        );
        let xlsx_bytes = to_bytes(xlsx_resp.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        assert!(xlsx_bytes.starts_with(b"PK\x03\x04"));
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(xlsx_bytes)).unwrap();
        let mut ws_xml = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut ws_xml)
            .unwrap();
        assert!(ws_xml.contains("<f>SUM(B2:B3)</f>"));

        // Teach-a-Bot Recordings (SENSITIVE_FIELD redaction) + Automatic Learning runs & approval.
        let (st, rec) = req_json(
            &app,
            Method::POST,
            "/recordings",
            Some(json!({
                "bot_id": "ops",
                "title": "Portal login for alice@example.com",
                "steps": [
                    {
                        "seq": 1,
                        "timestamp_ms": 1000,
                        "url": "https://portal.example.com",
                        "action": "type",
                        "target_role": "textbox",
                        "target_name": "Shipping address",
                        "typed_value": "123 Main St"
                    },
                    {
                        "seq": 2,
                        "timestamp_ms": 2000,
                        "url": "https://portal.example.com",
                        "action": "type",
                        "target_role": "textbox",
                        "target_name": "Account Password",
                        "input_type": "password",
                        "typed_value": "super-secret-pass!"
                    }
                ]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(!rec.to_string().contains("super-secret-pass!"));
        assert!(!rec.to_string().contains("alice@example.com"));
        assert_eq!(rec["recording"]["steps"][0]["sensitive"], false);
        assert_eq!(rec["recording"]["steps"][1]["sensitive"], true);
        assert_eq!(
            rec["recording"]["steps"][1]["target_name"],
            "[sensitive field]"
        );

        let (st, _) = req_json(
            &app,
            Method::PATCH,
            "/learning/settings",
            Some(json!({ "enabled": true })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, run_learn) = req_json(&app, Method::POST, "/learning/runs", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(run_learn["proposals"].as_array().unwrap().len(), 1);
        let prop_id = run_learn["proposals"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (st, approved) = req_json(
            &app,
            Method::POST,
            &format!("/learning/proposals/{prop_id}/approve"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(approved["proposal"]["status"], "approved");
    }
}
