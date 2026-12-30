use super::*;

#[test]
fn a_call_id_rides_the_wire_only_when_the_driver_has_one() {
    assert_eq!(call_id_of("item-7".into()), Some("item-7".to_string()));
    assert_eq!(call_id_of(String::new()), None);
}

/// A supervisor over a throwaway store with no harnesses: enough for
/// the maps and rule removal - nothing here spawns a session.
fn supervisor() -> Arc<Supervisor> {
    let dir = std::env::temp_dir().join(format!("or-supervisor-{}", Uuid::new_v4()));
    let store = Arc::new(StdMutex::new(Store::open(dir).expect("store opens")));
    let supervisor = Supervisor::new(store, HarnessRegistry::none());
    // The engines tick in the background and would hold the store's
    // directory open; the test asserts only the in-memory maps, so
    // the directory outlives the run as junk in temp. No cleanup to
    // race.
    supervisor
}

pub(super) fn session(status: SessionStatus) -> Session {
    Session {
        app_account_id: None,
        id: SessionId::new(),
        harness: "claude".into(),
        workspace: None,
        status,
        model: None,
        endpoint_id: None,
        effort: None,
        permission_mode: None,
        harness_session_ref: None,
        created_at: 0,
        updated_at: 0,
        last_prompt_at: None,
        last_error: None,
        next_turn: 0,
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

/// The move's quiet-chat rule, including the case a route test cannot
/// catch: a spawn still under way. A chat whose harness is up and only
/// waiting for its first message moves; one with no harness yet does not.
#[test]
fn a_chat_spawning_is_refused_and_one_waiting_for_its_first_message_is_not() {
    // A spawn still under way is refused, and the word says why.
    let err = refuse_busy(&session(SessionStatus::Starting), false).unwrap_err();
    assert!(err.to_string().contains("this chat is starting"), "{err}");
    // The same status with the harness up is only waiting for its first
    // message (claude, grok and agy name their conversation then).
    assert!(refuse_busy(&session(SessionStatus::Starting), true).is_ok());
    // A turn in flight is refused, whatever the process is doing.
    for status in [SessionStatus::Working, SessionStatus::Waiting] {
        let err = refuse_busy(&session(status), true).unwrap_err();
        assert!(
            err.to_string().contains("a turn is running in this chat"),
            "{err}"
        );
    }
    // Everything else moves.
    for status in [
        SessionStatus::Idle,
        SessionStatus::Stopped,
        SessionStatus::Failed,
    ] {
        assert!(refuse_busy(&session(status), true).is_ok(), "{status:?}");
    }
}

/// A schedule rule on this machine, saved through the real path.
async fn schedule_rule(supervisor: &Arc<Supervisor>) -> RuleId {
    let ws = std::env::temp_dir().join(format!("or-rule-ws-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&ws).expect("workspace dir");
    let machine = supervisor.this_machine;
    let rule = AutomationRule {
        id: RuleId::new(),
        name: "a rule".into(),
        trigger: openremote_core::Trigger {
            kind: TriggerKind::Schedule,
            time: Some("09:00".into()),
            every_minutes: None,
            once_at: None,
            cron: None,
            key: None,
        },
        harness: "claude".into(),
        app_account_id: None,
        model: None,
        effort: None,
        permission_mode: None,
        workspace: ws,
        machine,
        task: "a task".into(),
        enabled: true,
        priority: None,
        pause_on_failures: false,
        quiet_minutes: None,
        consecutive_failures: 0,
        runs: Vec::new(),
        last_chat: None,
        last_run: None,
        created_at: 0,
        updated_at: 0,
    };
    supervisor
        .save_rule(rule, None, None)
        .expect("rule saves")
        .id
}

#[tokio::test]
async fn a_run_nothing_happens_in_is_stopped_and_frees_its_rule() {
    let supervisor = supervisor();
    let rule = schedule_rule(&supervisor).await;
    let run = supervisor.with_store(|s| s.begin_rule_run(&rule)).unwrap();
    let mut chat = session(SessionStatus::Working);
    chat.updated_at = now_ms();
    let id = chat.id;
    supervisor
        .emit_all(&id, vec![EventPayload::SessionCreated { session: chat }])
        .unwrap();
    let entry = SessionEntry::new(dead_driver(), None);
    supervisor.sessions.lock().await.insert(id, entry);
    supervisor
        .with_store(|s| s.attach_rule_chat(&rule, run, id))
        .unwrap();

    supervisor.end_stuck_runs(now_ms() + 60_000, &[]);
    let running = |s: &mut Store| rule_has_running(s.rule(&rule).unwrap());
    assert!(supervisor.with_store(running), "still within its time");

    supervisor.end_stuck_runs(now_ms() + 3 * 60 * 60_000, &[]);
    let ended = supervisor.with_store(|s| s.rule(&rule).unwrap().runs[0].clone());
    assert_eq!(ended.status, openremote_core::AutomationRunStatus::Failed);
    assert_eq!(
        ended.error.as_deref(),
        Some("Stopped: nothing happened for 2 hours.")
    );
    for _ in 0..600 {
        if !supervisor.session(&id).unwrap().status.is_alive() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the chat was not stopped");
}

#[test]
fn a_look_that_comes_much_too_late_means_the_computer_slept() {
    let mut asleep = Vec::new();
    note_sleep(&mut asleep, 0, 9_000_000, 30_000);
    note_sleep(&mut asleep, 1_000_000, 1_031_000, 30_000);
    assert!(asleep.is_empty(), "the first look, and one on time");
    note_sleep(&mut asleep, 1_000_000, 9_000_000, 30_000);
    assert_eq!(asleep, [(1_030_000, 9_000_000)]);
}

fn interval_rule(every: u32, last_run: Option<i64>, created_at: i64) -> AutomationRule {
    AutomationRule {
        id: RuleId::new(),
        name: "an interval".into(),
        trigger: openremote_core::Trigger {
            kind: TriggerKind::Schedule,
            time: None,
            every_minutes: Some(every),
            once_at: None,
            cron: None,
            key: None,
        },
        harness: "claude".into(),
        app_account_id: None,
        model: None,
        effort: None,
        permission_mode: None,
        workspace: std::env::temp_dir(),
        machine: MachineId::new(),
        task: "a task".into(),
        enabled: true,
        priority: None,
        pause_on_failures: false,
        quiet_minutes: None,
        consecutive_failures: 0,
        runs: Vec::new(),
        last_chat: None,
        last_run,
        created_at,
        updated_at: 0,
    }
}

#[test]
fn an_interval_schedule_is_due_exactly_one_cadence_after_its_last_run() {
    let now = 1_000_000_000i64;
    let minute = 60_000i64;
    let due = |rule: &AutomationRule| {
        let last_look = now - minute;
        schedule_due(rule, Since { last_look, now }, chrono_tz::Tz::UTC)
    };
    assert!(due(&interval_rule(30, Some(now - 30 * minute), 0)));
    assert!(!due(&interval_rule(
        30,
        Some(now - 29 * minute - 59_999),
        0
    )));
    // No recorded run: the cadence counts from creation, not from zero.
    assert!(due(&interval_rule(30, None, now - 30 * minute)));
    assert!(!due(&interval_rule(30, None, now - 29 * minute)));
}

/// The clock looks every 30 seconds, and later when the computer is busy or
/// was asleep. A daily rule it was late for ran only the next day.
#[test]
fn a_daily_schedule_is_due_once_its_time_has_passed() {
    let minute = 60_000i64;
    let hour = 60 * minute;
    // 2026-03-02, a Monday, 09:00 in Paris.
    let nine = 1_772_438_400_000i64;
    let paris = chrono_tz::Europe::Paris;
    let mut daily = interval_rule(30, None, 0);
    daily.trigger.every_minutes = None;
    daily.trigger.time = Some("09:00".into());
    let due = |rule: &AutomationRule, last_look: i64, now: i64| {
        schedule_due(rule, Since { last_look, now }, paris)
    };
    assert!(!due(&daily, nine - minute, nine - 1));
    assert!(due(&daily, nine - minute, nine));
    assert!(due(&daily, nine - minute, nine + 4 * minute), "a slow look");
    assert!(!due(&daily, nine, nine + minute), "seen at the last look");
    assert!(due(&daily, 0, nine + 14 * minute), "after a restart");
    assert!(!due(&daily, 0, nine + 16 * minute), "too late");
    assert!(
        !due(&daily, nine - hour, nine - hour + minute),
        "not on UTC"
    );

    let mut ran = daily.clone();
    ran.last_run = Some(nine + minute);
    assert!(
        !due(&ran, 0, nine + 2 * minute),
        "it ran before the restart"
    );
    ran.last_run = Some(nine - 24 * hour);
    assert!(due(&ran, 0, nine + 2 * minute));
    let mut new = daily.clone();
    new.created_at = nine + minute;
    assert!(!due(&new, 0, nine + 2 * minute), "made after its time");
    daily.enabled = false;
    assert!(!due(&daily, nine - minute, nine));
}

fn moment(at: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(at)
        .expect("a moment")
        .timestamp_millis()
}

fn weekly_rule(cron: &str) -> AutomationRule {
    let mut rule = interval_rule(30, None, 0);
    rule.trigger.every_minutes = None;
    rule.trigger.cron = Some(cron.into());
    rule
}

/// "Every weekday at 6pm" became every day at 09:00.
#[test]
fn a_schedule_on_chosen_days_is_due_on_those_days_only() {
    let minute = 60_000i64;
    let paris = chrono_tz::Europe::Paris;
    let due = |rule: &AutomationRule, at: i64, zone: chrono_tz::Tz| {
        let last_look = at - minute;
        schedule_due(rule, Since { last_look, now: at }, zone)
    };
    let weekdays = weekly_rule("0 18 * * 1-5");
    let friday = moment("2026-03-06T18:00:00+01:00");
    let saturday = moment("2026-03-07T18:00:00+01:00");
    let monday = moment("2026-03-09T18:00:00+01:00");
    assert!(due(&weekdays, friday, paris));
    assert!(!due(&weekdays, saturday, paris));
    assert!(due(&weekdays, monday, paris));
    assert!(!due(&weekdays, friday - 9 * 60 * minute, paris), "not 9:00");
    // The day is the one on the machine's own clock.
    let tokyo = chrono_tz::Asia::Tokyo;
    assert!(!due(&weekdays, friday, tokyo));
    assert!(due(&weekdays, moment("2026-03-06T18:00:00+09:00"), tokyo));

    let mondays = weekly_rule("0 9 * * 1");
    assert!(due(&mondays, moment("2026-03-09T09:00:00+01:00"), paris));
    assert!(!due(&mondays, moment("2026-03-10T09:00:00+01:00"), paris));
    let mut ran = mondays.clone();
    ran.last_run = Some(moment("2026-03-09T09:00:10+01:00"));
    let restarted = Since {
        last_look: 0,
        now: moment("2026-03-09T09:05:00+01:00"),
    };
    assert!(!schedule_due(&ran, restarted, paris), "once that day");
}

/// Paris skips 02:30 on 29 March 2026 and shows it twice on 25 October.
#[test]
fn a_weekly_schedule_fires_once_when_the_clocks_change() {
    let minute = 60_000i64;
    let paris = chrono_tz::Europe::Paris;
    let mut rule = weekly_rule("30 2 * * 0");
    let mut fires = |from: i64, minutes: i64| {
        let mut at = Vec::new();
        for step in 1..=minutes {
            let now = from + step * minute;
            let last_look = now - minute;
            if schedule_due(&rule, Since { last_look, now }, paris) {
                rule.last_run = Some(now);
                at.push(now);
            }
        }
        at
    };
    let spring = fires(moment("2026-03-29T00:00:00+01:00"), 6 * 60);
    assert_eq!(spring, [moment("2026-03-29T03:00:00+02:00")]);
    let autumn = fires(moment("2026-10-25T00:00:00+02:00"), 6 * 60);
    assert_eq!(autumn, [moment("2026-10-25T02:30:00+02:00")]);
}

#[test]
fn a_schedule_on_chosen_days_is_one_the_editor_can_show() {
    for cron in ["0 18 * * 1-5", "30 9 * * 1,4", "0 0 * * 0", "5 7 * * *"] {
        assert_eq!(weekly_cron(cron).expect("readable"), cron);
    }
    let spaced = weekly_cron("  0  9 * *  1 ").expect("readable");
    assert_eq!(spaced, "0 9 * * 1");
    for cron in [
        "",
        "@weekly",
        "0 9 * *",
        "60 9 * * 1",
        "0 24 * * 1",
        "*/5 * * * *",
        "0 9 1 * *",
        "0 9 * 2 1",
        "0 9 * * 7",
        "0 9 * * 1,",
        "0 9 * * mon",
        "+1 9 * * 1",
    ] {
        assert!(weekly_cron(cron).is_err(), "{cron}");
    }
}

/// Every run of a daily rule had the same name, made of its task.
#[test]
fn the_chat_of_a_run_is_named_after_its_rule_and_its_time() {
    let at = moment("2026-12-06T18:00:00+01:00");
    let paris = chrono_tz::Europe::Paris;
    assert_eq!(
        run_title("Failing tests", at, paris),
        "Failing tests - Dec 6, 18:00"
    );
    let long = run_title(&"word ".repeat(40), at, paris);
    assert!(long.ends_with("… - Dec 6, 18:00"), "{long}");
}

/// A deleted rule leaves nothing behind in the clock's arming map:
/// removal drops the rule's entry, or the map ratchets with every
/// rule the account ever deleted.
#[tokio::test]
async fn removing_a_rule_evicts_its_fired_arming_entry() {
    let supervisor = supervisor();
    let id = schedule_rule(&supervisor).await;
    lock_recovering(&supervisor.fired).insert(id, "2001-01-01 09:00".into());
    supervisor.remove_rule(&id).expect("rule removes");
    assert!(
        lock_recovering(&supervisor.fired).get(&id).is_none(),
        "the removed rule's arming entry is evicted"
    );
}

/// The day prune: an entry from an earlier day is garbage the moment
/// the day changes - the engine arms per day, so it can never match
/// again - while the current day's arming survives to keep its
/// once-per-day guarantee.
#[test]
fn the_day_prune_drops_only_other_days_arming_entries() {
    let mut fired = HashMap::new();
    let old = RuleId::new();
    let today = RuleId::new();
    fired.insert(old, "2001-01-01 09:00".into());
    fired.insert(today, "2001-01-02 09:00".into());
    prune_fired(&mut fired, "2001-01-02");
    assert!(fired.contains_key(&today), "today's arming survives");
    assert!(!fired.contains_key(&old), "the old day's arming is gone");
}

/// The poisoning policy is real, not aspirational: a panic while the
/// lock is held poisons the mutex, and the shared acquisition must
/// recover the guard so the next request is served, not bricked.
#[test]
fn a_poisoned_store_lock_is_recovered_not_fatal() {
    let dir = std::env::temp_dir().join(format!("or-poisoned-lock-{}", Uuid::new_v4()));
    let store = Arc::new(StdMutex::new(
        Store::open(dir.clone()).expect("store opens"),
    ));
    let poisoned = Arc::clone(&store);
    // A real panic under the lock is what poisons a std mutex: the
    // spawned thread's unwind drops the guard on its way out.
    let panicked = std::thread::spawn(move || {
        let _guard = poisoned.lock().unwrap();
        panic!("boom under the store lock");
    })
    .join();
    assert!(panicked.is_err(), "the setup thread must have panicked");
    assert!(store.is_poisoned(), "the lock must be poisoned by now");
    // The shared policy: the next acquisition recovers the guard and
    // serves instead of taking the daemon's whole API down with it.
    let guard = lock_recovering(&store);
    let sessions = guard.sessions();
    assert!(
        sessions.is_empty(),
        "the recovered guard must read the store"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- supervisor lifecycle hardening ----
//
// The quiet-session stop path is covered end to end by e2e.rs's
// `stop_retires_pending_decisions_and_the_late_answer_conflicts`; the
// unit tests here drive the internals the e2e harness cannot stage
// deterministically - a wedged drain, a channel that ends without
// StdoutClosed, the ring's bounds, and the dead-write window.

/// A supervisor with a session created through the real path and a
/// map entry holding a stand-in driver whose process is already
/// gone. The registry stays empty - these tests drive the
/// supervisor's own settle paths, not any real harness's.
async fn lifecycle_supervisor() -> (Arc<Supervisor>, SessionId) {
    let supervisor = supervisor();
    let session = Session {
        app_account_id: None,
        id: SessionId::new(),
        harness: "claude".into(),
        workspace: None,
        status: SessionStatus::Starting,
        model: None,
        endpoint_id: None,
        effort: None,
        permission_mode: None,
        harness_session_ref: None,
        created_at: now_ms(),
        updated_at: now_ms(),
        last_prompt_at: None,
        last_error: None,
        next_turn: 0,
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
    };
    let id = session.id;
    supervisor
        .emit_all(&id, vec![EventPayload::SessionCreated { session }])
        .expect("session created");
    supervisor
        .sessions
        .lock()
        .await
        .insert(id, SessionEntry::new(dead_driver(), None));
    (supervisor, id)
}

#[tokio::test]
async fn a_resume_or_steer_mid_move_is_refused_and_the_slot_freed_lets_it_through() {
    let supervisor = supervisor();
    let session = Session {
        app_account_id: None,
        id: SessionId::new(),
        harness: "claude".into(),
        workspace: None,
        status: SessionStatus::Stopped,
        model: None,
        endpoint_id: None,
        effort: None,
        permission_mode: None,
        harness_session_ref: Some("c-1".into()),
        created_at: now_ms(),
        updated_at: now_ms(),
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
    };
    let id = session.id;
    supervisor
        .emit_all(&id, vec![EventPayload::SessionCreated { session }])
        .expect("session created");
    let slot = {
        lock_recovering(moving_chats()).insert(id);
        Moving(id)
    };
    let moving = |result: Result<(), SupervisorError>, what: &str| match result {
        Err(SupervisorError::Conflict(words)) => {
            assert!(words.contains("being moved"), "{what}: {words}")
        }
        other => panic!("{what} mid-move must be refused: {other:?}"),
    };
    moving(supervisor.resume(&id).await.map(|_| ()), "resume");
    moving(supervisor.steer(&id, "hi").await.map(|_| ()), "steer");
    moving(
        supervisor.queue_resume(&id).await.map(|_| ()),
        "queue resume",
    );
    // Once the move is over, the same resume gets past the move check
    // (and on to the harness, which this test has none of).
    drop(slot);
    if let Err(SupervisorError::Conflict(words)) = supervisor.resume(&id).await {
        assert!(!words.contains("being moved"), "{words}")
    }
}

/// A claude driver over a process that is gone: spawned through the
/// real path against this test binary run with argv that makes it
/// exit immediately - a dead harness process whose stdin write
/// fails, the shape the dead-write paths exercise. The binary runs
/// its own exe with `--version`-style argv; the test binary with an
/// unknown arg exits with the harness-error path quickly. Using the
/// real spawn keeps the channel, readers, and stdin all real.
fn dead_driver() -> crate::registry::SessionDriver {
    let resolution = Resolution::Executable(std::env::current_exe().expect("test exe"));
    let opts = openremote_harness::SpawnOptions {
        cwd: std::env::temp_dir(),
        // A nonexistent harness flag is irrelevant - the argv only
        // needs the claude stream-json shape so the spawn takes it.
        ..Default::default()
    };
    let (driver, rx) = openremote_claude::Driver::spawn(&resolution, opts)
        .map(|(d, r)| (crate::registry::SessionDriver::Claude(d), r))
        .expect("spawn the dead-driver stand-in");
    // Keep the receiver alive but unread; the driver's process exits
    // on its own (the test binary answers the claude argv's stdin EOF
    // by exiting), leaving the dead-driver state.
    std::mem::forget(rx);
    driver
}

/// A stopped session leaves no map entry behind, and a later prompt
/// on it answers NotFound by name - the supervisor's side of the
/// no-zombie contract. The stand-in driver has
/// no live process, so stop's fallback settle is the path taken -
/// the same path a print-mode harness between prompts takes.
#[tokio::test]
async fn a_settled_stop_leaves_no_answerable_entry_behind() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let stopped = supervisor.stop(&id).await.expect("stop settles");
    assert_eq!(stopped.status, SessionStatus::Stopped, "settled stopped");
    assert!(
        supervisor.sessions.lock().await.get(&id).is_none(),
        "the entry is removed - no zombie keeps the dead session answerable"
    );
    let err = supervisor.prompt(&id, "late").await.expect_err("refused");
    assert!(
        err.to_string().contains("not running"),
        "the error names the contract: {err}"
    );
}

/// The fallback settle must not duplicate what the pump already
/// wrote: when the entry is gone by the time the fallback looks
/// (the pump settled it during the drain window), the fallback
/// stands down - one boundary, one status event, no duplicates.
#[tokio::test]
async fn the_fallback_settle_stands_down_when_the_pump_settled_first() {
    let (supervisor, id) = lifecycle_supervisor().await;
    // Open a turn so a settle would append a boundary if it ran.
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            }],
        )
        .expect("working");
    // The pump's own settle path runs first and removes the entry.
    supervisor
        .settle_terminal_locked(&id, true)
        .await
        .expect("pump settles");
    // The fallback arrives with the stale entry handle stop holds:
    // the sessions map no longer has the id, so it must stand down.
    let stale = SessionEntry::new(dead_driver(), None);
    stale.stopping.store(true, AtomicOrdering::SeqCst);
    let before = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events")
        .len();
    let settled = supervisor.settle_stopped(&id, &stale).await;
    assert!(!settled, "the fallback stands down: the entry is gone");
    let after = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    assert_eq!(after.len(), before, "no duplicate events were appended");
}

/// Force-stop and the stop drain fallback must emit the open turn boundary
/// before transitioning the session to Stopped, matching `settle_terminal_locked`.
#[tokio::test]
async fn force_stop_and_fallback_settle_close_open_turn_before_stopped_status() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
            ],
        )
        .expect("open turn");
    let settled = supervisor.force_stop_only(&id).await.expect("force stop");
    assert_eq!(settled.status, SessionStatus::Stopped);
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    let tail: Vec<&EventPayload> = events.iter().rev().take(2).map(|e| &e.payload).collect();
    assert!(
        matches!(
            tail.as_slice(),
            [
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped,
                    ..
                },
                EventPayload::TurnCompleted {
                    coarse: TurnOutcome::Interrupted,
                    ..
                },
            ]
        ),
        "force_stop_only must close the turn before Stopped; tail: {tail:?}"
    );

    let (supervisor2, id2) = lifecycle_supervisor().await;
    let turn2 = supervisor2.with_store(|s| s.bump_turn(&id2)).expect("turn");
    supervisor2
        .emit_all(
            &id2,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn: turn2 },
            ],
        )
        .expect("open turn");
    let entry2 = supervisor2.entry(&id2).await.expect("live entry");
    assert!(supervisor2.settle_stopped(&id2, &entry2).await);
    let events2 = supervisor2
        .with_store(|s| s.events_after(&id2, None))
        .expect("events");
    let tail2: Vec<&EventPayload> = events2.iter().rev().take(2).map(|e| &e.payload).collect();
    assert!(
        matches!(
            tail2.as_slice(),
            [
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped,
                    ..
                },
                EventPayload::TurnCompleted {
                    coarse: TurnOutcome::Interrupted,
                    ..
                },
            ]
        ),
        "settle_stopped must close the turn before Stopped; tail: {tail2:?}"
    );
}

