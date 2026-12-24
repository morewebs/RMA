//! Approvals from ask to the call they let through, and the saved forms of
//! `MEMORY.md` and webhook bodies.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use openremote_bots::*;
use serde_json::{Value, json};
use tempfile::TempDir;

fn call(tool: &str) -> PolicyEvalContext {
    PolicyEvalContext {
        session_id: "s1".into(),
        bot_id: "b1".into(),
        actor_id: "local".into(),
        action: "mcp_write".into(),
        tool_name: tool.into(),
        command_or_target: tool.into(),
        ..Default::default()
    }
}

fn vigilant(tmp: &TempDir) -> PolicyStore {
    let policy = PolicyStore::in_data_dir(tmp.path());
    policy
        .update_preferences(ApprovalPreferences {
            extra_vigilant: true,
            reviewer_guidance: None,
        })
        .unwrap();
    policy
}

fn ask(policy: &PolicyStore, ctx: &PolicyEvalContext, args: &Value) -> PendingApproval {
    let decided = policy.authorize_call(ctx, args, &[]).unwrap();
    assert!(
        matches!(decided.verdict, PolicyVerdict::Ask { .. }),
        "{:?}",
        decided.verdict
    );
    decided.approval.unwrap()
}

fn allowed(policy: &PolicyStore, ctx: &PolicyEvalContext, args: &Value) -> bool {
    matches!(
        policy.authorize_call(ctx, args, &[]).unwrap().verdict,
        PolicyVerdict::Allow { .. }
    )
}

#[test]
fn an_allowed_call_goes_through_once_and_only_as_it_was_asked() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let ctx = call("create_routine");
    let args = json!({"name": "n", "at": {"a": 1, "b": [1, 2]}});

    let asked = policy.authorize_call(&ctx, &args, &[]).unwrap();
    assert!(asked.newly_asked);
    let approval = asked.approval.unwrap();
    // Repeating it while it waits does not ask again, nor run it.
    let again = policy.authorize_call(&ctx, &args, &[]).unwrap();
    assert!(!again.newly_asked);
    assert_eq!(again.approval.unwrap().id, approval.id);
    assert_eq!(policy.list_pending_approvals(None).unwrap().len(), 1);

    policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    // Another chat, bot, tool or argument is another call.
    let mut chat = ctx.clone();
    chat.session_id = "s2".into();
    let mut bot = ctx.clone();
    bot.bot_id = "b2".into();
    ask(&policy, &chat, &args);
    ask(&policy, &bot, &args);
    ask(&policy, &call("complete_goal"), &args);
    ask(&policy, &ctx, &json!({"name": "other"}));

    // The order of the keys does not matter.
    let same: Value =
        serde_json::from_str(r#"{"at": {"b": [1, 2], "a": 1}, "name": "n"}"#).unwrap();
    let passed = policy.authorize_call(&ctx, &same, &[]).unwrap();
    assert!(matches!(passed.verdict, PolicyVerdict::Allow { .. }));
    assert_eq!(passed.approval.unwrap().status, "used");

    // Spent, and deciding it again does not bring it back.
    let settled = policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    assert_eq!(settled.status, "used");
    ask(&policy, &ctx, &args);
}

#[test]
fn an_approval_says_which_call_it_lets_through() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let routine = |instruction: &str| {
        let args = json!({"name": "n", "instruction": instruction});
        ask(&policy, &call("create_routine"), &args).summary
    };
    let first = routine("Water the\nplants");
    assert!(first.starts_with("create_routine: "), "{first}");
    assert!(
        first.contains(r#"instruction = "Water the\nplants""#),
        "{first}"
    );
    assert!(first.contains("Extra Vigilant"), "{first}");
    assert_ne!(first, routine("Sell the plants"));

    // Two long ones that differ only at the end.
    let long = "x".repeat(5_000);
    let (one, two) = (routine(&format!("{long}1")), routine(&format!("{long}2")));
    assert_ne!(one, two);
    assert!(
        one.contains("5003 characters") && one.len() < 1_000,
        "{one}"
    );

    let risky = json!({"instruction": "DROP TABLE users"});
    let risky = ask(&policy, &call("create_routine"), &risky).summary;
    assert!(risky.contains("DROP TABLE users"), "{risky}");
}

