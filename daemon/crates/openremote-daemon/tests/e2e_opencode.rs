//! OpenCode e2e: the real HTTP API + SSE driving the real
//! openremote-opencode driver against the fixture's serve mode - a real
//! HTTP server with basic auth and the SSE bus, so the driver's entire
//! HTTP surface is exercised (spawn, listening-line discovery, auth,
//! session create, prompt, the event bus, permission and question
//! replies over HTTP).

mod common;

use common::*;
use serde_json::json;

async fn opencode_daemon(scenario: Option<&str>) -> (TestDaemon, tempfile::TempDir) {
    let daemon = start_daemon(&[
        ("claude", fixture_agent()),
        ("codex", fixture_agent()),
        ("grok", fixture_agent()),
        ("pi", fixture_agent()),
        ("opencode", fixture_agent()),
    ])
    .await;
    let ws = workspace(scenario);
    (daemon, ws)
}

async fn create_opencode(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "oc-create", "harness": "opencode", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    created.body["id"].as_str().expect("session id").to_string()
}

#[tokio::test]
async fn an_opencode_prompt_runs_a_real_turn_over_http() {
    let (daemon, ws) = opencode_daemon(Some("plain")).await;
    let id = create_opencode(&daemon, &ws).await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let _ = events;
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["harness_session_ref"].as_str(),
        Some("ses_fixture_1"),
        "opencode's own session id is the ref: {}",
        session.raw
    );

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-p1", "text": "ship the notes"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "message.delta",
            "message.added",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "stop", "opencode's own word");
    assert_eq!(completed.1["coarse"], "completed");
    let agent = events
        .iter()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .expect("agent message");
    assert!(
        agent.1["message"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("ship the notes"),
        "events:\n{}",
        dump(&events)
    );
}

/// A chat whose App ends while it starts says why, and once the cause is gone
/// it starts again: no message went in, so there is nothing to lose.
#[tokio::test]
async fn a_chat_whose_app_could_not_start_says_why_and_can_be_started_again() {
    let (daemon, ws) = opencode_daemon(Some("no-start")).await;
    let id = create_opencode(&daemon, &ws).await;
    let failed = until_status(&daemon, &id, &["failed"]).await;
    let why = "OpenCode could not start: it stopped with exit code 1.\n\
               Error: Unexpected error, the database is locked";
    assert_eq!(failed["last_error"], why, "{failed}");
    assert_eq!(failed["next_turn"], 0, "{failed}");

    let resume = format!("/sessions/{id}/resume");
    let again = call(
        &daemon,
        "POST",
        &resume,
        Some(json!({"request_id": "oc-resume-1"})),
    )
    .await;
    assert_eq!(again.status, 409, "raw: {}", again.raw);
    assert!(
        again.raw.contains("the database is locked"),
        "{}",
        again.raw
    );

    std::fs::write(ws.path().join("fixture-scenario"), "plain").expect("scenario file");
    let again = call(
        &daemon,
        "POST",
        &resume,
        Some(json!({"request_id": "oc-resume-2"})),
    )
    .await;
    assert_eq!(again.status, 200, "raw: {}", again.raw);
    let prompt = json!({"request_id": "oc-again", "text": "ship the notes"});
    let path = format!("/sessions/{id}/prompts");
    call(&daemon, "POST", &path, Some(prompt)).await;
    let events = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;
    let answered = events.iter().any(|(_, p)| {
        kind(p) == "message.added"
            && p["message"]["role"] == "assistant"
            && p["message"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("ship the notes"))
    });
    assert!(answered, "events:\n{}", dump(&events));
}