/// A zombie driver - the channel ends without StdoutClosed (harness
/// audit F10) - must not leave the entry: the pump's channel-end
/// path settles the session Failed, closes the dangling turn, and
/// removes the entry, so nothing stays answerable against a dead
/// driver.
#[tokio::test]
async fn a_channel_that_ends_without_stdoutclosed_still_removes_the_entry() {
    let (supervisor, id) = lifecycle_supervisor().await;
    // Leave a turn open so the settle must close it - the dangling
    // turn is half the finding. bump_turn is the real flow's own
    // numbering (prompt calls it before the events).
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
            ],
        )
        .expect("open turn");
    // The pump task's own channel-end path, staged directly.
    let entry = supervisor.entry(&id).await.expect("live entry");
    let generation = lock_recovering(&entry.process).generation;
    supervisor.settle_process_gone(&id, generation).await;
    let session = supervisor.session(&id).expect("session lives in the store");
    assert_eq!(
        session.status,
        SessionStatus::Failed,
        "a driver that vanished without a word failed its session"
    );
    assert!(
        supervisor.sessions.lock().await.get(&id).is_none(),
        "the zombie entry is gone"
    );
    assert!(
        lock_recovering(&supervisor.stderr_ring).get(&id).is_none(),
        "the stderr ring went with the entry"
    );
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    let kinds: Vec<&str> = events.iter().map(|e| e.kind()).collect();
    assert!(
        kinds.contains(&"turn.completed"),
        "the dangling turn got a synthetic boundary; kinds: {kinds:?}"
    );
    // A second call is a no-op: already settled and removed.
    supervisor.settle_process_gone(&id, generation).await;
    let session = supervisor.session(&id).expect("session still in the store");
    assert_eq!(session.status, SessionStatus::Failed, "unchanged");
}

