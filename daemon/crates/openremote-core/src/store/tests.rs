use super::*;
use crate::model::{DecisionKind, DecisionOption, PluginScope};
use crate::{EndpointAuthKind, EndpointSecret, ModelEndpoint};

pub(super) fn tempdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("or-core-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_unfinished_automation_is_not_replayed_after_restart() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let id = RuleId::new();
    let machine = store.ensure_this_machine();
    let rule: AutomationRule = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "One-time digest",
        "trigger": {"kind": "schedule", "once_at": crate::now_ms() + 60_000},
        "harness": "claude",
        "workspace": dir.as_path(),
        "machine": machine,
        "task": "Summarize the latest local changes.",
        "created_at": crate::now_ms(),
        "updated_at": crate::now_ms()
    }))
    .unwrap();
    store.save_rule(rule).unwrap();
    let run_id = store.begin_rule_run(&id).unwrap();
    assert!(!store.rule(&id).unwrap().enabled);
    drop(store);

    let mut reopened = Store::open(dir).unwrap();
    let rule = reopened.rule(&id).unwrap();
    assert_eq!(rule.runs.len(), 1);
    assert_eq!(rule.runs[0].id, run_id);
    assert_eq!(rule.runs[0].status, AutomationRunStatus::Unknown);
    assert!(!rule.enabled);
    assert!(reopened.begin_rule_run(&id).is_err());
}

/// A rule and a pick saved before accounts reached them load as they were,
/// and an old build is never shown a field it did not write.
#[test]
fn records_saved_before_accounts_still_load() {
    let old = serde_json::json!({
        "id": RuleId::new(),
        "name": "Digest",
        "trigger": {"kind": "schedule", "time": "09:00"},
        "harness": "codex",
        "workspace": "/tmp/w",
        "machine": MachineId::new(),
        "task": "Summarize.",
        "runs": [{"id": uuid::Uuid::new_v4(), "status": "failed", "started_at": 1}],
        "created_at": 1,
        "updated_at": 1
    });
    let rule: AutomationRule = serde_json::from_value(old).unwrap();
    assert_eq!(rule.app_account_id, None);
    assert_eq!(rule.runs[0].error, None);
    let saved = serde_json::to_value(&rule).unwrap();
    assert!(saved.get("app_account_id").is_none(), "{saved}");
    assert!(saved["runs"][0].get("error").is_none(), "{saved}");

    let next = serde_json::json!({"harness": "codex", "model": "a"});
    let next: crate::NextApp = serde_json::from_value(next).unwrap();
    assert_eq!(next.app_account_id, None);
}

#[test]
fn a_run_that_could_not_start_keeps_the_reason() {
    let mut store = Store::open(tempdir()).unwrap();
    let id = RuleId::new();
    let machine = store.ensure_this_machine();
    let rule: AutomationRule = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "Digest",
        "trigger": {"kind": "schedule", "time": "09:00"},
        "harness": "codex",
        "app_account_id": "work",
        "workspace": "/tmp/w",
        "machine": machine,
        "task": "Summarize.",
        "created_at": 1,
        "updated_at": 1
    }))
    .unwrap();
    store.save_rule(rule).unwrap();
    let run = store.begin_rule_run(&id).unwrap();
    store.fail_rule_run(&id, run, "It is signed out.").unwrap();
    let rule = store.rule(&id).unwrap();
    assert_eq!(rule.app_account_id.as_deref(), Some("work"));
    assert_eq!(rule.runs[0].status, AutomationRunStatus::Failed);
    assert_eq!(rule.runs[0].error.as_deref(), Some("It is signed out."));
}

/// A rule saved before there were weekly schedules reads and saves as it was,
/// and an RMA that does not know them finds no time of day in a new one.
#[test]
fn schedules_from_before_chosen_days_stay_as_they_were() {
    for old in [
        serde_json::json!({"kind": "schedule", "time": "09:00"}),
        serde_json::json!({"kind": "schedule", "every_minutes": 30}),
        serde_json::json!({"kind": "schedule", "once_at": 1_800_000_000_000_i64}),
        serde_json::json!({"kind": "webhook", "key": "secret"}),
    ] {
        let trigger: crate::Trigger = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(trigger.cron, None);
        assert_eq!(serde_json::to_value(&trigger).unwrap(), old);
    }
    let weekly = serde_json::json!({"kind": "schedule", "cron": "0 18 * * 1-5"});
    let trigger: crate::Trigger = serde_json::from_value(weekly.clone()).unwrap();
    assert_eq!(trigger.time, None);
    assert_eq!(serde_json::to_value(&trigger).unwrap(), weekly);
}

/// The lead of a rule's run hands the work to agents and ends its turn at
/// once. The rule fired again meanwhile, and its teams piled up.
#[test]
fn a_rules_run_goes_on_while_its_agents_work() {
    let mut store = Store::open(tempdir()).unwrap();
    let id = RuleId::new();
    let machine = store.ensure_this_machine();
    let rule: AutomationRule = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "Triage",
        "trigger": {"kind": "schedule", "every_minutes": 15},
        "harness": "claude",
        "workspace": "/tmp/w",
        "machine": machine,
        "task": "Start a worker per issue.",
        "created_at": 1,
        "updated_at": 1
    }))
    .unwrap();
    store.save_rule(rule).unwrap();
    let add = |store: &mut Store, parent: Option<SessionId>| {
        let mut chat = session();
        chat.status = SessionStatus::Working;
        chat.parent = parent.map(|chat| crate::ParentLink {
            chat,
            depth: 1,
            role: None,
            brief: String::new(),
            spawned_at: 0,
            start_id: None,
            workspace_mode: None,
            worktree_branch: None,
            worktree_base: None,
            worktree_repo: None,
            device: None,
        });
        let id = chat.id;
        store
            .append(id, EventPayload::SessionCreated { session: chat })
            .unwrap();
        id
    };
    let end_turn = |store: &mut Store, chat: SessionId, turn: u64| {
        let ended = EventPayload::TurnCompleted {
            turn,
            outcome: "success".into(),
            coarse: TurnOutcome::Completed,
        };
        store.append(chat, ended).unwrap();
        let status = SessionStatus::Idle;
        let idle = EventPayload::SessionStatusChanged {
            status,
            reason: None,
        };
        store.append(chat, idle).unwrap();
    };
    let status = |store: &Store| store.rule(&id).unwrap().runs[0].status;

    // The worker reports, and the lead's next turn is the end.
    let run = store.begin_rule_run(&id).unwrap();
    let lead = add(&mut store, None);
    store.attach_rule_chat(&id, run, lead).unwrap();
    let worker = add(&mut store, Some(lead));
    end_turn(&mut store, lead, 0);
    assert_eq!(status(&store), AutomationRunStatus::Running);
    assert!(store.begin_rule_run(&id).is_err(), "one run at a time");
    end_turn(&mut store, worker, 0);
    assert_eq!(status(&store), AutomationRunStatus::Running);
    end_turn(&mut store, lead, 1);
    assert_eq!(status(&store), AutomationRunStatus::Completed);

    // The worker ends without a report: the clock sees that all is quiet.
    let run = store.begin_rule_run(&id).unwrap();
    let lead = add(&mut store, None);
    store.attach_rule_chat(&id, run, lead).unwrap();
    let worker = add(&mut store, Some(lead));
    end_turn(&mut store, lead, 0);
    let later = crate::now_ms() + 60_000;
    store.settle_rule_runs(later).unwrap();
    assert_eq!(status(&store), AutomationRunStatus::Running);
    end_turn(&mut store, worker, 0);
    store.settle_rule_runs(crate::now_ms()).unwrap();
    assert_eq!(status(&store), AutomationRunStatus::Running, "too soon");
    store.settle_rule_runs(later).unwrap();
    assert_eq!(status(&store), AutomationRunStatus::Completed);
}

#[test]
fn a_run_is_stuck_when_its_chat_is_quiet_for_too_long_or_a_day_old() {
    let mut store = Store::open(tempdir()).unwrap();
    let id = RuleId::new();
    let machine = crate::MachineId::new();
    let rule: AutomationRule = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "Triage",
        "trigger": {"kind": "schedule", "every_minutes": 15},
        "harness": "claude",
        "workspace": "/tmp/w",
        "machine": machine,
        "task": "Look at the issues.",
        "created_at": 1,
        "updated_at": 1
    }))
    .unwrap();
    store.save_rule(rule).unwrap();
    let run = store.begin_rule_run(&id).unwrap();
    let mut chat = session();
    chat.status = SessionStatus::Working;
    let chat_id = chat.id;
    store
        .append(chat_id, EventPayload::SessionCreated { session: chat })
        .unwrap();
    store.attach_rule_chat(&id, run, chat_id).unwrap();

    let minute = 60_000;
    let start = crate::now_ms();
    let why = |store: &Store, at: i64| store.stuck_rule_runs(at, &[]).pop().map(|run| run.why);
    assert_eq!(why(&store, start + 119 * minute), None);
    let quiet = store.stuck_rule_runs(start + 121 * minute, &[]);
    assert_eq!((quiet[0].rule, quiet[0].run), (id, run));
    assert_eq!(quiet[0].chat, Some(chat_id));
    assert_eq!(quiet[0].why, "Stopped: nothing happened for 2 hours.");
    assert_eq!(quiet[0].quiet, [chat_id]);

    // RMA goes on with it when its App's limit is over.
    let limited = store.state.sessions.get_mut(&chat_id).unwrap();
    limited.limit = Some(
        serde_json::from_value(serde_json::json!({
            "harness": "claude", "since": 1, "next": {"at": 2, "text": "continue"}
        }))
        .unwrap(),
    );
    assert_eq!(why(&store, start + 121 * minute), None);
    store.state.sessions.get_mut(&chat_id).unwrap().limit = None;

    // The computer slept for an hour of it.
    let slept = [(start + 30 * minute, start + 90 * minute)];
    let awake = |at: i64| store.stuck_rule_runs(at, &slept).len();
    assert_eq!(awake(start + 179 * minute), 0);
    assert_eq!(awake(start + 181 * minute), 1);

    // The rule says how long. A chat that still works is left alone.
    let mut rule = store.rule(&id).unwrap().clone();
    rule.quiet_minutes = Some(30);
    store.save_rule(rule).unwrap();
    let late = start + 5 * 60 * minute;
    assert!(why(&store, late).is_some());
    store.state.sessions.get_mut(&chat_id).unwrap().updated_at = late - minute;
    assert_eq!(why(&store, late), None);

    // An approval nobody gives is no work.
    let waiting = store.state.sessions.get_mut(&chat_id).unwrap();
    waiting.status = SessionStatus::Waiting;
    assert_eq!(
        why(&store, late + 31 * minute).as_deref(),
        Some("Stopped: it waited for an answer for 30 minutes.")
    );

    // Nothing goes on for more than a day.
    let day = start + 24 * 60 * minute + minute;
    store.state.sessions.get_mut(&chat_id).unwrap().updated_at = day;
    assert_eq!(why(&store, day).as_deref(), Some("Stopped after 24 hours."));
    assert!(store.stuck_rule_runs(day, &[])[0].quiet.is_empty());

    // A run that has ended is not stuck.
    store.fail_rule_run(&id, run, "Stopped.").unwrap();
    assert_eq!(why(&store, day), None);
    assert!(store.begin_rule_run(&id).is_ok(), "the next run can start");
}

/// A webhook is tried again when its chat's App did not start. Each try left a
/// chat with nothing in it.
#[test]
fn only_a_chat_that_failed_before_a_word_was_said_is_forgotten() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut add = |status: SessionStatus, text: Option<&str>| {
        let mut chat = session();
        chat.status = status;
        let id = chat.id;
        let made = EventPayload::SessionCreated { session: chat };
        store.append(id, made).unwrap();
        if let Some(text) = text {
            let message = crate::model::ChatMessage {
                id: "m".into(),
                turn: 0,
                role: crate::MessageRole::User,
                text: text.into(),
                origin: None,
                by: None,
                images: Vec::new(),
                media: Vec::new(),
            };
            store
                .append(id, EventPayload::MessageAdded { message })
                .unwrap();
        }
        id
    };
    let empty = add(SessionStatus::Failed, None);
    let kept = [
        add(SessionStatus::Failed, Some("hello")),
        add(SessionStatus::Idle, None),
    ];
    assert!(store.forget_unused(&empty).unwrap());
    assert!(store.session(&empty).is_err());
    for chat in kept {
        assert!(!store.forget_unused(&chat).unwrap());
        assert!(store.session(&chat).is_ok());
    }
}

#[test]
fn a_private_chat_is_deleted_only_once_it_is_down() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let mut stopped = session();
    stopped.status = SessionStatus::Stopped;
    let mut running = session();
    running.status = SessionStatus::Idle;
    let mut synced = session();
    synced.status = SessionStatus::Stopped;
    synced.executor = Some(DeviceId::new());
    let (gone, kept) = (stopped.id, [running.id, synced.id]);
    for chat in [stopped, running, synced] {
        let made = EventPayload::SessionCreated {
            session: chat.clone(),
        };
        store.append(chat.id, made).unwrap();
    }
    assert!(store.delete_private(&gone).unwrap());
    assert!(store.session(&gone).is_err());
    assert!(!store.tombstoned(&gone), "no other device ever knew of it");
    assert!(!store.delete_private(&gone).unwrap());
    for chat in kept {
        assert!(!store.delete_private(&chat).unwrap());
        assert!(store.session(&chat).is_ok());
    }
    drop(store);
    assert!(Store::open(dir).unwrap().session(&gone).is_err());
}