#[tokio::test]
async fn opencode_permissions_flow_with_opencode_words() {
    let (daemon, ws) = opencode_daemon(Some("ask")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-p1", "text": "run the thing"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .and_then(|(_, p)| p.get("decision"))
        .expect("the decision");
    assert_eq!(decision["kind"], "approval");
    assert_eq!(
        decision["harness_request"]["action"], "bash",
        "opencode's own permission action rides verbatim"
    );
    let options: Vec<&str> = decision["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|o| o["id"].as_str().expect("option id"))
        .collect();
    // OpenCode's own reply words.
    assert_eq!(options, vec!["once", "always", "reject"]);
    let decision_id = decision["id"].as_str().expect("decision id").to_string();

    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "oc-a1", "choice": "once"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "decision.responded",
            "session.status_changed",
            "tool.started",
            "tool.result",
            "message.added",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let tool = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .expect("tool.result");
    assert_eq!(tool.1["name"], "bash");
    assert_eq!(tool.1["is_error"], false);
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "stop");
}

#[tokio::test]
async fn opencode_questions_flow_with_their_own_labels() {
    let (daemon, ws) = opencode_daemon(Some("question")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-p1", "text": "migrate the db"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .and_then(|(_, p)| p.get("decision"))
        .expect("the decision");
    assert_eq!(decision["kind"], "question");
    assert_eq!(
        decision["harness_request"]["questions"][0]["question"],
        "Which database?"
    );
    let options: Vec<&str> = decision["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|o| o["id"].as_str().expect("option id"))
        .collect();
    assert_eq!(options, vec!["Postgres", "SQLite"]);
    let decision_id = decision["id"].as_str().expect("decision id").to_string();

    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "oc-a1", "choice": "\0or-question/1:{\"answers\":[[\"Postgres\"]]}"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "decision.responded",
            "session.status_changed",
            "message.added",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let agent = events
        .iter()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .expect("agent message");
    assert!(
        agent.1["message"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("Postgres"),
        "the chosen label flows into the turn; events:\n{}",
        dump(&events)
    );
}

#[tokio::test]
async fn opencode_question_form_delivers_all_fields_in_one_reply() {
    let (daemon, ws) = opencode_daemon(Some("question-form")).await;
    let id = create_opencode(&daemon, &ws).await;
    let events_path = format!("/sessions/{id}/events");
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-form-prompt", "text": "ask about the deployment"})),
    )
    .await;
    let events = until_kinds(&daemon, &events_path, &["decision.requested"]).await;
    let decision = &events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .unwrap()
        .1["decision"];
    let questions = decision["harness_request"]["questions"].as_array();
    assert_eq!(
        questions.map(Vec::len),
        Some(2),
        "both form fields must reach the card"
    );
    let questions = questions.unwrap();
    assert_eq!(questions[0]["question"], "Where should this run?");
    assert_eq!(questions[1]["multiple"], true);
    let decision_id = decision["id"].as_str().unwrap();
    let path = format!("/decisions/{decision_id}/answer");
    let partial = call(
        &daemon, "POST", &path,
        Some(json!({"request_id": "oc-form-partial", "reply": {"kind": "answers", "answers": [["managed"]]}})),
    ).await;
    assert!(
        partial.status >= 400,
        "partial answer was accepted: {}",
        partial.raw
    );
    let reply = call(
        &daemon, "POST", &path,
        Some(json!({"request_id": "oc-form-answer", "reply": {"kind": "answers", "answers": [["managed"], ["backup", "export"]]}})),
    ).await;
    assert_eq!(reply.status, 200, "{}", reply.raw);
    let events = until_kinds(
        &daemon,
        &events_path,
        &[
            "decision.responded",
            "session.status_changed",
            "message.added",
            "turn.completed",
        ],
    )
    .await;
    let answer = events
        .iter()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .unwrap();
    assert_eq!(
        answer.1["message"]["text"],
        "done: {\"features\":[\"backup\",\"export\"],\"hosting\":\"managed\"}"
    );
}

#[tokio::test]
async fn sending_now_dismisses_the_opencode_form_and_bypasses_the_queue() {
    let (daemon, ws) = opencode_daemon(Some("question-form")).await;
    let id = create_opencode(&daemon, &ws).await;
    let events_path = format!("/sessions/{id}/events");
    let prompts_path = format!("/sessions/{id}/prompts");
    let prompt = call(
        &daemon,
        "POST",
        &prompts_path,
        Some(json!({"request_id": "ask-form", "text": "ask about the deployment"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    let events = until_kinds(
        &daemon,
        &events_path,
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision_id = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .unwrap()
        .1["decision"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let queued = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/queue"),
        Some(json!({"request_id": "unrelated-queued", "text": "A different follow-up"})),
    )
    .await;
    assert_eq!(queued.status, 200, "{}", queued.raw);

    let path = format!("/sessions/{id}/steer");
    let body = json!({"request_id": "replace-question", "text": "Use the existing service instead.", "dismiss_questions": true});
    let sent = call(&daemon, "POST", &path, Some(body.clone())).await;
    assert_eq!(sent.status, 200, "{}", sent.raw);
    let retried = call(&daemon, "POST", &path, Some(body)).await;
    assert_eq!(retried.status, 200, "{}", retried.raw);
    let events = until_kinds(
        &daemon,
        &events_path,
        &[
            "turn.started",
            "message.added",
            "message.delta",
            "message.added",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    assert!(
        events
            .iter()
            .any(|(_, p)| p["message"]["text"] == "done: Use the existing service instead.")
    );
    assert_eq!(
        events
            .iter()
            .filter(|(_, p)| p["message"]["text"] == "Use the existing service instead.")
            .count(),
        1
    );
    assert!(!events.iter().any(|(_, p)| kind(p) == "decision.responded"));
    let closed: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "decision.retired" && p["decision_id"] == decision_id)
        .collect();
    assert_eq!(closed.len(), 1, "the question closes once");
    assert_eq!(
        closed[0].1["by"], "person",
        "and the record says who did it"
    );
    assert!(
        events
            .iter()
            .any(|(_, p)| kind(p) == "turn.completed" && p["coarse"] == "interrupted")
    );
    assert!(
        !events
            .iter()
            .any(|(_, p)| p["message"]["text"] == "A different follow-up")
    );
    let late = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "late-form-answer", "choice": "managed"})),
    )
    .await;
    assert_eq!(late.status, 409, "{}", late.raw);
}

#[tokio::test]
async fn opencode_interrupts_and_resumes() {
    let (daemon, ws) = opencode_daemon(Some("ask")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-p1", "text": "needs approval"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;

    // Interrupt while the permission is pending.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/interrupt"),
        Some(json!({"request_id": "oc-int"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "aborted", "opencode's own word");
    assert_eq!(completed.1["coarse"], "interrupted");

    // Stop kills the serve child; resume reattaches the same session id.
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "oc-stop"})),
    )
    .await;
    assert_eq!(stopped.body["status"], "stopped", "raw: {}", stopped.raw);
    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "oc-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["harness_session_ref"].as_str(),
        Some("ses_fixture_1"),
        "resume rides the same opencode session"
    );
}

/// A chat whose session OpenCode no longer has would go on empty.
#[tokio::test]
async fn a_chat_that_is_gone_from_opencode_is_not_started_over() {
    let (daemon, ws) = opencode_daemon(None).await;
    let id = create_opencode(&daemon, &ws).await;
    // Before its first message a chat has nothing to go back to.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "gone-prompt", "text": "hello"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "gone-stop"})),
    )
    .await;
    assert_eq!(stopped.body["status"], "stopped", "raw: {}", stopped.raw);
    std::fs::write(ws.path().join("fixture-scenario"), "gone").unwrap();
    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "gone-resume"})),
    )
    .await;
    assert_ne!(resumed.status, 200, "raw: {}", resumed.raw);
    assert!(
        resumed
            .raw
            .contains("This chat isn't in OpenCode's history on this machine."),
        "raw: {}",
        resumed.raw
    );
}