/// The stderr ring keeps a bounded tail and the death reason splices
/// its last lines: a harness that dies
/// explaining itself on stderr leaves its own words in the Failed
/// reason, and a chatty harness cannot grow the ring without bound.
#[tokio::test]
async fn a_dying_harnesss_last_stderr_words_reach_the_failed_reason() {
    let (supervisor, id) = lifecycle_supervisor().await;
    for i in 0..(STDERR_RING_LINES + 4) {
        supervisor
            .pump_one(
                &id,
                DriverEvent::Stderr {
                    line: format!("chatter {i}"),
                },
            )
            .await
            .expect("stderr pump");
    }
    // The ring kept only the tail (the guard never crosses the await
    // points below).
    let kept = {
        let ring = lock_recovering(&supervisor.stderr_ring);
        ring.get(&id).expect("ring exists").clone()
    };
    assert_eq!(kept.len(), STDERR_RING_LINES, "the ring is bounded");
    assert_eq!(
        kept.front().map(String::as_str),
        Some("chatter 4"),
        "the oldest beyond the bound was dropped"
    );
    assert_eq!(
        kept.back().map(String::as_str),
        Some(&*format!("chatter {}", STDERR_RING_LINES + 3)),
        "the newest is the ring's tail"
    );
    // The death reason quotes the ring's last few lines, in order.
    // The ring holds chatter 4..=11 (12 lines, ring of 8), so the
    // last 4 are 8..=11.
    let reason = supervisor.death_reason(&id);
    assert!(
        reason.contains("chatter 8 | chatter 9 | chatter 10 | chatter 11"),
        "the reason splices the last {STDERR_REASON_LINES} lines in order; got: {reason}"
    );
    // And the settle puts them into the Failed reason on the record.
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            }],
        )
        .expect("alive");
    supervisor
        .settle_terminal_locked(&id, false)
        .await
        .expect("settle");
    let session = supervisor.session(&id).expect("session");
    assert_eq!(session.status, SessionStatus::Failed);
    assert!(
        session
            .last_error
            .as_deref()
            .is_some_and(|r| r.contains("chatter 11")),
        "the harness's own last words are the failure reason; got: {:?}",
        session.last_error
    );
    // An empty ring keeps the honest generic fact.
    let (supervisor2, id2) = lifecycle_supervisor().await;
    assert_eq!(
        supervisor2.death_reason(&id2),
        "harness process exited",
        "no stderr, no invented words"
    );
}

/// One runaway stderr line must not ride into the session record
/// whole: the ring bounds the line itself, not just the count.
#[tokio::test]
async fn a_runaway_stderr_line_is_truncated_into_the_ring() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let runaway: String = "x".repeat(STDERR_LINE_BOUND + 500);
    supervisor
        .pump_one(
            &id,
            DriverEvent::Stderr {
                line: runaway.clone(),
            },
        )
        .await
        .expect("stderr pump");
    let kept = {
        let ring = lock_recovering(&supervisor.stderr_ring);
        ring.get(&id).expect("ring exists").clone()
    };
    let line = kept.back().expect("the line was kept").clone();
    assert!(
        line.chars().count() <= STDERR_LINE_BOUND + 4,
        "the runaway line is bounded; len: {}",
        line.chars().count()
    );
    assert!(line.ends_with(" ..."), "the truncation says so");
    let reason = supervisor.death_reason(&id);
    assert!(
        reason.chars().count() < STDERR_LINE_BOUND + 100,
        "the reason carries the truncated line only; got {} chars",
        reason.chars().count()
    );
}

/// A slow-draining pump: stop must wait for the
/// transcript to stop advancing - not a flat clock - so the tail
/// lands. A fake pump applies events slower than the old 3s fallback
/// could tolerate... no: slower than one quiet window, exactly the
/// pace a chatty stream on a slow disk produces. Every event must be
/// in the log, the open turn closed, and the pending decision
/// retired when stop returns.
#[tokio::test]
async fn stop_drains_a_slow_backlog_before_settling() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
            ],
        )
        .expect("open turn");
    // A pending decision the stop must retire: decisions left
    // answerable against a dead process are the other half of the
    // finding.
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::DecisionRequested {
                decision: Decision {
                    id: DecisionId::new(),
                    session_id: id,
                    turn,
                    kind: openremote_core::DecisionKind::Approval,
                    state: DecisionState::Pending,
                    harness_request: Value::Null,
                    harness_ref: Some("cr-1".into()),
                    tool_name: Some("Bash".into()),
                    options: Vec::new(),
                    created_at: now_ms(),
                    answer: None,
                },
            }],
        )
        .expect("pending decision");
    // The fake pump: six tail events, one per 300ms - each slower
    // than a quiet slice but faster than the quiet window, so the
    // drain's seq evidence keeps it waiting exactly as a real
    // mid-drain backlog would.
    let pumper = Arc::clone(&supervisor);
    let pump_id = id;
    let pump = tokio::spawn(async move {
        for i in 0..6 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Err(err) = pumper.emit_all(
                &pump_id,
                vec![EventPayload::MessageAdded {
                    message: openremote_core::ChatMessage {
                        id: Uuid::new_v4().to_string(),
                        turn,
                        role: openremote_core::MessageRole::Assistant,
                        text: format!("tail {i}"),
                        origin: None,
                        by: None,
                        images: Vec::new(),
                        media: Vec::new(),
                    },
                }],
            ) {
                eprintln!("fake pump: {err}");
            }
        }
    });
    let stopped = supervisor.stop(&id).await.expect("stop settles");
    assert_eq!(stopped.status, SessionStatus::Stopped);
    // The pump finished before the settle - every tail event landed.
    pump.await.expect("fake pump done");
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    let texts: Vec<&str> = events
        .iter()
        .filter_map(|e| match &e.payload {
            EventPayload::MessageAdded { message } => Some(message.text.as_str()),
            _ => None,
        })
        .collect();
    for i in 0..6 {
        assert!(
            texts.contains(&format!("tail {i}").as_str()),
            "tail {i} landed; texts: {texts:?}"
        );
    }
    let kinds: Vec<&str> = events.iter().map(|e| e.kind()).collect();
    let boundary = kinds
        .iter()
        .position(|k| *k == "turn.completed")
        .expect("the open turn was closed");
    let last_tail = texts.len();
    assert!(
        kinds[..boundary].contains(&"message.added"),
        "the boundary follows the drained tail; kinds: {kinds:?}, {last_tail} messages"
    );
    // The decision retired with the process.
    let decisions = supervisor.decisions(&id);
    assert_eq!(
        decisions[0].state,
        DecisionState::Retired,
        "retired, not answerable"
    );
    assert!(
        supervisor.sessions.lock().await.get(&id).is_none(),
        "the entry is removed after the drain"
    );
}