fn stopped_chat(store: &mut Store) -> SessionId {
    let mut chat = session();
    chat.status = SessionStatus::Stopped;
    let id = chat.id;
    store
        .append(id, EventPayload::SessionCreated { session: chat })
        .unwrap();
    id
}

#[test]
fn a_deleted_chat_whose_files_stayed_does_not_come_back() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let id = stopped_chat(&mut store);
    let folder = session_dir(&dir, &id);
    // RMA stopped after it had saved the removal, before the files went.
    store.forget_session(&id);
    store.persist().unwrap();
    drop(store);
    assert!(folder.join("events.jsonl").is_file());
    let mut store = Store::open(dir.clone()).unwrap();
    assert!(store.session(&id).is_err());
    assert!(!folder.exists(), "what was left went at the start");

    // The same chat may come back from another device, with a log of its own.
    store.state.removed.insert(id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("events.jsonl"), "left over\n").unwrap();
    let mut chat = session();
    chat.id = id;
    store
        .append(id, EventPayload::SessionCreated { session: chat })
        .unwrap();
    assert_eq!(store.events_after(&id, None).unwrap().len(), 1);
    drop(store);
    assert!(Store::open(dir).unwrap().session(&id).is_ok());
}

#[test]
fn no_files_go_before_the_removal_is_saved() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let id = stopped_chat(&mut store);
    // A folder with something in it can't be replaced by the state file.
    let state = dir.join("state.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir_all(state.join("in-the-way")).unwrap();
    assert!(store.delete_private(&id).is_err());
    assert!(session_dir(&dir, &id).join("events.jsonl").is_file());
}

pub(super) fn session() -> Session {
    Session {
        app_account_id: None,
        id: SessionId::new(),
        harness: "claude".into(),
        workspace: Some("/tmp/w".into()),
        status: SessionStatus::Starting,
        model: None,
        endpoint_id: None,
        effort: None,
        permission_mode: None,
        harness_session_ref: None,
        created_at: 0,
        updated_at: 0,
        last_prompt_at: None,
        last_error: None,
        next_turn: 1,
        fast: false,
        approved_tools: Vec::new(),
        executor: None,
        title: None,
        title_source: None,
        queue: Vec::new(),
        queue_paused: false,
        mentioned_chats: Vec::new(),
        carry_transcript: None,
        next_app: None,
        bot_id: None,
        participant_bot_ids: Vec::new(),
        brief_mode: None,
        started_by: None,
        rule_id: None,
        imported_from: None,
        pinned: false,
        limit: None,
        moved_to: None,
        moving_to: None,
        parent: None,
    }
}

fn decision(session: &Session) -> Decision {
    Decision {
        id: DecisionId::new(),
        session_id: session.id,
        turn: 1,
        kind: DecisionKind::Approval,
        state: DecisionState::Pending,
        harness_request: serde_json::json!({"tool_name": "Bash", "input": {"command": "ls"}}),
        harness_ref: Some("cr-1".into()),
        tool_name: Some("Bash".into()),
        options: vec![
            DecisionOption {
                id: "allow".into(),
                label: "Allow".into(),
            },
            DecisionOption {
                id: "deny".into(),
                label: "Deny".into(),
            },
        ],
        created_at: 0,
        answer: None,
    }
}

#[test]
fn mcp_servers_saved_under_the_old_plugins_name_still_load() {
    // Before the plugin system took the name, MCP servers were saved
    // as `plugins` in state.json. Such a file must still load them -
    // and the next save writes the new name.
    let dir = tempdir();
    std::fs::create_dir_all(&dir).unwrap();
    let machine = MachineId::new();
    let entry = serde_json::json!({
        "id": "custom-docs@m",
        "name": "docs",
        "detail": "search the docs",
        "command": "docs-mcp --stdio",
        "machine": machine,
        "needs_key": false,
        "created_at": 0,
        "updated_at": 0,
    });
    let state = serde_json::json!({
        "sessions": {}, "decisions": {}, "receipts": {},
        "plugins": {"custom-docs@m": entry},
    });
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    let mut store = Store::open(dir.clone()).unwrap();
    assert_eq!(store.mcp_servers().len(), 1);
    assert_eq!(store.mcp_server("custom-docs@m").unwrap().name, "docs");
    store
        .set_mcp_server_enabled("custom-docs@m", false)
        .unwrap();
    let saved = std::fs::read_to_string(dir.join("state.json")).unwrap();
    assert!(saved.contains("\"mcp_servers\""), "{saved}");
    assert!(!saved.contains("\"plugins\""), "{saved}");
}

#[test]
fn plugins_installed_before_marketplaces_are_filed_under_local() {
    // The first plugin builds keyed an install by its bare name and
    // knew no marketplaces. Such a state loads with each one filed as
    // name@local, so a marketplace's plugin of the same name can sit
    // beside it.
    let dir = tempdir();
    std::fs::create_dir_all(&dir).unwrap();
    let plugin = serde_json::json!({
        "name": "toy",
        "runtime": "process",
        "powers": ["run_programs"],
        "source": {"kind": "folder", "path": "/somewhere/toy"},
        "scope": "machine",
        "enabled": true,
        "installed_at": 1,
        "updated_at": 1,
    });
    let state = serde_json::json!({
        "sessions": {}, "decisions": {}, "receipts": {},
        "installed_plugins": {"toy": plugin},
    });
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    let store = Store::open(dir.clone()).unwrap();
    let toy = store.installed_plugin("toy@local").unwrap();
    assert_eq!(toy.marketplace, "local");
    assert!(store.installed_plugin("toy").is_err());
    let saved = std::fs::read_to_string(dir.join("state.json")).unwrap();
    assert!(saved.contains("\"toy@local\""), "{saved}");
}

fn installed(name: &str, scope: PluginScope, project: Option<ProjectId>) -> InstalledPlugin {
    InstalledPlugin {
        name: name.into(),
        marketplace: "local".into(),
        resolved: None,
        command: None,
        version: None,
        description: None,
        runtime: crate::model::PluginRuntime::Wasm,
        powers: vec![crate::model::PluginPower::AgentTools],
        source: crate::model::PluginSource::Folder {
            path: "/somewhere".into(),
        },
        scope,
        project,
        contributes: crate::model::PluginContributions {
            tools: vec![crate::model::ToolContribution {
                name: "shout".into(),
                description: "upper-case a line".into(),
                input_schema: serde_json::json!({"type": "object"}),
                read_only: true,
                timeout_secs: None,
            }],
            ..Default::default()
        },
        harness: None,
        enabled: true,
        installed_at: 1,
        updated_at: 1,
    }
}

#[test]
fn plugins_installed_before_scopes_and_contributions_still_load() {
    // A store written by the build that had one scope and no
    // `contributes` or `project`: the same record JSON, with only what
    // that build wrote. It loads as a machine install that adds
    // nothing, under the same id - and a harness plugin's record, which
    // already named its harness, shows it as what it contributes.
    let dir = tempdir();
    let content = serde_json::json!({
        "name": "notes",
        "marketplace": "openremote",
        "runtime": "content",
        "powers": [],
        "source": {"kind": "folder", "path": "/somewhere/notes"},
        "scope": "machine",
        "enabled": false,
        "installed_at": 7,
        "updated_at": 8,
    });
    let driver = serde_json::json!({
        "name": "freebuff",
        "marketplace": "local",
        "runtime": "process",
        "powers": ["run_programs", "network"],
        "source": {"kind": "folder", "path": "/somewhere/freebuff"},
        "scope": "machine",
        "harness": {"id": "freebuff", "name": "Freebuff"},
        "enabled": true,
        "installed_at": 1,
        "updated_at": 1,
    });
    let state = serde_json::json!({
        "sessions": {}, "decisions": {}, "receipts": {},
        "installed_plugins": {"notes@openremote": content, "freebuff@local": driver},
    });
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    let store = Store::open(dir.clone()).unwrap();
    let notes = store.installed_plugin("notes@openremote").unwrap();
    assert_eq!(notes.scope, PluginScope::Machine);
    assert_eq!(notes.project, None);
    assert!(notes.contributes.is_empty());
    assert!(!notes.enabled);
    assert_eq!((notes.installed_at, notes.updated_at), (7, 8));
    let freebuff = store.installed_plugin("freebuff@local").unwrap();
    assert_eq!(freebuff.powers.len(), 2);
    assert_eq!(
        freebuff.contributes.harnesses,
        vec![freebuff.harness.clone().unwrap()]
    );
    assert!(freebuff.contributes.tools.is_empty());
    drop(store);
    // The next open reads what was saved, and the backfill holds still.
    let again = Store::open(dir).unwrap();
    assert_eq!(
        again
            .installed_plugin("freebuff@local")
            .unwrap()
            .contributes
            .harnesses
            .len(),
        1
    );
}

#[test]
fn a_plugin_installed_for_a_project_keeps_it_and_two_projects_sit_side_by_side() {
    let dir = tempdir();
    let (one, two) = (ProjectId::new(), ProjectId::new());
    let mut store = Store::open(dir.clone()).unwrap();
    store
        .put_installed_plugin(installed("shout", PluginScope::Machine, None))
        .unwrap();
    store
        .put_installed_plugin(installed("shout", PluginScope::Project, Some(one)))
        .unwrap();
    store
        .put_installed_plugin(installed("shout", PluginScope::ProjectLocal, Some(two)))
        .unwrap();
    assert_eq!(store.installed_plugins().len(), 3);
    drop(store);
    // Saved and reopened: every record is still under its own id, with
    // its scope, its project and what it contributes.
    let mut store = Store::open(dir).unwrap();
    let machine = store.installed_plugin("shout@local").unwrap();
    assert_eq!(
        (machine.scope, machine.project),
        (PluginScope::Machine, None)
    );
    let repo = store
        .installed_plugin(&format!("shout@local~{one}"))
        .unwrap();
    assert_eq!(
        (repo.scope, repo.project),
        (PluginScope::Project, Some(one))
    );
    assert_eq!(repo.contributes.tools[0].name, "shout");
    let local = store
        .installed_plugin(&format!("shout@local~{two}"))
        .unwrap();
    assert_eq!(
        (local.scope, local.project),
        (PluginScope::ProjectLocal, Some(two))
    );
    // Turning one off leaves the others, and removing one is by its id.
    store
        .set_installed_plugin_enabled(&format!("shout@local~{one}"), false)
        .unwrap();
    assert!(store.installed_plugin("shout@local").unwrap().enabled);
    store
        .remove_installed_plugin(&format!("shout@local~{two}"))
        .unwrap();
    assert_eq!(store.installed_plugins().len(), 2);
}

#[test]
fn a_project_install_without_its_project_is_refused() {
    // It would take the plain id, the one this machine's own install
    // of the plugin has, and replace that record.
    let mut store = Store::open(tempdir()).unwrap();
    store
        .put_installed_plugin(installed("shout", PluginScope::Machine, None))
        .unwrap();
    for scope in [PluginScope::Project, PluginScope::ProjectLocal] {
        let err = store
            .put_installed_plugin(installed("shout", scope, None))
            .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err}");
    }
    assert_eq!(
        store.installed_plugin("shout@local").unwrap().scope,
        PluginScope::Machine
    );
}

fn global(name: &str, at: i64, by: Option<DeviceId>) -> GlobalPluginRecord {
    GlobalPluginRecord {
        name: name.into(),
        marketplace: "local".into(),
        version: None,
        description: None,
        runtime: crate::model::PluginRuntime::Wasm,
        powers: vec![crate::model::PluginPower::AgentTools],
        source: crate::model::PluginSource::Folder {
            path: "/somewhere".into(),
        },
        resolved: "abc".into(),
        archive: None,
        at,
        by,
        removed: false,
    }
}

#[test]
fn this_devices_own_word_replaces_the_record_and_a_removal_turns_off_without_a_new_time() {
    let mut store = Store::open(tempdir()).unwrap();
    // A record from the future (a peer's clock) is held; this device's
    // own write still replaces it.
    store
        .merge_global_plugin(global("shout", 9_000, None))
        .unwrap();
    store.put_global_plugin(global("shout", 10, None)).unwrap();
    assert_eq!(store.global_plugin("shout@local").unwrap().at, 10);
    // Turned off for another device's removal: the time it was installed
    // or updated here is kept, so the removal still reads as newer.
    let mut here = installed("shout", PluginScope::Global, None);
    here.updated_at = 5;
    store.put_installed_plugin(here).unwrap();
    let off = store
        .turn_off_installed_plugin_keeping_time("shout@local")
        .unwrap();
    assert!(!off.enabled);
    assert_eq!(off.updated_at, 5);
}