#[tokio::test]
async fn a_failed_step_ends_the_turn_with_opencodes_own_error() {
    // A provider failure: step.failed is the only boundary - no
    // step.ended follows (the real CLI's shape, observed live) - and the
    // turn must still complete with OpenCode's own error words.
    let (daemon, ws) = opencode_daemon(Some("fail")).await;
    let id = create_opencode(&daemon, &ws).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-fail", "text": "ship the notes"})),
    )
    .await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        // daemon.error rides after the status change - collect past it so
        // the harness's own error words are in the batch.
        &["turn.completed", "session.status_changed", "daemon.error"],
    )
    .await;
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "error");
    assert_eq!(completed.1["coarse"], "failed");
    let error = events
        .iter()
        .find(|(_, p)| kind(p) == "daemon.error")
        .expect("the harness's own error as a note");
    assert_eq!(
        error.1["message"].as_str().expect("message"),
        "Provider request failed with HTTP 403",
        "opencode's own error words"
    );

    // The session lands idle, not working-forever.
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(session.body["status"], "idle", "raw: {}", session.raw);
}

/// A server-side close of the event stream mid-turn is terminal for the
/// session, not silence: the fixture's `drop`
/// scenario closes the SSE connection after the first delta and never
/// finishes the turn. The watcher reports the boundary (StdoutClosed),
/// so the supervisor fails the session instead of leaving it Working
/// forever behind a live serve child.
#[tokio::test]
async fn repeated_server_side_event_stream_closes_land_the_session_terminal() {
    let (daemon, ws) = opencode_daemon(Some("drop")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-drop", "text": "ship the notes"})),
    )
    .await;

    // The turn starts, the delta lands, then the stream closes: the
    // watcher reports the boundary, the supervisor closes the open turn
    // with a failed boundary and fails the session. The old watcher
    // ended silently on a clean EOF and the session sat Working forever
    // behind a live serve child.
    let path = format!("/sessions/{id}/events");
    let events = tokio::time::timeout(
        std::time::Duration::from_secs(12),
        until_kinds(
            &daemon,
            &path,
            &["message.delta", "turn.completed", "session.status_changed"],
        ),
    )
    .await
    .expect("repeated closes must exhaust retries and settle the turn");
    let boundary = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("the synthetic boundary closes the open turn");
    assert_eq!(boundary.1["coarse"], "failed", "events:\n{}", dump(&events));
    let terminal = events
        .iter()
        .rev()
        .find(|(_, p)| kind(p) == "session.status_changed")
        .expect("a status change after the drop");
    assert_eq!(
        terminal.1["status"],
        "failed",
        "exhausting reconnects must not leave the session working; events:\n{}",
        dump(&events)
    );
    assert_eq!(
        terminal.1["reason"].as_str().unwrap_or_default(),
        "harness process exited",
        "the boundary is the harness's own exit vocabulary"
    );
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(session.body["status"], "failed", "raw: {}", session.raw);
}