/// A closed turn followed by its trailing events (a failed turn's
/// error note, a status change) must not be closed twice: the
/// boundary decision scans to the last turn-scoped event, not the
/// log's last line. This is the grok `die` shape end to end - a
/// failed turn with its note, then a stop that finds nothing to
/// close.
#[tokio::test]
async fn a_closed_turn_with_trailing_events_is_not_closed_twice() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
                EventPayload::TurnCompleted {
                    turn,
                    outcome: "failed".into(),
                    coarse: TurnOutcome::Failed,
                },
                // The failed turn's own note lands after the boundary
                // - trailing, never deciding.
                EventPayload::DaemonError {
                    message: "grok exited before the turn finished".into(),
                },
            ],
        )
        .expect("turn closed with a trailing note");
    assert!(
        supervisor.open_turn_boundary(&id).is_empty(),
        "the closed turn is not closed twice"
    );
    // The next turn's events then open a fresh decision point.
    let next = supervisor
        .with_store(|s| s.bump_turn(&id))
        .expect("next turn");
    supervisor
        .emit_all(&id, vec![EventPayload::TurnStarted { turn: next }])
        .expect("next turn started");
    assert_eq!(
        supervisor.open_turn_boundary(&id).len(),
        1,
        "the new open turn is closable"
    );
}

/// A prompt whose write fails after the turn's events are durable:
/// the turn must not dangle - a synthetic
/// failed boundary lands for the just-bumped turn, and the session
/// settles Failed with the write's own reason.
#[tokio::test]
async fn a_failed_prompt_write_closes_the_justbumped_turn() {
    let (supervisor, id) = lifecycle_supervisor().await;
    // The session must be alive for prompt to proceed past its checks.
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::SessionStatusChanged {
                status: SessionStatus::Idle,
                reason: None,
            }],
        )
        .expect("idle");
    // The stand-in driver's process exits on its own soon after the
    // spawn (the test binary under claude argv answers stdin EOF by
    // exiting); give it a moment to be gone, then send into the
    // dead-driver window the audit describes.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let result = supervisor.prompt(&id, "retry into a dead harness").await;
    // Whatever the write did, the turn cannot dangle. On a busy machine the
    // stand-in can outlive the pause above, so the write succeeds and its
    // close settles the turn a moment later: wait for that settle.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline
        && supervisor.session(&id).expect("session").status != SessionStatus::Failed
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    let kinds: Vec<&str> = events.iter().map(|e| e.kind()).collect();
    assert!(
        kinds.contains(&"turn.started"),
        "the turn was recorded; kinds: {kinds:?}"
    );
    assert!(
        kinds.contains(&"turn.completed"),
        "the failed write still closed the turn; kinds: {kinds:?}"
    );
    let session = supervisor.session(&id).expect("session");
    assert_eq!(
        session.status,
        SessionStatus::Failed,
        "the session settles Failed with the write's own reason; kinds: {kinds:?}"
    );
    let reason = session.last_error.unwrap_or_default();
    assert!(
        !reason.is_empty(),
        "the failure names the write error, not nothing"
    );
    // A write that raced the process's last moment still left the
    // closed turn and the settled session - the contract holds
    // either way, so the error arm only asserts the caller sees
    // something; the Ok arm needs nothing more.
    let _ = result;
}

/// The failed-write arm and the pump's StdoutClosed settle race for
/// the same session when the process death behind the write also
/// delivers its close event. Whichever settles first is the record;
/// the loser must append nothing on top - one boundary for the turn,
/// one terminal status for the session, whichever order they run in.
/// The arm routes its boundary through open_turn_boundary (a no-op
/// on a closed turn) and its status only while the session reads
/// alive; the pump's settle skips its status the same way.
#[tokio::test]
async fn a_failed_prompt_write_racing_the_pumps_close_settles_once() {
    // Pump first: the StdoutClosed settle closes the turn and fails
    // the session before the prompt arm takes the order lock back.
    let (supervisor, id) = lifecycle_supervisor().await;
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            }],
        )
        .expect("working");
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(&id, vec![EventPayload::TurnStarted { turn }])
        .expect("turn started");
    supervisor
        .settle_terminal_locked(&id, false)
        .await
        .expect("pump settles first");
    // The prompt arm arrives late with its write already failed; its
    // own route reads the store, not the entry, and must find
    // nothing left to append.
    let mut payloads = supervisor.open_turn_boundary(&id);
    if supervisor
        .session(&id)
        .map(|s| s.status.is_alive())
        .unwrap_or(false)
    {
        payloads.push(EventPayload::SessionStatusChanged {
            status: SessionStatus::Failed,
            reason: Some("write failed".into()),
        });
    }
    assert!(
        payloads.is_empty(),
        "the loser appends nothing: the turn is closed and the status is terminal; got {payloads:?}"
    );

    // Arm first: the prompt arm settles, then the pump's close
    // event finds the session already terminal and appends no
    // second status.
    let (supervisor, id) = lifecycle_supervisor().await;
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::SessionStatusChanged {
                status: SessionStatus::Working,
                reason: None,
            }],
        )
        .expect("working");
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(&id, vec![EventPayload::TurnStarted { turn }])
        .expect("turn started");
    // The arm's own route: boundary via the scan, status while alive.
    let mut payloads = supervisor.open_turn_boundary(&id);
    assert_eq!(payloads.len(), 1, "the open turn is closable");
    if supervisor
        .session(&id)
        .map(|s| s.status.is_alive())
        .unwrap_or(false)
    {
        payloads.push(EventPayload::SessionStatusChanged {
            status: SessionStatus::Failed,
            reason: Some("write failed".into()),
        });
    }
    supervisor
        .emit_all(&id, payloads)
        .expect("arm settles first");
    // Now the pump's settle arrives.
    supervisor
        .settle_terminal_locked(&id, false)
        .await
        .expect("pump settles second");
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    let kinds: Vec<&str> = events.iter().map(|e| e.kind()).collect();
    let boundaries = kinds.iter().filter(|k| **k == "turn.completed").count();
    // The arm's Failed status is the last word: the pump's late
    // settle found the session terminal and appended nothing after
    // it. (The Working status the test emitted while opening the
    // turn is a live status, not a settle - it does not count.)
    let settles = kinds
        .iter()
        .filter(|k| **k == "session.status_changed")
        .count();
    assert_eq!(
        boundaries, 1,
        "one boundary whichever settled first; kinds: {kinds:?}"
    );
    assert_eq!(
        settles, 2,
        "the setup's Working plus exactly one terminal settle; kinds: {kinds:?}"
    );
    assert_eq!(
        kinds.last(),
        Some(&"session.status_changed"),
        "the arm's settle is the final event; the pump appended nothing after it"
    );
}

/// A live harness is refused mid-turn before the driver is written to,
/// because the driver reads its own screen between turns. A start-time
/// harness keeps its own path: the driver answers, and an idle process
/// is restarted (a working one gets the same sentence).
#[test]
fn a_live_model_change_is_refused_while_a_turn_works() {
    for status in [
        SessionStatus::Starting,
        SessionStatus::Working,
        SessionStatus::Waiting,
    ] {
        let err = refuse_live_mid_turn(true, status).expect("a live harness is refused");
        assert!(err.contains("wait for this turn to finish"), "{err}");
        // A start-time harness is not refused here; its driver decides.
        assert!(refuse_live_mid_turn(false, status).is_none(), "{status:?}");
    }
    for status in [
        SessionStatus::Idle,
        SessionStatus::Stopped,
        SessionStatus::Failed,
    ] {
        assert!(refuse_live_mid_turn(true, status).is_none(), "{status:?}");
    }
}

/// Wiring pin, source text. The race a refusal could win is an order of
/// statements: the change must be stored and its prior held before the
/// driver is written to, or a fast refusal restores first and the late
/// store write puts the refused model back. No test can schedule the
/// pump between two awaits on demand, so the order itself is pinned.
#[test]
fn a_live_change_is_stored_and_held_before_the_driver_write() {
    let src = include_str!("../supervisor.rs");
    let body = src
        .split("async fn apply_live_settings(")
        .nth(1)
        .expect("apply_live_settings is in this file")
        .split("/// Point a stopped chat")
        .next()
        .expect("the function has a body");
    let stored = body
        .find("self.store_settings(id, settings)?")
        .expect("stored");
    let held = body.find("prior_live_settings()).insert(").expect("held");
    let written = body.find(".apply_settings(live)").expect("written");
    assert!(stored < held && held < written, "store, hold, then write");
    // The delete path and both ends of a driver forget the held values.
    assert!(include_str!("../sync.rs").contains("forget_live_settings(&id)"));
    assert!(src.matches("forget_live_settings(id);").count() >= 3);
}

