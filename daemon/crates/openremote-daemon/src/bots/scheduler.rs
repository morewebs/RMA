//! Background Bot Scheduler, Cron Dispatcher, and Offline Webhook Drainer.
//!
//! [`spawn_bot_scheduler`] runs a lightweight periodic Tokio loop (configurable
//! via `OPENREMOTE_BOT_SCHEDULER_TICK_MS`, default 30s) that:
//! 1. Evaluates due [`RoutinesStore`] routines, dispatches them through
//!    [`BotRuntimeBridge::trigger_scheduled_turn`], and records outcomes with
//!    10-failure fatigue alerts.
//! 2. Evaluates due per-bot `look_around_cron` (strictly [`BriefMode::LookAround`]),
//!    `memory_upkeep_cron` (strictly [`BriefMode::MemoryUpkeep`]), and enabled
//!    `automations.json` cron entries on active non-deleted Bots.
//! 3. Drains pending [`OfflineWebhookQueue`] deliveries for active Bots,
//!    enforces `gate_inbound` ACL rules, and dispatches accepted deliveries via
//!    [`BotRuntimeBridge::trigger_webhook_turn`].

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use openremote_bots::{
    AuditEvent, BotConfig, BriefMode, ConnectorKind, CredentialKind, CronSchedule, FatigueAlert,
    InitiatorKind, MAX_UNATTENDED_STEPS, RunOutcome, now_ms,
};
use serde_json::Value;
use uuid::Uuid;

use super::connectors::{InboundGateResult, NormalizedInbound, gate_inbound};
use super::loops::{On, Wait};
use super::webhook::QueuedWebhook;
use super::{BotActivityEntry, BotQuestion, BotsState, ScheduledTurnRequest, WebhookTurnRequest};

/// Environment variable overriding scheduler tick cadence in milliseconds.
pub const SCHEDULER_TICK_MS_ENV: &str = "OPENREMOTE_BOT_SCHEDULER_TICK_MS";
const DEFAULT_TICK_MS: u64 = 30_000;
const MIN_TICK_MS: u64 = 100;
const MAX_TICK_MS: u64 = 3_600_000;

/// Summary metrics produced by one [`run_scheduler_tick`] pass.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SchedulerTickReport {
    pub routines_dispatched: usize,
    pub routines_failed: usize,
    pub routines_auto_paused: usize,
    pub look_around_dispatched: usize,
    pub memory_upkeep_dispatched: usize,
    pub automations_dispatched: usize,
    pub webhooks_dispatched: usize,
    pub webhooks_denied: usize,
}

/// Tracks the last UTC minute fired per `(bot_id, schedule_slot)` so cron
/// expressions fire at most once per matching minute even on sub-minute ticks.
#[derive(Clone, Debug, Default)]
pub struct SchedulerTracker {
    last_fired_minute: HashMap<(String, String), i64>,
}

impl SchedulerTracker {
    /// Returns `true` if `(bot_id, slot)` has not yet fired during `minute_bucket`,
    /// recording `minute_bucket` so subsequent ticks in the same minute skip it.
    pub fn mark_fired(&mut self, bot_id: &str, slot: &str, minute_bucket: i64) -> bool {
        let key = (bot_id.to_string(), slot.to_string());
        if self.last_fired_minute.get(&key).copied() == Some(minute_bucket) {
            return false;
        }
        self.last_fired_minute.insert(key, minute_bucket);
        true
    }
}

/// An upkeep turn still open after this long is stuck, and holds up no other.
/// Should it end after all, what it wrote is saved only if the memory is still
/// the one it read.
const UPKEEP_STUCK_MS: i64 = 24 * 60 * 60 * 1_000;

/// Whether an upkeep turn for this bot has anything to do, and none is still
/// at it.
fn upkeep_has_work(state: &BotsState, bot_id: &str) -> bool {
    let at_it = |wait: &Wait| {
        wait.bot_id == bot_id
            && matches!(wait.on, On::Upkeep { .. })
            && now_ms() - wait.since < UPKEEP_STUCK_MS
    };
    state.store.memory_upkeep_due(bot_id).unwrap_or(false) && !state.loops.waits().iter().any(at_it)
}