/// OpenCode goes on while nobody listens. What it said and did in that time,
/// and that it finished, was lost: the chat stayed on Working for good.
#[tokio::test]
async fn a_turn_that_ends_between_two_connections_is_told_in_full() {
    let (daemon, ws) = opencode_daemon(Some("missed-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-missed", "text": "keep going"})),
    )
    .await;
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    let said: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .map(|(_, p)| p["message"]["text"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(said, ["Looking.", "done: keep going"], "{}", dump(&events));
    for once in ["tool.started", "tool.result", "turn.completed"] {
        let count = events.iter().filter(|(_, p)| kind(p) == once).count();
        assert_eq!(count, 1, "{once}:\n{}", dump(&events));
    }
    until_status(&daemon, &id, &["idle"]).await;
}

#[tokio::test]
async fn a_request_made_between_two_connections_can_be_answered() {
    let (daemon, ws) = opencode_daemon(Some("missed-ask-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-asked", "text": "run it"})),
    )
    .await;
    let events = until_count(&daemon, &path, "decision.requested", 1).await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .map(|(_, p)| p["decision"]["id"].as_str().expect("id").to_string())
        .expect("asked");
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "oc-answer", "choice": "once"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    assert!(
        events
            .iter()
            .any(|(_, p)| p["message"]["text"] == "once: run it"),
        "{}",
        dump(&events)
    );
}

/// The model does not answer and OpenCode tries again and again. The chat
/// said nothing of it and just looked busy.
#[tokio::test]
async fn a_chat_says_that_its_model_does_not_answer() {
    let (daemon, ws) = opencode_daemon(Some("waits-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-waits", "text": "go"})),
    )
    .await;
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    let notes: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "note.added")
        .map(|(_, p)| p["text"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        notes,
        ["OpenCode got no answer from its model and is trying again: Rate limited, try 1"],
        "told once for the three tries"
    );
}

/// The agent's own run ends while its subagent works on. The chat called that
/// the end, and everything after it came into a chat that looked finished.
#[tokio::test]
async fn a_chat_works_until_its_background_subagent_has_reported() {
    let (daemon, ws) = opencode_daemon(Some("background-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-bg", "text": "hand it on"})),
    )
    .await;
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    let at =
        |wanted: &dyn Fn(&serde_json::Value) -> bool| events.iter().position(|(_, p)| wanted(p));
    let said = at(&|p| p["message"]["text"] == "The subagent is done.");
    let ended = at(&|p| kind(p) == "turn.completed");
    assert!(said.is_some() && said < ended, "{}", dump(&events));

    // Stop reaches the subagent, and the run its report starts.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-bg2", "text": "wait for it"})),
    )
    .await;
    until_count(&daemon, &path, "tool.result", 2).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/interrupt"),
        Some(json!({"request_id": "oc-bg-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    let last = events
        .iter()
        .rfind(|(_, p)| kind(p) == "turn.completed")
        .expect("ended");
    assert_eq!(last.1["coarse"], "interrupted", "{}", dump(&events));
    until_status(&daemon, &id, &["idle"]).await;
}

#[tokio::test]
async fn a_brief_event_stream_close_does_not_stop_the_open_turn() {
    let (daemon, ws) = opencode_daemon(Some("reconnect-once")).await;
    let id = create_opencode(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_kinds(&daemon, &path, &["session.status_changed"]).await;
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-reconnect", "text": "keep going"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);

    let events = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        until_kinds(
            &daemon,
            &path,
            &["turn.completed", "session.status_changed"],
        ),
    )
    .await
    .expect("the turn should settle promptly");
    assert!(
        events.iter().all(|(_, p)| {
            kind(p) != "session.status_changed"
                || !matches!(p["status"].as_str(), Some("failed" | "stopped"))
        }),
        "no false stop while reconnecting:\n{}",
        dump(&events)
    );
    let completed: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "turn.completed")
        .collect();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].1["coarse"], "completed");
    assert!(
        events
            .iter()
            .any(|(_, p)| p["message"]["text"] == "done: keep going"),
        "reply survived reconnect:\n{}",
        dump(&events)
    );
}