#[test]
fn a_permission_word_an_app_does_not_take_is_refused_with_its_modes() {
    let modes = openremote_core::model::canonical_permission_modes(true);
    let refused = refuse_permission_word("claude", "Claude Code", &modes, "yolo")
        .expect("Claude Code has no such mode");
    assert!(
        refused.contains("Claude Code has no permission mode \"yolo\""),
        "{refused}"
    );
    assert!(
        refused.contains("manual, accept_edits, plan, auto, bypass_permissions"),
        "{refused}"
    );
    // A listed mode, the App's own spelling of one, and clearing the choice
    // all pass.
    for word in [
        "manual",
        "bypass_permissions",
        "acceptEdits",
        "dontAsk",
        "",
        "  ",
    ] {
        assert_eq!(
            refuse_permission_word("claude", "Claude Code", &modes, word),
            None,
            "{word}"
        );
    }
    // Another App's words are not this App's.
    assert!(refuse_permission_word("claude", "Claude Code", &modes, "on-request").is_some());
    assert_eq!(
        refuse_permission_word("codex", "Codex", &modes, "on-request"),
        None
    );
    // OpenCode also takes its own permission config, and only a valid one.
    let base = openremote_core::model::canonical_permission_modes(false);
    assert_eq!(
        refuse_permission_word("opencode", "OpenCode", &base, r#"{"edit":"ask"}"#),
        None
    );
    assert!(refuse_permission_word("opencode", "OpenCode", &base, r#"{"edit":"aks"}"#).is_some());
    assert!(refuse_permission_word("opencode", "OpenCode", &base, "auto").is_some());
    // An App that lists no modes keeps its word as free text.
    assert_eq!(refuse_permission_word("pi", "Pi", &[], "anything"), None);
    // A plugin's App takes exactly the modes its manifest lists.
    let plugin = [openremote_core::model::PermissionWord::new("ask", "Ask")];
    assert_eq!(refuse_permission_word("acme", "Acme", &plugin, "ask"), None);
    assert!(refuse_permission_word("acme", "Acme", &plugin, "manual").is_some());
}

#[test]
fn an_effort_the_chats_model_does_not_have_is_refused_with_its_levels() {
    let model =
        |name: &str, efforts: &[&str], is_default: bool| openremote_harness::ModelDescriptor {
            model: name.into(),
            display_name: None,
            resolved_model: Some(format!("{name}-resolved")),
            reasoning_efforts: efforts.iter().map(|e| (*e).to_string()).collect(),
            is_default,
            detail: None,
            note: None,
        };
    let models = [
        model("opus", &["low", "high"], true),
        model("haiku", &[], false),
    ];
    let refused = refuse_effort(&models, Some("opus"), "ultra-mega").expect("not a level");
    assert_eq!(
        refused,
        "opus has no effort level \"ultra-mega\". Its levels: low, high."
    );
    assert_eq!(refuse_effort(&models, Some("opus"), "high"), None);
    // The id a running chat reports back names the same model.
    assert!(refuse_effort(&models, Some("OPUS-resolved"), "max").is_some());
    // No model picked: the App's default one decides.
    assert!(refuse_effort(&models, None, "max").is_some());
    assert_eq!(refuse_effort(&models, None, "low"), None);
    // Where the App does not say, the effort passes as named.
    assert_eq!(refuse_effort(&models, Some("haiku"), "max"), None);
    assert_eq!(refuse_effort(&models, Some("a-custom-model"), "max"), None);
    assert_eq!(refuse_effort(&models, Some("opus"), " "), None);
}

#[test]
fn the_cli_folder_joins_the_end_of_path_once() {
    use std::ffi::OsString;
    let cli = std::path::Path::new(if cfg!(windows) {
        r"C:\rma\bin"
    } else {
        "/opt/rma/bin"
    });
    let user = if cfg!(windows) {
        r"C:\tools;C:\Windows"
    } else {
        "/usr/local/bin:/usr/bin"
    };
    let joined = path_with_cli(Some(OsString::from(user).as_os_str()), cli).expect("added");
    let entries: Vec<_> = std::env::split_paths(&joined).collect();
    assert_eq!(entries.last().map(std::path::PathBuf::as_path), Some(cli));
    assert_eq!(
        entries.len(),
        3,
        "the user's own entries stay first: {joined}"
    );
    assert!(joined.starts_with(user), "{joined}");
    // Already there: the PATH is left as the chat inherits it.
    assert_eq!(
        path_with_cli(Some(OsString::from(&joined).as_os_str()), cli),
        None
    );
    // No PATH at all still gives the chat a way to `rma-cli`.
    assert_eq!(
        path_with_cli(None, cli).as_deref(),
        Some(cli.to_string_lossy().as_ref())
    );
}

#[test]
fn no_hint_without_matching_cli() {
    let dir = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let folder = dir.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (ours, users, empty) = (folder("ours"), folder("users"), folder("empty"));
    let path = |folders: &[&std::path::PathBuf]| std::env::join_paths(folders).unwrap();
    let users_path = path(&[&empty, &users]);

    assert!(
        !finds_our_cli(Some(&users_path), &ours),
        "none came with this RMA"
    );
    std::fs::write(ours.join(CLI_NAME), "ours").unwrap();
    assert!(finds_our_cli(Some(&users_path), &ours));
    assert!(finds_our_cli(None, &ours));

    // Another one of that name comes first, unless ours is before it.
    let shadows: &[&str] = if cfg!(windows) {
        &["rma-cli.cmd", "rma-cli.ps1", "rma-cli.exe", "rma-cli"]
    } else {
        &["rma-cli"]
    };
    for name in shadows {
        let other = users.join(name);
        std::fs::write(&other, "another").unwrap();
        assert!(!finds_our_cli(Some(&users_path), &ours), "{name}");
        assert!(finds_our_cli(Some(&path(&[&ours, &users])), &ours));
        std::fs::remove_file(other).unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(ours.join(CLI_NAME), users.join(CLI_NAME)).unwrap();
        assert!(finds_our_cli(Some(&users_path), &ours), "a link to ours");
    }
}

#[tokio::test]
async fn recap_counts_the_local_publish_path_not_replicated_events() {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let main = tmp.path().join("main-project");
    let gitdir = main.join(".git/worktrees/working-copy");
    let working = tmp.path().join("unrelated-worktree-name");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::create_dir_all(&working).unwrap();
    std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/fixture\n").unwrap();
    std::fs::write(
        working.join(".git"),
        format!("gitdir: {}\n", gitdir.display()),
    )
    .unwrap();
    let store = Arc::new(StdMutex::new(Store::open(data.clone()).unwrap()));
    let supervisor = Supervisor::new(Arc::clone(&store), HarnessRegistry::none());
    let app = crate::app::App::assemble(
        crate::app::AppOptions {
            data_dir: data.clone(),
            token: "recap-fixture".into(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        Arc::clone(&store),
        Arc::clone(&supervisor),
    );
    let id = SessionId::new();
    let session: Session = serde_json::from_value(serde_json::json!({
        "id": id, "harness": "fixture", "workspace": working, "status": "idle",
        "created_at": now_ms(), "updated_at": now_ms(),
    }))
    .unwrap();
    supervisor
        .emit_all(&id, vec![EventPayload::SessionCreated { session }])
        .unwrap();
    let message = EventPayload::MessageAdded {
        message: openremote_core::ChatMessage {
            id: "prompt".into(),
            turn: 0,
            role: openremote_core::MessageRole::User,
            text: "private fixture prompt".into(),
            origin: None,
            by: None,
            images: vec![],
            media: Vec::new(),
        },
    };
    let tool = |turn| EventPayload::ToolStarted {
        turn,
        name: "Edit".into(),
        call_id: Some("edit".into()),
        parent_call_id: None,
        input: serde_json::json!({"file_path":"C:/sensitive/fixture.rs", "old_string":"a\nb", "new_string":"sensitive content\nb\nc"}),
    };
    let result = |turn| EventPayload::ToolResult {
        turn,
        name: "Edit".into(),
        call_id: Some("edit".into()),
        parent_call_id: None,
        output: serde_json::json!("sensitive output"),
        is_error: false,
        images: vec![],
        shown: Vec::new(),
    };
    let finish = |turn| EventPayload::TurnCompleted {
        turn,
        outcome: "success".into(),
        coarse: TurnOutcome::Completed,
    };
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::TurnStarted { turn: 0 },
                message,
                tool(0),
                result(0),
                finish(0),
            ],
        )
        .unwrap();
    // Replication publishes only to the SSE listeners, not to the tap.
    let copied = lock_recovering(&store)
        .append_batch(
            id,
            vec![
                EventPayload::TurnStarted { turn: 1 },
                tool(1),
                result(1),
                finish(1),
            ],
        )
        .unwrap();
    for event in copied {
        supervisor.announce(serde_json::to_string(&event).unwrap());
    }
    let router = crate::http::router(app);
    let history = || async {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/recap/history")
                    .header("authorization", "Bearer recap-fixture")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice::<Value>(&to_bytes(response.into_body(), 32_768).await.unwrap())
            .unwrap()
    };
    let view = history().await;
    let turns = view["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 1);
    let row = &turns[0];
    assert_eq!(row["app"], "fixture");
    assert_eq!(row["project"], "main-project");
    assert_eq!(row["files_changed"], 1);
    assert_eq!(row["lines_added"], 2);
    assert_eq!(row["lines_removed"], 1);
    assert!(row["start"].as_i64().unwrap() <= row["end"].as_i64().unwrap());
    let path = data.join("features/recap/recap.json");
    let saved = std::fs::read_to_string(&path).unwrap();
    for text in [
        "private fixture prompt",
        "sensitive",
        "fixture.rs",
        "unrelated-worktree-name",
    ] {
        assert!(!saved.contains(text));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/recap/prefs")
                .header("authorization", "Bearer recap-fixture")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"enabled":false}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::TurnStarted { turn: 2 },
                tool(2),
                result(2),
                finish(2),
            ],
        )
        .unwrap();
    let off = history().await;
    assert_eq!(off["turns"], view["turns"]);
    assert_eq!(off["prefs"]["enabled"], false);
}

/// What plugins say is for the agent; the user reads the tool's own words,
/// in an App that reports text and in one that reports a JSON list of parts.
#[test]
fn a_replaced_result_is_shown_in_the_tools_own_words() {
    let replaced = Replaced::default();
    let chat = SessionId::new();
    let call = (chat, "c1".to_string());
    let long = "a \"line\"\nand more";
    let keep = |new: Option<&str>, note: Option<&str>| {
        let kept = Kept {
            swap: new.map(|new| (long.to_string(), new.to_string())),
            note: note.map(String::from),
        };
        replaced.keep(call.clone(), kept);
    };
    let shown = |text: &str| replaced.original(call.clone(), text.into());

    // Claude Code numbers a file's lines, and has its own words for nothing.
    for said in ["cut \"short\"", "31\tcut \"short\"", "(no output)", long] {
        keep(Some("cut \"short\""), None);
        assert_eq!(shown(said), long);
    }
    // Told once, and a call no plugin changed is left as it is.
    assert_eq!(shown("same"), "same");

    // Pi reports a note at the end of the text.
    keep(None, Some("<note>"));
    assert_eq!(shown("own\n<note>"), "own");
    keep(Some("cut"), Some("<note>"));
    assert_eq!(shown("cut\n<note>"), long);

    let text = |words: &str| serde_json::json!({"type": "text", "text": words});
    let list = |parts: &[serde_json::Value]| serde_json::Value::from(parts).to_string();
    keep(Some("cut"), Some("<note>"));
    assert_eq!(
        shown(&list(&[text("cut"), text("<note>")])),
        list(&[text(long)])
    );
    let picture = serde_json::json!({"type": "file", "data": "AAAA"});
    keep(None, Some("<note>"));
    assert_eq!(
        shown(&list(&[picture.clone(), text("<note>")])),
        list(&[picture])
    );

    // One chat's turn ending, or many lost results, leave the others' alone.
    keep(Some("cut"), None);
    replaced.forget(&SessionId::new());
    for i in 0..Replaced::KEPT - 1 {
        let swap = Some((String::new(), String::new()));
        replaced.keep((SessionId::new(), i.to_string()), Kept { swap, note: None });
    }
    assert_eq!(shown("cut"), long);
    keep(Some("cut"), None);
    replaced.forget(&chat);
    assert_eq!(shown("cut"), "cut");
}

/// A chat whose turn is open, with one request from a subagent waiting.
async fn chat_with_a_subagents_request() -> (Arc<Supervisor>, SessionId, DecisionId) {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Working,
                    reason: None,
                },
                EventPayload::TurnStarted { turn },
            ],
        )
        .expect("open turn");
    supervisor
        .pump_one(&id, subagent_asks("cr-1"))
        .await
        .expect("asked");
    let decision = supervisor.decisions(&id)[0].id;
    (supervisor, id, decision)
}