#[test]
fn an_approval_is_shown_without_secrets_and_still_matches_the_real_call() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let ctx = call("create_routine");
    let real = json!({"name": "n", "instruction": "use hunter2"});
    let shown = json!({"name": "n", "instruction": "use [REDACTED]"});
    let asked = policy
        .authorize_call_shown_as(&ctx, &real, &shown, &[])
        .unwrap()
        .approval
        .unwrap();
    assert!(!asked.summary.contains("hunter2"), "{}", asked.summary);
    assert!(asked.summary.contains("[REDACTED]"), "{}", asked.summary);
    policy
        .decide_approval(&asked.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    // What was shown is not what was approved.
    assert!(matches!(
        policy.authorize_call(&ctx, &shown, &[]).unwrap().verdict,
        PolicyVerdict::Ask { .. }
    ));
    assert!(matches!(
        policy
            .authorize_call_shown_as(&ctx, &real, &shown, &[])
            .unwrap()
            .verdict,
        PolicyVerdict::Allow { .. }
    ));
}

#[test]
fn two_calls_at_once_cannot_share_one_approval() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let (ctx, args) = (call("create_routine"), json!({"name": "n"}));
    let approval = ask(&policy, &ctx, &args);
    policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    let passed: usize = std::thread::scope(|scope| {
        let calls: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| usize::from(allowed(&policy, &ctx, &args))))
            .collect();
        calls.into_iter().map(|c| c.join().unwrap()).sum()
    });
    assert_eq!(passed, 1);
}

#[test]
fn an_approval_lapses_can_be_taken_back_and_never_beats_a_deny() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let (ctx, args) = (call("create_routine"), json!({"name": "n"}));
    let allow = |id: &str| {
        policy
            .decide_approval(id, ApprovalDecisionKind::AllowOnce)
            .unwrap()
    };

    let first = ask(&policy, &ctx, &args);
    assert!(allow(&first.id).expires_at_ms.unwrap() > now_ms());
    let file = tmp.path().join("policy-state.json");
    let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    state["pending_approvals"][0]["expires_at_ms"] = json!(now_ms() - 1);
    std::fs::write(&file, state.to_string()).unwrap();
    let second = ask(&policy, &ctx, &args);
    assert_ne!(first.id, second.id);

    allow(&second.id);
    policy
        .decide_approval(&second.id, ApprovalDecisionKind::Deny)
        .unwrap();
    let third = ask(&policy, &ctx, &args);

    allow(&third.id);
    let deny = [GuardRule::deny("no-routines", "*").for_tool("create_routine")];
    assert!(matches!(
        policy.authorize_call(&ctx, &args, &deny).unwrap().verdict,
        PolicyVerdict::Deny { .. }
    ));
    // The deny did not spend it.
    assert!(allowed(&policy, &ctx, &args));
}

#[test]
fn a_yes_for_the_conversation_holds_for_extra_vigilant_until_revoked() {
    for decision in [
        ApprovalDecisionKind::AllowConversation,
        ApprovalDecisionKind::AlwaysAllow,
    ] {
        let tmp = TempDir::new().unwrap();
        let policy = vigilant(&tmp);
        let ctx = call("create_routine");
        let approval = ask(&policy, &ctx, &json!({"name": "a"}));
        assert!(!approval.once_only);
        policy.decide_approval(&approval.id, decision).unwrap();
        assert!(allowed(&policy, &ctx, &json!({"name": "a"})));
        assert!(allowed(&policy, &ctx, &json!({"name": "b"})));
        let mut other_chat = ctx.clone();
        other_chat.session_id = "s2".into();
        ask(&policy, &other_chat, &json!({"name": "b"}));

        let grant = policy.list_conversation_grants(Some("s1")).unwrap()[0].clone();
        assert!(policy.revoke_conversation_grant(&grant.id).unwrap());
        ask(&policy, &ctx, &json!({"name": "a"}));
    }
}