#[test]
fn the_accounts_global_records_keep_the_latest_write_and_survive_a_reopen() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    assert!(
        store
            .merge_global_plugin(global("shout", 10, None))
            .unwrap()
    );
    // An older write is not kept; a newer one is.
    assert!(!store.merge_global_plugin(global("shout", 5, None)).unwrap());
    let mut later = global("shout", 20, None);
    later.removed = true;
    assert!(store.merge_global_plugin(later).unwrap());
    // The same moment from two devices settles the same way on both.
    let (a, b) = (DeviceId::new(), DeviceId::new());
    let (low, high) = if a.to_string() < b.to_string() {
        (a, b)
    } else {
        (b, a)
    };
    assert!(
        store
            .merge_global_plugin(global("other", 30, Some(low)))
            .unwrap()
    );
    assert!(
        store
            .merge_global_plugin(global("other", 30, Some(high)))
            .unwrap()
    );
    assert!(
        !store
            .merge_global_plugin(global("other", 30, Some(low)))
            .unwrap()
    );
    drop(store);
    let store = Store::open(dir).unwrap();
    assert!(store.global_plugin("shout@local").unwrap().removed);
    assert_eq!(store.global_plugin("other@local").unwrap().by, Some(high));
    assert_eq!(store.global_plugins().len(), 2);
    // Records are the account's word, not an install: nothing here.
    assert!(store.installed_plugins().is_empty());
}

#[test]
fn turning_a_plugin_off_never_changes_what_the_user_approved() {
    // powers, scope, project and contributes are the install record: the
    // store's other writes to the record leave them as they were.
    let dir = tempdir();
    let project = ProjectId::new();
    let mut store = Store::open(dir).unwrap();
    let before = installed("shout", PluginScope::Project, Some(project));
    let id = before.id();
    store.put_installed_plugin(before.clone()).unwrap();
    let after = store.set_installed_plugin_enabled(&id, false).unwrap();
    assert!(!after.enabled);
    assert_eq!(after.powers, before.powers);
    assert_eq!((after.scope, after.project), (before.scope, before.project));
    assert_eq!(after.contributes, before.contributes);
}

#[test]
fn a_seeded_marketplace_the_user_removed_stays_removed() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let record = MarketplaceRecord {
        name: "openremote".into(),
        source: crate::model::MarketplaceSource::Github {
            repo: "morewebs/OpenRemote-plugins".into(),
            reference: None,
        },
        enabled: true,
        removable: false,
        owner: None,
        description: None,
        plugin_count: 0,
        added_at: 0,
        refreshed_at: None,
        error: None,
        heads: Default::default(),
    };
    assert!(store.seed_marketplace(record.clone()).unwrap());
    assert!(!store.seed_marketplace(record.clone()).unwrap());
    store.remove_marketplace("openremote").unwrap();
    drop(store);
    let mut store = Store::open(dir).unwrap();
    assert!(!store.seed_marketplace(record).unwrap());
    assert!(store.marketplace("openremote").is_err());
}

#[test]
fn a_worker_keeps_its_place_in_the_tree_through_updates_from_older_devices() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut worker = session();
    worker.parent = Some(crate::model::ParentLink {
        chat: SessionId::new(),
        depth: 1,
        role: Some("worker".into()),
        brief: "fix the parser".into(),
        spawned_at: 1,
        start_id: None,
        workspace_mode: None,
        worktree_branch: None,
        worktree_base: None,
        worktree_repo: None,
        device: None,
    });
    store
        .append(
            worker.id,
            EventPayload::SessionCreated {
                session: worker.clone(),
            },
        )
        .unwrap();
    // A device that predates teams writes its copy without the field.
    let mut raw = serde_json::to_value(&worker).unwrap();
    raw.as_object_mut().unwrap().remove("parent");
    let older: Session = serde_json::from_value(raw).unwrap();
    assert!(older.parent.is_none());
    store
        .append(worker.id, EventPayload::SessionUpdated { session: older })
        .unwrap();
    assert_eq!(store.session(&worker.id).unwrap().parent, worker.parent);
}

#[test]
fn a_chats_browser_use_is_kept_and_never_taken_back() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    assert!(!store.browser_used(&s.id));
    store.note_browser_used(&s.id).unwrap();
    // An update to the chat leaves it on.
    store
        .append(s.id, EventPayload::SessionUpdated { session: s.clone() })
        .unwrap();
    assert!(store.browser_used(&s.id));
    // It is this device's own fact: the chat as it travels to the
    // user's other devices (in its events) does not carry it.
    let shared = serde_json::to_string(store.session(&s.id).unwrap()).unwrap();
    assert!(!shared.contains("browser"), "{shared}");
    drop(store);
    let mut store = Store::open(dir).unwrap();
    assert!(store.browser_used(&s.id));
    // A chat that is gone takes it along.
    store.forget_session(&s.id);
    assert!(!store.browser_used(&s.id));
}

#[test]
fn events_round_trip_through_the_log() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store
        .append(
            s.id,
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            },
        )
        .unwrap();
    store
        .append(
            s.id,
            EventPayload::MessageAdded {
                message: crate::model::ChatMessage {
                    id: "m1".into(),
                    turn: 1,
                    role: crate::model::MessageRole::Assistant,
                    text: "hi".into(),
                    origin: None,
                    by: None,
                    images: Vec::new(),
                    media: Vec::new(),
                },
            },
        )
        .unwrap();

    let store = Store::open(dir).unwrap();
    let all = store.events_after(&s.id, None).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].kind(), "session.created");
    assert_eq!(all[1].kind(), "session.status_changed");
    assert!(
        serde_json::to_string(&all[2].payload)
            .unwrap()
            .contains("hi")
    );
    // resume boundary: a client holding seq 1 gets only the tail
    assert_eq!(store.events_after(&s.id, Some(1)).unwrap().len(), 1);
}

#[test]
fn retiring_a_decision_emits_nothing_and_blocks_late_answers() {
    let dir = tempdir();
    let mut store = Store::open(dir).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    let d = decision(&s);
    let d_id = d.id;
    store
        .append(s.id, EventPayload::DecisionRequested { decision: d })
        .unwrap();
    let before = store.events_after(&s.id, None).unwrap().len();

    let retired = store.retire_pending(&s.id).unwrap();
    assert_eq!(retired, 1);
    // The contract: no event is invented for the retirement.
    assert_eq!(store.events_after(&s.id, None).unwrap().len(), before);
    assert_eq!(store.decision(&d_id).unwrap().state, DecisionState::Retired);
}

#[test]
fn a_crashed_session_fails_on_reopen_and_its_decisions_retire() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store
        .append(
            s.id,
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            },
        )
        .unwrap();
    let d = decision(&s);
    let d_id = d.id;
    store
        .append(s.id, EventPayload::DecisionRequested { decision: d })
        .unwrap();
    drop(store);

    let reopened = Store::open(dir).unwrap();
    let loaded = reopened.session(&s.id).unwrap();
    assert_eq!(loaded.status, SessionStatus::Failed);
    assert_eq!(loaded.last_error.as_deref(), Some("daemon restart"));
    assert_eq!(
        reopened.decision(&d_id).unwrap().state,
        DecisionState::Retired
    );
}

/// A lead waits for its workers' reports, and one cut off by a crash sends
/// none.
#[test]
fn a_restart_tells_a_lead_which_workers_it_cut_off() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let lead = session();
    let worker_of = |title: &str| {
        let mut worker = session();
        worker.title = Some(title.into());
        worker.parent = Some(
            serde_json::from_value(serde_json::json!({
                "chat": lead.id, "depth": 1, "brief": "work", "spawned_at": 1
            }))
            .unwrap(),
        );
        worker
    };
    let (busy, idle) = (worker_of("Busy"), worker_of("Idle"));
    for (chat, status) in [
        (&lead, SessionStatus::Idle),
        (&busy, SessionStatus::Working),
        (&idle, SessionStatus::Idle),
    ] {
        let created = EventPayload::SessionCreated {
            session: chat.clone(),
        };
        let now = EventPayload::SessionStatusChanged {
            status,
            reason: None,
        };
        store.append_batch(chat.id, vec![created, now]).unwrap();
    }
    drop(store);

    let store = Store::open(dir.clone()).unwrap();
    let told = store.session(&lead.id).unwrap();
    assert!(told.queue_paused);
    assert_eq!(told.queue.len(), 1, "{:?}", told.queue);
    assert!(told.queue[0].text.contains("\"Busy\""), "{:?}", told.queue);
    assert_eq!(told.queue[0].origin.as_ref().unwrap().chat, busy.id);
    drop(store);
    let again = Store::open(dir).unwrap();
    assert_eq!(again.session(&lead.id).unwrap().queue.len(), 1, "said once");
}

/// A lead on another machine reads it in the worker's own chat, which that
/// machine has a copy of.
#[test]
fn a_restart_tells_a_lead_elsewhere_in_the_workers_chat() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let (me, there) = (crate::DeviceId::new(), crate::DeviceId::new());
    store.set_this_device(Some(me)).unwrap();
    let worker_of = |turns: u64| {
        let mut worker = session();
        worker.title = Some("Far".into());
        worker.executor = Some(me);
        worker.next_turn = turns;
        worker.parent = Some(
            serde_json::from_value(serde_json::json!({
                "chat": SessionId::new(), "depth": 1, "brief": "work", "spawned_at": 1,
                "device": there
            }))
            .unwrap(),
        );
        worker
    };
    // One at work, one that waits for more, and one still without its brief.
    let (busy, idle, starting) = (worker_of(1), worker_of(1), worker_of(0));
    for (chat, status) in [
        (&busy, SessionStatus::Working),
        (&idle, SessionStatus::Idle),
        (&starting, SessionStatus::Starting),
    ] {
        let created = EventPayload::SessionCreated {
            session: chat.clone(),
        };
        let now = EventPayload::SessionStatusChanged {
            status,
            reason: None,
        };
        store.append_batch(chat.id, vec![created, now]).unwrap();
    }
    drop(store);

    // Once is enough, however often RMA starts again.
    drop(Store::open(dir.clone()).unwrap());
    let store = Store::open(dir).unwrap();
    let told = |chat: &Session| {
        let events = store.events_after(&chat.id, None).unwrap();
        let mut told = Vec::new();
        for event in events {
            if let EventPayload::WorkerReport { text, note, .. } = event.payload {
                assert!(!note);
                told.push(text);
            }
        }
        told
    };
    assert_eq!(told(&busy).len(), 1);
    assert!(told(&busy)[0].contains("cut off"), "{:?}", told(&busy));
    assert_eq!(told(&starting).len(), 1);
    assert!(told(&idle).is_empty());
}

/// No turn of a chat that is down will end and send its queue on. Held, the
/// chat offers to.
#[test]
fn a_restart_holds_the_queue_of_every_chat_that_is_down() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let waiting = |text: &str| crate::model::QueuedMessage {
        id: text.into(),
        text: text.into(),
        at: 1,
        origin: None,
        by: None,
        images: Vec::new(),
    };
    let mut ids = Vec::new();
    for status in [
        SessionStatus::Working,
        SessionStatus::Idle,
        SessionStatus::Stopped,
    ] {
        let s = session();
        ids.push(s.id);
        let queue = vec![waiting("next")];
        for payload in [
            EventPayload::SessionCreated { session: s.clone() },
            EventPayload::QueueChanged {
                queue,
                paused: false,
            },
            EventPayload::SessionStatusChanged {
                status,
                reason: None,
            },
        ] {
            store.append(s.id, payload).unwrap();
        }
    }
    drop(store);

    let reopened = Store::open(dir).unwrap();
    for id in ids {
        let chat = reopened.session(&id).unwrap();
        assert!(!chat.status.is_alive());
        assert_eq!(chat.queue.len(), 1);
        assert!(chat.queue_paused, "{:?}", chat.status);
    }
}

