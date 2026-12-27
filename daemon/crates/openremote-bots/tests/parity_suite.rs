//! Parity verification suite for openremote-bots: lifecycle/preferences,
//! unified routines/goals/chief-of-staff, dual-tier reviewed memory, semantic
//! approvals & boundaries & CSV audit, SSRF/reliability/redactor, and 6-kind artifacts.

use std::collections::{BTreeMap, BTreeSet};

use openremote_bots::*;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn soft_delete_duplicate_preferences_groups_and_memory_reset() {
    let tmp = TempDir::new().unwrap();
    let store = BotStore::new(tmp.path());
    let prefs = PreferencesStore::in_data_dir(tmp.path());

    let mut cfg = BotConfig::new("ops-bot", "Ops Watch", "ops", "claude").unwrap();
    cfg.delegation_bot_ids = vec!["sec-bot".to_string()];
    cfg.backend = Some(BotBackend::RemoteAgUi {
        endpoint: "https://agent.example.com/agui".to_string(),
        framework: Some("langgraph".to_string()),
        auth_header_secret_ref: Some("openremote/bots/ops-agui".to_string()),
        callback_token_sha256: None,
    });
    store
        .create_bot(&cfg, "# Ops Soul\n", "- Fact 1\n")
        .unwrap();
    store
        .write_automations(
            "ops-bot",
            &[BotAutomationSpec {
                id: "daily".into(),
                name: "Daily check".into(),
                trigger_type: "cron".into(),
                schedule_or_event: "0 9 * * *".into(),
                prompt: "Check uptime".into(),
                paused: false,
            }],
        )
        .unwrap();

    // Duplicate pauses automations and starts with fresh memory.
    let dup = store
        .duplicate_bot("ops-bot", "ops-copy", Some("Ops Clone"), Some("ops-clone"))
        .unwrap();
    assert_eq!(dup.config.name, "Ops Clone");
    assert_eq!(dup.memory_md, "");
    let dup_autos = store.read_automations("ops-copy").unwrap();
    assert_eq!(dup_autos.len(), 1);
    assert!(dup_autos[0].paused);

    // Reset memory snapshots before wiping and supports 1-click undo.
    let snap = store.reset_bot_memory("ops-bot").unwrap();
    assert!(!snap.id.is_empty());
    assert_eq!(store.read_memory("ops-bot").unwrap(), "");
    let undone = store.undo_memory("ops-bot").unwrap();
    assert!(undone.restored_content.contains("Fact 1"));

    // Preferences persist per actor.
    let p = prefs
        .update(
            "local",
            "ops-bot",
            &BotPreferencePatch {
                pinned: Some(true),
                hidden: Some(false),
                paused_for_user: None,
                notify_level: Some(NotifyLevel::NeedsYouOnly),
            },
        )
        .unwrap();
    assert!(p.pinned);
    assert_eq!(p.notify_level, NotifyLevel::NeedsYouOnly);

    // Groups persist in daemon store.
    store
        .save_group(BotGroup {
            id: "release-crew".into(),
            name: "Release crew".into(),
            bot_ids: vec!["ops-bot".into(), "ops-copy".into()],
            note: "Handoffs".into(),
            created_at: 0,
        })
        .unwrap();
    assert_eq!(store.list_groups().unwrap().len(), 1);
    assert!(store.delete_group("release-crew").unwrap());
    assert!(store.list_groups().unwrap().is_empty());

    // Soft delete hides from active list while keeping tombstone readable via get_bot.
    let deleted = store.soft_delete_bot("ops-copy").unwrap();
    assert!(deleted.is_deleted());
    assert!(!deleted.is_active());
    assert_eq!(store.list_bots().unwrap().len(), 1);
    assert_eq!(store.list_bots_including_deleted().unwrap().len(), 2);
}