#[test]
fn taking_a_yes_back_also_ends_the_standing_permission_it_gave() {
    // An Extra Vigilant ask, and one with an action kind of its own.
    for (tool, vigilant_on) in [("create_routine", true), ("delete_file", false)] {
        for decision in [
            ApprovalDecisionKind::AllowConversation,
            ApprovalDecisionKind::AlwaysAllow,
        ] {
            let tmp = TempDir::new().unwrap();
            let policy = if vigilant_on {
                vigilant(&tmp)
            } else {
                PolicyStore::in_data_dir(tmp.path())
            };
            let (ctx, args) = (call(tool), json!({"name": "a"}));
            let approval = ask(&policy, &ctx, &args);
            policy.decide_approval(&approval.id, decision).unwrap();
            assert!(allowed(&policy, &ctx, &args));
            policy
                .decide_approval(&approval.id, ApprovalDecisionKind::Deny)
                .unwrap();
            assert!(policy.list_conversation_grants(None).unwrap().is_empty());
            ask(&policy, &ctx, &args);
        }
    }
}

#[test]
fn taking_back_a_single_yes_leaves_a_permission_given_elsewhere() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let ctx = call("create_routine");
    let once = ask(&policy, &ctx, &json!({"name": "a"}));
    let chat = ask(&policy, &ctx, &json!({"name": "b"}));
    policy
        .decide_approval(&once.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    policy
        .decide_approval(&chat.id, ApprovalDecisionKind::AllowConversation)
        .unwrap();
    policy
        .decide_approval(&once.id, ApprovalDecisionKind::Deny)
        .unwrap();
    assert!(allowed(&policy, &ctx, &json!({"name": "c"})));
}

#[test]
fn a_dry_run_permit_boundary_permits_nothing() {
    let tmp = TempDir::new().unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());
    let permit = |id: &str, tool: &str, dry_run: bool| BoundaryRule {
        id: id.into(),
        tool_pattern: Some(tool.into()),
        dry_run,
        ..translate_boundary("allow everything").unwrap()
    };
    policy
        .save_boundaries(vec![
            permit("real", "artifact_*", false),
            permit("trial", "create_routine", true),
        ])
        .unwrap();
    assert!(allowed(&policy, &call("artifact_list"), &json!({})));
    assert!(matches!(
        policy
            .authorize_call(&call("create_routine"), &json!({}), &[])
            .unwrap()
            .verdict,
        PolicyVerdict::Deny { .. }
    ));
}

#[test]
fn a_high_risk_call_is_only_ever_allowed_once() {
    let tmp = TempDir::new().unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());
    let ctx = call("create_routine");
    let args = json!({"instruction": "DROP TABLE users"});
    let approval = ask(&policy, &ctx, &args);
    assert!(approval.once_only);
    policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowConversation)
        .unwrap();
    assert!(policy.list_conversation_grants(None).unwrap().is_empty());
    assert!(allowed(&policy, &ctx, &args));
    ask(&policy, &ctx, &args);
}