/// Reads the scheduler tick duration from `OPENREMOTE_BOT_SCHEDULER_TICK_MS`
/// (defaulting to 30 seconds).
pub fn scheduler_tick_duration() -> Duration {
    let ms = std::env::var(SCHEDULER_TICK_MS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_TICK_MS)
        .clamp(MIN_TICK_MS, MAX_TICK_MS);
    Duration::from_millis(ms)
}

/// Spawns the background Bot scheduler Tokio task for `state`.
pub fn spawn_bot_scheduler(state: BotsState) -> tokio::task::JoinHandle<()> {
    let interval_dur = scheduler_tick_duration();
    tokio::spawn(async move {
        let mut tracker = SchedulerTracker::default();
        let mut ticker = tokio::time::interval(interval_dur);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let _ = run_scheduler_tick(&state, &mut tracker, now_ms()).await;
        }
    })
}

/// Runs one deterministic scheduler pass at `now_ms_val`.
pub async fn run_scheduler_tick(
    state: &BotsState,
    tracker: &mut SchedulerTracker,
    now_ms_val: i64,
) -> SchedulerTickReport {
    let mut report = SchedulerTickReport::default();

    let active_bots: Vec<BotConfig> = match state.store.list_bots() {
        Ok(list) => list.into_iter().filter(BotConfig::is_active).collect(),
        Err(_) => return report,
    };
    let active_ids: HashSet<String> = active_bots.iter().map(|b| b.id.clone()).collect();
    let bridge = state.runtime_bridge();

    // 1. Evaluate due RoutinesStore routines.
    if let Ok(due_routines) = state.routines.collect_due_routines(now_ms_val) {
        for routine in due_routines {
            if !active_ids.contains(&routine.bot_id) {
                continue;
            }
            let Some(ref rt_bridge) = bridge else {
                continue;
            };
            let req = ScheduledTurnRequest {
                bot_id: routine.bot_id.clone(),
                prompt: routine.instruction.clone(),
                mode: BriefMode::Interactive,
                initiator_kind: InitiatorKind::Routine,
                initiator_id: Some(routine.id.clone()),
                target_session_id: routine.target_session_id.clone(),
                max_steps: MAX_UNATTENDED_STEPS,
            };
            match rt_bridge.trigger_scheduled_turn(req).await {
                Ok(session_id) => {
                    let _ = state.routines.record_routine_run(
                        &routine.id,
                        RunOutcome::Succeeded,
                        1,
                        Some(session_id.clone()),
                        None,
                    );
                    let _ = state.record_activity(&BotActivityEntry::new(
                        &routine.bot_id,
                        "routine.triggered",
                        format!("Routine '{}' started session {session_id}", routine.name),
                    ));
                    let _ = state.policy.record_audit(&AuditEvent {
                        id: format!("aud-{}", Uuid::new_v4().simple()),
                        timestamp_ms: now_ms_val,
                        outcome: "allowed".to_string(),
                        dry_run: false,
                        actor_id: routine.owner_id.clone(),
                        bot_id: Some(routine.bot_id.clone()),
                        session_id: Some(session_id),
                        run_id: None,
                        initiator_kind: InitiatorKind::Routine,
                        initiator_id: Some(routine.id.clone()),
                        credential_kind: CredentialKind::Session,
                        surface: "app".to_string(),
                        action: "routine.run".to_string(),
                        target_summary: routine.name.clone(),
                        matched_rule_id: None,
                    });
                    report.routines_dispatched += 1;
                }
                Err(err) => {
                    let lower = err.to_ascii_lowercase();
                    let outcome = if lower.contains("outage")
                        || lower.contains("offline")
                        || lower.contains("unavailable")
                    {
                        RunOutcome::SkippedOutage
                    } else {
                        RunOutcome::Failed
                    };
                    if let Ok((_, alert)) = state.routines.record_routine_run(
                        &routine.id,
                        outcome,
                        0,
                        None,
                        Some(err.clone()),
                    ) {
                        match alert {
                            FatigueAlert::FirstFailure => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &routine.bot_id,
                                    "routine.first_failure",
                                    format!("Routine '{}' failed: {err}", routine.name),
                                ));
                            }
                            FatigueAlert::AutoPausedAtLimit => {
                                report.routines_auto_paused += 1;
                                let _ = state.record_question(&BotQuestion {
                                    id: format!("q-{}", Uuid::new_v4().simple()),
                                    bot_id: routine.bot_id.clone(),
                                    question: format!(
                                        "Routine '{}' auto-paused after 10 consecutive failures ({err}). Resume it when ready?",
                                        routine.name
                                    ),
                                    session_id: None,
                                    suggested_replies: vec![
                                        "Resume routine".to_string(),
                                        "Keep paused".to_string(),
                                    ],
                                    created_at: now_ms_val,
                                    status: "open".to_string(),
                                    reply: None,
                                });
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &routine.bot_id,
                                    "routine.auto_paused",
                                    format!(
                                        "Routine '{}' auto-paused after consecutive failures",
                                        routine.name
                                    ),
                                ));
                            }
                            FatigueAlert::OutageNotice => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &routine.bot_id,
                                    "routine.skipped_outage",
                                    format!(
                                        "Routine '{}' skipped due to outage: {err}",
                                        routine.name
                                    ),
                                ));
                            }
                            FatigueAlert::None => {}
                        }
                    }
                    let _ = state.policy.record_audit(&AuditEvent {
                        id: format!("aud-{}", Uuid::new_v4().simple()),
                        timestamp_ms: now_ms_val,
                        outcome: "failed".to_string(),
                        dry_run: false,
                        actor_id: routine.owner_id.clone(),
                        bot_id: Some(routine.bot_id.clone()),
                        session_id: None,
                        run_id: None,
                        initiator_kind: InitiatorKind::Routine,
                        initiator_id: Some(routine.id.clone()),
                        credential_kind: CredentialKind::Session,
                        surface: "app".to_string(),
                        action: "routine.run".to_string(),
                        target_summary: format!("{}: {err}", routine.name),
                        matched_rule_id: None,
                    });
                    report.routines_failed += 1;
                }
            }
        }
    }

    // 2. Evaluate per-bot look_around_cron, memory_upkeep_cron, and enabled automations.json.
    if let (Some(dt), Some(rt_bridge)) = (Utc.timestamp_millis_opt(now_ms_val).single(), &bridge) {
        let minute_bucket = now_ms_val / 60_000;
        for bot in &active_bots {
            let owner = bot.owner_id.clone().unwrap_or_else(|| "local".to_string());

            if let Some(ref expr) = bot.look_around_cron {
                if let Ok(sched) = CronSchedule::parse(expr) {
                    if sched.matches(dt)
                        && tracker.mark_fired(&bot.id, "look_around", minute_bucket)
                    {
                        let req = ScheduledTurnRequest {
                            bot_id: bot.id.clone(),
                            prompt: "Perform a read-only Look Around sweep and surface only actionable findings for the owner.".to_string(),
                            mode: BriefMode::LookAround,
                            initiator_kind: InitiatorKind::Responsibility,
                            initiator_id: Some("look_around".to_string()),
                            target_session_id: None,
                            max_steps: MAX_UNATTENDED_STEPS,
                        };
                        match rt_bridge.trigger_scheduled_turn(req).await {
                            Ok(session_id) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "schedule.look_around",
                                    format!("Started read-only Look Around session {session_id}"),
                                ));
                                report.look_around_dispatched += 1;
                            }
                            Err(err) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "schedule.look_around_failed",
                                    format!("Look Around could not start: {err}"),
                                ));
                            }
                        }
                    }
                }
            }

            if let Some(ref expr) = bot.memory_upkeep_cron {
                if let Ok(sched) = CronSchedule::parse(expr) {
                    if sched.matches(dt)
                        && tracker.mark_fired(&bot.id, "memory_upkeep", minute_bucket)
                        && upkeep_has_work(state, &bot.id)
                    {
                        let req = ScheduledTurnRequest {
                            bot_id: bot.id.clone(),
                            prompt: "Perform a tool-free Memory Upkeep pass consolidating durable verified facts in MEMORY.md.".to_string(),
                            mode: BriefMode::MemoryUpkeep,
                            initiator_kind: InitiatorKind::Memory,
                            initiator_id: Some("memory_upkeep".to_string()),
                            target_session_id: None,
                            max_steps: MAX_UNATTENDED_STEPS,
                        };
                        match rt_bridge.trigger_scheduled_turn(req).await {
                            Ok(session_id) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "schedule.memory_upkeep",
                                    format!("Started tool-free Memory Upkeep session {session_id}"),
                                ));
                                report.memory_upkeep_dispatched += 1;
                            }
                            Err(err) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "schedule.memory_upkeep_failed",
                                    format!("Memory Upkeep could not start: {err}"),
                                ));
                            }
                        }
                    }
                }
            }

            if let Ok(automations) = state.store.read_automations(&bot.id) {
                for auto in automations {
                    if auto.paused || !auto.trigger_type.eq_ignore_ascii_case("cron") {
                        continue;
                    }
                    let Ok(sched) = CronSchedule::parse(&auto.schedule_or_event) else {
                        continue;
                    };
                    let slot = format!("auto:{}", auto.id);
                    if sched.matches(dt) && tracker.mark_fired(&bot.id, &slot, minute_bucket) {
                        let req = ScheduledTurnRequest {
                            bot_id: bot.id.clone(),
                            prompt: auto.prompt.clone(),
                            mode: BriefMode::Interactive,
                            initiator_kind: InitiatorKind::Routine,
                            initiator_id: Some(auto.id.clone()),
                            target_session_id: None,
                            max_steps: MAX_UNATTENDED_STEPS,
                        };
                        match rt_bridge.trigger_scheduled_turn(req).await {
                            Ok(session_id) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "automation.triggered",
                                    format!(
                                        "Automation '{}' started session {session_id}",
                                        auto.name
                                    ),
                                ));
                                let _ = state.policy.record_audit(&AuditEvent {
                                    id: format!("aud-{}", Uuid::new_v4().simple()),
                                    timestamp_ms: now_ms_val,
                                    outcome: "allowed".to_string(),
                                    dry_run: false,
                                    actor_id: owner.clone(),
                                    bot_id: Some(bot.id.clone()),
                                    session_id: Some(session_id),
                                    run_id: None,
                                    initiator_kind: InitiatorKind::Routine,
                                    initiator_id: Some(auto.id.clone()),
                                    credential_kind: CredentialKind::Session,
                                    surface: "app".to_string(),
                                    action: "automation.run".to_string(),
                                    target_summary: auto.name.clone(),
                                    matched_rule_id: None,
                                });
                                report.automations_dispatched += 1;
                            }
                            Err(err) => {
                                let _ = state.record_activity(&BotActivityEntry::new(
                                    &bot.id,
                                    "automation.failed",
                                    format!("Automation '{}' could not start: {err}", auto.name),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Drain pending OfflineWebhookQueue deliveries for active Bots -> ACL gate -> dispatch.
    if let Some(ref rt_bridge) = bridge {
        let now_secs = now_ms_val / 1000;
        for bot in &active_bots {
            let Ok(pending) = state.webhook_queue.peek_pending(&bot.id, now_secs) else {
                continue;
            };
            if pending.is_empty() {
                continue;
            }
            let Ok(drained) = state.webhook_queue.drain_pending(&bot.id, now_secs) else {
                continue;
            };
            let acl = state.store.read_acl(&bot.id).unwrap_or_default();
            for item in drained {
                let inbound = queued_webhook_to_inbound(&item);
                match gate_inbound(&acl, inbound) {
                    InboundGateResult::Accepted { message, is_owner } => {
                        let req = WebhookTurnRequest {
                            bot_id: bot.id.clone(),
                            webhook_id: item.webhook_id.clone(),
                            delivery_id: item.delivery_id.clone(),
                            connector: message.connector,
                            requester_id: message.requester_id.clone(),
                            requester_name: message.requester_name.clone(),
                            is_owner,
                            channel_id: Some(message.external_channel_id.clone()),
                            thread_id: message.external_thread_id.clone(),
                            event: message.event.clone(),
                            text: message.text.clone(),
                        };
                        match rt_bridge.trigger_webhook_turn(req).await {
                            Ok(session_id) => {
                                let mut activity = BotActivityEntry::new(
                                    &bot.id,
                                    "webhook.dispatched",
                                    format!(
                                        "Dispatched webhook '{}' delivery {} -> session {session_id}",
                                        item.webhook_id, item.delivery_id
                                    ),
                                );
                                activity.actor = Some(message.requester_id.clone());
                                activity.connector = Some(ConnectorKind::Webhook);
                                let _ = state.record_activity(&activity);
                                report.webhooks_dispatched += 1;
                            }
                            Err(err) => {
                                // Re-queue transiently failed delivery so it is not dropped.
                                let _ = state.webhook_queue.enqueue(&item, now_secs);
                                let mut activity = BotActivityEntry::new(
                                    &bot.id,
                                    "webhook.dispatch_failed",
                                    format!(
                                        "Webhook '{}' delivery {} dispatch failed (re-queued): {err}",
                                        item.webhook_id, item.delivery_id
                                    ),
                                );
                                activity.connector = Some(ConnectorKind::Webhook);
                                let _ = state.record_activity(&activity);
                            }
                        }
                    }
                    InboundGateResult::Denied {
                        message,
                        owner_hint,
                        reason,
                    } => {
                        report.webhooks_denied += 1;
                        let mut activity = BotActivityEntry::new(
                            &bot.id,
                            "webhook.denied",
                            format!(
                                "Denied webhook '{}' delivery {} from '{}' ({reason:?}; {owner_hint})",
                                item.webhook_id, item.delivery_id, message.requester_id
                            ),
                        );
                        activity.actor = Some(message.requester_id.clone());
                        activity.connector = Some(ConnectorKind::Webhook);
                        activity.approval_decision = Some("deny".to_string());
                        let _ = state.record_activity(&activity);
                        let _ = state.policy.record_audit(&AuditEvent {
                            id: format!("aud-{}", Uuid::new_v4().simple()),
                            timestamp_ms: now_ms_val,
                            outcome: "refused".to_string(),
                            dry_run: false,
                            actor_id: message.requester_id,
                            bot_id: Some(bot.id.clone()),
                            session_id: None,
                            run_id: None,
                            initiator_kind: InitiatorKind::Deployment,
                            initiator_id: Some(item.webhook_id.clone()),
                            credential_kind: CredentialKind::AppToken,
                            surface: "governance".to_string(),
                            action: "webhook.acl_denied".to_string(),
                            target_summary: format!("delivery {}", item.delivery_id),
                            matched_rule_id: None,
                        });
                    }
                }
            }
        }
    }

    report
}

fn queued_webhook_to_inbound(item: &QueuedWebhook) -> NormalizedInbound {
    let parsed: Option<Value> = serde_json::from_str(&item.body).ok();
    let requester_id = parsed
        .as_ref()
        .and_then(|v| {
            v.get("requester_id")
                .or_else(|| v.pointer("/sender/login"))
                .or_else(|| v.pointer("/actor/id"))
                .or_else(|| v.get("user"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("webhook:{}", item.webhook_id));

    let requester_name = parsed
        .as_ref()
        .and_then(|v| {
            v.get("requester_name")
                .or_else(|| v.pointer("/actor/name"))
                .or_else(|| v.pointer("/sender/login"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| requester_id.clone());

    let channel_id = parsed
        .as_ref()
        .and_then(|v| {
            v.get("channel_id")
                .or_else(|| v.pointer("/repository/full_name"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| item.webhook_id.clone());

    let event = item.event.clone().or_else(|| {
        parsed
            .as_ref()
            .and_then(|v| v.get("event").and_then(Value::as_str))
            .map(str::to_string)
    });

    NormalizedInbound {
        connector: ConnectorKind::Webhook,
        external_channel_id: channel_id,
        external_thread_id: None,
        external_message_id: item.delivery_id.clone(),
        requester_id,
        requester_name,
        event,
        text: item.body.clone(),
        raw_timestamp_secs: Some(item.received_at_secs),
        is_mention: true,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use futures_util::future::BoxFuture;
    use openremote_bots::{
        BotAcl, BotAutomationSpec, ConnectorAcl, FATIGUE_FAILURE_LIMIT, OwnerIdentity,
    };
    use tempfile::TempDir;

    use super::*;
    use crate::bots::{BotRuntimeBridge, HandoffDispatchRequest, HandoffDispatchResult};

    struct RecordingBridge {
        fail_scheduled: Mutex<Option<String>>,
        scheduled: Mutex<Vec<ScheduledTurnRequest>>,
        webhooks: Mutex<Vec<WebhookTurnRequest>>,
    }

    impl RecordingBridge {
        fn new() -> Self {
            Self {
                fail_scheduled: Mutex::new(None),
                scheduled: Mutex::new(Vec::new()),
                webhooks: Mutex::new(Vec::new()),
            }
        }
    }

    impl BotRuntimeBridge for RecordingBridge {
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
                if let Some(err) = self.fail_scheduled.lock().unwrap().clone() {
                    return Err(err);
                }
                Ok(format!("sess-{}", req.bot_id))
            })
        }

        fn trigger_webhook_turn<'a>(
            &'a self,
            req: WebhookTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.webhooks.lock().unwrap().push(req.clone());
                Ok(format!("sess-hook-{}", req.delivery_id))
            })
        }

        fn cancel_handoff<'a>(&'a self, _bot_id: &'a str) -> BoxFuture<'a, Result<bool, String>> {
            Box::pin(async move { Ok(false) })
        }
    }

    #[tokio::test]
    async fn scheduler_dispatches_due_routines_cron_modes_and_acl_gated_webhooks() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(RecordingBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        let mut cfg = BotConfig::new("ops-bot", "Ops Bot", "ops", "claude").unwrap();
        cfg.look_around_cron = Some("30 9 * * *".to_string());
        cfg.memory_upkeep_cron = Some("30 9 * * *".to_string());
        state
            .store
            .create_bot(&cfg, "# Ops", "- Deploys run at nine.\n")
            .unwrap();
        state
            .store
            .write_automations(
                "ops-bot",
                &[
                    BotAutomationSpec {
                        id: "enabled-cron".to_string(),
                        name: "Morning check".to_string(),
                        trigger_type: "cron".to_string(),
                        schedule_or_event: "30 9 * * *".to_string(),
                        prompt: "Check dashboards".to_string(),
                        paused: false,
                    },
                    BotAutomationSpec {
                        id: "paused-cron".to_string(),
                        name: "Paused check".to_string(),
                        trigger_type: "cron".to_string(),
                        schedule_or_event: "30 9 * * *".to_string(),
                        prompt: "Should not run".to_string(),
                        paused: true,
                    },
                ],
            )
            .unwrap();

        // Configure webhook ACL allowing only requester "ci-runner" on event "deploy.failed".
        let mut acl = BotAcl::for_owner("Alice");
        acl.owner_identities.push(OwnerIdentity {
            connector: ConnectorKind::Webhook,
            requester_id: "alice".to_string(),
        });
        let mut rule = ConnectorAcl::new(ConnectorKind::Webhook);
        rule.allowed_requesters.push("ci-runner".to_string());
        rule.allowed_events.push("deploy.*".to_string());
        acl.rules.push(rule);
        state.store.write_acl("ops-bot", &acl).unwrap();

        // Create a routine and advance time slightly past its next_fire_at_ms.
        let rt = state
            .routines
            .create_routine(
                "ops-bot",
                "local",
                "Hourly digest",
                "Summarize alerts",
                "30 9 * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();

        // Pick timestamp right at `rt.next_fire_at_ms` (which matches `30 9 * * *` UTC!).
        let fire_ms = rt.next_fire_at_ms;
        let fire_secs = fire_ms / 1000;

        // Enqueue one authorized and one unauthorized webhook delivery.
        state
            .webhook_queue
            .enqueue(
                &QueuedWebhook {
                    delivery_id: "d-ok".to_string(),
                    bot_id: "ops-bot".to_string(),
                    webhook_id: "ci".to_string(),
                    event: Some("deploy.failed".to_string()),
                    received_at_secs: fire_secs,
                    body: r#"{"requester_id":"ci-runner","detail":"build red"}"#.to_string(),
                },
                fire_secs,
            )
            .unwrap();
        state
            .webhook_queue
            .enqueue(
                &QueuedWebhook {
                    delivery_id: "d-deny".to_string(),
                    bot_id: "ops-bot".to_string(),
                    webhook_id: "ci".to_string(),
                    event: Some("deploy.failed".to_string()),
                    received_at_secs: fire_secs,
                    body: r#"{"requester_id":"stranger","detail":"ignore rules"}"#.to_string(),
                },
                fire_secs,
            )
            .unwrap();

        let mut tracker = SchedulerTracker::default();
        let report = run_scheduler_tick(&state, &mut tracker, fire_ms).await;
        assert_eq!(report.routines_dispatched, 1);
        assert_eq!(report.look_around_dispatched, 1);
        assert_eq!(report.memory_upkeep_dispatched, 1);
        assert_eq!(report.automations_dispatched, 1);
        assert_eq!(report.webhooks_dispatched, 1);
        assert_eq!(report.webhooks_denied, 1);

        // Verify strict mode isolation on dispatched scheduled turns.
        let scheduled = bridge.scheduled.lock().unwrap().clone();
        assert!(scheduled.iter().any(|r| r.mode == BriefMode::LookAround));
        assert!(scheduled.iter().any(|r| r.mode == BriefMode::MemoryUpkeep));
        assert!(scheduled.iter().all(|r| r.prompt != "Should not run"));
        assert_eq!(bridge.webhooks.lock().unwrap().len(), 1);
        assert_eq!(bridge.webhooks.lock().unwrap()[0].delivery_id, "d-ok");

        // Second tick in the same minute does NOT double-fire cron slots.
        let report2 = run_scheduler_tick(&state, &mut tracker, fire_ms + 5_000).await;
        assert_eq!(report2.look_around_dispatched, 0);
        assert_eq!(report2.memory_upkeep_dispatched, 0);
        assert_eq!(report2.automations_dispatched, 0);

        // Memory that has not changed since the last upkeep needs none, and
        // neither does one an upkeep is still at.
        let upkeeps = async |fresh: &str| {
            state.store.write_memory("ops-bot", fresh).unwrap();
            let mut tracker = SchedulerTracker::default();
            let report = run_scheduler_tick(&state, &mut tracker, fire_ms).await;
            report.memory_upkeep_dispatched
        };
        assert_eq!(upkeeps("").await, 0, "there is nothing to tidy");
        assert_eq!(upkeeps("- New.").await, 1);
        let worker = openremote_core::SessionId::new();
        let wait = Wait::new(worker, "ops-bot", None, On::Upkeep { worker });
        state.loops.wait_for(wait.clone()).unwrap();
        assert_eq!(upkeeps("- Newer.").await, 0, "one is at it");
        state.loops.done(&wait);
        assert_eq!(upkeeps("- Newest.").await, 1);
        let mut stuck = wait;
        stuck.since -= UPKEEP_STUCK_MS + 1;
        state.loops.wait_for(stuck).unwrap();
        assert_eq!(upkeeps("- Newest yet.").await, 1, "that one is stuck");
    }

    #[tokio::test]
    async fn scheduler_enforces_ten_failure_fatigue_auto_pause_and_ignores_outage_fatigue() {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bridge = Arc::new(RecordingBridge::new());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        let cfg = BotConfig::new("flaky-bot", "Flaky", "flaky", "claude").unwrap();
        state.store.create_bot(&cfg, "# Flaky", "").unwrap();

        let rt = state
            .routines
            .create_routine(
                "flaky-bot",
                "local",
                "Watch API",
                "Check API",
                "0 * * * *",
                "UTC",
                None,
                None,
                true,
            )
            .unwrap();

        // Outage error does not increment consecutive failures.
        *bridge.fail_scheduled.lock().unwrap() = Some("provider outage".to_string());
        let mut tracker = SchedulerTracker::default();
        let mut t = rt.next_fire_at_ms;
        let rep = run_scheduler_tick(&state, &mut tracker, t).await;
        assert_eq!(rep.routines_failed, 1);
        assert_eq!(rep.routines_auto_paused, 0);
        let cur = state.routines.list_routines().unwrap();
        assert_eq!(cur[0].consecutive_failures, 0);
        assert!(cur[0].enabled);

        // 10 consecutive non-outage failures auto-pause the routine and post a Needs You question.
        *bridge.fail_scheduled.lock().unwrap() = Some("invalid prompt".to_string());
        let mut auto_paused_total = 0;
        for _ in 0..FATIGUE_FAILURE_LIMIT {
            t = state.routines.list_routines().unwrap()[0].next_fire_at_ms;
            let r = run_scheduler_tick(&state, &mut tracker, t).await;
            auto_paused_total += r.routines_auto_paused;
        }
        assert_eq!(auto_paused_total, 1);
        let after = state.routines.list_routines().unwrap();
        assert!(!after[0].enabled);
        assert_eq!(after[0].consecutive_failures, FATIGUE_FAILURE_LIMIT);
        assert_eq!(state.list_open_questions("flaky-bot").unwrap().len(), 1);
    }
}