#[test]
fn routines_floor_cap_fatigue_offline_drain_goals_and_chief_of_staff() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());

    // 15-minute floor rejects */5.
    let fast = store.create_routine(
        "bot-a",
        "user-1",
        "Too fast",
        "ping",
        "*/5 * * * *",
        "UTC",
        None,
        None,
        true,
    );
    assert!(matches!(fast, Err(RoutineError::BelowMinInterval(_, 5))));

    // 20-enabled cap rejects the 21st; pausing one opens a slot.
    let mut created_ids = Vec::new();
    for i in 0..MAX_ENABLED_ROUTINES_PER_USER {
        let r = store
            .create_routine(
                "bot-a",
                "user-1",
                format!("Routine {i}"),
                "Run check",
                "0 * * * *",
                "UTC",
                Some("sess-1".into()),
                None,
                true,
            )
            .unwrap();
        created_ids.push(r.id);
    }
    let over_cap = store.create_routine(
        "bot-a",
        "user-1",
        "Routine 21",
        "Run check",
        "0 * * * *",
        "UTC",
        None,
        None,
        true,
    );
    assert!(matches!(over_cap, Err(RoutineError::EnabledCapReached(_))));
    store.pause_routine(&created_ids[0]).unwrap();
    let rt = store
        .create_routine(
            "bot-a",
            "user-1",
            "Routine 21",
            "Run check",
            "0 * * * *",
            "UTC",
            None,
            None,
            true,
        )
        .unwrap();

    // 10-failure fatigue alerts only on 1st and 10th; SkippedOutage does not count toward fatigue.
    for _ in 0..15 {
        let (r, alert) = store
            .record_routine_run(
                &rt.id,
                RunOutcome::SkippedOutage,
                0,
                None,
                Some("outage".into()),
            )
            .unwrap();
        assert_eq!(r.consecutive_failures, 0);
        assert!(r.enabled);
        assert_eq!(alert, FatigueAlert::OutageNotice);
    }
    let mut alerts = Vec::new();
    for step in 1..=10 {
        let (r, alert) = store
            .record_routine_run(&rt.id, RunOutcome::Failed, 2, None, Some("boom".into()))
            .unwrap();
        alerts.push(alert);
        if step < 10 {
            assert!(r.enabled);
        } else {
            assert!(!r.enabled);
        }
    }
    assert_eq!(alerts[0], FatigueAlert::FirstFailure);
    assert!(alerts[1..9].iter().all(|a| *a == FatigueAlert::None));
    assert_eq!(alerts[9], FatigueAlert::AutoPausedAtLimit);

    // Offline 30-day forward drain fires zero stale runs.
    let mut stale_rt = store.resume_routine(&rt.id).unwrap();
    let thirty_days_later = stale_rt.next_fire_at_ms + 30 * 24 * 60 * 60 * 1000;
    let should_fire = stale_rt.drain_missed_window(thirty_days_later).unwrap();
    assert!(!should_fire);
    assert!(stale_rt.next_fire_at_ms > thirty_days_later);

    // Outcome Goal completion disables linked routine automatically.
    assert!(matches!(
        store.create_goal("bot-a", "user-1", "Bad", "x", None, true, true, None),
        Err(RoutineError::ConflictingGoalMode)
    ));
    let goal = store
        .create_goal(
            "bot-a",
            "user-1",
            "Ship v1",
            "Watch CI",
            Some("Green".into()),
            true,
            false,
            None,
        )
        .unwrap();
    store.pause_routine(&created_ids[1]).unwrap();
    let linked = store
        .create_routine(
            "bot-a",
            "user-1",
            "Goal driver",
            "Check",
            "0 9 * * *",
            "UTC",
            None,
            Some(goal.id.clone()),
            true,
        )
        .unwrap();
    let (done_goal, disabled) = store.complete_goal(&goal.id).unwrap();
    assert_eq!(done_goal.status, GoalStatus::Completed);
    assert_eq!(disabled, vec![linked.id]);

    // NL RoutineBox parser.
    assert!(matches!(
        parse_routine_sentence(
            "Check status every 5 minutes",
            Some("bot-a"),
            "UTC",
            &[],
            &[]
        ),
        RoutineReadOutcome::Refused { .. }
    ));
    assert!(matches!(
        parse_routine_sentence(
            "Only tell me if https://news.ycombinator.com changes every hour",
            Some("bot-a"),
            "UTC",
            &[],
            &[]
        ),
        RoutineReadOutcome::Refused { .. }
    ));
    assert!(matches!(
        parse_routine_sentence("Summarize Linear tickets every morning at 9am", Some("bot-a"), "UTC", &["github".into()], &[]),
        RoutineReadOutcome::Refused { fix: Some(ref f), .. } if f == "connect_app"
    ));
    assert!(matches!(
        parse_routine_sentence(
            "Review open PRs every weekday at 9:30am",
            Some("bot-a"),
            "UTC",
            &["github".into()],
            &[]
        ),
        RoutineReadOutcome::Ready { .. }
    ));

    // Chief of Staff caps sweep at 8 bots round-robin and tracks Raised/HeldBack.
    let mut coverage = BTreeMap::new();
    for i in 0..11 {
        coverage.insert(format!("bot-{i:02}"), CoverageMode::ReportToChief);
    }
    coverage.insert("direct-bot".into(), CoverageMode::ReachDirectly);
    store
        .setup_chief_of_staff(CheckInCadence::Every4Hours, coverage)
        .unwrap();
    let pass1 = store.select_chief_sweep_bots().unwrap();
    let pass2 = store.select_chief_sweep_bots().unwrap();
    assert_eq!(pass1.len(), MAX_CHIEF_BOTS_PER_SWEEP);
    assert_eq!(pass2.len(), MAX_CHIEF_BOTS_PER_SWEEP);
    assert_ne!(pass1[0], pass2[0]);
    assert!(!pass1.contains(&"direct-bot".to_string()));
    store
        .record_chief_closed_item(
            "bot-01",
            "Build red",
            "Blocking release",
            ChiefItemDisposition::Raised,
        )
        .unwrap();
    let cos = store.get_chief_of_staff().unwrap();
    assert_eq!(cos.closed_items.len(), 1);
}