#[test]
fn a_chats_pictures_reload_by_hash_and_go_when_the_chat_does() {
    let dir = tempdir();
    let sha = "b".repeat(64);
    let s = session();
    {
        let mut store = Store::open(dir.clone()).unwrap();
        store
            .blobs()
            .put(&sha, "image/png", b"the picture", s.id)
            .unwrap();
        let mut message = user_message(1, "");
        if let EventPayload::MessageAdded { message } = &mut message {
            message.images = vec![crate::ImageRef {
                blob: sha.clone(),
                mime: "image/png".into(),
            }];
        }
        store
            .append_batch(
                s.id,
                vec![EventPayload::SessionCreated { session: s.clone() }, message],
            )
            .unwrap();
        // The log names the picture; its bytes are not in it.
        let raw = fs::read_to_string(store.event_log(&s.id)).unwrap();
        assert!(raw.contains(&sha) && !raw.contains("the picture"));
        // A message of pictures alone names nothing.
        assert_eq!(store.session(&s.id).unwrap().title, None);
    }

    let mut store = Store::open(dir).unwrap();
    let events = store.events_after(&s.id, None).unwrap();
    let images = events
        .iter()
        .find_map(|e| match &e.payload {
            EventPayload::MessageAdded { message } => Some(message.images.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(images[0].blob, sha);
    assert_eq!(
        store.blobs().get(&sha).unwrap(),
        Some(("image/png".to_string(), b"the picture".to_vec()))
    );

    let stone = Tombstone {
        at: 1,
        by: DeviceId::new(),
    };
    store.tombstone(s.id, stone).unwrap();
    assert_eq!(store.blobs().get(&sha).unwrap(), None);
}

fn user_message(turn: u64, text: &str) -> EventPayload {
    EventPayload::MessageAdded {
        message: crate::model::ChatMessage {
            id: format!("m{turn}"),
            turn,
            role: MessageRole::User,
            text: text.into(),
            origin: None,
            by: None,
            images: Vec::new(),
            media: Vec::new(),
        },
    }
}

fn prompted_at(store: &Store, id: &SessionId) -> Option<i64> {
    store.session(id).unwrap().last_prompt_at
}

#[test]
fn only_the_users_own_message_moves_the_last_prompt() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut s = session();
    s.status = SessionStatus::Idle;
    let created = EventPayload::SessionCreated { session: s.clone() };
    store.append(s.id, created).unwrap();
    assert_eq!(prompted_at(&store, &s.id), None);

    let sent = store.append(s.id, user_message(1, "hello")).unwrap();
    let at = prompted_at(&store, &s.id);
    assert_eq!(at, sent.at);
    assert!(at.is_some());

    // The App's work, its reply and another agent's message are not the user.
    std::thread::sleep(std::time::Duration::from_millis(3));
    let mut reply = user_message(1, "done");
    if let EventPayload::MessageAdded { message } = &mut reply {
        message.role = MessageRole::Assistant;
    }
    let mut report = user_message(2, "the tests pass");
    if let EventPayload::MessageAdded { message } = &mut report {
        message.origin = Some(crate::model::Origin {
            kind: "agent".into(),
            chat: SessionId::new(),
            title: "Worker".into(),
            report: true,
            note: false,
            message: None,
        });
    }
    let working = EventPayload::SessionStatusChanged {
        status: SessionStatus::Working,
        reason: None,
    };
    store
        .append_batch(s.id, vec![working, reply, report])
        .unwrap();
    assert_eq!(prompted_at(&store, &s.id), at);
    assert!(store.session(&s.id).unwrap().updated_at > at.unwrap());

    // An update written before the last message does not take it back.
    let update = EventPayload::SessionUpdated { session: s.clone() };
    store.append(s.id, update).unwrap();
    assert_eq!(prompted_at(&store, &s.id), at);
}

#[test]
fn a_queued_message_counts_once_when_it_is_written() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut s = session();
    s.status = SessionStatus::Working;
    let created = EventPayload::SessionCreated { session: s.clone() };
    store.append(s.id, created).unwrap();
    let queue = |queue: Vec<crate::model::QueuedMessage>| EventPayload::QueueChanged {
        queue,
        paused: false,
    };
    let waiting = crate::model::QueuedMessage {
        id: "q".into(),
        text: "and then this".into(),
        at: 5_000,
        origin: None,
        by: None,
        images: Vec::new(),
    };
    store.append(s.id, queue(vec![waiting])).unwrap();
    assert_eq!(prompted_at(&store, &s.id), Some(5_000));

    // The reply ends and the message goes in: nobody sent anything now.
    store
        .append_batch(
            s.id,
            vec![queue(Vec::new()), user_message(2, "and then this")],
        )
        .unwrap();
    assert_eq!(prompted_at(&store, &s.id), Some(5_000));

    // The same words typed again are a new message.
    let again = user_message(3, "and then this");
    store.append(s.id, again).unwrap();
    assert!(prompted_at(&store, &s.id) > Some(5_000));
}

#[test]
fn copied_messages_were_not_sent_now() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut s = session();
    s.status = SessionStatus::Stopped;
    let created = EventPayload::SessionCreated { session: s.clone() };
    store
        .append_batch(s.id, vec![created, user_message(1, "from an export")])
        .unwrap();
    assert_eq!(prompted_at(&store, &s.id), None);
}

/// The raw log of a chat, as a peer would receive it.
fn log_values(store: &Store, id: &SessionId) -> Vec<serde_json::Value> {
    let (lines, _) = store.raw_range(id, 0, usize::MAX).unwrap();
    lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// A reader who names no place to start is given the end of a long log, not
/// the beginning of it.
#[test]
fn the_tail_of_a_log_is_its_newest_lines_in_order() {
    let mut store = Store::open(tempdir()).unwrap();
    let s = session();
    let mut payloads = vec![EventPayload::SessionCreated { session: s.clone() }];
    payloads.extend((1..20).map(|turn| user_message(turn, "a message")));
    store.append_batch(s.id, payloads).unwrap();
    let seqs = |lines: Vec<String>| -> Vec<u64> {
        lines
            .iter()
            .map(|l| serde_json::from_str::<SeqLine>(l).unwrap().seq)
            .collect()
    };
    let (all, head) = store.raw_tail(&s.id, usize::MAX).unwrap();
    let line = all.last().unwrap().len();
    assert_eq!((seqs(all), head), ((0..20).collect(), 20));
    let (newest, head) = store.raw_tail(&s.id, line * 2).unwrap();
    assert_eq!((seqs(newest), head), (vec![18, 19], 20));
    let (one, _) = store.raw_tail(&s.id, 1).unwrap();
    assert_eq!(seqs(one), [19]);
}

#[test]
fn a_batch_is_one_contiguous_dated_append_and_names_the_chat() {
    let mut store = Store::open(tempdir()).unwrap();
    let s = session();
    let events = store
        .append_batch(
            s.id,
            vec![
                EventPayload::SessionCreated { session: s.clone() },
                user_message(1, "Fix the login redirect loop\nand add a test"),
                EventPayload::MessageDelta {
                    turn: 1,
                    text: "On it".into(),
                },
            ],
        )
        .unwrap();
    assert_eq!(
        events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert!(events.iter().all(|e| e.at.is_some()));
    assert_eq!(
        store.session(&s.id).unwrap().title.as_deref(),
        Some("Fix the login redirect loop")
    );
    assert_eq!(log_values(&store, &s.id).len(), 3);
    assert!(store.append_batch(s.id, vec![]).unwrap().is_empty());
}

#[test]
fn a_workers_report_does_not_name_its_leads_chat() {
    let mut store = Store::open(tempdir()).unwrap();
    let s = session();
    let EventPayload::MessageAdded {
        message: mut report,
    } = user_message(1, "Report from your worker calc: all done")
    else {
        unreachable!()
    };
    report.origin = Some(crate::model::Origin {
        kind: "agent".into(),
        chat: SessionId::new(),
        title: "calc".into(),
        report: true,
        note: false,
        message: None,
    });
    store
        .append_batch(
            s.id,
            vec![
                EventPayload::SessionCreated { session: s.clone() },
                EventPayload::MessageAdded { message: report },
            ],
        )
        .unwrap();
    assert_eq!(store.session(&s.id).unwrap().title, None);
    // The user's own first words still do.
    store
        .append_batch(s.id, vec![user_message(2, "Add a division function")])
        .unwrap();
    assert_eq!(
        store.session(&s.id).unwrap().title.as_deref(),
        Some("Add a division function")
    );
}

#[test]
fn a_copy_grows_only_by_contiguous_replication() {
    let elsewhere = DeviceId::new();
    let mut source = Store::open(tempdir()).unwrap();
    source.set_this_device(Some(elsewhere)).unwrap();
    let mut s = session();
    s.executor = Some(elsewhere);
    source
        .append_batch(
            s.id,
            vec![
                EventPayload::SessionCreated { session: s.clone() },
                user_message(1, "Deploy the site"),
                EventPayload::MessageDelta {
                    turn: 1,
                    text: "Done".into(),
                },
            ],
        )
        .unwrap();
    let mut log = log_values(&source, &s.id);
    // A newer device's event type rides along verbatim.
    log.push(serde_json::json!({
        "seq": 3, "session_id": s.id.to_string(), "type": "future.event", "x": 1
    }));

    let mut copy = Store::open(tempdir()).unwrap();
    copy.set_this_device(Some(DeviceId::new())).unwrap();
    // Out of order: the first event must be session.created at 0.
    assert!(matches!(
        copy.append_replicated(s.id, elsewhere, log[1..].to_vec()),
        Err(StoreError::Gap { have: 0, got: 1 })
    ));
    let done = copy
        .append_replicated(s.id, elsewhere, log[..2].to_vec())
        .unwrap();
    assert_eq!(
        done,
        ReplicaAppend {
            appended: 2,
            head: 2
        }
    );
    // Overlap is skipped; the rest continues the copy.
    let done = copy
        .append_replicated(s.id, elsewhere, log.clone())
        .unwrap();
    assert_eq!(
        done,
        ReplicaAppend {
            appended: 2,
            head: 4
        }
    );
    assert_eq!(
        log_values(&copy, &s.id),
        log,
        "the copy is the log, verbatim"
    );
    let copied = copy.session(&s.id).unwrap();
    assert_eq!(copied.title.as_deref(), Some("Deploy the site"));
    assert!(!copy.executes_here(copied));

    // A copy can't be written to as if it ran here, and the runner's own
    // log never takes replicated events.
    assert!(matches!(
        copy.append(s.id, user_message(2, "hi")),
        Err(StoreError::Conflict(_))
    ));
    assert!(matches!(
        source.append_replicated(s.id, elsewhere, log.clone()),
        Err(StoreError::Conflict(_))
    ));

    // A chat synced after it started opens with no runner named; the
    // copy takes the runner it was pulled for, never "private here".
    let mut later = session();
    later.executor = None;
    let raw = serde_json::to_value(Event {
        seq: 0,
        session_id: later.id,
        at: None,
        actor_device_id: None,
        payload: EventPayload::SessionCreated {
            session: later.clone(),
        },
    })
    .unwrap();
    copy.append_replicated(later.id, elsewhere, vec![raw.clone()])
        .unwrap();
    let taken = copy.session(&later.id).unwrap();
    assert_eq!(taken.executor, Some(elsewhere));
    assert!(!copy.executes_here(taken));
    // And a copy can't be claimed for this device or another runner.
    let me = copy.this_device().unwrap();
    assert!(matches!(
        copy.append_replicated(SessionId::new(), me, vec![raw.clone()]),
        Err(StoreError::Conflict(_))
    ));
    assert!(matches!(
        copy.append_replicated(later.id, DeviceId::new(), vec![raw]),
        Err(StoreError::Conflict(_))
    ));
}

#[test]
fn deletion_is_remembered_and_removal_purges_synced_chats_only() {
    let me = DeviceId::new();
    let mut store = Store::open(tempdir()).unwrap();
    store.set_this_device(Some(me)).unwrap();
    let private = session();
    let mut synced = session();
    synced.executor = Some(me);
    synced.bot_id = Some("scout".into());
    synced.title = Some("Tidy the build".into());
    let mut other = session();
    other.executor = Some(me);
    for s in [&private, &synced, &other] {
        store
            .append(s.id, EventPayload::SessionCreated { session: s.clone() })
            .unwrap();
    }
    let (summaries, _) = store.summaries();
    assert_eq!(summaries.len(), 2, "only synced chats are summarised");
    // A device orders its list by these, so they travel with the row.
    let row = summaries.iter().find(|row| row.id == synced.id).unwrap();
    assert_eq!(row.created_at, synced.created_at);
    assert_eq!(row.last_prompt_at, None);
    assert_eq!(row.bot_id.as_deref(), Some("scout"));
    // And it says what the chat is, or a list would show it without a name
    // until its log is read.
    assert_eq!(row.harness, synced.harness);
    assert_eq!(row.title.as_deref(), Some("Tidy the build"));
    assert_eq!(row.workspace, synced.workspace);
    assert_eq!(row.status, Some(synced.status));

    let stone = Tombstone { at: 1, by: me };
    store.tombstone(other.id, stone).unwrap();
    assert!(store.session(&other.id).is_err());
    assert!(store.tombstoned(&other.id));
    assert!(matches!(
        store.append(
            other.id,
            EventPayload::SessionCreated {
                session: other.clone()
            }
        ),
        Err(StoreError::Conflict(_))
    ));
    assert!(
        !store
            .dir
            .join("sessions")
            .join(other.id.to_string())
            .exists()
    );

    assert_eq!(store.purge_synced().unwrap(), 1);
    assert!(store.session(&synced.id).is_err());
    assert!(store.session(&private.id).is_ok(), "private chats stay");
    assert_eq!(store.this_device(), None);
    assert!(!store.tombstoned(&other.id));
}

#[test]
fn a_restart_reconciles_only_chats_running_here_and_tells_peers() {
    let me = DeviceId::new();
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    store.set_this_device(Some(me)).unwrap();
    let working = EventPayload::SessionStatusChanged {
        status: SessionStatus::Working,
        reason: None,
    };
    let private = session();
    let mut synced = session();
    synced.executor = Some(me);
    for s in [&private, &synced] {
        store
            .append_batch(
                s.id,
                vec![
                    EventPayload::SessionCreated { session: s.clone() },
                    working.clone(),
                ],
            )
            .unwrap();
    }
    // A copy of a chat that is working on another device.
    let elsewhere = DeviceId::new();
    let mut mirrored = session();
    mirrored.executor = Some(elsewhere);
    let log: Vec<serde_json::Value> = [
        EventPayload::SessionCreated {
            session: mirrored.clone(),
        },
        working.clone(),
    ]
    .into_iter()
    .enumerate()
    .map(|(seq, payload)| {
        serde_json::to_value(Event {
            seq: seq as u64,
            session_id: mirrored.id,
            at: Some(1),
            actor_device_id: None,
            payload,
        })
        .unwrap()
    })
    .collect();
    store
        .append_replicated(mirrored.id, elsewhere, log)
        .unwrap();
    drop(store);

    let store = Store::open(dir).unwrap();
    assert_eq!(
        store.session(&private.id).unwrap().status,
        SessionStatus::Failed
    );
    assert_eq!(log_values(&store, &private.id).len(), 2, "private: silent");
    assert_eq!(
        store.session(&synced.id).unwrap().status,
        SessionStatus::Failed
    );
    let synced_log = log_values(&store, &synced.id);
    assert_eq!(synced_log.len(), 3, "synced: the restart is an event");
    assert_eq!(synced_log[2]["reason"], "daemon restart");
    assert_eq!(
        store.session(&mirrored.id).unwrap().status,
        SessionStatus::Working,
        "a copy waits for its runner"
    );
}

#[test]
fn a_torn_log_heals_and_unrecorded_events_are_reapplied() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    let log = store.event_log(&s.id);
    drop(store);
    // The daemon died after writing an event but before state.json, and
    // again in the middle of the next line.
    let unrecorded = serde_json::to_string(&Event {
        seq: 1,
        session_id: s.id,
        at: Some(5),
        actor_device_id: None,
        payload: user_message(1, "Rename the module"),
    })
    .unwrap();
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    write!(file, "{unrecorded}\n{{\"seq\":2,\"sess").unwrap();
    drop(file);

    let mut store = Store::open(dir).unwrap();
    assert!(
        fs::read_to_string(&log).unwrap().ends_with('\n'),
        "torn line cut"
    );
    assert_eq!(
        store.session(&s.id).unwrap().title.as_deref(),
        Some("Rename the module")
    );
    let next = store.append(s.id, user_message(2, "and test it")).unwrap();
    assert_eq!(next.seq, 2, "no sequence number is reused");
}

/// Put a next_seq into state.json directly: the on-disk shape of
/// power loss landing state.json's fsynced rewrite while the log's
/// append was still in flight.
fn force_next_seq(dir: &std::path::Path, id: &SessionId, seq: u64) {
    let path = dir.join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    if state.get("next_seq").is_none() {
        state["next_seq"] = serde_json::json!({});
    }
    state["next_seq"][id.to_string()] = serde_json::json!(seq);
    fs::write(&path, serde_json::to_string(&state).unwrap()).unwrap();
}

#[test]
fn a_state_ahead_of_its_log_rewinds_to_the_log_s_true_tail() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store.append(s.id, user_message(1, "Ship it")).unwrap();
    drop(store);
    // state.json credits the log with five events; the log holds two.
    force_next_seq(&dir, &s.id, 5);
    let mut store = Store::open(dir).unwrap();
    assert_eq!(store.head(&s.id), 2, "rewound to the log's true tail");
    let next = store.append(s.id, user_message(2, "still going")).unwrap();
    assert_eq!(next.seq, 2, "no number is skipped: no gap to wedge a peer");
}