#[tokio::test]
async fn opencode_receives_mcp_servers_and_echoes_permission_mode_on_init() {
    let (daemon, ws) = opencode_daemon(Some("plain")).await;
    let permission = r#"{"edit":"ask","bash":"ask"}"#;
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "oc-mcp-perm",
            "harness": "opencode",
            "workspace": ws.path(),
            "permission_mode": permission
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id");
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["permission_mode"].as_str(),
        Some(permission),
        "validated permission config echoes on Initialized: {}",
        session.raw
    );

    // The daemon attaches its read-a-chat `openremote` MCP server to every spawn;
    // OpenCode receives it through OPENCODE_CONFIG_CONTENT.
    let cfg_path = ws.path().join("fixture-opencode-config");
    let raw_cfg = std::fs::read_to_string(&cfg_path)
        .unwrap_or_else(|e| panic!("OPENCODE_CONFIG_CONTENT not recorded at {cfg_path:?}: {e}"));
    let parsed: serde_json::Value = serde_json::from_str(&raw_cfg).expect("valid config json");
    assert_eq!(parsed["mcp"]["openremote"]["type"], "local");
    assert_eq!(parsed["mcp"]["openremote"]["enabled"], true);
    assert!(
        parsed["mcp"]["openremote"]["command"]
            .as_array()
            .is_some_and(|cmd| !cmd.is_empty()),
        "MCP server command populated: {parsed}"
    );
}

#[tokio::test]
async fn opencode_v2_reports_context_used_and_cost_from_step_end() {
    let (daemon, ws) = opencode_daemon(Some("stats-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-stats", "text": "measure tokens"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "context.used",
            "thinking.tokens",
            "usage.cost",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let context = events
        .iter()
        .find(|(_, p)| kind(p) == "context.used")
        .expect("context.used");
    assert_eq!(context.1["used"], 1250, "events:\n{}", dump(&events));
    assert_eq!(context.1["window"], 128000, "events:\n{}", dump(&events));
    let thinking = events
        .iter()
        .find(|(_, p)| kind(p) == "thinking.tokens")
        .expect("thinking.tokens");
    assert_eq!(thinking.1["tokens"], 40, "events:\n{}", dump(&events));
    let cost = events
        .iter()
        .find(|(_, p)| kind(p) == "usage.cost")
        .expect("usage.cost");
    assert_eq!(cost.1["cost_usd"], 0.025, "events:\n{}", dump(&events));
}

#[tokio::test]
async fn opencode_v2_permissions_reply_with_decision_on_api_routes() {
    let (daemon, ws) = opencode_daemon(Some("ask-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-v2-ask", "text": "check v2"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision_id = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .and_then(|(_, p)| p.pointer("/decision/id"))
        .and_then(|v| v.as_str())
        .expect("decision id")
        .to_string();

    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "oc-v2-ans", "choice": "once"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["message.added", "turn.completed", "session.status_changed"],
    )
    .await;
    let reply = events
        .iter()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .expect("assistant message");
    assert!(
        reply.1["message"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("v2:once:check v2"),
        "v2 permission decision flowed back over /api route: {}",
        dump(&events)
    );
}

#[tokio::test]
async fn a_v2_retry_keeps_working_until_the_execution_succeeds() {
    let (daemon, ws) = opencode_daemon(Some("retry-v2")).await;
    let id = create_opencode(&daemon, &ws).await;
    let response = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "oc-retry", "text": "fixture prompt"})),
    )
    .await;
    assert!(response.status < 300, "{}", response.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    let completed = events
        .iter()
        .position(|(_, p)| kind(p) == "turn.completed")
        .unwrap();
    assert_eq!(events[completed].1["coarse"], "completed");
    assert!(events[..completed].iter().any(|(_, p)| {
        kind(p) == "message.added" && p["message"]["text"] == "Recovered after retry"
    }));
    assert!(!events.iter().any(|(_, p)| kind(p) == "daemon.error"));
}

/// A subagent's permission is still open when the chat's turn ends. It is
/// answered on the subagent's own session, and the chat rests after it.
#[tokio::test]
async fn an_opencode_subagents_permission_outlives_the_turn() {
    let (daemon, ws) = opencode_daemon(Some("subagent")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "ocs-1", "text": "hand it on"})),
    )
    .await;
    let path = format!("/sessions/{id}/events");
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .map(|(_, p)| p["decision"]["id"].as_str().expect("id").to_string())
        .expect("the subagent asked");
    until_status(&daemon, &id, &["waiting"]).await;
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "ocs-a", "choice": "once"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    until_status(&daemon, &id, &["idle"]).await;
    let replies = std::fs::read_to_string(ws.path().join("fixture-opencode-replies")).unwrap();
    assert!(
        replies.contains("/session/ses_child_1/permission/per_child_1/reply once"),
        "{replies}"
    );
}