fn subagent_asks(harness_ref: &str) -> DriverEvent {
    DriverEvent::ApprovalRequested {
        approval: openremote_harness::events::ApprovalRequest {
            harness_ref: harness_ref.into(),
            request: serde_json::json!({"openremote_from_subagent": true}),
            spec: openremote_harness::events::DecisionSpec {
                kind: openremote_core::DecisionKind::Approval,
                options: Vec::new(),
                tool_name: Some("Bash".into()),
                summary: None,
                interrupts_turn: Vec::new(),
            },
        },
    }
}

fn turn_ends() -> DriverEvent {
    DriverEvent::TurnCompleted {
        subtype: "success".into(),
        coarse: TurnOutcome::Completed,
        is_error: false,
        error_message: None,
    }
}

fn suggests(text: &str) -> DriverEvent {
    DriverEvent::PromptSuggested { text: text.into() }
}

/// What an App guesses is offered only in a chat that rests, and offering it
/// is nothing new in the chat: it keeps its place in the list.
#[tokio::test]
async fn a_suggestion_is_kept_only_while_the_chat_rests() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let offered = || {
        let events = supervisor.turn_events(&id).into_iter();
        events
            .filter_map(|event| match event.payload {
                EventPayload::PromptSuggested { text, .. } => Some(text),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    let working = EventPayload::SessionStatusChanged {
        status: SessionStatus::Working,
        reason: None,
    };
    supervisor
        .emit_all(&id, vec![working, EventPayload::TurnStarted { turn }])
        .expect("open turn");
    let late = supervisor.pump_one(&id, suggests("too late"));
    late.await.expect("dropped");
    assert!(offered().is_empty(), "a turn runs");

    supervisor.pump_one(&id, turn_ends()).await.expect("ended");
    let before = supervisor.session(&id).expect("session").updated_at;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let guess = supervisor.pump_one(&id, suggests("run the\ntests"));
    guess.await.expect("offered");
    assert_eq!(offered(), ["run the tests"]);
    let session = supervisor.session(&id).expect("session");
    assert_eq!(session.updated_at, before);
    assert_eq!(session.status, SessionStatus::Idle);
}

fn closed(harness_ref: &str) -> DriverEvent {
    DriverEvent::DecisionClosed {
        harness_ref: harness_ref.into(),
    }
}

/// A subagent can outlive the turn that started it. What it asked stays
/// answerable, the chat says it waits, and settling it leaves the chat idle.
#[tokio::test]
async fn a_subagents_request_outlives_the_turn_and_leaves_the_chat_idle() {
    let (supervisor, id, decision) = chat_with_a_subagents_request().await;
    let status = || supervisor.session(&id).expect("session").status;
    assert_eq!(status(), SessionStatus::Waiting);
    supervisor.pump_one(&id, turn_ends()).await.expect("ended");
    assert_eq!(status(), SessionStatus::Waiting, "someone still waits");
    assert_eq!(
        supervisor.decision(&decision).expect("decision").state,
        DecisionState::Pending
    );
    assert!(!supervisor.turn_running(&id).expect("alive"));
    supervisor
        .pump_one(&id, closed("cr-1"))
        .await
        .expect("closed");
    assert_eq!(status(), SessionStatus::Idle);

    // One that asks with no turn open goes the same way.
    supervisor
        .pump_one(&id, subagent_asks("cr-2"))
        .await
        .expect("asked late");
    assert_eq!(status(), SessionStatus::Waiting);
    supervisor
        .pump_one(&id, closed("cr-2"))
        .await
        .expect("closed");
    assert_eq!(status(), SessionStatus::Idle, "no turn to go back to");
}

#[tokio::test]
async fn a_subagents_request_settled_inside_the_turn_goes_back_to_work() {
    let (supervisor, id, _) = chat_with_a_subagents_request().await;
    supervisor
        .pump_one(&id, closed("cr-1"))
        .await
        .expect("closed");
    assert_eq!(
        supervisor.session(&id).expect("session").status,
        SessionStatus::Working
    );
}

#[tokio::test]
async fn a_stop_closes_what_a_subagent_still_asks() {
    for forced in [false, true] {
        let (supervisor, id, decision) = chat_with_a_subagents_request().await;
        supervisor.pump_one(&id, turn_ends()).await.expect("ended");
        let stopped = if forced {
            supervisor.force_stop_only(&id).await
        } else {
            supervisor.stop(&id).await
        };
        assert_eq!(stopped.expect("stops").status, SessionStatus::Stopped);
        assert_eq!(
            supervisor.decision(&decision).expect("decision").state,
            DecisionState::Retired,
            "forced: {forced}"
        );
    }
}

/// A process replaced between turns takes its requests and Claude Code's
/// grants with it.
#[tokio::test]
async fn a_replaced_process_leaves_nothing_waiting_and_nothing_granted() {
    let (supervisor, id, decision) = chat_with_a_subagents_request().await;
    supervisor.pump_one(&id, turn_ends()).await.expect("ended");
    supervisor
        .with_store(|s| s.note_approved_tool(&id, "Bash(ls *)"))
        .expect("granted");
    supervisor.forget_replaced_process(&id).expect("settled");
    let session = supervisor.session(&id).expect("session");
    assert_eq!(session.status, SessionStatus::Idle);
    assert!(session.approved_tools.is_empty());
    assert_eq!(
        supervisor.decision(&decision).expect("decision").state,
        DecisionState::Retired
    );
}

/// Stop turns a subagent's request down. One its App has no no for, or no
/// longer knows, is closed all the same, so the chat does not wait for good.
#[tokio::test]
async fn a_request_that_cannot_be_turned_down_does_not_leave_the_chat_waiting() {
    for no in [None, Some("deny")] {
        let (supervisor, id, decision) = chat_with_a_subagents_request().await;
        if let Some(no) = no {
            // The App can be told, but this one is not there to hear it.
            let gone = supervisor.entry(&id).await.expect("entry").driver;
            gone.lock().await.shutdown().await.expect("gone");
            supervisor.with_store(|s| {
                let mut asked = s.decision(&decision).expect("decision").clone();
                asked.options = vec![openremote_core::DecisionOption {
                    id: no.into(),
                    label: no.into(),
                }];
                s.append(id, EventPayload::DecisionRequested { decision: asked })
                    .expect("stored");
            });
        }
        supervisor.pump_one(&id, turn_ends()).await.expect("ended");
        supervisor.refuse_subagent_requests(&id, false).await;
        assert_eq!(
            supervisor.decision(&decision).expect("decision").state,
            DecisionState::Retired,
            "{no:?}"
        );
        assert_eq!(
            supervisor.session(&id).expect("session").status,
            SessionStatus::Idle,
            "{no:?}"
        );
    }
}

/// A message a plugin's hook still holds is dropped by Stop, and what a
/// subagent asks is turned down by that same Stop.
#[tokio::test]
async fn a_stop_that_drops_a_held_message_turns_a_subagents_request_down_too() {
    let (supervisor, id, decision) = chat_with_a_subagents_request().await;
    supervisor.pump_one(&id, turn_ends()).await.expect("ended");
    let turn = supervisor.with_store(|s| s.bump_turn(&id)).expect("turn");
    let working = EventPayload::SessionStatusChanged {
        status: SessionStatus::Working,
        reason: None,
    };
    supervisor
        .emit_all(&id, vec![working, EventPayload::TurnStarted { turn }])
        .expect("open turn");
    let (cancel, _held) = oneshot::channel();
    let entry = supervisor.entry(&id).await.expect("entry");
    lock_recovering(&entry.hooking).replace(cancel);

    supervisor.interrupt(&id).await.expect("stops");
    assert_eq!(
        supervisor.decision(&decision).expect("decision").state,
        DecisionState::Retired
    );
    assert_eq!(
        supervisor.session(&id).expect("session").status,
        SessionStatus::Idle
    );
}

/// A write that fails while the old process is settled must not leave the new
/// one unheard.
#[tokio::test]
async fn a_new_process_is_heard_even_when_settling_the_old_one_fails() {
    let (supervisor, id, _) = chat_with_a_subagents_request().await;
    supervisor.pump_one(&id, turn_ends()).await.expect("ended");
    let entry = supervisor.entry(&id).await.expect("entry");
    let generation = lock_recovering(&entry.process).generation;
    let (tx, rx) = mpsc::channel(4);

    // A folder in the file's place: the state cannot be saved.
    let state = supervisor.with_store(|s| s.dir().join("state.json"));
    std::fs::remove_file(&state).expect("state file");
    std::fs::create_dir(&state).expect("in its place");
    assert!(supervisor.take_over(&id, generation, rx).is_err());
    std::fs::remove_dir(&state).expect("writable again");

    tx.send(subagent_asks("cr-new"))
        .await
        .expect("a pump reads");
    let heard = async {
        while !supervisor
            .decisions(&id)
            .iter()
            .any(|d| d.harness_ref.as_deref() == Some("cr-new"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), heard)
        .await
        .expect("the new process is heard");
}

/// A chat with one message, and its copy from before that message.
fn forked(supervisor: &Supervisor, session: Session) -> Session {
    let id = session.id;
    let message = serde_json::from_value(serde_json::json!({
        "id": "m1", "turn": 0, "role": "user", "text": "hello", "at": 0
    }))
    .unwrap();
    supervisor
        .with_store(|store| {
            store.append_batch(
                id,
                vec![
                    EventPayload::SessionCreated { session },
                    EventPayload::MessageAdded { message },
                ],
            )
        })
        .unwrap();
    supervisor
        .fork_chat_before_message(&id, "m1", true)
        .unwrap()
        .session
}

#[tokio::test]
async fn a_copied_chat_drops_an_account_of_another_machine_and_says_so() {
    let supervisor = supervisor();
    let mut chat = session(SessionStatus::Stopped);
    chat.app_account_id = Some(Uuid::new_v4().to_string());
    let copy = forked(&supervisor, chat);
    assert_eq!(copy.app_account_id, None);
    assert_eq!(supervisor.session(&copy.id).unwrap().app_account_id, None);
    let events = supervisor
        .with_store(|store| store.events_after(&copy.id, None))
        .unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::NoteAdded { text } if text.contains("account of another machine")
    )));
}