#[test]
fn a_log_that_skips_numbers_is_cut_back_to_its_contiguous_run() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store.append(s.id, user_message(1, "one")).unwrap();
    drop(store);
    // Power loss kept a later page of the log but lost seq 2's, and
    // state.json recorded all of it: the log jumps 1 -> 3.
    let orphan = |seq: u64, text: &str| {
        serde_json::to_string(&Event {
            seq,
            session_id: s.id,
            at: Some(9),
            actor_device_id: None,
            payload: user_message(seq, text),
        })
        .unwrap()
    };
    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(
            dir.join("sessions")
                .join(s.id.to_string())
                .join("events.jsonl"),
        )
        .unwrap();
    writeln!(log, "{}", orphan(3, "lost the middle")).unwrap();
    writeln!(log, "{}", orphan(4, "kept the later page")).unwrap();
    drop(log);
    force_next_seq(&dir, &s.id, 5);

    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(
        store.head(&s.id),
        2,
        "the contiguous run's tail, not the skipped numbers"
    );
    let seqs: Vec<u64> = store
        .events_after(&s.id, None)
        .unwrap()
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(
        seqs,
        vec![0, 1],
        "the gapped lines are cut: a peer pulling never hits a jump"
    );
    // The cut lines are real messages: they wait in a .bad sibling,
    // never deleted.
    let log_dir = dir.join("sessions").join(s.id.to_string());
    let salvaged = fs::read_dir(&log_dir)
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("events.jsonl.bad-")
        })
        .expect("the discarded lines are preserved, not deleted");
    let salvaged = fs::read_to_string(salvaged.path()).unwrap();
    assert_eq!(
        salvaged.lines().count(),
        2,
        "seq 3 and 4 wait in the sibling, verbatim"
    );
    assert!(salvaged.contains("lost the middle"));
    assert!(salvaged.contains("kept the later page"));
    // Reopening the healed store cuts nothing more and never appends
    // the same discarded bytes twice.
    drop(store);
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(store.head(&s.id), 2);
    let again: Vec<u64> = store
        .events_after(&s.id, None)
        .unwrap()
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(again, vec![0, 1]);
    let salvaged_again: Vec<String> = fs::read_dir(&log_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("events.jsonl.bad-")
        })
        .map(|e| fs::read_to_string(e.path()).unwrap())
        .collect();
    assert_eq!(
        salvaged_again
            .iter()
            .map(|s| s.lines().count())
            .sum::<usize>(),
        2,
        "the second open salvaged nothing new"
    );
}

#[test]
fn a_tombstoned_chat_s_orphan_log_stays_dormant_at_open() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store
        .append(s.id, user_message(1, "Delete me everywhere"))
        .unwrap();
    let log = store.event_log(&s.id);
    let log_text = fs::read_to_string(&log).unwrap();
    let id = s.id;
    // Deleted everywhere, but the delete's dir removal half-failed: the
    // log outlives the session record while the tombstone stands.
    store
        .tombstone(
            id,
            Tombstone {
                at: 1,
                by: DeviceId::new(),
            },
        )
        .unwrap();
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, log_text).unwrap();
    // Simulate a state.json that no longer names the chat: the orphan
    // log plus a tombstone entry is what survives.
    let mut state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("state.json")).unwrap()).unwrap();
    state["sessions"]
        .as_object_mut()
        .unwrap()
        .remove(&id.to_string());
    state["next_seq"]
        .as_object_mut()
        .unwrap()
        .remove(&id.to_string());
    fs::write(
        dir.join("state.json"),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();

    let store = Store::open(dir.clone()).unwrap();
    assert!(
        store.session(&id).is_err(),
        "the tombstone wins: a deleted chat never comes back"
    );
    assert!(store.tombstoned(&id));
    assert!(
        store
            .dir
            .join("sessions")
            .join(id.to_string())
            .join("events.jsonl")
            .exists(),
        "the orphan log is left as is, not deleted"
    );
}

#[test]
fn a_corrupt_state_is_quarantined_and_the_logs_re_derive_the_chats() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store
        .append(s.id, user_message(1, "Recover the title"))
        .unwrap();
    drop(store);
    // Disk-full during the rewrite, or external truncation: an
    // unparseable state.json where the daemon boots.
    fs::write(dir.join("state.json"), "{ not json").unwrap();

    let mut store = Store::open(dir.clone()).unwrap();
    let loaded = store.session(&s.id).unwrap();
    assert_eq!(loaded.title.as_deref(), Some("Recover the title"));
    assert_eq!(store.head(&s.id), 2, "the log is the history");
    // The bad file is never deleted; it waits beside the fresh one.
    let bad = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("state.json.bad-")
        })
        .expect("the corrupt state is quarantined, not deleted");
    assert_eq!(fs::read_to_string(bad.path()).unwrap(), "{ not json");
    let next = store.append(s.id, user_message(2, "still works")).unwrap();
    assert_eq!(next.seq, 2);
}

#[test]
fn receipts_are_idempotent_by_request_id() {
    let dir = tempdir();
    let mut store = Store::open(dir).unwrap();
    let r = Receipt {
        request_id: "req-1".into(),
        session_id: None,
        status: crate::model::ReceiptStatus::Completed,
        result: Some(serde_json::json!({"ok": true})),
        error: None,
        updated_at: 1,
    };
    assert!(store.record_receipt(r).unwrap());
    let mut dup = Receipt {
        request_id: "req-1".into(),
        session_id: None,
        status: crate::model::ReceiptStatus::Failed,
        result: None,
        error: Some("late".into()),
        updated_at: 2,
    };
    assert!(!store.record_receipt(dup.clone()).unwrap());
    let stored = store.receipt("req-1").unwrap();
    // the first terminal state wins; the duplicate is not re-executed
    assert_eq!(stored.status, crate::model::ReceiptStatus::Completed);
    dup.status = crate::model::ReceiptStatus::Accepted;
    assert!(!store.record_receipt(dup).unwrap());
    assert_eq!(
        store.receipt("req-1").unwrap().status,
        crate::model::ReceiptStatus::Completed
    );
}

#[test]
fn an_accepted_receipt_progresses_to_its_terminal_state() {
    let dir = tempdir();
    let mut store = Store::open(dir).unwrap();
    let accepted = Receipt {
        request_id: "req-2".into(),
        session_id: None,
        status: crate::model::ReceiptStatus::Accepted,
        result: None,
        error: None,
        updated_at: 1,
    };
    assert!(store.record_receipt(accepted).unwrap());
    let completed = Receipt {
        request_id: "req-2".into(),
        session_id: None,
        status: crate::model::ReceiptStatus::Completed,
        result: Some(serde_json::json!({"delivered": true})),
        error: None,
        updated_at: 2,
    };
    assert!(store.record_receipt(completed).unwrap());
    assert_eq!(
        store.receipt("req-2").unwrap().status,
        crate::model::ReceiptStatus::Completed
    );
    // and a second duplicate of the ORIGINAL accepted form changes nothing
    let again = Receipt {
        request_id: "req-2".into(),
        session_id: None,
        status: crate::model::ReceiptStatus::Accepted,
        result: None,
        error: None,
        updated_at: 3,
    };
    assert!(!store.record_receipt(again).unwrap());
    assert_eq!(
        store.receipt("req-2").unwrap().status,
        crate::model::ReceiptStatus::Completed
    );
}

#[test]
fn receipts_are_bounded_and_recent_ids_stay_idempotent() {
    let dir = tempdir();
    // A state.json straight off an older, unbounded install: more
    // receipts than the cap, which the first open must bound.
    let mut receipts = serde_json::Map::new();
    for i in 0..(RECEIPT_CAP + 2) {
        let receipt = Receipt {
            request_id: format!("old-{i}"),
            session_id: None,
            status: ReceiptStatus::Completed,
            result: None,
            error: None,
            updated_at: i as i64,
        };
        receipts.insert(format!("old-{i}"), serde_json::to_value(receipt).unwrap());
    }
    let state = serde_json::json!({
        "sessions": {},
        "decisions": {},
        "receipts": receipts,
    });
    fs::write(
        dir.join("state.json"),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();

    let mut store = Store::open(dir).unwrap();
    assert!(
        store.receipt("old-0").is_none(),
        "past the cap, the oldest go"
    );
    assert!(store.receipt("old-1").is_none());
    assert!(store.receipt("old-2").is_some(), "a cap's worth stays");
    // One more landing evicts the next oldest, never the recent ones.
    let fresh = Receipt {
        request_id: "new".into(),
        session_id: None,
        status: ReceiptStatus::Completed,
        result: Some(serde_json::json!({"ok": true})),
        error: None,
        updated_at: RECEIPT_CAP as i64 + 100,
    };
    assert!(store.record_receipt(fresh).unwrap());
    assert!(store.receipt("old-2").is_none());
    assert!(store.receipt("old-3").is_some());
    // A recent terminal receipt still dedups: a retry never re-executes.
    let dup = Receipt {
        request_id: "new".into(),
        session_id: None,
        status: ReceiptStatus::Failed,
        result: None,
        error: Some("late".into()),
        updated_at: RECEIPT_CAP as i64 + 101,
    };
    assert!(!store.record_receipt(dup).unwrap());
    assert_eq!(
        store.receipt("new").unwrap().status,
        ReceiptStatus::Completed
    );
}

#[test]
fn this_machine_exists_from_the_first_open_and_keeps_its_id() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let id = store.ensure_this_machine();
    let machine = store.machine(&id).unwrap().clone();
    assert!(machine.this_machine);
    assert_eq!(machine.status, MachineStatus::Online);
    assert_eq!(machine.platform, std::env::consts::OS);

    // Reopen: same machine, same id, no duplicates.
    drop(store);
    let reopened = Store::open(dir).unwrap();
    assert_eq!(reopened.machines().len(), 1);
    assert_eq!(reopened.machine(&id).unwrap().id, id);
}