#[test]
fn memory_review_gate_app_revocation_hybrid_recall_projection_and_dedup_import() {
    let tmp = TempDir::new().unwrap();
    let bot_store = BotStore::new(tmp.path());
    let mem_store = MemoryStore::in_data_dir(tmp.path());

    let cfg = BotConfig::new("eng-bot", "Eng Bot", "eng", "claude").unwrap();
    bot_store
        .create_bot(&cfg, "# Soul\n", "# Initial\n")
        .unwrap();

    // Unconfirmed bot-formed memory MUST NOT enter recall.
    let pending = mem_store
        .propose_from_bot(
            "local",
            "eng-bot",
            "User prefers Rust 2024",
            true,
            Some("check the build"),
            None,
        )
        .unwrap();
    assert_eq!(pending.review_state, MemoryReviewState::PendingReview);
    assert!(
        mem_store
            .recall("local", "eng-bot", &[], "Rust", None, 10)
            .unwrap()
            .is_empty()
    );

    // Explicit user "remember that..." confirms immediately as Personal.
    let direct = mem_store
        .propose_from_bot(
            "local",
            "eng-bot",
            "My timezone is America/New_York",
            true,
            Some("Remember that my timezone is America/New_York"),
            None,
        )
        .unwrap();
    assert_eq!(direct.review_state, MemoryReviewState::Confirmed);
    assert_eq!(direct.scope, MemoryScope::Personal);

    // App-sourced bot-scoped memory disappears immediately when that App is revoked.
    let lin = mem_store
        .add_memory(
            "local",
            MemoryScope::Bot,
            Some("eng-bot".into()),
            MemorySourceKind::AppSource,
            None,
            Some("linear".into()),
            MemoryReviewState::Confirmed,
            "ENG sprint ends every Thursday",
            Some(vec![1.0, 0.0, 0.0]),
        )
        .unwrap();
    let with_linear = mem_store
        .recall(
            "local",
            "eng-bot",
            &["linear".into()],
            "sprint",
            Some(&[1.0, 0.0, 0.0]),
            5,
        )
        .unwrap();
    assert_eq!(with_linear.len(), 1);
    assert_eq!(with_linear[0].id, lin.id);

    let revoked = mem_store
        .recall("local", "eng-bot", &[], "sprint", Some(&[1.0, 0.0, 0.0]), 5)
        .unwrap();
    assert!(revoked.is_empty());

    // Projecting to MEMORY.md preserves 1-click Undo history.
    let snap = mem_store
        .project_to_memory_md(&bot_store, "local", "eng-bot", &["linear".into()])
        .unwrap();
    assert_eq!(snap.seq, 1);
    let md = bot_store.read_memory("eng-bot").unwrap();
    assert!(md.contains("America/New_York"));
    assert!(md.contains("ENG sprint ends every Thursday"));
    let undone = bot_store.undo_memory("eng-bot").unwrap();
    assert!(undone.restored_content.contains("# Initial"));

    // Cross-assistant import deduplicates exact re-pastes.
    let paste = "- Uses Windows 11 dark theme\n- My timezone is America/New_York\n";
    let preview = mem_store
        .preview_cross_assistant_import("local", paste)
        .unwrap();
    assert_eq!(preview.len(), 2);
    assert!(!preview[0].duplicate);
    assert!(preview[1].duplicate);
    let added = mem_store
        .apply_cross_assistant_import("local", &[preview[0].content.clone()], None)
        .unwrap();
    assert_eq!(added.len(), 1);
    let repeat = mem_store
        .apply_cross_assistant_import("local", &[preview[0].content.clone()], None)
        .unwrap();
    assert!(repeat.is_empty());
}