/// Deleted here is not the same as never here: such a chat stops and says so
/// instead of going on with another sign-in.
#[tokio::test]
async fn a_copied_chat_keeps_an_account_this_machine_had() {
    let supervisor = supervisor();
    let codex = crate::app_accounts::apps::adapter("codex").unwrap();
    let accounts = supervisor.app_accounts.of(codex);
    let account = accounts.create("Work").unwrap().id;
    for deleted in [false, true] {
        if deleted {
            accounts.delete(&account).unwrap();
        }
        let mut chat = session(SessionStatus::Stopped);
        chat.harness = "codex".into();
        chat.app_account_id = Some(account.clone());
        assert!(!supervisor.on_plan(&chat), "an ordinary account has tools");
        let copy = forked(&supervisor, chat);
        assert_eq!(copy.app_account_id.as_ref(), Some(&account));
    }
}

/// Accounts that can't be read right now are not another machine's: the copy
/// is refused, and never goes on with the existing sign-in.
#[tokio::test]
async fn a_chat_is_not_copied_while_its_accounts_cannot_be_read() {
    let supervisor = supervisor();
    let codex = crate::app_accounts::apps::adapter("codex").unwrap();
    let account = supervisor.app_accounts.of(codex).create("Work").unwrap().id;
    let data = supervisor.with_store(|store| store.dir().to_path_buf());
    std::fs::write(data.join("app-accounts/codex/registry.json"), "damaged").unwrap();
    let mut chat = session(SessionStatus::Stopped);
    chat.harness = "codex".into();
    chat.app_account_id = Some(account);
    let id = chat.id;
    supervisor
        .emit_all(&id, vec![EventPayload::SessionCreated { session: chat }])
        .unwrap();
    let refused = supervisor.fork_chat_before_message(&id, "m1", true);
    let why = refused.expect_err("the copy is refused").to_string();
    assert!(
        why.contains("Couldn't read the saved App accounts"),
        "{why}"
    );
    assert_eq!(supervisor.sessions().len(), 1);
}

/// A rule is not saved with an account this machine doesn't have. One it
/// already runs on may be gone by now, and the rule can still be edited.
#[tokio::test]
async fn a_rule_takes_no_unknown_account_and_stays_editable_without_its_own() {
    let supervisor = supervisor();
    let mut rule = interval_rule(60, None, 0);
    rule.harness = "codex".into();
    rule.machine = supervisor.this_machine;
    rule.app_account_id = Some("gone".into());
    supervisor.save_rule(rule.clone(), None, None).unwrap_err();
    assert!(supervisor.rules().is_empty());

    let saved = supervisor.with_store(|s| s.save_rule(rule)).unwrap();
    let mut edited = saved.clone();
    edited.name = "Another name".into();
    let edited = supervisor.save_rule(edited, Some(saved.id), None).unwrap();
    assert_eq!(edited.app_account_id.as_deref(), Some("gone"));
    let mut moved = edited.clone();
    moved.app_account_id = Some("another".into());
    supervisor
        .save_rule(moved, Some(saved.id), None)
        .unwrap_err();
}

/// Other devices read why an unattended run failed, so the reason leaves out
/// what the account is called.
#[tokio::test]
async fn an_unattended_failure_names_the_app_and_not_the_account() {
    let supervisor = supervisor();
    let codex = crate::app_accounts::apps::adapter("codex").unwrap();
    let accounts = supervisor.app_accounts.of(codex);
    let account = accounts.create("Private label").unwrap().id;
    let why = |account: Option<&str>| {
        let error = SupervisorError::Conflict("the first reason".into());
        supervisor
            .unattended_failure("codex", account, error)
            .to_string()
    };
    assert!(why(None).contains("the first reason"));
    let signed_out = why(Some(&account));
    assert!(signed_out.contains("is signed out"), "{signed_out}");
    assert!(!signed_out.contains("Private label"), "{signed_out}");
    accounts.delete(&account).unwrap();
    let deleted = why(Some(&account));
    assert!(deleted.contains("was deleted"), "{deleted}");
}

/// Changing the account is a new chat; only a change of App may bring one.
#[tokio::test]
async fn a_chat_keeps_the_account_it_has_in_its_app() {
    let supervisor = supervisor();
    let mut chat = session(SessionStatus::Stopped);
    chat.harness = "codex".into();
    chat.app_account_id = Some("mine".into());
    let ask = |account: &str, endpoint: Option<&str>| {
        supervisor.check_switch_account(&chat, "codex", account, endpoint)
    };
    assert!(ask("mine", None).is_ok());
    let other = ask("other", None).unwrap_err().to_string();
    assert!(other.contains("A chat keeps its account"), "{other}");
    let both = ask("mine", Some("my-endpoint")).unwrap_err().to_string();
    assert!(both.contains("or a custom endpoint"), "{both}");
}

// ---- messages that could not go in ----

/// Open a turn, as a message the user sent does.
fn open_turn(supervisor: &Supervisor, id: &SessionId) -> u64 {
    let turn = supervisor.with_store(|s| s.bump_turn(id)).expect("turn");
    let working = EventPayload::SessionStatusChanged {
        status: SessionStatus::Working,
        reason: None,
    };
    supervisor
        .emit_all(id, vec![working, EventPayload::TurnStarted { turn }])
        .expect("open turn");
    turn
}

fn settle_at(supervisor: &Supervisor, id: &SessionId, status: SessionStatus) {
    let reason = None;
    supervisor
        .emit_all(
            id,
            vec![EventPayload::SessionStatusChanged { status, reason }],
        )
        .expect("status");
}

fn queued(text: &str) -> QueuedMessage {
    QueuedMessage {
        id: Uuid::new_v4().to_string(),
        text: text.into(),
        at: now_ms(),
        origin: None,
        by: None,
        images: Vec::new(),
    }
}

fn waits_for_the_turn(turn: u64, text: &str) -> Steered {
    Steered {
        ticket: Uuid::new_v4(),
        turn,
        already_shown: false,
        text: text.into(),
        origin: None,
        by: None,
        images: Vec::new(),
        delivered: None,
    }
}

fn queue_of(supervisor: &Supervisor, id: &SessionId) -> (Vec<String>, bool) {
    let session = supervisor.session(id).expect("session");
    let texts = session.queue.into_iter().map(|m| m.text).collect();
    (texts, session.queue_paused)
}

/// What the chat says went wrong, in order.
fn complaints(supervisor: &Supervisor, id: &SessionId) -> Vec<String> {
    supervisor
        .with_store(|s| s.events_after(id, None))
        .expect("events")
        .into_iter()
        .filter_map(|event| match event.payload {
            EventPayload::DaemonError { message } => Some(message),
            _ => None,
        })
        .collect()
}

/// An App that turns down a message in the middle of its work goes on
/// working. The chat was marked as failed, and the next message then ended
/// the work.
#[tokio::test]
async fn a_message_refused_mid_turn_leaves_the_turn_running() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = open_turn(&supervisor, &id);
    // The stand-in's process ends by itself; from then on every write fails.
    let deadline = Instant::now() + Duration::from_secs(30);
    while supervisor.prompt(&id, "and the tests").await.is_ok() {
        assert!(Instant::now() < deadline, "the stand-in never went away");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let session = supervisor.session(&id).expect("session");
    assert_eq!(session.status, SessionStatus::Working);
    assert_eq!(supervisor.current_turn(&id), turn);
    assert_eq!(supervisor.current_turn_open(&id), Some(true));
    let said = complaints(&supervisor, &id);
    assert_eq!(said.len(), 1, "{said:?}");
}

#[tokio::test]
async fn a_message_queued_for_a_chat_that_is_down_is_held() {
    let (supervisor, id) = lifecycle_supervisor().await;
    supervisor.stop(&id).await.expect("stops");
    supervisor.queue_add(&id, "go on").await.expect("queued");
    assert_eq!(
        queue_of(&supervisor, &id),
        (vec!["go on".to_string()], true)
    );
}

/// A picture that is gone cannot be sent. The message stays where it was, and
/// the chat says why nothing happens.
#[tokio::test]
async fn a_queued_message_that_cannot_be_sent_stays_and_says_why() {
    let (supervisor, id) = lifecycle_supervisor().await;
    settle_at(&supervisor, &id, SessionStatus::Idle);
    let mut message = queued("look at this");
    message.images.push(ImageRef {
        blob: "c".repeat(64),
        mime: "image/png".into(),
    });
    supervisor
        .emit_queue(&id, vec![message, queued("then this")], false)
        .expect("queue");
    let _ = supervisor.drain_queue(&id).await;
    assert_eq!(
        queue_of(&supervisor, &id),
        (vec!["look at this".into(), "then this".into()], true)
    );
    let said = complaints(&supervisor, &id);
    assert_eq!(said.len(), 1, "{said:?}");
}