#[test]
fn added_machines_wait_and_duplicates_are_rejected() {
    let dir = tempdir();
    let mut store = Store::open(dir).unwrap();
    let added = store.create_machine("Build Box", "macos").unwrap();
    assert_eq!(added.status, MachineStatus::Waiting);
    assert_eq!(added.name, "build-box");
    assert!(added.enrollment_token.is_some());
    assert!(!added.this_machine);

    // slug-equal names are duplicates, whatever they were typed as
    assert!(store.create_machine("build  BOX", "linux").is_err());
    assert!(store.create_machine("  ", "linux").is_err());
    assert_eq!(store.machines().len(), 2); // this machine + the waiting one

    // waiting machines go away; this machine never does
    store.remove_machine(&added.id).unwrap();
    assert_eq!(store.machines().len(), 1);
    let this_id = store.ensure_this_machine();
    assert!(store.remove_machine(&this_id).is_err());
}

#[test]
fn presence_folds_into_the_24_hour_band() {
    let mut store = Store::open(tempdir()).unwrap();
    let id = store.ensure_this_machine();

    // present right now: the last slice is up, the rest is history
    let band = store.presence(&id);
    assert_eq!(band.len(), 48);
    assert!(band[47]);

    // marking again within the same half hour changes nothing
    let before = store.presence(&id);
    store.mark_present(&id).unwrap();
    assert_eq!(store.presence(&id), before);

    // a machine that never checked in has an all-down band
    let added = store.create_machine("spare", "linux").unwrap();
    assert!(!store.presence(&added.id).iter().any(|up| *up));
}

#[test]
fn a_folder_registers_once_and_removal_leaves_the_chats_alone() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();

    let project = Project {
        id: crate::ids::ProjectId::new(),
        folders: vec!["/tmp/one".into()],
        created_at: 0,
        updated_at: 0,
    };
    let saved = store.save_project(project).unwrap();
    assert_eq!(saved.folders, vec![std::path::PathBuf::from("/tmp/one")]);
    assert!(saved.updated_at > 0);

    // The same folder in another project is a conflict, whatever the
    // project's other folders are.
    let dup = Project {
        id: crate::ids::ProjectId::new(),
        folders: vec!["/tmp/elsewhere".into(), "/tmp/one".into()],
        created_at: 0,
        updated_at: 0,
    };
    assert!(matches!(
        store.save_project(dup),
        Err(StoreError::Conflict(_))
    ));

    // Removing the project unregisters it; the folder stays registrable
    // again, and a chat in it was never the project's to remove.
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    store.remove_project(&saved.id).unwrap();
    assert!(store.project(&saved.id).is_err());
    assert_eq!(store.session(&s.id).unwrap().workspace, s.workspace);

    // Registered projects persist across a reopen.
    let again = Project {
        id: crate::ids::ProjectId::new(),
        folders: vec!["/tmp/one".into()],
        created_at: 0,
        updated_at: 0,
    };
    let id = again.id;
    store.save_project(again).unwrap();
    drop(store);
    let reopened = Store::open(dir).unwrap();
    assert_eq!(reopened.project(&id).unwrap().folders.len(), 1);
}

pub(super) fn endpoint(id: &str, harness: &str, name: &str) -> ModelEndpoint {
    ModelEndpoint {
        id: id.into(),
        harness: harness.into(),
        name: name.into(),
        base_url: "http://localhost:4000/v1".into(),
        models_path: None,
        default_model: None,
        auth_kind: EndpointAuthKind::Bearer,
        key: Some(EndpointSecret::new("k".into())),
        enabled: true,
        is_default: false,
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn endpoint_records_validate_normalize_and_redact() {
    let mut store = Store::open(tempdir()).unwrap();
    // An unknown harness is refused, not stored.
    let mut bad = endpoint("e-bad", "pi", "Office");
    bad.key = Some(EndpointSecret::new("k".into()));
    assert!(store.put_model_endpoint(bad).is_err());
    // A bearer record without a key is refused.
    let mut nokey = endpoint("e-nokey", "claude", "Office");
    nokey.key = None;
    assert!(store.put_model_endpoint(nokey).is_err());
    // A keyless record carrying a key is refused.
    let mut withkey = endpoint("e-withkey", "claude", "Local");
    withkey.auth_kind = EndpointAuthKind::None;
    assert!(store.put_model_endpoint(withkey).is_err());
    // An address with credentials or another protocol is refused.
    for base in [
        "http://user:pass@localhost:4000/v1",
        "ftp://localhost:4000/v1",
    ] {
        let mut entry = endpoint("e-url", "claude", "Office");
        entry.base_url = base.into();
        assert!(store.put_model_endpoint(entry).is_err(), "{base}");
    }
    // The bar is shape, not reachability: loopback and LAN hosts are
    // allowed, and the trailing slash collapses to one canonical form.
    let mut entry = endpoint("e-1", "claude", "Office");
    entry.base_url = "HTTP://127.0.0.1:4000/v1/".into();
    let saved = store.put_model_endpoint(entry).unwrap();
    assert_eq!(saved.base_url, "http://127.0.0.1:4000/v1");
    // The view carries metadata only: no key material, `has_key` instead.
    let view = saved.view();
    assert!(view.has_key);
    let raw = serde_json::to_string(&view).unwrap();
    assert!(!raw.contains("\"key\""), "{raw}");
    // A duplicate display name on the same harness is refused,
    // whatever the case - another harness may share it.
    let dup = endpoint("e-2", "claude", "office");
    assert!(store.put_model_endpoint(dup).is_err());
    let mut other = endpoint("e-3", "codex", "office");
    other.key = Some(EndpointSecret::new("k".into()));
    assert!(store.put_model_endpoint(other).is_ok());
    // The secret persists in the owner-only state and survives a reopen.
    drop(store);
}

#[test]
fn endpoint_secret_survives_a_reopen_and_views_stay_redacted() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    store
        .put_model_endpoint(endpoint("e-1", "claude", "Office"))
        .unwrap();
    drop(store);
    let reopened = Store::open(dir).unwrap();
    let entry = reopened.model_endpoint("e-1").unwrap();
    assert!(entry.key.as_ref().is_some_and(|k| !k.is_empty()));
    let raw = serde_json::to_string(&entry.view()).unwrap();
    assert!(!raw.contains("\"key\""), "{raw}");
}

#[test]
fn endpoint_defaults_are_exclusive_and_disabled_ones_drop_out() {
    let mut store = Store::open(tempdir()).unwrap();
    store
        .put_model_endpoint(endpoint("e-1", "claude", "One"))
        .unwrap();
    let mut two = endpoint("e-2", "claude", "Two");
    two.is_default = true;
    store.put_model_endpoint(two).unwrap();
    assert_eq!(store.default_model_endpoint("claude").unwrap().id, "e-2");
    assert!(!store.model_endpoint("e-1").unwrap().is_default);
    // Turning the default off drops the default too - a chat created
    // with no pick then runs on the harness's own provider.
    store.set_model_endpoint_enabled("e-2", false).unwrap();
    assert!(store.default_model_endpoint("claude").is_none());
    // A disabled endpoint cannot be named the default.
    assert!(
        store
            .set_model_endpoint_default("claude", Some("e-2"))
            .is_err()
    );
    store.set_model_endpoint_enabled("e-2", true).unwrap();
    store
        .set_model_endpoint_default("claude", Some("e-2"))
        .unwrap();
    assert_eq!(store.default_model_endpoint("claude").unwrap().id, "e-2");
    // Clearing the default leaves the records, resolves none.
    store.set_model_endpoint_default("claude", None).unwrap();
    assert!(store.default_model_endpoint("claude").is_none());
    assert!(
        store
            .resolve_model_endpoint("claude", None)
            .unwrap()
            .is_none()
    );
}

#[test]
fn endpoint_resolution_names_a_record_or_the_default() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut one = endpoint("e-1", "claude", "One");
    one.is_default = true;
    store.put_model_endpoint(one).unwrap();
    store
        .put_model_endpoint(endpoint("e-2", "claude", "Two"))
        .unwrap();
    // Named: the record. Unnamed: the default.
    assert_eq!(
        store
            .resolve_model_endpoint("claude", Some("e-2"))
            .unwrap()
            .unwrap()
            .id,
        "e-2"
    );
    assert_eq!(
        store
            .resolve_model_endpoint("claude", None)
            .unwrap()
            .unwrap()
            .id,
        "e-1"
    );
    // A record of another harness, and a disabled one, refuse with a
    // conflict - never silently the provider.
    store
        .put_model_endpoint(endpoint("e-x", "codex", "X"))
        .unwrap();
    assert!(store.resolve_model_endpoint("claude", Some("e-x")).is_err());
    store.set_model_endpoint_enabled("e-2", false).unwrap();
    assert!(store.resolve_model_endpoint("claude", Some("e-2")).is_err());
    // Unknown ids are not found, not conflicts.
    assert!(matches!(
        store.resolve_model_endpoint("claude", Some("e-missing")),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn session_endpoints_point_stopped_chats_and_model_ids_are_shape_checked() {
    let mut store = Store::open(tempdir()).unwrap();
    store
        .put_model_endpoint(endpoint("e-1", "claude", "One"))
        .unwrap();
    let mut s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    // Pointing names the record; clearing returns to the App's own provider.
    let updated = store.set_session_endpoint(&s.id, Some("e-1")).unwrap();
    assert_eq!(updated.endpoint_id.as_deref(), Some("e-1"));
    s = updated;
    assert_eq!(
        store.session(&s.id).unwrap().endpoint_id.as_deref(),
        Some("e-1")
    );
    let cleared = store.set_session_endpoint(&s.id, None).unwrap();
    assert!(cleared.endpoint_id.is_none());
    assert!(
        store
            .set_session_endpoint(&s.id, Some("e-missing"))
            .is_err()
    );
    // A custom model id is free text in the harness's own spelling -
    // the only bar is shape.
    store
        .update_session_settings(&s.id, Some("my-custom-model-1".into()), None, None, None)
        .unwrap();
    assert_eq!(
        store.session(&s.id).unwrap().model.as_deref(),
        Some("my-custom-model-1")
    );
    assert!(
        store
            .update_session_settings(&s.id, Some("bad\nmodel".into()), None, None, None)
            .is_err()
    );
    // Empty means unpicked, never a model named "".
    store
        .update_session_settings(&s.id, Some("   ".into()), None, None, None)
        .unwrap();
    assert!(store.session(&s.id).unwrap().model.is_none());
}

#[test]
fn endpoint_url_helpers_follow_the_v1_convention() {
    use crate::model::{endpoint_models_url, normalize_endpoint_base_url, validate_model_id};
    assert_eq!(
        endpoint_models_url("http://localhost:4000/v1", None).unwrap(),
        "http://localhost:4000/v1/models"
    );
    assert_eq!(
        endpoint_models_url("http://localhost:4000/v1/", None).unwrap(),
        "http://localhost:4000/v1/models"
    );
    assert_eq!(
        endpoint_models_url("http://localhost:4000/openai", Some("v1/models")).unwrap(),
        "http://localhost:4000/openai/v1/models"
    );
    assert_eq!(
        normalize_endpoint_models_path_override(" /v1/models/ "),
        "v1/models"
    );
    assert!(validate_model_id("gpt-4.1-mini").is_ok());
    assert!(validate_model_id("").is_err());
    assert!(validate_model_id("bad\nmodel").is_err());
    assert_eq!(
        normalize_endpoint_base_url("localhost:4000/v1?x=1").unwrap(),
        "http://localhost:4000/v1"
    );
}

fn normalize_endpoint_models_path_override(raw: &str) -> String {
    crate::model::normalize_endpoint_models_path(raw).unwrap()
}

fn chat_message(id: &str, turn: u64, role: MessageRole, text: &str) -> crate::ChatMessage {
    crate::ChatMessage {
        id: id.into(),
        turn,
        role,
        text: text.into(),
        origin: None,
        by: None,
        images: Vec::new(),
        media: Vec::new(),
    }
}

#[test]
fn turn_snapshots_persist_and_clear_on_tombstone() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let device = DeviceId::new();
    store.set_this_device(Some(device)).unwrap();
    let mut s = session();
    s.executor = Some(device);
    let sid = s.id;
    store
        .append(sid, EventPayload::SessionCreated { session: s })
        .unwrap();

    let snap1 = TurnSnapshot {
        session_id: sid,
        turn: 1,
        repo_root: dir.clone(),
        pre_turn_tree_sha: "1111111111111111111111111111111111111111".into(),
        pre_turn_ref: Some(format!("refs/openremote/snapshots/{sid}/1-pre")),
        post_turn_tree_sha: None,
        post_turn_ref: None,
        created_at: 200,
        completed_at: None,
        turn_start_seq: Some(4),
    };
    let snap0 = TurnSnapshot {
        session_id: sid,
        turn: 0,
        repo_root: dir.clone(),
        pre_turn_tree_sha: "0000000000000000000000000000000000000000".into(),
        pre_turn_ref: Some(format!("refs/openremote/snapshots/{sid}/0-pre")),
        post_turn_tree_sha: None,
        post_turn_ref: None,
        created_at: 100,
        completed_at: None,
        turn_start_seq: Some(1),
    };
    store.record_pre_turn_snapshot(snap1).unwrap();
    store.record_pre_turn_snapshot(snap0).unwrap();
    store
        .record_post_turn_snapshot(
            &sid,
            0,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            Some(format!("refs/openremote/snapshots/{sid}/0-post")),
            150,
        )
        .unwrap();
    drop(store);

    let mut reopened = Store::open(dir).unwrap();
    let list = reopened.turn_snapshots(&sid).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].turn, 0);
    assert_eq!(
        list[0].post_turn_tree_sha.as_deref(),
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    );
    assert_eq!(list[0].completed_at, Some(150));
    assert_eq!(list[1].turn, 1);
    assert_eq!(list[1].post_turn_tree_sha, None);

    reopened
        .tombstone(
            sid,
            Tombstone {
                at: 300,
                by: device,
            },
        )
        .unwrap();
    assert!(reopened.turn_snapshots(&sid).is_err());
}