/// OpenCode settled a subagent's permission and the word of it was lost.
/// Answering it closes it, so the chat does not wait for good.
#[tokio::test]
async fn answering_a_request_opencode_no_longer_knows_closes_it() {
    let (daemon, ws) = opencode_daemon(Some("subagent-lost")).await;
    let id = create_opencode(&daemon, &ws).await;
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "ocl-1", "text": "hand it on"})),
    )
    .await;
    let path = format!("/sessions/{id}/events");
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    let decision = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .map(|(_, p)| p["decision"]["id"].as_str().expect("id").to_string())
        .expect("the subagent asked");
    until_status(&daemon, &id, &["waiting"]).await;
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "ocl-a", "choice": "once"})),
    )
    .await;
    assert_eq!(answer.status, 409, "raw: {}", answer.raw);
    until_status(&daemon, &id, &["idle"]).await;
    until_count(&daemon, &path, "decision.retired", 1).await;
}

/// "Send now and dismiss the question" with a subagent's question: the
/// subagent is stopped and the message goes in as a turn of its own. OpenCode
/// takes no message into a running turn, so one that runs gives way to it, as
/// it does for any message sent now.
#[tokio::test]
async fn sending_now_dismisses_an_opencode_subagents_form() {
    for (first, running) in [("hand it on", false), ("hand it on and go on", true)] {
        let (daemon, ws) = opencode_daemon(Some("subagent-form")).await;
        let id = create_opencode(&daemon, &ws).await;
        until_status(&daemon, &id, &["idle"]).await;
        call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({"request_id": "ocf-1", "text": first})),
        )
        .await;
        let path = format!("/sessions/{id}/events");
        until_count(&daemon, &path, "decision.requested", 1).await;
        until_count(&daemon, &path, "turn.completed", usize::from(!running)).await;
        until_status(&daemon, &id, &["waiting"]).await;
        let sent = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/steer"),
            Some(json!({"request_id": "ocf-2", "text": "never mind", "dismiss_questions": true})),
        )
        .await;
        assert_eq!(sent.status, 200, "raw: {}", sent.raw);
        let events = until_count(&daemon, &path, "turn.completed", 2).await;
        let of = |wanted: &str| events.iter().filter(|(_, p)| kind(p) == wanted).count();
        assert_eq!(of("turn.started"), 2, "{first}: {}", dump(&events));
        let outcomes: Vec<bool> = events
            .iter()
            .filter(|(_, p)| kind(p) == "turn.completed")
            .map(|(_, p)| p["coarse"] == "interrupted")
            .collect();
        assert_eq!(outcomes, [running, false], "{first}: {}", dump(&events));
        until_status(&daemon, &id, &["idle"]).await;
        let replies = std::fs::read_to_string(ws.path().join("fixture-opencode-replies")).unwrap();
        assert!(
            replies.contains("/session/ses_child_1/interrupt"),
            "{replies}"
        );
        let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
        assert_ne!(decisions.body[0]["state"], "pending", "{}", decisions.raw);
    }
}