/// The queue lost its next message to a question that was still open: it was
/// taken off the queue first and refused after.
#[tokio::test]
async fn an_open_question_keeps_the_queue_whole() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = open_turn(&supervisor, &id);
    supervisor
        .emit_all(
            &id,
            vec![EventPayload::DecisionRequested {
                decision: Decision {
                    id: DecisionId::new(),
                    session_id: id,
                    turn: turn + 1,
                    kind: openremote_core::DecisionKind::Question,
                    state: DecisionState::Pending,
                    harness_request: Value::Null,
                    harness_ref: Some("cr-1".into()),
                    tool_name: None,
                    options: Vec::new(),
                    created_at: now_ms(),
                    answer: None,
                },
            }],
        )
        .expect("asked");
    settle_at(&supervisor, &id, SessionStatus::Idle);
    supervisor
        .require_no_question(&id)
        .expect_err("it still waits for an answer");
    supervisor
        .emit_queue(&id, vec![queued("go on")], false)
        .expect("queue");
    let _ = supervisor.drain_queue(&id).await;
    assert_eq!(queue_of(&supervisor, &id).0, vec!["go on".to_string()]);
}

/// "Send now" ends the turn first. The message was kept in memory only, and
/// went with the App when the App went first.
#[tokio::test]
async fn a_message_waiting_for_a_turn_to_stop_outlives_its_app() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = open_turn(&supervisor, &id);
    supervisor
        .emit_queue(&id, vec![queued("later")], false)
        .expect("queue");
    lock_recovering(&supervisor.steer_next).insert(id, waits_for_the_turn(turn, "now"));
    supervisor
        .settle_terminal_locked(&id, false)
        .await
        .expect("the App went away");
    assert_eq!(
        queue_of(&supervisor, &id),
        (vec!["now".into(), "later".into()], true)
    );
}

/// The same for a stop. What was left behind also refused every later
/// message: one was "already waiting for this turn to stop".
#[tokio::test]
async fn a_stop_gives_back_the_message_that_waited_for_it() {
    for force in [false, true] {
        let (supervisor, id) = lifecycle_supervisor().await;
        let turn = open_turn(&supervisor, &id);
        lock_recovering(&supervisor.steer_next).insert(id, waits_for_the_turn(turn, "now"));
        if force {
            supervisor.force_stop(&id).await.expect("stops");
        } else {
            supervisor.stop(&id).await.expect("stops");
        }
        assert_eq!(
            queue_of(&supervisor, &id),
            (vec!["now".to_string()], true),
            "force: {force}"
        );
        assert!(!lock_recovering(&supervisor.steer_next).contains_key(&id));
    }
}

/// A call the App never answers holds its driver. A forced stop is for just
/// that, and waited for it.
#[tokio::test]
async fn a_forced_stop_does_not_wait_for_a_call_that_hangs() {
    let (supervisor, id) = lifecycle_supervisor().await;
    open_turn(&supervisor, &id);
    let entry = supervisor.entry(&id).await.expect("entry");
    let _hangs = entry.driver.lock().await;
    let stopped = tokio::time::timeout(Duration::from_secs(20), supervisor.force_stop(&id))
        .await
        .expect("the stop ends")
        .expect("stops");
    assert_eq!(stopped.status, SessionStatus::Stopped);
}

/// A chat in a Git project of its own.
async fn chat_in_a_project() -> (Arc<Supervisor>, SessionId, tempfile::TempDir) {
    let (supervisor, id) = lifecycle_supervisor().await;
    settle_at(&supervisor, &id, SessionStatus::Idle);
    let project = tempfile::tempdir().expect("project");
    let made = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(project.path())
        .status()
        .expect("git runs");
    assert!(made.success());
    let mut session = supervisor.session(&id).expect("session");
    session.workspace = Some(project.path().to_path_buf());
    supervisor
        .emit_all(&id, vec![EventPayload::SessionUpdated { session }])
        .expect("in the project");
    (supervisor, id, project)
}

/// Git can take minutes to read a large project, and other chats' reads of it
/// go first. Neither the user nor the App waits for that.
#[tokio::test]
async fn a_message_reaches_the_app_while_git_reads_the_project() {
    let (supervisor, id, project) = chat_in_a_project().await;
    let root = crate::git_place::place(project.path())
        .expect("a Git project")
        .root;
    let lock = supervisor.repo_snapshot_lock(&root);
    let _another_chat_reads = lock.lock().await;
    // The stand-in App is gone, so its answer to the message is an error:
    // that it comes at all means the message was handed over.
    let handed = tokio::time::timeout(Duration::from_secs(3), supervisor.prompt(&id, "hello"))
        .await
        .expect("the message waits for Git");
    assert!(handed.is_err());
    let events = supervisor
        .with_store(|s| s.events_after(&id, None))
        .expect("events");
    assert!(events.iter().any(|e| e.kind() == "message.added"));
}

#[tokio::test]
async fn a_project_read_before_the_agent_acts_is_the_turns_snapshot() {
    let (supervisor, id, project) = chat_in_a_project().await;
    std::fs::write(project.path().join("a.txt"), "before").expect("a file");
    let turn = open_turn(&supervisor, &id);
    supervisor.capture_pre_turn_snapshot(&id, turn, 0).await;
    assert!(supervisor.turn_snapshot(&id, turn).is_ok());
}

/// The agent may have changed the project by then, and a revert to such a
/// snapshot would keep its edits.
#[tokio::test]
async fn a_project_read_after_the_agent_acts_is_no_snapshot() {
    let (supervisor, id, _project) = chat_in_a_project().await;
    let turn = open_turn(&supervisor, &id);
    supervisor
        .pump_one(
            &id,
            DriverEvent::TextDelta {
                text: "On it".into(),
            },
        )
        .await
        .expect("the agent speaks");
    supervisor.capture_pre_turn_snapshot(&id, turn, 0).await;
    assert!(supervisor.turn_snapshot(&id, turn).is_err());
    // The next turn's is its own.
    settle_at(&supervisor, &id, SessionStatus::Idle);
    let next = open_turn(&supervisor, &id);
    supervisor.capture_pre_turn_snapshot(&id, next, 0).await;
    assert!(supervisor.turn_snapshot(&id, next).is_ok());
}

/// An App that takes the interrupt and never says its turn is over must not
/// keep the chat from ever sending again.
#[tokio::test]
async fn a_turn_that_never_ends_gives_the_waiting_message_back() {
    let (supervisor, id) = lifecycle_supervisor().await;
    let turn = open_turn(&supervisor, &id);
    let waiting = waits_for_the_turn(turn, "now");
    let ticket = waiting.ticket;
    lock_recovering(&supervisor.steer_next).insert(id, waiting);
    // One that waited earlier changes nothing for this one.
    supervisor.turn_never_ended(&id, Uuid::new_v4()).await;
    assert!(queue_of(&supervisor, &id).0.is_empty());
    supervisor.turn_never_ended(&id, ticket).await;
    assert_eq!(queue_of(&supervisor, &id), (vec!["now".to_string()], true));
    assert!(!lock_recovering(&supervisor.steer_next).contains_key(&id));
    assert_eq!(complaints(&supervisor, &id).len(), 1);
}

/// A chat of Codex's conversation `conversation` that was asked something.
fn asked(supervisor: &Supervisor, conversation: &str) -> SessionId {
    let mut chat = session(SessionStatus::Idle);
    chat.harness = "codex".into();
    chat.harness_session_ref = Some(conversation.into());
    let id = chat.id;
    let message = serde_json::from_value(serde_json::json!({
        "id": "m1", "turn": 0, "role": "user", "text": "build a page", "at": 0
    }))
    .unwrap();
    supervisor
        .emit_all(
            &id,
            vec![
                EventPayload::SessionCreated { session: chat },
                EventPayload::MessageAdded { message },
            ],
        )
        .unwrap();
    id
}

#[tokio::test]
async fn a_chat_takes_the_title_its_app_saved_and_keeps_its_place() {
    let supervisor = supervisor();
    let chat = |n: u8| format!("01800000-0000-7000-8000-00000000000{n}");
    let (named, renamed) = (asked(&supervisor, &chat(1)), asked(&supervisor, &chat(2)));
    supervisor.rename(&renamed, "Mine").unwrap();
    let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let chats = crate::native_chats::NativeChats::of_codex(
        data.path(),
        home.path(),
        &[(&chat(1), "Build landing page"), (&chat(2), "Its name")],
    );
    let before = supervisor.session(&named).unwrap().updated_at;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    supervisor.adopt_saved_titles(&chats);
    let now = supervisor.session(&named).unwrap();
    assert_eq!(now.title.as_deref(), Some("Build landing page"));
    assert_eq!(now.title_source, Some(openremote_core::TitleSource::App));
    assert_eq!(now.updated_at, before);
    let now = supervisor.session(&renamed).unwrap();
    assert_eq!(now.title.as_deref(), Some("Mine"));
}

#[tokio::test]
async fn an_apps_title_replaces_the_first_message_and_never_a_chosen_name() {
    let (supervisor, _) = lifecycle_supervisor().await;
    let id = asked(&supervisor, "thread-1");
    let titled = |title: &str| DriverEvent::TitleReported {
        title: title.into(),
    };
    let name = || supervisor.session(&id).unwrap().title.unwrap();
    assert_eq!(name(), "build a page");
    supervisor
        .pump_one(&id, titled("Build page."))
        .await
        .unwrap();
    assert_eq!(name(), "Build page");
    supervisor
        .pump_one(&id, titled("Build landing page"))
        .await
        .unwrap();
    assert_eq!(name(), "Build landing page");
    let events = supervisor.turn_events(&id).len();
    supervisor
        .pump_one(&id, titled("Build landing page"))
        .await
        .unwrap();
    supervisor.pump_one(&id, titled("  ")).await.unwrap();
    assert_eq!(supervisor.turn_events(&id).len(), events, "nothing new");
    supervisor.rename(&id, "Mine").unwrap();
    supervisor
        .pump_one(&id, titled("Its own again"))
        .await
        .unwrap();
    assert_eq!(name(), "Mine");
}