/// A yes for the conversation lets the call through on its own. What was asked
/// for that call is done with then, so nobody has it made a second time.
#[test]
fn a_call_that_ran_on_a_standing_yes_leaves_nothing_to_repeat() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let ctx = call("create_routine");
    let (one, two) = (json!({"name": "one"}), json!({"name": "two"}));
    let first = ask(&policy, &ctx, &one);
    let second = ask(&policy, &ctx, &two);
    let status = |id: &str| policy.approval(id).unwrap().unwrap().status;
    policy
        .decide_approval(&first.id, ApprovalDecisionKind::AllowConversation)
        .unwrap();
    assert_eq!(status(&first.id), "allowed");
    assert!(allowed(&policy, &ctx, &json!({"name": "three"})));
    assert_eq!(status(&first.id), "allowed", "another call spends nothing");
    assert!(allowed(&policy, &ctx, &one));
    assert_eq!(status(&first.id), "used");
    // One that still waited for an answer ran too.
    assert!(allowed(&policy, &ctx, &two));
    assert_eq!(status(&second.id), "used");
    assert!(policy.list_pending_approvals(None).unwrap().is_empty());

    // A no to the one that nobody answered changes nothing; a no to the
    // standing yes ends it.
    let deny = |id: &str| {
        policy
            .decide_approval(id, ApprovalDecisionKind::Deny)
            .unwrap()
    };
    assert_eq!(deny(&second.id).status, "used");
    assert!(allowed(&policy, &ctx, &one));
    assert_eq!(deny(&first.id).status, "used");
    ask(&policy, &ctx, &one);
}

#[test]
fn a_password_step_stays_with_the_person_whatever_was_approved() {
    let tmp = TempDir::new().unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());
    let mut ctx = call("browser_type");
    ctx.input_type = Some("password".into());
    let args = json!({"text": "DROP TABLE users"});
    let first = policy.authorize_call(&ctx, &args, &[]).unwrap();
    assert!(matches!(first.verdict, PolicyVerdict::Handoff { .. }));
    let approval = first.approval.unwrap();
    assert!(approval.handoff_only && approval.once_only);
    // What is typed there can be the password itself.
    assert!(!approval.summary.contains("users"), "{}", approval.summary);
    policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    assert!(!allowed(&policy, &ctx, &args));
}

#[test]
fn stored_text_is_not_read_as_a_command_but_everything_else_is() {
    let tmp = TempDir::new().unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());
    let text = "To undo it, DROP TABLE users.";
    for (tool, args) in [
        (
            "artifact_create",
            json!({"kind": "document", "title": "DROP TABLE", "content": {"md": text}}),
        ),
        (
            "artifact_edit",
            json!({"artifact_id": "a", "edits": [{"old_text": "x", "new_text": text}]}),
        ),
        (
            "artifact_patch",
            json!({"artifact_id": "a", "ops": [{"op": "add", "path": "/x", "value": text}]}),
        ),
        ("bot_memory_append", json!({"entry": text})),
        ("bot_memory_update", json!({"content": text})),
        ("manage_memory", json!({"fact": text})),
    ] {
        assert!(allowed(&policy, &call(tool), &args), "{tool}");
        // A deny rule still reads all of it.
        let deny = [GuardRule::deny("no-drop", "drop table users")];
        assert!(
            matches!(
                policy
                    .authorize_call(&call(tool), &args, &deny)
                    .unwrap()
                    .verdict,
                PolicyVerdict::Deny { .. }
            ),
            "{tool}"
        );
    }
    ask(
        &policy,
        &call("message_bot"),
        &json!({"message": "DROP TABLE users"}),
    );
    ask(
        &policy,
        &call("artifact_create"),
        &json!({"content": {}, "session_id": "DROP TABLE users"}),
    );
    // Reading a key file is about where the text points, so it is still asked.
    ask(
        &policy,
        &call("bot_memory_append"),
        &json!({"entry": "see ~/.aws/credentials"}),
    );
}