#[test]
fn fork_before_message_keeps_only_preceding_messages_and_clears_resume_ref() {
    let dir = tempdir();
    let mut store = Store::open(dir).unwrap();
    let device = DeviceId::new();
    store.set_this_device(Some(device)).unwrap();
    let mut src = session();
    src.harness_session_ref = Some("native-thread-42".into());
    src.executor = Some(device);
    src.model = Some("sonnet".into());
    src.effort = Some("high".into());
    src.next_turn = 2;
    src.title = Some("Initial task".into());
    let src_id = src.id;

    let sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    store
        .blobs()
        .put(sha, "image/png", b"png-data", src_id)
        .unwrap();
    let mut m1 = chat_message("m1", 0, MessageRole::User, "first prompt");
    m1.images.push(crate::ImageRef {
        blob: sha.into(),
        mime: "image/png".into(),
    });
    let m2 = chat_message("m2", 0, MessageRole::Assistant, "first reply");
    let m3 = chat_message("m3", 1, MessageRole::User, "second prompt");
    let m4 = chat_message("m4", 1, MessageRole::Assistant, "second reply");

    store
        .append_batch(
            src_id,
            vec![
                EventPayload::SessionCreated { session: src },
                EventPayload::TurnStarted { turn: 0 },
                EventPayload::MessageAdded { message: m1 },
                EventPayload::MessageAdded { message: m2 },
                EventPayload::TurnCompleted {
                    turn: 0,
                    outcome: "success".into(),
                    coarse: TurnOutcome::Completed,
                },
                EventPayload::TurnStarted { turn: 1 },
                EventPayload::MessageAdded { message: m3 },
                EventPayload::MessageAdded { message: m4 },
            ],
        )
        .unwrap();
    let orig_head = store.head(&src_id);
    let orig_updated = store.session(&src_id).unwrap().updated_at;

    // Default exclusive fork before m3 copies strictly m1 and m2.
    let forked = store.fork_chat_before_message(&src_id, "m3", true).unwrap();
    assert_ne!(forked.session.id, src_id);
    assert_eq!(forked.copied_messages, 2);
    assert_eq!(forked.session.harness_session_ref, None);
    assert_eq!(forked.session.executor, None);
    assert_eq!(forked.session.status, SessionStatus::Stopped);
    assert_eq!(
        forked.session.workspace,
        store.session(&src_id).unwrap().workspace
    );
    assert_eq!(forked.session.model.as_deref(), Some("sonnet"));
    assert_eq!(forked.session.effort.as_deref(), Some("high"));
    assert_eq!(forked.session.next_turn, 1);
    assert_eq!(forked.session.carry_transcript, Some(3));
    assert_eq!(forked.session.title.as_deref(), Some("Initial task (fork)"));
    assert!(store.blobs().held_by(sha, forked.session.id));

    let forked_msgs: Vec<String> = store
        .events_after(&forked.session.id, None)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.payload {
            EventPayload::MessageAdded { message } => Some(message.id),
            _ => None,
        })
        .collect();
    assert_eq!(forked_msgs, vec!["m1", "m2"]);

    // Inclusive fork includes the target message itself.
    let inclusive = store
        .fork_chat_before_message(&src_id, "m3", false)
        .unwrap();
    assert_eq!(inclusive.copied_messages, 3);
    assert_eq!(inclusive.session.next_turn, 2);
    let inc_msgs: Vec<String> = store
        .events_after(&inclusive.session.id, None)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.payload {
            EventPayload::MessageAdded { message } => Some(message.id),
            _ => None,
        })
        .collect();
    assert_eq!(inc_msgs, vec!["m1", "m2", "m3"]);

    // Forking before the very first message yields zero copied messages.
    let empty = store.fork_chat_before_message(&src_id, "m1", true).unwrap();
    assert_eq!(empty.copied_messages, 0);
    assert_eq!(empty.session.next_turn, 0);
    assert_eq!(empty.session.carry_transcript, Some(1));

    // Unknown message returns NotFound.
    assert!(matches!(
        store.fork_chat_before_message(&src_id, "missing", true),
        Err(StoreError::NotFound(_))
    ));

    // Original session is untouched.
    let orig = store.session(&src_id).unwrap();
    assert_eq!(
        orig.harness_session_ref.as_deref(),
        Some("native-thread-42")
    );
    assert_eq!(orig.executor, Some(device));
    assert_eq!(orig.updated_at, orig_updated);
    assert_eq!(store.head(&src_id), orig_head);
}

#[test]
fn rewind_before_turn_truncates_local_log_and_refuses_synced_chat() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let mut s = session();
    s.harness_session_ref = Some("thread-1".into());
    s.next_turn = 2;
    s.status = SessionStatus::Idle;
    let sid = s.id;
    let mut d1 = decision(&s);
    d1.turn = 1;
    store
        .append_batch(
            sid,
            vec![
                EventPayload::SessionCreated { session: s },
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn: 0 },
                EventPayload::MessageAdded {
                    message: chat_message("m0", 0, MessageRole::User, "turn 0"),
                },
                EventPayload::TurnCompleted {
                    turn: 0,
                    outcome: "success".into(),
                    coarse: TurnOutcome::Completed,
                },
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Idle,
                    reason: None,
                },
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn: 1 },
                EventPayload::MessageAdded {
                    message: chat_message("m1", 1, MessageRole::User, "turn 1"),
                },
                EventPayload::DecisionRequested { decision: d1 },
            ],
        )
        .unwrap();
    for t in 0..=1 {
        store
            .record_pre_turn_snapshot(TurnSnapshot {
                session_id: sid,
                turn: t,
                repo_root: dir.clone(),
                pre_turn_tree_sha: format!("{t}").repeat(40),
                pre_turn_ref: None,
                post_turn_tree_sha: None,
                post_turn_ref: None,
                created_at: 100 + t as i64,
                completed_at: None,
                turn_start_seq: Some(if t == 0 { 1 } else { 6 }),
            })
            .unwrap();
    }

    let (rewound, removed) = store.rewind_session_before_turn(&sid, 1).unwrap();
    assert_eq!(removed, 4);
    assert_eq!(rewound.next_turn, 1);
    assert_eq!(rewound.harness_session_ref, None);
    assert_eq!(rewound.carry_transcript, Some(6));
    assert_eq!(rewound.status, SessionStatus::Stopped);
    assert_eq!(store.head(&sid), 6);
    assert!(store.decisions(&sid).is_empty());
    assert_eq!(store.turn_snapshots(&sid).unwrap().len(), 1);
    assert_eq!(store.turn_snapshots(&sid).unwrap()[0].turn, 0);
    drop(store);

    // Log reopens cleanly with contiguous sequence numbers.
    let mut reopened = Store::open(dir).unwrap();
    let events = reopened.events_after(&sid, None).unwrap();
    assert_eq!(events.len(), 6);
    assert_eq!(events.last().unwrap().seq, 5);

    // Synced chats refuse in-place rewind to preserve log monotonicity.
    let device = DeviceId::new();
    reopened.set_this_device(Some(device)).unwrap();
    let mut synced = session();
    synced.executor = Some(device);
    let synced_id = synced.id;
    reopened
        .append(synced_id, EventPayload::SessionCreated { session: synced })
        .unwrap();
    assert!(matches!(
        reopened.rewind_session_before_turn(&synced_id, 0),
        Err(StoreError::Conflict(_))
    ));
}

/// A subagent goes on after the turn that started it, so what it asked does
/// too. The end of the App's process ends both.
#[test]
fn a_subagents_request_outlives_the_turn_but_not_the_process() {
    let dir = std::env::temp_dir().join(format!("or-subagent-{}", uuid::Uuid::new_v4()));
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    let sid = s.id;
    let own = decision(&s);
    let mut childs = decision(&s);
    childs.harness_request["openremote_from_subagent"] = serde_json::json!(true);
    let (own_id, childs_id) = (own.id, childs.id);
    let ended = EventPayload::TurnCompleted {
        turn: 1,
        outcome: "success".into(),
        coarse: TurnOutcome::Completed,
    };
    store
        .append_batch(
            sid,
            vec![
                EventPayload::SessionCreated { session: s },
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Waiting,
                    reason: None,
                },
                EventPayload::DecisionRequested { decision: own },
                EventPayload::DecisionRequested { decision: childs },
                ended,
            ],
        )
        .unwrap();
    assert_eq!(
        store.decision(&own_id).unwrap().state,
        DecisionState::Retired
    );
    assert_eq!(
        store.decision(&childs_id).unwrap().state,
        DecisionState::Pending
    );
    store
        .append(
            sid,
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Stopped,
                reason: None,
            },
        )
        .unwrap();
    assert_eq!(
        store.decision(&childs_id).unwrap().state,
        DecisionState::Retired
    );

    // The daemon died with one still open.
    let mut again = decision(store.session(&sid).unwrap());
    again.harness_request["openremote_from_subagent"] = serde_json::json!(true);
    let again_id = again.id;
    store
        .append_batch(
            sid,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Waiting,
                    reason: None,
                },
                EventPayload::DecisionRequested { decision: again },
            ],
        )
        .unwrap();
    drop(store);
    let reopened = Store::open(dir).unwrap();
    assert_eq!(
        reopened.decision(&again_id).unwrap().state,
        DecisionState::Retired
    );
}

/// A chat can wait for a subagent with its own turn over: that work is done,
/// so a restart stops it. One that waited inside its turn lost work.
#[test]
fn a_restart_fails_a_waiting_chat_only_when_its_turn_was_open() {
    for ended in [true, false] {
        let dir = std::env::temp_dir().join(format!("or-waiting-{}", uuid::Uuid::new_v4()));
        let mut store = Store::open(dir.clone()).unwrap();
        let s = session();
        let sid = s.id;
        let mut asked = decision(&s);
        asked.harness_request["openremote_from_subagent"] = serde_json::json!(true);
        store
            .append(sid, EventPayload::SessionCreated { session: s })
            .unwrap();
        let turn = store.bump_turn(&sid).unwrap();
        let mut events = vec![
            EventPayload::TurnStarted { turn },
            EventPayload::DecisionRequested { decision: asked },
        ];
        if ended {
            events.push(EventPayload::TurnCompleted {
                turn,
                outcome: "success".into(),
                coarse: TurnOutcome::Completed,
            });
        }
        events.push(EventPayload::SessionStatusChanged {
            status: SessionStatus::Waiting,
            reason: None,
        });
        store.append_batch(sid, events).unwrap();
        drop(store);
        let status = Store::open(dir).unwrap().session(&sid).unwrap().status;
        let wanted = if ended {
            SessionStatus::Stopped
        } else {
            SessionStatus::Failed
        };
        assert_eq!(status, wanted, "turn ended: {ended}");
    }
}

/// Claude Code keeps "allow for this chat" in its own process. Codex's word
/// stays on the chat as before.
#[test]
fn claudes_grants_for_a_chat_end_with_its_process() {
    for (harness, left) in [("claude", 0), ("codex", 1)] {
        for restart in [false, true] {
            let dir = std::env::temp_dir().join(format!("or-grants-{}", uuid::Uuid::new_v4()));
            let mut store = Store::open(dir.clone()).unwrap();
            let mut s = session();
            s.harness = harness.into();
            s.status = SessionStatus::Idle;
            let sid = s.id;
            store
                .append(sid, EventPayload::SessionCreated { session: s })
                .unwrap();
            store.note_approved_tool(&sid, "Bash(ls *)").unwrap();
            if restart {
                drop(store);
                store = Store::open(dir).unwrap();
            } else {
                store
                    .append(
                        sid,
                        EventPayload::SessionStatusChanged {
                            status: SessionStatus::Stopped,
                            reason: None,
                        },
                    )
                    .unwrap();
            }
            let kept = store.session(&sid).unwrap().approved_tools.len();
            assert_eq!(kept, left, "{harness}, restart: {restart}");
        }
    }
}