#[test]
fn policy_action_kinds_session_exemption_boundaries_what_if_and_formula_safe_csv() {
    let tmp = TempDir::new().unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());

    // Negative false-positive controls for semantic action kinds.
    assert!(
        classify_semantic_action(&ActionClassifyInput {
            tool_name: "STRIPE_POST_V1_PLANS_OVERVIEW".into(),
            ..Default::default()
        })
        .is_none()
    );
    assert!(
        classify_semantic_action(&ActionClassifyInput {
            tool_name: "GMAIL_LIST_ARCHIVED".into(),
            ..Default::default()
        })
        .is_none()
    );
    assert!(
        classify_semantic_action(&ActionClassifyInput {
            action_intent: "navigate".into(),
            url: Some("https://s3.example.com/file?X-Amz-Credential=abc".into()),
            element_role: Some("treeitem".into()),
            element_name: Some("Sent".into()),
            prose_body: Some("Please delete password and pay $500".into()),
            ..Default::default()
        })
        .is_none()
    );

    // Positive detections.
    assert_eq!(
        classify_semantic_action(&ActionClassifyInput {
            tool_name: "HUBSPOT_ARCHIVE_CONTACT".into(),
            ..Default::default()
        })
        .unwrap()
        .kind,
        SemanticActionKind::DeleteOrArchive
    );
    let pwd_cls = classify_semantic_action(&ActionClassifyInput {
        action_intent: "type".into(),
        url: Some("https://portal.example.com/security/2fa".into()),
        input_type: Some("password".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(pwd_cls.kind, SemanticActionKind::CredentialOrSecurity);
    assert!(pwd_cls.requires_human_handoff);

    // Session-created resource exemption flips permanently once shared.
    policy
        .record_session_creation("s1", "docs", "doc_1")
        .unwrap();
    let delete_ctx = PolicyEvalContext {
        session_id: "s1".into(),
        bot_id: "b1".into(),
        actor_id: "local".into(),
        action: "mcp_write".into(),
        tool_name: "DOCS_DELETE_FILE".into(),
        command_or_target: "doc_1".into(),
        app_id: Some("docs".into()),
        resource_id: Some("doc_1".into()),
        ..Default::default()
    };
    let before_share = policy.evaluate_what_if(&delete_ctx, &[]).unwrap();
    assert!(matches!(
        before_share.final_verdict,
        PolicyVerdict::Allow { .. }
    ));

    policy.mark_resource_shared("s1", "docs", "doc_1").unwrap();
    let after_share = policy.evaluate_what_if(&delete_ctx, &[]).unwrap();
    assert!(matches!(
        after_share.final_verdict,
        PolicyVerdict::Ask {
            action_kind: Some(SemanticActionKind::DeleteOrArchive),
            ..
        }
    ));

    // Cedar-style Boundaries: forbid beats permit and blocks unattended runs.
    let forbid_unattended = BoundaryRule {
        id: "no-unattended-shell".into(),
        name: "No unattended shell".into(),
        effect: BoundaryEffect::Forbid,
        action: "run_command".into(),
        bot_id: None,
        tool_pattern: None,
        host_pattern: None,
        path_pattern: None,
        initiator_not_person: Some(true),
        dry_run: false,
        enabled: true,
        cedar_text: None,
    };
    let permit_all = BoundaryRule {
        id: "permit-all".into(),
        name: "Permit all".into(),
        effect: BoundaryEffect::Permit,
        action: "*".into(),
        bot_id: None,
        tool_pattern: None,
        host_pattern: None,
        path_pattern: None,
        initiator_not_person: None,
        dry_run: false,
        enabled: true,
        cedar_text: None,
    };
    policy
        .save_boundaries(vec![permit_all, forbid_unattended])
        .unwrap();
    let routine_shell = PolicyEvalContext {
        bot_id: "b1".into(),
        action: "run_command".into(),
        tool_name: "shell".into(),
        initiator_kind: InitiatorKind::Routine,
        ..Default::default()
    };
    let res = policy.evaluate_what_if(&routine_shell, &[]).unwrap();
    assert!(matches!(res.final_verdict, PolicyVerdict::Deny { .. }));

    // Formula-safe CSV export neutralizes leading =, +, -, @ and self-audits.
    for payload in ["=CMD|' /C calc'!A0", "+1+1", "-2+3", "@SUM(A1:A2)"] {
        policy
            .record_audit(&AuditEvent {
                id: format!("aud-{payload}"),
                timestamp_ms: now_ms(),
                outcome: "allowed".into(),
                dry_run: false,
                actor_id: "local".into(),
                bot_id: Some("b1".into()),
                session_id: Some("s1".into()),
                run_id: None,
                initiator_kind: InitiatorKind::Routine,
                initiator_id: None,
                credential_kind: CredentialKind::Session,
                surface: "app".into(),
                action: "read".into(),
                target_summary: payload.into(),
                matched_rule_id: None,
            })
            .unwrap();
    }
    let (csv, truncated) = policy
        .export_audit_csv(
            &AuditQuery {
                nobody_watching: Some(true),
                ..Default::default()
            },
            "local",
        )
        .unwrap();
    assert!(truncated.is_none());
    assert!(csv.contains("'=CMD|"));
    assert!(csv.contains("'+1+1"));
    assert!(csv.contains("'-2+3"));
    assert!(csv.contains("'@SUM(A1:A2)"));
    let all_after = policy.query_audit(&AuditQuery::default()).unwrap();
    assert!(all_after.iter().any(|e| e.action == "audit.exported"));

    // Signed RunAssertion verifies cleanly and rejects tampering/expiry.
    let assertion = RunAssertion {
        run_id: "r1".into(),
        session_id: "s1".into(),
        bot_id: "b1".into(),
        actor_id: "local".into(),
        initiator_kind: InitiatorKind::Routine,
        initiator_id: Some("rt-1".into()),
        credential_kind: CredentialKind::Session,
        credential_id: None,
        handoff_depth: 1,
        issued_at_ms: 1000,
        expires_at_ms: 5000,
    };
    let sig = assertion.sign(b"daemon-hmac-key");
    assert!(assertion.verify(b"daemon-hmac-key", &sig, 2000));
    assert!(!assertion.verify(b"daemon-hmac-key", &sig, 6000));
    assert!(!assertion.verify(b"wrong-key", &sig, 2000));
}

#[test]
fn ssrf_guard_reliability_loops_sensitive_field_redactor_and_tool_virtualization() {
    // SSRF guard blocks metadata & private IPs unless explicitly pinned (zero wildcards).
    assert!(validate_remote_target_url("http://169.254.169.254/latest/meta-data", &[]).is_err());
    assert!(validate_remote_target_url("http://[fd00:ec2::254]/", &[]).is_err());
    assert!(
        validate_remote_target_url(
            "http://metadata.google.internal/",
            &["metadata.google.internal".into()]
        )
        .is_err()
    );
    assert!(validate_remote_target_url("http://127.0.0.1:8080/agui", &[]).is_err());
    assert!(validate_remote_target_url("http://127.0.0.1:8080/agui", &["*".into()]).is_err());
    assert!(
        validate_remote_target_url("http://127.0.0.1:8080/agui", &["127.0.0.1:8080".into()])
            .is_ok()
    );
    assert!(validate_remote_target_url("https://agui.example.com/run", &[]).is_ok());

    // TurnReliability: 5 silent steps, circular loop on 4th repeat, stop-hook max 2 nudges.
    let mut rel = TurnReliability::default();
    for _ in 0..4 {
        assert!(rel.record_silent_step(false).is_none());
    }
    assert!(rel.record_silent_step(false).is_some());

    assert_eq!(
        rel.record_tool_step("search", "{}", "h1"),
        LoopVerdict::Continue
    );
    assert_eq!(
        rel.record_tool_step("search", "{}", "h1"),
        LoopVerdict::Continue
    );
    assert_eq!(
        rel.record_tool_step("search", "{}", "h1"),
        LoopVerdict::WarnInjectTransient
    );
    assert_eq!(
        rel.record_tool_step("search", "{}", "h1"),
        LoopVerdict::StopLoopSynthesize
    );

    assert!(
        rel.check_stop_hook("Let me check that now", false, false)
            .is_some()
    );
    assert!(
        rel.check_stop_hook("Let me check that now", false, false)
            .is_some()
    );
    assert!(
        rel.check_stop_hook("Let me check that now", false, false)
            .is_none()
    );

    // Context overflow & compaction.
    let ov = parse_context_overflow(
        "Rate limit reached: tokens per minute (TPM): Limit 30000, Requested 45000",
    )
    .unwrap();
    assert!(ov.per_minute);
    assert_eq!(ov.limit, Some(30000));
    assert_eq!(ov.requested, Some(45000));
    let archived = compact_tool_output("call_9", &"x".repeat(5000), 1000);
    assert!(archived.contains("recall_earlier_results(\"call_9\")"));

    // SENSITIVE_FIELD word-boundary accuracy.
    assert!(!is_sensitive_field_label("shipping address"));
    assert!(!is_sensitive_field_label("pizza topping"));
    assert!(!is_sensitive_field_label("hotpot order"));
    assert!(is_sensitive_field_label("cc-csc"));
    assert!(is_sensitive_field_label("new_password"));
    assert!(is_sensitive_field_label("Enter verification code"));
    assert!(is_sensitive_field_label("4-digit PIN"));

    let clean_step = sanitize_demonstration_step(DemonstrationStep {
        seq: 1,
        timestamp_ms: 1,
        url: "https://shop.example.com".into(),
        action: "input".into(),
        target_role: "textbox".into(),
        target_name: "shipping notes for alice@example.com tok_AbCdEf1234567890GhIjKlMnOpQrStUv"
            .into(),
        input_type: Some("text".into()),
        typed_value: Some("Reach bob@corp.io".into()),
        sensitive: false,
    });
    assert!(!clean_step.sensitive);
    assert!(!clean_step.target_name.contains("alice@example.com"));
    assert!(!clean_step.target_name.contains("tok_AbCdEf"));
    assert_eq!(clean_step.typed_value.as_deref(), Some("Reach [redacted]"));

    let pwd_step = sanitize_demonstration_step(DemonstrationStep {
        seq: 2,
        timestamp_ms: 2,
        url: "https://shop.example.com/login".into(),
        action: "input".into(),
        target_role: "textbox".into(),
        target_name: "Account Password".into(),
        input_type: Some("password".into()),
        typed_value: Some("hunter2".into()),
        sensitive: false,
    });
    assert!(pwd_step.sensitive);
    assert_eq!(pwd_step.target_name, "[sensitive field]");
    assert!(pwd_step.typed_value.is_none());

    // Tool virtualization past 50 tools & stateless replay.
    let mut catalog = vec![ToolDescriptor {
        name: "ask_person".into(),
        app: "core".into(),
        summary: "Ask person".into(),
        read_only: true,
        core: true,
    }];
    for i in 0..80 {
        catalog.push(ToolDescriptor {
            name: format!("shopify_tool_{i}"),
            app: "shopify".into(),
            summary: if i == 42 {
                "refund order".into()
            } else {
                "catalog item".into()
            },
            read_only: false,
            core: false,
        });
    }
    let plan1 = plan_tools_for_turn(&catalog, &[], &[], &[]);
    assert!(plan1.include_search_tools);
    assert_eq!(plan1.active_tools, vec!["ask_person"]);
    assert_eq!(plan1.deferred_tools.len(), 80);

    let deferred_set: BTreeSet<String> = plan1.deferred_tools.into_iter().collect();
    let hits = search_deferred_tools(&catalog, &deferred_set, "refund order", 5);
    assert_eq!(hits[0].name, "shopify_tool_42");
    let plan2 = plan_tools_for_turn(&catalog, &[], &[], &["shopify_tool_42".into()]);
    assert!(plan2.active_tools.contains(&"shopify_tool_42".to_string()));
}

#[test]
fn artifacts_strict_validation_concurrency_exact_edits_patch_and_ooxml_export() {
    let tmp = TempDir::new().unwrap();
    let store = ArtifactStore::in_data_dir(tmp.path());

    // Strict schema catches typo `layot`, mismatched chart lengths, duplicate sheet tabs, unpinned semver, `../` paths.
    let bad_slides = json!({ "slides": [{ "layout": "title" }, { "layot": "content" }] });
    let slide_issues = validate_artifact_content(ArtifactKind::Slides, &bad_slides);
    assert!(
        slide_issues
            .iter()
            .any(|i| i.pointer == "/slides/1" && i.message.contains("layot"))
    );

    let bad_dash = json!({
        "datasets": { "rev": [] },
        "widgets": [{
            "id": "w1", "title": "Rev", "kind": "chart", "dataset": "rev",
            "chart": { "labels": ["Q1", "Q2"], "series": [{ "values": [10] }] }
        }]
    });
    assert!(!validate_artifact_content(ArtifactKind::Dashboard, &bad_dash).is_empty());

    let bad_page = json!({
        "files": { "../escape.js": "alert(1)" },
        "packages": { "react": "^19.0.0" }
    });
    let page_issues = validate_artifact_content(ArtifactKind::Page, &bad_page);
    assert_eq!(page_issues.len(), 2);

    // Create + exact single-match edit + if_version conflict + patch + restore.
    let doc = store
        .create(
            ArtifactKind::Document,
            "Release Brief",
            "local",
            Some("release-bot".into()),
            None,
            json!({ "markdown": "# Release Brief\nStatus: Draft\n" }),
        )
        .unwrap();
    assert_eq!(doc.meta.current_version, 1);

    // 0 matches fails atomically without changing version.
    assert!(matches!(
        store.edit(
            &doc.meta.id,
            1,
            "local",
            &[ExactEditOp {
                old_text: "NOPE".into(),
                new_text: "Y".into()
            }]
        ),
        Err(ArtifactError::EditMatchError { matches: 0, .. })
    ));
    let v2 = store
        .edit(
            &doc.meta.id,
            1,
            "local",
            &[ExactEditOp {
                old_text: "Status: Draft".into(),
                new_text: "Status: Ready".into(),
            }],
        )
        .unwrap();
    assert_eq!(v2.meta.current_version, 2);

    // Stale if_version returns VersionConflict.
    assert!(matches!(
        store.rewrite(
            &doc.meta.id,
            1,
            "local",
            "stale",
            json!({ "markdown": "stale" })
        ),
        Err(ArtifactError::VersionConflict {
            expected: 1,
            actual: 2
        })
    ));

    // Sheet OOXML export preserves `=SUM(B2:B3)` formula nodes.
    let sheet = store
        .create(
            ArtifactKind::Sheet,
            "Q4 Numbers",
            "local",
            None,
            None,
            json!({
                "sheets": [{
                    "name": "Summary",
                    "columns": ["Item", "Amount"],
                    "rows": [["Hosting", 120], ["AI", 80], ["Total", "=SUM(B2:B3)"]]
                }]
            }),
        )
        .unwrap();
    let xlsx_entries = build_ooxml_entries(&sheet, "xlsx").unwrap();
    let sheet1 = String::from_utf8(xlsx_entries["xl/worksheets/sheet1.xml"].clone()).unwrap();
    assert!(sheet1.contains("<f>SUM(B2:B3)</f>"));
    assert!(xlsx_entries.contains_key("[Content_Types].xml"));
}

#[test]
fn a_routine_goal_or_check_is_changed_in_place_and_deleted() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let goal = store
        .create_goal(
            "bot-a",
            "me",
            "Faster builds",
            "Watch them",
            None,
            false,
            true,
            None,
        )
        .unwrap();
    let routine = store
        .create_routine(
            "bot-a",
            "me",
            "Report",
            "Say what changed",
            "0 9 * * *",
            "UTC",
            None,
            Some(goal.id.clone()),
            true,
        )
        .unwrap();
    let check = store
        .create_check_in(
            "bot-a",
            "me",
            "Alerts",
            "Look at them",
            CheckInCadence::OnceDaily,
        )
        .unwrap();
    let edit = |id: &str, edit: RoutineEdit| store.edit_row(id, &edit);

    edit(
        &routine.id,
        RoutineEdit {
            name: Some(" Morning report ".into()),
            cron_5: Some("30 7 * * 1-5".into()),
            timezone: Some("Europe/Paris".into()),
            enabled: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let saved = store.list_routines().unwrap().remove(0);
    assert_eq!(saved.id, routine.id);
    assert_eq!(saved.name, "Morning report");
    assert_eq!(saved.instruction, "Say what changed");
    assert_eq!(saved.cron_5, "30 7 * * 1-5");
    assert_eq!(saved.timezone, "Europe/Paris");
    assert!(!saved.enabled);

    // The floor holds for a change as it does for a new routine.
    let fast = RoutineEdit {
        cron_5: Some("*/5 * * * *".into()),
        ..Default::default()
    };
    assert!(matches!(
        edit(&routine.id, fast),
        Err(RoutineError::BelowMinInterval(_, 5))
    ));
    let empty = RoutineEdit {
        instruction: Some("  ".into()),
        ..Default::default()
    };
    assert!(matches!(
        edit(&check.id, empty),
        Err(RoutineError::InvalidInput(_))
    ));
    let misplaced = RoutineEdit {
        cadence: Some(CheckInCadence::EveryHour),
        ..Default::default()
    };
    assert!(matches!(
        edit(&routine.id, misplaced),
        Err(RoutineError::InvalidInput(_))
    ));

    edit(
        &goal.id,
        RoutineEdit {
            success_criteria: Some(Some("under two minutes".into())),
            trigger: Some(("github".into(), "push".into())),
            enabled: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let saved = store.list_goals().unwrap().remove(0);
    assert!(saved.ends_when_met && !saved.recurring);
    assert_eq!(saved.status, GoalStatus::Paused);
    assert_eq!(saved.triggers.len(), 1);
    assert_eq!(saved.triggers[0].event, "push");

    edit(
        &check.id,
        RoutineEdit {
            cadence: Some(CheckInCadence::EveryHour),
            enabled: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let saved = store.list_check_ins().unwrap().remove(0);
    assert_eq!(saved.cadence, CheckInCadence::EveryHour);
    assert!(!saved.enabled);

    // A deleted goal lets go of the routine that worked towards it.
    assert!(store.delete_row(&goal.id).unwrap());
    let saved = store.list_routines().unwrap().remove(0);
    assert_eq!(saved.goal_id, None);
    assert!(saved.linked_goal_ids.is_empty());
    assert!(store.delete_row(&check.id).unwrap());
    assert!(store.delete_row(&routine.id).unwrap());
    assert!(!store.delete_row(&routine.id).unwrap());
    assert!(store.list_merged().unwrap().is_empty());
}

#[test]
fn turning_a_routine_back_on_by_an_edit_keeps_the_cap() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let make = |enabled: bool| {
        store
            .create_routine(
                "bot-a",
                "me",
                "R",
                "Look",
                "0 * * * *",
                "UTC",
                None,
                None,
                enabled,
            )
            .unwrap()
    };
    let off = make(false);
    for _ in 0..MAX_ENABLED_ROUTINES_PER_USER {
        make(true);
    }
    let on = RoutineEdit {
        enabled: Some(true),
        ..Default::default()
    };
    assert!(matches!(
        store.edit_row(&off.id, &on),
        Err(RoutineError::EnabledCapReached(_))
    ));
}

fn on_failed_checks(only_tells: bool) -> RoutineEvent {
    RoutineEvent {
        kind: EventKind::CheckFailed,
        repository: Some("acme/app".into()),
        only_tells,
        until: None,
    }
}

fn new_event_routine(event: RoutineEvent, replaces: Option<String>) -> NewEventRoutine {
    NewEventRoutine {
        bot_id: "bot-a".into(),
        owner_id: "me".into(),
        name: "Failed checks".into(),
        instruction: "Find out why".into(),
        event,
        enabled: true,
        replaces,
    }
}

#[test]
fn an_event_routine_is_a_routine_without_a_time() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let made = store
        .create_event_routine(new_event_routine(on_failed_checks(true), None))
        .unwrap();
    let row = store.list_merged().unwrap().remove(0);
    assert_eq!(row.kind, "routine");
    assert_eq!(row.band, RoutineBand::EventOrManual);
    assert_eq!(row.starts, "When a check fails in acme/app");
    assert_eq!(row.does, "Only tell you");
    assert_eq!(row.next_fire_at_ms, None);

    // The clock never starts it.
    store.refresh_next_fires(i64::MAX - 1).unwrap();
    let due = store.collect_due(i64::MAX - 1, |_| false).unwrap();
    assert!(due.due.is_empty() && due.missed.is_empty());

    store.pause_routine(&made.id).unwrap();
    assert!(store.resume_routine(&made.id).unwrap().enabled);

    // To the clock and back, in place.
    let clock = RoutineEdit {
        cron_5: Some("0 9 * * *".into()),
        timezone: Some("UTC".into()),
        ..Default::default()
    };
    store.edit_row(&made.id, &clock).unwrap();
    assert_eq!(store.list_routines().unwrap()[0].event, None);
    let event = RoutineEdit {
        event: Some(on_failed_checks(false)),
        ..Default::default()
    };
    store.edit_row(&made.id, &event).unwrap();
    let saved = store.list_routines().unwrap().remove(0);
    assert_eq!(saved.event, Some(on_failed_checks(false)));
    assert!(saved.cron_5.is_empty());

    let mut nowhere = on_failed_checks(false);
    nowhere.repository = Some("acme/app/../../user".into());
    assert!(matches!(
        store.create_event_routine(new_event_routine(nowhere, None)),
        Err(RoutineError::InvalidInput(_))
    ));
}

/// Only telling is done in a chat of its own, never in one that may do more.
#[test]
fn a_routine_that_comes_to_only_tell_leaves_the_chat_it_went_on_in() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let chat = Some("chat-1".to_string());
    let made = store
        .create_routine(
            "bot-a",
            "me",
            "Checks",
            "Look",
            "0 9 * * *",
            "UTC",
            chat,
            None,
            true,
        )
        .unwrap();
    for (only_tells, target) in [(false, Some("chat-1")), (true, None)] {
        let edit = RoutineEdit {
            event: Some(on_failed_checks(only_tells)),
            ..Default::default()
        };
        store.edit_row(&made.id, &edit).unwrap();
        let saved = store.list_routines().unwrap().remove(0);
        assert_eq!(saved.target_session_id.as_deref(), target);
    }
}

#[test]
fn a_routine_saved_before_events_worked_is_kept_off_until_it_is_finished() {
    let tmp = TempDir::new().unwrap();
    let state = serde_json::json!({ "goals": [
        {
            "id": "goal-1", "bot_id": "bot-a", "owner_id": "me", "title": "Failed checks",
            "instruction": "Find out why", "status": "active", "created_at_ms": 1,
            "triggers": [{ "id": "trg-1", "source": "github", "event": "check_run.failed" }]
        },
        {
            "id": "goal-2", "bot_id": "bot-a", "owner_id": "me", "title": "Messages",
            "instruction": "Read them", "status": "active", "created_at_ms": 1,
            "triggers": [{ "id": "trg-2", "source": "slack", "event": "message.posted" }]
        },
        {
            "id": "goal-3", "bot_id": "bot-a", "owner_id": "me", "title": "No event",
            "instruction": "Go on", "status": "active", "created_at_ms": 1
        }
    ] });
    std::fs::write(tmp.path().join("routines-state.json"), state.to_string()).unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    assert_eq!(store.set_aside_old_events().unwrap(), 2);
    assert_eq!(store.set_aside_old_events().unwrap(), 0);

    let rows = store.list_merged().unwrap();
    let row = |id: &str| rows.iter().find(|row| row.id == id).unwrap();
    assert!(!row("goal-1").enabled && !row("goal-2").enabled && row("goal-3").enabled);
    assert_eq!(
        row("goal-1").event.as_ref().map(|event| event.kind),
        Some(EventKind::CheckFailed)
    );
    assert_eq!(row("goal-2").event, None);
    assert!(row("goal-1").note.is_some() && row("goal-3").note.is_none());

    // Neither a switch nor an edit starts it as it is.
    assert!(matches!(
        store.set_goal_status("goal-1", GoalStatus::Active),
        Err(RoutineError::InvalidInput(_))
    ));
    let on = RoutineEdit {
        enabled: Some(true),
        ..Default::default()
    };
    assert!(store.edit_row("goal-1", &on).is_err());

    let made = store
        .create_event_routine(new_event_routine(
            on_failed_checks(false),
            Some("goal-1".into()),
        ))
        .unwrap();
    let rows = store.list_merged().unwrap();
    assert!(rows.iter().any(|row| row.id == made.id && row.enabled));
    assert!(!rows.iter().any(|row| row.id == "goal-1"));

    // An older console still saves one the old way.
    let old = store.add_goal_trigger("goal-3", "github", "push", None);
    assert_eq!(old.unwrap().status, GoalStatus::Paused);
}

#[test]
fn an_event_an_older_rma_dropped_turns_the_routine_off() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let made = store
        .create_event_routine(new_event_routine(on_failed_checks(false), None))
        .unwrap();
    let path = tmp.path().join("routines-state.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    state["routines"][0]
        .as_object_mut()
        .unwrap()
        .remove("event");
    std::fs::write(&path, state.to_string()).unwrap();

    assert_eq!(store.set_aside_old_events().unwrap(), 1);
    let row = store.list_merged().unwrap().remove(0);
    assert!(!row.enabled && row.note.is_some());
    assert!(store.resume_routine(&made.id).is_err());
}

#[test]
fn finds_nobody_reads_pause_the_event_routine_too() {
    let tmp = TempDir::new().unwrap();
    let store = RoutinesStore::in_data_dir(tmp.path());
    let made = store
        .create_event_routine(new_event_routine(on_failed_checks(true), None))
        .unwrap();
    for _ in 0..PROACTIVITY_AUTO_PAUSE_IGNORED {
        store
            .record_check_in_item("bot-a", Some(made.id.clone()), "me", "A find", "More")
            .unwrap();
    }
    let row = store.list_merged().unwrap().remove(0);
    assert!(!row.enabled && row.note.is_some());
}

#[test]
fn a_sentence_that_starts_on_an_event_says_which() {
    let read =
        |said: &str| parse_routine_sentence(said, Some("bot-a"), "UTC", &["slack".into()], &[]);
    let RoutineReadOutcome::Ready { draft } = read("When a check fails on GitHub, find out why")
    else {
        panic!("not ready");
    };
    assert_eq!(draft.starts, "event");
    assert_eq!(draft.does, "act");
    assert_eq!(draft.event, Some(EventKind::CheckFailed));
    let RoutineReadOutcome::Ready { draft } = read("Let me know when a check fails") else {
        panic!("not ready");
    };
    assert_eq!((&*draft.starts, &*draft.does), ("event", "only_tell"));
    assert!(matches!(
        read("When the moon rises, howl"),
        RoutineReadOutcome::NeedsMore { missing, .. } if missing == "event"
    ));
    let RoutineReadOutcome::Ready { draft } = read("Every day at 9am comment on new issues") else {
        panic!("not ready");
    };
    assert_eq!(draft.starts, "schedule");
}
