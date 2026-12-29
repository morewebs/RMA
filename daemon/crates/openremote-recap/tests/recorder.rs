use openremote_core::{
    Decision, DecisionId, DecisionKind, DecisionOption, DecisionState, EventPayload, SessionId,
    SessionStatus, TurnOutcome,
};
use openremote_recap::{Capture, History, Origin, Recorder};
use serde_json::{Value, json};

const T0: i64 = 1_800_000_000;

fn observe(rec: &mut Recorder, session: SessionId, at: i64, payload: EventPayload) {
    let event = Capture::new(at, &payload).unwrap();
    rec.observe(session, event, || {
        Some(Origin::new("codex", r"C:\private\Project\"))
    });
}

fn start(turn: u64) -> EventPayload {
    EventPayload::TurnStarted { turn }
}

fn end(turn: u64) -> EventPayload {
    EventPayload::TurnCompleted {
        turn,
        outcome: "interrupted".into(),
        coarse: TurnOutcome::Interrupted,
    }
}

fn tool(turn: u64, name: &str, id: &str, input: Value) -> EventPayload {
    EventPayload::ToolStarted {
        turn,
        name: name.into(),
        input,
        call_id: Some(id.into()),
        parent_call_id: None,
    }
}

fn result(turn: u64, name: &str, id: &str, is_error: bool, output: Value) -> EventPayload {
    EventPayload::ToolResult {
        turn,
        name: name.into(),
        output,
        is_error,
        call_id: Some(id.into()),
        parent_call_id: None,
        images: vec![],
        shown: Vec::new(),
    }
}

fn ask(session_id: SessionId, id: DecisionId, kind: DecisionKind) -> EventPayload {
    EventPayload::DecisionRequested {
        decision: Decision {
            id,
            session_id,
            turn: 0,
            kind,
            state: DecisionState::Pending,
            harness_request: json!({"prompt":"secret plan"}),
            harness_ref: None,
            tool_name: None,
            options: vec![DecisionOption {
                id: "opt-2".into(),
                label: "Reject".into(),
            }],
            created_at: T0 * 1000,
            answer: None,
        },
    }
}

fn answer(id: DecisionId, choice: &str) -> EventPayload {
    EventPayload::DecisionResponded {
        decision_id: id,
        choice: choice.into(),
        reply: None,
        by: None,
    }
}

#[test]
fn completed_edits_and_typed_questions_count_but_no_chat_payload_is_saved() {
    let mut rec = Recorder::new(History::default());
    let s = SessionId::new();
    observe(&mut rec, s, T0, start(0));
    for (id, input, failed) in [
        (
            "edit",
            json!({"file_path":"/private/a.rs","old_string":"a\nb\nc","new_string":"a\nB\nc\nd"}),
            false,
        ),
        (
            "write",
            json!({"TargetFile":"/private/b.rs","CodeContent":"one\ntwo\nthree\n"}),
            false,
        ),
        (
            "same",
            json!({"path":"/private/a.rs","oldText":"x","newText":"y"}),
            false,
        ),
        (
            "failed",
            json!({"path":"/private/fail.rs","content":"should not count"}),
            true,
        ),
    ] {
        observe(&mut rec, s, T0 + 1, tool(0, "Edit", id, input));
        observe(
            &mut rec,
            s,
            T0 + 2,
            result(0, "Edit", id, failed, Value::Null),
        );
    }
    observe(
        &mut rec,
        s,
        T0 + 3,
        tool(
            0,
            "commandExecution",
            "run",
            json!({"command":"private command"}),
        ),
    );
    observe(
        &mut rec,
        s,
        T0 + 3,
        tool(
            0,
            "AskUserQuestion",
            "ask",
            json!({"question":"secret plan"}),
        ),
    );
    let question = DecisionId::new();
    observe(
        &mut rec,
        s,
        T0 + 3,
        ask(s, question, DecisionKind::Question),
    );
    observe(&mut rec, s, T0 + 4, answer(question, "opt-2"));
    observe(
        &mut rec,
        s,
        T0 + 4,
        tool(
            0,
            "Write",
            "pending",
            json!({"path":"/private/pending.rs","content":"must not count"}),
        ),
    );
    observe(&mut rec, s, T0 + 5, end(0));
    assert_eq!(
        serde_json::to_value(rec.history().view(0)).unwrap(),
        json!({
            "turns": [{"app":"codex","project":"Project","start":T0,"end":T0+5,
                "files_changed":2,"lines_added":6,"lines_removed":2,"commands_run":1,"questions":1}],
            "decisions": [], "prefs": {"enabled":true,"hide_projects":false,"last_shown_week":""}
        })
    );
    let saved = serde_json::to_string(rec.history()).unwrap();
    for payload in [
        "secret plan",
        "private command",
        "a.rs",
        "private",
        "three",
        "pending",
        &s.to_string(),
    ] {
        assert!(!saved.contains(payload), "saved {payload}");
    }
}

#[test]
fn completed_patch_replaces_preview_and_preserves_other_turns() {
    let mut rec = Recorder::new(History::default());
    let s = SessionId::new();
    let other = SessionId::new();
    observe(&mut rec, s, T0, start(0));
    rec.observe(other, Capture::new(T0 + 1, &start(0)).unwrap(), || {
        Some(Origin::new("pi", "Other"))
    });
    observe(
        &mut rec,
        s,
        T0 + 2,
        tool(
            0,
            "fileChange",
            "patch",
            json!({"changes":[{"path":"draft","diff":"+preview\n"}]}),
        ),
    );
    observe(
        &mut rec,
        s,
        T0 + 3,
        result(
            0,
            "fileChange",
            "patch",
            false,
            json!(json!({"changes":[
        {"path":"a","diff":"--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n\\ No newline at end of file"},
        {"path":"b","diff":"+one\n+two\n"}
    ]}).to_string()),
        ),
    );
    // Close the old draft when the next turn starts; a late completion must not close the new one.
    observe(&mut rec, s, T0 + 4, start(1));
    observe(&mut rec, s, T0 + 5, end(0));
    observe(&mut rec, s, T0 + 6, end(1));
    observe(
        &mut rec,
        other,
        T0 + 7,
        EventPayload::SessionStatusChanged {
            status: SessionStatus::Failed,
            reason: None,
        },
    );
    let records = &rec.history().turns;
    assert_eq!(records.len(), 3);
    assert_eq!(
        (
            records[0].end,
            records[0].files_changed,
            records[0].lines_added,
            records[0].lines_removed
        ),
        (T0 + 3, 2, 3, 1)
    );
    assert_eq!((records[1].start, records[1].end), (T0 + 4, T0 + 6));
    assert_eq!(
        (
            records[2].app.as_str(),
            records[2].project.as_str(),
            records[2].end
        ),
        ("pi", "Other", T0 + 7)
    );
}

#[test]
fn decisions_only_count_known_answered_approvals_and_retire_at_end() {
    let mut rec = Recorder::new(History::default());
    let s = SessionId::new();
    observe(&mut rec, s, T0, start(0));
    for (choice, expected) in [
        ("opt-2", "deny"),
        ("acceptForSession", "allow"),
        ("abortCommand", "deny"),
    ] {
        let id = DecisionId::new();
        observe(&mut rec, s, T0 + 1, ask(s, id, DecisionKind::Approval));
        observe(&mut rec, s, T0 + 2, answer(id, choice));
        observe(&mut rec, s, T0 + 2, answer(id, choice));
        assert_eq!(
            serde_json::to_value(rec.history().decisions.last().unwrap()).unwrap(),
            json!({"app":"codex","date":T0+2,"decision":expected})
        );
    }
    let retired = DecisionId::new();
    observe(&mut rec, s, T0 + 3, ask(s, retired, DecisionKind::Approval));
    observe(
        &mut rec,
        s,
        T0 + 3,
        EventPayload::DecisionRetired {
            decision_id: retired,
            by: None,
        },
    );
    observe(&mut rec, s, T0 + 4, answer(retired, "opt-2"));
    let closed = DecisionId::new();
    observe(&mut rec, s, T0 + 5, ask(s, closed, DecisionKind::Approval));
    observe(&mut rec, s, T0 + 6, end(0));
    observe(&mut rec, s, T0 + 7, answer(closed, "opt-2"));
    assert_eq!(rec.history().decisions.len(), 3);
}

#[test]
fn disabled_or_cleared_drafts_cannot_reappear_on_late_events() {
    let mut rec = Recorder::new(History::default());
    let s = SessionId::new();
    observe(&mut rec, s, T0, start(0));
    observe(&mut rec, s, T0 + 1, end(0));
    observe(&mut rec, s, T0 + 2, start(1));
    rec.patch_prefs(Some(false), Some(true));
    observe(&mut rec, s, T0 + 3, start(2));
    observe(&mut rec, s, T0 + 4, end(2));
    assert_eq!(rec.history().turns.len(), 1);
    rec.patch_prefs(Some(true), None);
    observe(&mut rec, s, T0 + 4, tool(1, "Bash", "late", json!({})));
    observe(&mut rec, s, T0 + 5, end(1));
    assert_eq!(rec.history().turns.len(), 1);
    observe(&mut rec, s, T0 + 6, start(3));
    assert!(rec.mark_shown("2027-01-11"));
    assert!(!rec.mark_shown("2027-01-11"));
    rec.clear();
    observe(&mut rec, s, T0 + 7, end(3));
    assert!(rec.history().turns.is_empty());
    assert!(rec.history().prefs.hide_projects);
    assert_eq!(rec.history().prefs.last_shown_week, "2027-01-11");
}

#[test]
fn retention_has_an_inclusive_age_edge_and_caps_turns_and_decisions() {
    let window = 12 * 7 * 86400;
    let cutoff = T0 - window;
    let mut h: History = serde_json::from_value(json!({
        "turns":[{"start":cutoff-1},{"start":cutoff}],
        "decisions":[{"date":cutoff-1},{"date":cutoff,"decision":"deny"}]
    }))
    .unwrap();
    assert!(h.prune(T0));
    assert_eq!(h.turns[0].start, cutoff);
    assert_eq!(h.decisions[0].date, cutoff);
    assert_eq!(h.turns.len(), 1);
    assert_eq!(h.decisions.len(), 1);
    let short: History = serde_json::from_value(json!({
        "turns": (0..10_005).rev().map(|i|json!({"start":cutoff+i})).collect::<Vec<_>>(),
        "decisions": (0..10_005).rev().map(|i|json!({"date":cutoff+i})).collect::<Vec<_>>(),
    }))
    .unwrap();
    h = short;
    assert!(h.prune(T0));
    assert_eq!((h.turns.len(), h.turns[0].start), (10_000, cutoff + 5));
    assert_eq!(
        (h.decisions.len(), h.decisions[0].date),
        (10_000, cutoff + 5)
    );
    assert_eq!(
        serde_json::to_value(h.view(cutoff + 10_003)).unwrap()["turns"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn inactivity_closes_at_the_last_observed_event_and_live_drafts_are_bounded() {
    let mut rec = Recorder::new(History::default());
    let s = SessionId::new();
    observe(&mut rec, s, T0, start(0));
    observe(&mut rec, s, T0 + 600, tool(0, "Bash", "run", Value::Null));
    rec.close_stale(T0 + 3 * 3600);
    assert_eq!(rec.history().turns[0].end, T0 + 600);
    for offset in 0..257 {
        observe(&mut rec, SessionId::new(), T0 + 3 * 3600 + offset, start(0));
    }
    assert_eq!(rec.history().turns.len(), 2);
    assert_eq!(rec.history().turns[1].start, T0 + 3 * 3600);
}