#[test]
fn state_schema_version_backs_up_unversioned_files_and_refuses_future_versions() {
    let dir = std::env::temp_dir().join(format!("or-schema-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    // Legacy unversioned state.json (schema_version absent -> 0).
    fs::write(
        dir.join("state.json"),
        r#"{"sessions":{},"decisions":{},"receipts":{}}"#,
    )
    .unwrap();
    let store = Store::open(dir.clone()).unwrap();
    assert_eq!(store.schema_version(), STATE_SCHEMA_VERSION);
    let bak_created = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("state.json.bak-v0-")
    });
    assert!(
        bak_created,
        "expected pre-migration backup of v0 state.json"
    );
    let explicit_bak = store.backup_state().unwrap();
    assert!(explicit_bak.is_file());
    drop(store);

    // Future schema version must fail loudly rather than silently dropping fields.
    fs::write(
        dir.join("state.json"),
        format!(
            r#"{{"schema_version":{},"sessions":{{}},"decisions":{{}},"receipts":{{}}}}"#,
            STATE_SCHEMA_VERSION + 9
        ),
    )
    .unwrap();
    let err = Store::open(dir.clone()).err().expect("future schema fails");
    assert!(
        err.to_string().contains("newer than this daemon supports"),
        "{err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn trust_policy_and_guarded_tombstones_enforce_consent_and_monotonic_timestamps() {
    let dir = std::env::temp_dir().join(format!("or-trust-{}", uuid::Uuid::new_v4()));
    let mut store = Store::open(dir.clone()).unwrap();
    let peer_a = DeviceId::new();
    let peer_b = DeviceId::new();
    let mut policy = TrustPolicy::default();
    assert!(policy.peer_may_drive(&peer_a));
    assert!(!policy.auto_rerun_plugin_commands);
    policy.denied_remote_peers.insert(peer_b);
    assert!(policy.peer_may_drive(&peer_a));
    assert!(!policy.peer_may_drive(&peer_b));
    policy.allowed_remote_peers.insert(peer_a);
    assert!(policy.peer_may_drive(&peer_a));
    policy.allow_remote_control = false;
    assert!(!policy.peer_may_drive(&peer_a));
    store.set_trust_policy(policy.clone()).unwrap();
    drop(store);

    let mut reopened = Store::open(dir.clone()).unwrap();
    assert_eq!(reopened.trust_policy(), &policy);
    let me = DeviceId::new();
    reopened.set_this_device(Some(me)).unwrap();

    // Synced session carries actor_device_id and rejects stale tombstones.
    let mut s = session();
    s.executor = Some(me);
    s.updated_at = 5_000;
    let sid = s.id;
    let events = reopened
        .append_batch(sid, vec![EventPayload::SessionCreated { session: s }])
        .unwrap();
    assert_eq!(events[0].actor_device_id, Some(me));

    // Stale remote tombstone older than updated_at is ignored.
    let applied_stale = reopened
        .tombstone_checked(
            sid,
            Tombstone {
                at: 4_000,
                by: peer_a,
            },
        )
        .unwrap();
    assert!(!applied_stale);
    assert!(reopened.session(&sid).is_ok());

    // Newer tombstone deletes cleanly.
    let applied_fresh = reopened
        .tombstone_checked(
            sid,
            Tombstone {
                at: 6_000,
                by: peer_a,
            },
        )
        .unwrap();
    assert!(applied_fresh);
    assert!(reopened.session(&sid).is_err());

    // Private session is never deleted by tombstone_checked.
    let p = session();
    let pid = p.id;
    reopened
        .append_batch(pid, vec![EventPayload::SessionCreated { session: p }])
        .unwrap();
    assert!(
        !reopened
            .tombstone_checked(
                pid,
                Tombstone {
                    at: 9_999,
                    by: peer_a
                }
            )
            .unwrap()
    );
    assert!(reopened.session(&pid).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pure_streaming_deltas_coalesce_state_writes_and_survive_crash_reopen() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    let sid = s.id;
    store
        .append_batch(sid, vec![EventPayload::SessionCreated { session: s }])
        .unwrap();

    let state_path = dir.join("state.json");
    let before = fs::read_to_string(&state_path).unwrap();

    // Small pure-delta batches append to `events.jsonl` without rewriting `state.json`.
    for i in 0..5 {
        store
            .append_batch(
                sid,
                vec![EventPayload::MessageDelta {
                    turn: 0,
                    text: format!("chunk-{i} "),
                }],
            )
            .unwrap();
    }
    let after_small = fs::read_to_string(&state_path).unwrap();
    assert_eq!(
        before, after_small,
        "small streaming delta batches should skip whole-file state.json rewrite"
    );
    assert_eq!(store.next_seq(&sid), 6);

    // Simulating a crash reopen before any non-delta event: `heal_logs` catches
    // up all 5 deltas from `events.jsonl` cleanly.
    drop(store);
    let reopened = Store::open(dir.clone()).unwrap();
    assert_eq!(reopened.next_seq(&sid), 6);
    let events = reopened.events_after(&sid, None).unwrap();
    assert_eq!(events.len(), 6);
    let _ = fs::remove_dir_all(&dir);
}

/// Make the next saves of `state.json` fail, on every system: nothing can be
/// renamed over a directory.
fn block_state(dir: &std::path::Path) {
    fs::remove_file(dir.join("state.json")).unwrap();
    fs::create_dir(dir.join("state.json")).unwrap();
}

fn unblock_state(dir: &std::path::Path) {
    fs::remove_dir(dir.join("state.json")).unwrap();
}

#[test]
fn a_failed_save_of_the_state_never_hides_an_event() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    block_state(&dir);
    let said = store
        .append(s.id, user_message(1, "Still here"))
        .expect("the event is in the log, so whoever watches the chat is told");
    assert_eq!(said.seq, 1);
    let next = store.append(s.id, user_message(2, "And here")).unwrap();
    assert_eq!(next.seq, 2);
    unblock_state(&dir);
    drop(store);

    let store = Store::open(dir).unwrap();
    assert_eq!(store.head(&s.id), 3);
    assert_eq!(store.events_after(&s.id, None).unwrap().len(), 3);
}

#[test]
fn a_failed_write_of_the_log_leaves_no_gap_in_it() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    let log = store.event_log(&s.id);
    let aside = log.with_extension("aside");
    fs::rename(&log, &aside).unwrap();
    fs::create_dir(&log).unwrap();
    assert!(store.append(s.id, user_message(1, "Not written")).is_err());
    assert!(
        store.session(&s.id).unwrap().title.is_none(),
        "what the log does not hold did not happen"
    );
    fs::remove_dir(&log).unwrap();
    fs::rename(&aside, &log).unwrap();

    let next = store.append(s.id, user_message(1, "Written")).unwrap();
    assert_eq!(next.seq, 1, "the number of the lost event is used again");
    let seqs: Vec<u64> = store
        .events_after(&s.id, None)
        .unwrap()
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(seqs, vec![0, 1]);
}

#[test]
fn a_state_far_behind_its_log_replays_all_of_what_it_missed() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    let old = fs::read(dir.join("state.json")).unwrap();
    // The first event the state missed is further back than the end of the
    // log that a start looks at.
    let mut switched = store.session(&s.id).unwrap().clone();
    switched.model = Some("sonnet".into());
    store
        .append(s.id, EventPayload::SessionUpdated { session: switched })
        .unwrap();
    for n in 2..60 {
        store
            .append(s.id, user_message(n, &"x".repeat(3000)))
            .unwrap();
    }
    drop(store);
    fs::write(dir.join("state.json"), old).unwrap();

    let store = Store::open(dir).unwrap();
    assert_eq!(store.head(&s.id), 60);
    assert_eq!(
        store.session(&s.id).unwrap().model.as_deref(),
        Some("sonnet")
    );
}

#[test]
fn a_failed_save_is_tried_again_without_another_event() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    let s = session();
    store
        .append(s.id, EventPayload::SessionCreated { session: s.clone() })
        .unwrap();
    block_state(&dir);
    store.append(s.id, user_message(1, "Keep me")).unwrap();
    unblock_state(&dir);
    store.save_if_behind();
    assert!(
        !dir.join("state.json").exists(),
        "not at once: a save that fails is slow, and the chats wait for it"
    );
    store
        .save_again_at
        .store(crate::now_ms() - 1, std::sync::atomic::Ordering::Relaxed);
    store.save_if_behind();
    let saved = fs::read_to_string(dir.join("state.json")).unwrap();
    assert!(saved.contains("Keep me"));
    fs::remove_file(dir.join("state.json")).unwrap();
    store.save_if_behind();
    assert!(
        !dir.join("state.json").exists(),
        "nothing is due after a save that worked"
    );
}

const LONG_ASK: &str = "please fix the failing login test now, supercalifragilistic";

/// A chat with one message in it, called `title` by an RMA that kept no
/// source.
fn named_before_sources(store: &mut Store, title: Option<&str>) -> SessionId {
    let s = session();
    let id = s.id;
    store
        .append_batch(
            id,
            vec![
                EventPayload::SessionCreated { session: s },
                user_message(1, LONG_ASK),
            ],
        )
        .unwrap();
    let chat = store.state.sessions.get_mut(&id).unwrap();
    if let Some(title) = title {
        chat.title = Some(title.into());
    }
    chat.title_source = None;
    id
}

#[test]
fn the_source_of_an_older_name_is_told_by_its_words() {
    let mut store = Store::open(tempdir()).unwrap();
    let first = Some(TitleSource::FirstMessage);
    let cut = named_before_sources(&mut store, None);
    assert_eq!(store.title_source(&cut), first);
    let hard = "please fix the failing login test now, super…";
    let hard = named_before_sources(&mut store, Some(hard));
    assert_eq!(store.title_source(&hard), first);
    let typed = named_before_sources(&mut store, Some("Login"));
    assert_eq!(store.title_source(&typed), Some(TitleSource::User));
    assert!(store.backfill_titles());
    assert_eq!(store.session(&hard).unwrap().title_source, first);
    assert_eq!(
        store.session(&typed).unwrap().title.as_deref(),
        Some("Login")
    );
    assert!(!store.backfill_titles(), "told once");
}

#[test]
fn an_update_from_a_device_without_sources_keeps_what_the_name_is() {
    let mut store = Store::open(tempdir()).unwrap();
    let mut s = session();
    let id = s.id;
    let created = EventPayload::SessionCreated { session: s.clone() };
    store
        .append_batch(id, vec![created, user_message(1, LONG_ASK)])
        .unwrap();
    let mut heard = |title: Option<&str>, source: Option<TitleSource>| {
        s.title = title.map(Into::into);
        s.title_source = source;
        let session = s.clone();
        store
            .append(id, EventPayload::SessionUpdated { session })
            .unwrap();
        let now = store.session(&id).unwrap();
        (now.title.clone().unwrap(), now.title_source.unwrap())
    };
    let hard = "please fix the failing login test now, super…";
    assert_eq!(heard(Some(hard), None).1, TitleSource::FirstMessage);
    let written = ("Fix login test".to_string(), TitleSource::App);
    assert_eq!(
        heard(Some("Fix login test"), Some(TitleSource::App)),
        written
    );
    assert_eq!(heard(Some("Fix login test"), None), written);
    assert_eq!(heard(None, None), written);
    // A device that keeps no source only renames when the user does.
    let typed = ("Mine".to_string(), TitleSource::User);
    assert_eq!(heard(Some("Mine"), None), typed);
}

#[test]
fn old_store_keeps_defaults() {
    let dir = tempdir();
    drop(Store::open(dir.clone()).unwrap());
    let path = dir.join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let kept = state.as_object_mut().unwrap().remove("agent_context");
    assert!(kept.is_some());
    fs::write(&path, state.to_string()).unwrap();
    let context = Store::open(dir).unwrap().agent_context();
    assert_eq!(context, AgentContext::default());
    assert!(context.tab_notes && context.plugin_instructions && !context.add_servers);
}

#[test]
fn partial_stored_context_defaults_missing_fields() {
    let dir = tempdir();
    drop(Store::open(dir.clone()).unwrap());
    let path = dir.join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["agent_context"] = serde_json::json!({ "tab_notes": false });
    fs::write(&path, state.to_string()).unwrap();
    assert_eq!(
        Store::open(dir).unwrap().agent_context(),
        AgentContext {
            tab_notes: false,
            ..AgentContext::default()
        }
    );
}

#[test]
fn every_agent_context_is_kept_across_a_restart() {
    let dir = tempdir();
    for bits in 0..8_u8 {
        let context = AgentContext {
            tab_notes: bits & 1 != 0,
            plugin_instructions: bits & 2 != 0,
            add_servers: bits & 4 != 0,
        };
        let mut store = Store::open(dir.clone()).unwrap();
        store.set_agent_context(context).unwrap();
        drop(store);
        assert_eq!(Store::open(dir.clone()).unwrap().agent_context(), context);
    }
}

#[test]
fn save_failure_keeps_previous_value() {
    let dir = tempdir();
    let mut store = Store::open(dir.clone()).unwrap();
    // A folder with something in it can't be replaced by the state file.
    let state = dir.join("state.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir_all(state.join("in-the-way")).unwrap();
    let wanted = AgentContext {
        add_servers: true,
        ..AgentContext::default()
    };
    assert!(store.set_agent_context(wanted).is_err());
    assert_eq!(store.agent_context(), AgentContext::default());
}