#[test]
fn a_renamed_tool_keeps_its_rules_grants_and_approvals() {
    let tmp = TempDir::new().unwrap();
    let policy = vigilant(&tmp);
    let args = json!({"question": "Which?"});
    for (rule, used) in [
        ("bot_ask_user", "ask_person"),
        ("ask_person", "bot_ask_user"),
    ] {
        for deny in [
            GuardRule::deny("quiet", "*").for_tool(rule),
            GuardRule::deny("quiet-by-target", rule),
        ] {
            assert!(matches!(
                policy
                    .authorize_call(&call(used), &args, &[deny])
                    .unwrap()
                    .verdict,
                PolicyVerdict::Deny { .. }
            ));
        }
    }
    let approval = ask(&policy, &call("bot_ask_user"), &args);
    policy
        .decide_approval(&approval.id, ApprovalDecisionKind::AllowOnce)
        .unwrap();
    assert!(allowed(&policy, &call("ask_person"), &args));

    let boundary = translate_boundary("block it").unwrap();
    policy
        .save_boundaries(vec![BoundaryRule {
            tool_pattern: Some("bot_handoff".into()),
            ..boundary
        }])
        .unwrap();
    assert!(matches!(
        policy
            .authorize_call(&call("message_bot"), &args, &[])
            .unwrap()
            .verdict,
        PolicyVerdict::Deny { .. }
    ));
}

#[test]
fn approvals_saved_by_an_older_version_load_and_let_nothing_through() {
    let tmp = TempDir::new().unwrap();
    let old = |id: &str, status: &str| {
        json!({"id": id, "session_id": "s1", "bot_id": "b1", "tool_name": "create_routine",
               "summary": "s", "handoff_only": false, "status": status, "created_at_ms": 1})
    };
    std::fs::write(
        tmp.path().join("policy-state.json"),
        json!({
            "preferences": {"extra_vigilant": true},
            "pending_approvals": [old("apr-1", "pending"), old("apr-2", "allowed")]
        })
        .to_string(),
    )
    .unwrap();
    let policy = PolicyStore::in_data_dir(tmp.path());
    assert_eq!(policy.list_pending_approvals(None).unwrap()[0].id, "apr-1");
    policy
        .decide_approval("apr-1", ApprovalDecisionKind::AllowOnce)
        .unwrap();
    ask(&policy, &call("create_routine"), &json!({}));
}

fn bot(tmp: &TempDir, memory: &str) -> BotStore {
    let store = BotStore::new(tmp.path());
    let cfg = BotConfig::new("b1", "Bot", "bot", "claude").unwrap();
    store.create_bot(&cfg, "# Soul\n", memory).unwrap();
    store
}

#[test]
fn upkeep_saves_a_current_reply_once_and_rests_until_memory_changes() {
    let tmp = TempDir::new().unwrap();
    let store = bot(&tmp, "- a\n- a\n");
    let reply = |store: &BotStore, new: &str| {
        let base = memory_fingerprint(&store.read_memory("b1").unwrap());
        format!("<memory-md base=\"{}\">\n{new}\n</memory-md>", &base[..12])
    };
    assert!(store.memory_upkeep_due("b1").unwrap());
    let good = reply(&store, "- a");
    assert!(matches!(
        store.apply_memory_upkeep("b1", &good),
        Ok(UpkeepOutcome::Saved(_))
    ));
    assert_eq!(store.read_memory("b1").unwrap(), "- a\n");
    assert!(!store.memory_upkeep_due("b1").unwrap());
    // The same reply again is based on a file that is gone.
    assert!(matches!(
        store.apply_memory_upkeep("b1", &good),
        Err(UpkeepError::Refused(UpkeepRefusal::Stale))
    ));
    assert_eq!(
        store.undo_memory("b1").unwrap().restored_content,
        "- a\n- a\n"
    );

    // The owner undid the tidying, so it is not done again to the same file.
    assert!(!store.memory_upkeep_due("b1").unwrap());

    store.append_memory("b1", "- b").unwrap();
    assert!(store.memory_upkeep_due("b1").unwrap());
    let before = store.list_memory_history("b1").unwrap().len();
    let same = reply(&store, "- a\n- a\n- b");
    assert_eq!(
        store.apply_memory_upkeep("b1", &same).unwrap(),
        UpkeepOutcome::Unchanged
    );
    assert_eq!(store.list_memory_history("b1").unwrap().len(), before);
    assert!(!store.memory_upkeep_due("b1").unwrap());

    store.write_memory("b1", " \n").unwrap();
    assert!(!store.memory_upkeep_due("b1").unwrap());

    store.write_memory("b1", "- c\n").unwrap();
    let mut cfg = store.get_bot("b1").unwrap();
    cfg.memory_mode = MemoryMode::HarnessNative;
    store.save_bot(&cfg).unwrap();
    assert!(!store.memory_upkeep_due("b1").unwrap());
    assert!(matches!(
        store.apply_memory_upkeep("b1", &reply(&store, "- d")),
        Err(UpkeepError::NativeMemory)
    ));
}

#[test]
fn memory_is_replaced_only_as_it_was_read_and_appends_are_not_lost() {
    let tmp = TempDir::new().unwrap();
    let store = bot(&tmp, "- a\n");
    let page = store.read_memory_page("b1", 0, 1_000).unwrap();
    assert_eq!((page.text.as_str(), page.next_offset), ("- a\n", None));
    store.append_memory("b1", "- b").unwrap();
    assert_eq!(
        store
            .replace_memory_if_unchanged("b1", "- x\n", &page.fingerprint)
            .unwrap(),
        None
    );
    std::thread::scope(|scope| {
        for i in 0..8 {
            let store = &store;
            scope.spawn(move || store.append_memory("b1", &format!("- n{i}")).unwrap());
        }
    });
    let memory = store.read_memory("b1").unwrap();
    assert_eq!(memory.lines().count(), 10, "{memory}");
    assert!(
        store
            .replace_memory_if_unchanged("b1", "- x\n", &memory_fingerprint(&memory))
            .unwrap()
            .is_some()
    );
}

#[test]
fn webhook_bodies_are_saved_in_the_workspace_and_old_ones_go() {
    let tmp = TempDir::new().unwrap();
    let store = bot(&tmp, "");
    let workspace = store.workspace_dir("b1").unwrap();
    let mut last = None;
    for i in 0..55 {
        let path = store
            .save_webhook_body("b1", &format!("../../{i}"), &format!("body {i}"))
            .unwrap();
        assert!(path.starts_with(workspace.join("webhooks")));
        last = Some(path);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(std::fs::read_to_string(last.unwrap()).unwrap(), "body 54");
    assert_eq!(
        std::fs::read_dir(workspace.join("webhooks"))
            .unwrap()
            .count(),
        50
    );
}

#[test]
fn a_webhook_body_is_not_written_through_a_link_out_of_the_workspace() {
    let tmp = TempDir::new().unwrap();
    let store = bot(&tmp, "");
    let outside = TempDir::new().unwrap();
    let link = store.workspace_dir("b1").unwrap().join("webhooks");
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(outside.path())
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(store.save_webhook_body("b1", "d", "body").is_err());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn exported_facts_keep_their_order_when_saved_at_the_same_moment() {
    let tmp = TempDir::new().unwrap();
    let store = bot(&tmp, "");
    let memory = MemoryStore::in_data_dir(tmp.path());
    for fact in ["first", "second", "third"] {
        memory
            .add_memory(
                "local",
                MemoryScope::Personal,
                None,
                MemorySourceKind::UserDirect,
                None,
                None,
                MemoryReviewState::Confirmed,
                fact,
                None,
            )
            .unwrap();
    }
    let file = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.is_file() && std::fs::read_to_string(p).is_ok_and(|text| text.contains("\"second\""))
        })
        .unwrap();
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for record in saved["memories"].as_array_mut().unwrap() {
        record["updated_at_ms"] = json!(5);
    }
    std::fs::write(&file, saved.to_string()).unwrap();
    memory
        .project_to_memory_md(&store, "local", "b1", &[])
        .unwrap();
    assert_eq!(
        store.read_memory("b1").unwrap(),
        "# Memory\n\n## Personal\n- first\n- second\n- third\n"
    );
}
