//! Claude Code e2e: the real HTTP API + SSE driving the real driver
//! against the fixture agent process. No mocks in between - these tests
//! are the contract the console leans on.
//!
//! Diagnostics ship with the tests (the standing lesson): every failure
//! dumps the events seen so far, not just the assertion that tripped.

mod common;

use common::*;
use serde_json::json;

// ---- the tests ----

#[tokio::test]
async fn healthz_is_open_and_everything_else_needs_the_token() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let health = call(&daemon, "GET", "/healthz", None).await;
    assert_eq!(health.status, 200, "raw: {}", health.raw);
    let anon = call_with_token(&daemon, "wrong-token", "GET", "/sessions", None).await;
    assert_eq!(anon.status, 401, "raw: {}", anon.raw);
    let good = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(good.status, 200, "raw: {}", good.raw);
}

#[tokio::test]
async fn notices_serve_the_embedded_file_and_need_the_token() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let anon = call_with_token(&daemon, "wrong-token", "GET", "/notices", None).await;
    assert_eq!(anon.status, 401, "raw: {}", anon.raw);
    let good = call(&daemon, "GET", "/notices", None).await;
    assert_eq!(good.status, 200, "raw: {}", good.raw);
    // The reply is the repo's notices file verbatim (not JSON), so it
    // begins and ends like the file does.
    assert!(
        good.raw.contains("# Third-party notices"),
        "notices head missing; raw head: {}",
        &good.raw[..good.raw.len().min(200)]
    );
    assert!(
        good.raw.contains("once_cell polyfill"),
        "the ring attribution at the file's end is missing; raw tail: {}",
        &good.raw[good.raw.len().saturating_sub(400)..]
    );
}

#[tokio::test]
async fn a_prompt_runs_a_real_turn_end_to_end() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));

    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let session = created.body.as_object().expect("session object");
    let id = session
        .get("id")
        .and_then(|v| v.as_str())
        .expect("session id");

    // The init frame arrives from a real process spawn; wait for idle.
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "session.created"),
        "no session.created in:\n{}",
        dump(&events)
    );

    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt", "text": "hello fixture"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "turn.started",
            "message.added",
            "message.added",
            "context.used",
            "usage.cost",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let kinds: Vec<String> = events.iter().map(|(_, p)| kind(p)).collect();
    assert!(
        kinds.contains(&"turn.started".to_string()),
        "events:\n{}",
        dump(&events)
    );
    assert!(
        kinds.contains(&"turn.completed".to_string()),
        "events:\n{}",
        dump(&events)
    );

    // The store saw the harness conversation id (from system/init).
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    let body = session.body.as_object().expect("session");
    assert!(
        body.get("harness_session_ref")
            .and_then(|v| v.as_str())
            .is_some(),
        "harness_session_ref missing: {body:?}"
    );
}

#[tokio::test]
async fn deleting_a_private_chat_stops_it_and_leaves_its_folder_alone() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let kept = ws.path().join("kept.txt");
    std::fs::write(&kept, "the project's own file").unwrap();
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let path = format!("/sessions/{}", created.body["id"].as_str().unwrap());
    until_kinds(
        &daemon,
        &format!("{path}/events"),
        &["session.status_changed"],
    )
    .await;

    let deleted = call(&daemon, "DELETE", &path, None).await;
    assert_eq!(deleted.status, 204, "raw: {}", deleted.raw);
    assert_eq!(call(&daemon, "GET", &path, None).await.status, 404);
    let index = call(&daemon, "GET", "/sessions", None).await;
    assert!(!index.raw.contains(created.body["id"].as_str().unwrap()));
    assert!(kept.is_file(), "only RMA's copy of the chat goes");
    assert_eq!(call(&daemon, "DELETE", &path, None).await.status, 404);
}

#[tokio::test]
async fn approvals_flow_through_decisions() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("approve"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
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
        Some(json!({"request_id": "r-prompt", "text": "run the thing"})),
    )
    .await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "tool.started",
            "decision.requested",
            "session.status_changed",
        ],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "decision.requested"),
        "no decision.requested in:\n{}",
        dump(&events)
    );

    // The pending decision is queryable, with the harness's request verbatim.
    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    let list = decisions.body.as_array().cloned().unwrap_or_default();
    assert_eq!(list.len(), 1, "decisions: {decisions:?}");
    let decision = &list[0];
    assert_eq!(decision["state"], "pending");
    assert_eq!(decision["kind"], "approval");
    assert_eq!(decision["harness_request"]["tool_name"], "Bash");
    let options: Vec<&str> = decision["options"]
        .as_array()
        .expect("options array")
        .iter()
        .map(|o| o["id"].as_str().expect("option id"))
        .collect();
    assert_eq!(options, vec!["allow", "deny"]);
    let decision_id = decision["id"].as_str().expect("decision id").to_string();
    let index = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(
        index.body[0]["attention"],
        json!({"id": decision_id, "kind": "approval", "since": decision["created_at"],
            "count": 1, "text": null}),
        "an approval summary must not disclose its native input"
    );

    // Answer allow; the turn finishes and the tool result lands.
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "r-answer", "choice": "allow"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "decision.responded",
            "session.status_changed",
            "tool.result",
            "message.added",
            "context.used",
            "usage.cost",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let tool_result = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .expect("tool.result event");
    assert_eq!(tool_result.1["name"], "Bash");
    assert_eq!(tool_result.1["is_error"], false);
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("turn.completed");
    assert_eq!(completed.1["coarse"], "completed");
}

#[tokio::test]
async fn structured_questions_deliver_the_chosen_answer() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("question"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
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
        Some(json!({"request_id": "r-prompt", "text": "which database"})),
    )
    .await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "tool.started",
            "decision.requested",
            "session.status_changed",
        ],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "decision.requested"),
        "no decision.requested in:\n{}",
        dump(&events)
    );
    // The pending decision is the structured question itself: its own
    // options, in the harness's own words.
    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    let list = decisions.body.as_array().cloned().unwrap_or_default();
    assert_eq!(list.len(), 1, "decisions: {decisions:?}");
    let decision = &list[0];
    assert_eq!(decision["state"], "pending");
    assert_eq!(decision["kind"], "question");
    assert_eq!(decision["harness_request"]["tool_name"], "AskUserQuestion");
    let options: Vec<&str> = decision["options"]
        .as_array()
        .expect("options array")
        .iter()
        .map(|o| o["id"].as_str().expect("option id"))
        .collect();
    assert_eq!(options, vec!["Postgres", "SQLite"]);
    let decision_id = decision["id"].as_str().expect("decision id").to_string();

    let index = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(index.status, 200, "raw: {}", index.raw);
    assert_eq!(index.body[0]["id"], id);
    assert!(index.body[0]["attention_head"].as_u64().unwrap() > 0);
    assert_eq!(
        index.body[0]["attention"],
        json!({"id": decision_id, "kind": "question", "since": decision["created_at"],
            "count": 1, "text": "Which database?"})
    );

    let queued = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/queue"),
        Some(json!({"request_id": "waiting-follow-up", "text": "Follow up after the question"})),
    )
    .await;
    assert_eq!(queued.status, 200, "{}", queued.raw);
    let session = &queued.body["result"];
    assert_eq!(session["queue"][0]["text"], "Follow up after the question");
    assert_eq!(session["status"], "waiting");
    let decision_after_queue =
        call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    assert_eq!(decision_after_queue.body[0]["state"], "pending");
    let queue_id = session["queue"][0]["id"].as_str().unwrap();
    let removed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/queue/{queue_id}/remove"),
        Some(json!({"request_id": "remove-waiting-follow-up"})),
    )
    .await;
    assert_eq!(removed.status, 200, "{}", removed.raw);

    for action in ["steer", "prompts"] {
        let refused = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/{action}"),
            Some(json!({"request_id": format!("waiting-{action}"), "text": "keep this a draft"})),
        )
        .await;
        assert_eq!(refused.status, 409, "{action}: {}", refused.raw);
    }
    assert_eq!(decision["harness_request"]["openremote_question_v1"], true);
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert!(session.body["queue"].as_array().is_none_or(Vec::is_empty));

    // Answer with a non-"allow" word - the whole point: the chosen label
    // must reach the model, not collapse into a tool denial.
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({
            "request_id": "r-answer",
            "reply": {"kind": "answers", "answers": [["Postgres"], ["Lint, including imports", "Tests"]]}
        })),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    assert_eq!(answer.body["answer"]["reply"]["kind"], "answers");
    let index = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(
        index.body[0].get("attention"),
        Some(&serde_json::Value::Null)
    );

    // The turn's consequence events have already landed by the time the
    // answer call returns (the order lock holds across the write); the
    // decision.responded event is in the log too. Collect the full log
    // from the start and assert on what the harness did with the answer.
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "decision.responded"),
        "the answer is recorded; events:\n{}",
        dump(&events)
    );
    // The harness RECEIVED the answer: the fixture echoes the answers
    // object it was answered with - the chosen label under the question's
    // own text, and not a denial.
    let tool_result = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .expect("tool.result event");
    assert_eq!(tool_result.1["name"], "AskUserQuestion");
    assert_eq!(
        tool_result.1["is_error"],
        false,
        "events:\n{}",
        dump(&events)
    );
    let output = tool_result.1["output"].as_str().unwrap_or_default();
    assert!(
        output.contains("question answered"),
        "the answer must be delivered, not denied; output: {output}"
    );
    assert!(
        output.contains("\"Which database?\":\"Postgres\""),
        "the chosen label rides the SDK's answers shape; output: {output}"
    );
    assert!(
        output.contains("\"What should run?\":[\"Lint, including imports\",\"Tests\"]"),
        "both labels reach Claude without splitting the first at its comma; output: {output}"
    );
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("turn.completed");
    assert_eq!(completed.1["coarse"], "completed");
}

#[tokio::test]
async fn a_general_question_reply_reaches_claude_without_a_new_prompt() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("question"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "open-text-question", "harness": "claude", "workspace": ws.path()
        })),
    )
    .await;
    let id = created.body["id"].as_str().unwrap();
    let route = format!("/sessions/{id}/events");
    until_kinds(&daemon, &route, &["session.status_changed"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "ask-text", "text": "help pick a database"})),
    )
    .await;
    let events = until_kinds(&daemon, &route, &["decision.requested"]).await;
    let asked = events
        .iter()
        .find(|(_, event)| kind(event) == "decision.requested")
        .unwrap();
    let id = asked.1["decision"]["id"].as_str().unwrap();
    let reply = json!({"kind": "text", "text": "Use what we already run in production."});
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{id}/answer"),
        Some(json!({"request_id": "answer-text", "reply": reply})),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.raw);
    assert_eq!(answer.body["answer"]["reply"], reply);
    let events = until_kinds(&daemon, &route, &["turn.completed"]).await;
    let recorded = events
        .iter()
        .find(|(_, event)| kind(event) == "decision.responded")
        .unwrap();
    assert_eq!(recorded.1["reply"], reply);
    assert_eq!(
        events
            .iter()
            .filter(|(_, event)| kind(event) == "turn.started")
            .count(),
        1
    );
    let tool = events
        .iter()
        .find(|(_, event)| kind(event) == "tool.result")
        .unwrap();
    assert_eq!(
        tool.1["output"],
        "question reply: Use what we already run in production."
    );
}

#[tokio::test]
async fn late_answers_get_an_explicit_error() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("approve"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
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
        Some(json!({"request_id": "r-prompt", "text": "run it"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;

    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    let decision_id = decisions.body[0]["id"]
        .as_str()
        .expect("decision id")
        .to_string();

    // A word from another App is refused with this approval's own choices,
    // and the approval stays open for a real answer.
    let foreign = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "r-answer-0", "choice": "accept"})),
    )
    .await;
    assert_eq!(foreign.status, 409, "raw: {}", foreign.raw);
    assert!(
        foreign.raw.contains("no choice \\\"accept\\\"") && foreign.raw.contains("allow, deny"),
        "the refusal names the word and the choices; raw: {}",
        foreign.raw
    );

    // Answer, then answer again: the second is rejected, explicitly.
    let first = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "r-answer-1", "choice": "allow"})),
    )
    .await;
    assert_eq!(first.status, 200, "raw: {}", first.raw);
    let second = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "r-answer-2", "choice": "allow"})),
    )
    .await;
    assert_eq!(
        second.status, 409,
        "late answer must 409; raw: {}",
        second.raw
    );
    assert!(
        second.body["error"]
            .as_str()
            .unwrap_or("")
            .contains("no longer pending"),
        "error should name the contract; got: {}",
        second.raw
    );
}

#[tokio::test]
async fn receipts_dedup_mutations() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let body = json!({"request_id": "r-prompt", "text": "once"});
    let first = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(body.clone()),
    )
    .await;
    assert_eq!(first.status, 200, "raw: {}", first.raw);
    let duplicate = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(body),
    )
    .await;
    assert_eq!(duplicate.status, 200, "raw: {}", duplicate.raw);
    assert_eq!(
        duplicate.body["status"], "completed",
        "duplicate returns the stored outcome"
    );

    // Only one turn ran.
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    let turns: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "turn.started")
        .collect();
    assert_eq!(
        turns.len(),
        1,
        "duplicate prompt must not start a second turn; events:\n{}",
        dump(&events)
    );

    // A receipt nobody recorded is unknown - that's the crash window.
    let unknown = call(&daemon, "GET", "/receipts/never-sent", None).await;
    assert_eq!(unknown.status, 200, "raw: {}", unknown.raw);
    assert_eq!(unknown.body["status"], "unknown");
}

#[tokio::test]
async fn stop_retires_pending_decisions_and_the_late_answer_conflicts() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("approve"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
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
        Some(json!({"request_id": "r-prompt", "text": "needs approval"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    let decision_id = decisions.body[0]["id"]
        .as_str()
        .expect("decision id")
        .to_string();

    let stop = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "r-stop"})),
    )
    .await;
    assert_eq!(stop.status, 200, "raw: {}", stop.raw);
    assert_eq!(
        stop.body["status"], "stopped",
        "session settles stopped; body: {}",
        stop.raw
    );

    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    assert_eq!(
        decisions.body[0]["state"], "retired",
        "decisions: {decisions:?}"
    );

    let late = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "r-late", "choice": "allow"})),
    )
    .await;
    assert_eq!(
        late.status, 409,
        "answer on a stopped session must conflict; raw: {}",
        late.raw
    );
}

#[tokio::test]
async fn resume_runs_a_new_process_on_the_same_conversation() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let before = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    let harness_ref = before.body["harness_session_ref"]
        .as_str()
        .expect("harness ref")
        .to_string();

    // A full turn, then stop, then resume: the fixture echoes --resume=<id>
    // back as its session_id, so the conversation ref must survive.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt-1", "text": "first"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "r-stop"})),
    )
    .await;
    assert_eq!(stopped.body["status"], "stopped", "raw: {}", stopped.raw);

    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "r-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    assert_eq!(resumed.body["status"], "starting");

    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let after = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        after.body["harness_session_ref"]
            .as_str()
            .expect("ref after resume"),
        harness_ref,
        "resume must ride the same harness conversation"
    );

    // The resumed session takes a new prompt and completes a second turn.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt-2", "text": "second"})),
    )
    .await;
    let events = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.started",
        2,
    )
    .await;
    let turns: Vec<_> = events
        .iter()
        .filter(|(_, p)| kind(p) == "turn.started")
        .collect();
    assert_eq!(
        turns.len(),
        2,
        "both turns must be in the log; events:\n{}",
        dump(&events)
    );
    let completed = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        2,
    )
    .await;
    assert_eq!(
        completed
            .iter()
            .filter(|(_, p)| kind(p) == "turn.completed")
            .count(),
        2,
        "both turns complete on the resumed process; events:\n{}",
        dump(&completed)
    );
}

#[tokio::test]
async fn a_picked_permission_word_survives_the_init_echo_and_resume() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    // Create with the harness's own word for "run everything": the argv
    // carries it, the harness's init frame echoes it back, and the store
    // must keep the user's word - never the echo's default.
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-create",
            "harness": "claude",
            "workspace": ws.path(),
            "permission_mode": "bypassPermissions",
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let after_init = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        after_init.body["permission_mode"].as_str(),
        Some("bypassPermissions"),
        "the init echo must not overwrite the chosen word; raw: {}",
        after_init.raw
    );

    // A full turn, stop, resume: the stored word rides the new process's
    // argv (the fixture echoes it in init again) and survives.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt", "text": "first"})),
    )
    .await;
    until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        1,
    )
    .await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "r-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);

    // A word Claude Code does not take is refused with its modes, and the
    // chat keeps the word it had: stored, it would only fail the next start.
    let refused = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/settings"),
        Some(json!({"request_id": "r-settings-bad", "permission_mode": "yolo"})),
    )
    .await;
    assert_eq!(refused.status, 409, "raw: {}", refused.raw);
    assert!(
        refused.raw.contains("no permission mode \\\"yolo\\\"")
            && refused.raw.contains("bypass_permissions"),
        "the refusal names the word and the modes; raw: {}",
        refused.raw
    );
    let kept = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        kept.body["permission_mode"].as_str(),
        Some("bypassPermissions"),
        "raw: {}",
        kept.raw
    );

    // A stopped chat can change the word through settings - start-time
    // only, so the change lands on resume.
    let changed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/settings"),
        Some(json!({"request_id": "r-settings", "permission_mode": "plan"})),
    )
    .await;
    assert_eq!(changed.status, 200, "raw: {}", changed.raw);
    assert_eq!(
        changed.body["permission_mode"].as_str(),
        Some("plan"),
        "a stopped chat's settings write the word; raw: {}",
        changed.raw
    );

    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "r-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let after_resume = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        after_resume.body["permission_mode"].as_str(),
        Some("plan"),
        "resume must re-pass the stored word; raw: {}",
        after_resume.raw
    );
}

#[tokio::test]
async fn permission_settings_rebind_a_persistent_app_before_its_next_prompt() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("hold"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-create",
            "harness": "claude",
            "workspace": ws.path(),
            "permission_mode": "default",
        })),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    let path = format!("/sessions/{id}");
    let events_path = format!("{path}/events");
    let first = call(
        &daemon,
        "POST",
        &format!("{path}/prompts"),
        Some(json!({"request_id": "r-prompt-1", "text": "first"})),
    )
    .await;
    assert_eq!(first.status, 200, "{}", first.raw);
    until_count(&daemon, &events_path, "tool.started", 1).await;
    let original = call(&daemon, "GET", &path, None).await;
    let conversation = original.body["harness_session_ref"].as_str().unwrap();

    let queued = call(
        &daemon,
        "POST",
        &format!("{path}/queue"),
        Some(json!({"request_id": "r-prompt-2", "text": "second"})),
    )
    .await;
    assert_eq!(queued.status, 200, "{}", queued.raw);
    let live = call(
        &daemon,
        "POST",
        &format!("{path}/settings"),
        Some(json!({"request_id": "r-live", "permission_mode": "plan"})),
    )
    .await;
    assert_eq!(live.status, 200, "{}", live.raw);
    assert_eq!(live.body["status"], "working");
    assert_eq!(live.body["permission_mode"], "plan");
    let ledger = ws.path().join("fixture-claude-argv");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);

    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    let events = until_count(&daemon, &events_path, "turn.completed", 2).await;
    assert!(events.iter().all(|(_, p)| match kind(p).as_str() {
        "turn.completed" => p["coarse"] == "completed",
        "session.status_changed" => !matches!(p["status"].as_str(), Some("stopped" | "failed")),
        _ => true,
    }));
    let argv = std::fs::read_to_string(&ledger).unwrap();
    let launches: Vec<_> = argv.lines().collect();
    assert_eq!(launches.len(), 2, "{argv}");
    assert!(launches[0].contains("--permission-mode default"), "{argv}");
    assert!(launches[1].contains("--permission-mode plan"), "{argv}");
    assert!(
        launches[1].contains(&format!("--resume={conversation}")),
        "{argv}"
    );
    let current = call(&daemon, "GET", &path, None).await;
    assert_eq!(current.body["harness_session_ref"], conversation);
    assert_eq!(current.body["permission_mode"], "plan");
}

/// A fork runs with the permission of the chat it came from. Its App has not
/// saved a conversation yet when the user changes that before the first
/// message, so it starts afresh and is not asked to go back to one.
#[tokio::test]
async fn a_fork_keeps_its_chats_permission_and_takes_a_change_before_its_first_message() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-create",
            "harness": "claude",
            "workspace": ws.path(),
            "permission_mode": "bypass_permissions",
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    let events_path = format!("/sessions/{id}/events");
    for (nth, text) in ["Keep the blue header", "Add a footer"].iter().enumerate() {
        let sent = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({"request_id": format!("r-prompt-{nth}"), "text": text})),
        )
        .await;
        assert_eq!(sent.status, 200, "{}", sent.raw);
        until_count(&daemon, &events_path, "turn.completed", nth + 1).await;
        until_status(&daemon, &id, &["idle"]).await;
    }
    let events = until_count(&daemon, &events_path, "turn.completed", 2).await;
    let second = events
        .iter()
        .filter(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "user")
        .nth(1)
        .map(|(_, p)| p["message"]["id"].clone())
        .expect("the second message");

    let forked = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/fork"),
        Some(json!({"request_id": "r-fork", "before_message_id": second})),
    )
    .await;
    assert_eq!(forked.status, 201, "{}", forked.raw);
    let fork = &forked.body["session"];
    let source = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(fork["permission_mode"], "bypass_permissions");
    assert_eq!(fork["permission_mode"], source.body["permission_mode"]);
    let fork = fork["id"].as_str().expect("fork id").to_string();

    let ledger = ws.path().join("fixture-claude-argv");
    let launches = || -> Vec<String> {
        std::fs::read_to_string(&ledger)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    };
    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{fork}/resume"),
        Some(json!({"request_id": "r-fork-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    until_status(&daemon, &fork, &["idle"]).await;
    let first_launch = launches().pop().unwrap();
    assert!(
        first_launch.contains("bypassPermissions"),
        "the fork starts with its chat's permission: {first_launch}"
    );
    let before = launches().len();

    let changed = call(
        &daemon,
        "POST",
        &format!("/sessions/{fork}/settings"),
        Some(json!({"request_id": "r-fork-plan", "permission_mode": "plan"})),
    )
    .await;
    assert_eq!(changed.status, 200, "{}", changed.raw);
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{fork}/prompts"),
        Some(json!({"request_id": "r-fork-prompt", "text": "Go another way"})),
    )
    .await;
    assert_eq!(sent.status, 200, "{}", sent.raw);
    let events = until_count(
        &daemon,
        &format!("/sessions/{fork}/events"),
        "message.added",
        4,
    )
    .await;
    let reply = events
        .iter()
        .rev()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .and_then(|(_, p)| p["message"]["text"].as_str())
        .expect("a reply");
    assert!(
        reply.contains("Keep the blue header") && reply.ends_with("Go another way"),
        "the fork carries the chat so far: {reply}"
    );
    assert!(!reply.contains("Add a footer"), "{reply}");
    let launched = launches();
    assert_eq!(launched.len(), before + 1, "{launched:?}");
    let last = launched.last().unwrap();
    assert!(last.contains("--permission-mode plan"), "{last}");
    assert!(!last.contains("--resume"), "{last}");
}

/// Choosing Bypass while the App waits for an answer is the answer: the
/// reply goes on. An App that already runs with Bypass and asks all the same
/// means to ask, so that request stays the user's.
#[tokio::test]
async fn choosing_bypass_lets_a_waiting_reply_go_on() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    for (word, goes_on) in [("default", true), ("bypass_permissions", false)] {
        let ws = workspace(Some("approve"));
        let created = call(
            &daemon,
            "POST",
            "/sessions",
            Some(json!({
                "request_id": format!("r-create-{word}"),
                "harness": "claude",
                "workspace": ws.path(),
                "permission_mode": word,
            })),
        )
        .await;
        assert_eq!(created.status, 201, "{}", created.raw);
        let id = created.body["id"].as_str().expect("session id").to_string();
        let events_path = format!("/sessions/{id}/events");
        let sent = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({"request_id": format!("r-prompt-{word}"), "text": "run it"})),
        )
        .await;
        assert_eq!(sent.status, 200, "{}", sent.raw);
        until_count(&daemon, &events_path, "decision.requested", 1).await;
        until_status(&daemon, &id, &["waiting"]).await;

        let chosen = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/settings"),
            Some(json!({
                "request_id": format!("r-bypass-{word}"),
                "permission_mode": "bypass_permissions",
            })),
        )
        .await;
        assert_eq!(chosen.status, 200, "{}", chosen.raw);
        let decision = || async {
            call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None)
                .await
                .body[0]
                .clone()
        };
        if goes_on {
            until_count(&daemon, &events_path, "turn.completed", 1).await;
            let answered = decision().await;
            assert_eq!(answered["answer"]["choice"], "allow", "{answered}");
        } else {
            let open = decision().await;
            assert_eq!(open["state"], "pending", "{open}");
            until_status(&daemon, &id, &["waiting"]).await;
        }
    }
}

#[tokio::test]
async fn sse_resume_after_seq_gets_only_the_tail() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt-1", "text": "first"})),
    )
    .await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    let cursor = events
        .iter()
        .rev()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("a completed first turn")
        .0;

    // A second turn, then reconnect after the cursor.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt-2", "text": "second"})),
    )
    .await;
    let tail = sse_collect(&daemon, &format!("/sessions/{id}/events?after={cursor}"), 3).await;
    assert!(
        tail.iter().all(|(seq, _)| *seq > cursor),
        "resume must not repeat events; got:\n{}",
        dump(&tail)
    );
    assert!(
        tail.iter().any(|(_, p)| kind(p) == "turn.started"),
        "the new turn must arrive; got:\n{}",
        dump(&tail)
    );
}

#[tokio::test]
async fn a_malformed_after_cursor_is_a_bad_request_not_a_full_replay() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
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
        Some(json!({"request_id": "r-prompt-1", "text": "first"})),
    )
    .await;
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    // Absent stays a fresh connect: the whole history replays, and the
    // first event is in it (the console's contract for a first open).
    let full = sse_collect(&daemon, &format!("/sessions/{id}/events"), 3).await;
    assert!(
        full.iter().any(|(_, p)| kind(p) == "session.created"),
        "no cursor must replay from the start; got:\n{}",
        dump(&full)
    );
    // Present-but-garbage is a broken client, not a fresh connect: 400,
    // so the bug surfaces instead of thousands of silent duplicate frames.
    let bad = call(
        &daemon,
        "GET",
        &format!("/sessions/{id}/events?after=not-a-seq"),
        None,
    )
    .await;
    assert_eq!(bad.status, 400, "raw: {}", bad.raw);
    assert!(
        bad.body["error"].as_str().unwrap_or("").contains("cursor"),
        "the error must name the cursor; raw: {}",
        bad.raw
    );
}

#[tokio::test]
async fn an_unavailable_harness_creates_a_failed_session_not_an_error() {
    // A harness the registry knows nothing about: the same path a probe
    // that found nothing takes (backend lookup fails → explicit error, no
    // phantom session). The registry's slots don't matter - an id no slot
    // fills is unavailable everywhere.
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(
            json!({"request_id": "r-create", "harness": "no-such-harness", "workspace": ws.path()}),
        ),
    )
    .await;
    assert_eq!(created.status, 400, "raw: {}", created.raw);
    assert!(
        created.body["error"]
            .as_str()
            .unwrap_or("")
            .contains("not available"),
        "the error names the harness; got: {}",
        created.raw
    );
}

#[tokio::test]
async fn a_malformed_device_id_is_a_bad_request_not_a_silent_local_chat() {
    // `device_id: "abc"` used to parse to None - "no device named" - so
    // the chat silently created here instead of on the machine the user
    // named, surfaced only by the chat never appearing on other devices.
    // Present-but-invalid is a broken client's 400; absent keeps its
    // meaning (run here).
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));

    let bad = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-bad-device",
            "harness": "claude",
            "workspace": ws.path(),
            "device_id": "abc",
        })),
    )
    .await;
    assert_eq!(bad.status, 400, "raw: {}", bad.raw);
    assert!(
        bad.body["error"]
            .as_str()
            .unwrap_or("")
            .contains("device_id"),
        "the error names the field; raw: {}",
        bad.raw
    );

    // The refusal opened nothing - no silent local chat where the user
    // had named their machine.
    let sessions = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(
        sessions.body.as_array().map(Vec::len),
        Some(0),
        "the refused create must open nothing; raw: {}",
        sessions.raw
    );

    // Absent keeps its meaning: the same request minus the field is a
    // local chat. (A well-formed id takes the Cloud path - the
    // e2e_cloud_sessions suite covers it.)
    let local = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-local",
            "harness": "claude",
            "workspace": ws.path(),
        })),
    )
    .await;
    assert_eq!(local.status, 201, "raw: {}", local.raw);
    let after = call(&daemon, "GET", "/sessions", None).await;
    assert_eq!(
        after.body.as_array().map(Vec::len),
        Some(1),
        "the local create is the only chat; raw: {}",
        after.raw
    );
}

#[tokio::test]
async fn console_origins_can_fetch_the_daemon_and_foreign_origins_cannot() {
    // The console is a webview on another origin (vite dev on
    // http://localhost:5173; Tauri production on http://tauri.localhost /
    // tauri://localhost) - without CORS headers its fetches are blocked
    // by the webview. This is the test that would have caught the
    // first-run "connect to the daemon" dead end.
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;

    // Preflight for a bearer-authed POST from the dev origin.
    let preflight = raw_http(
        &daemon,
        "OPTIONS",
        "/sessions",
        &[
            ("Origin", "http://localhost:5173"),
            ("Access-Control-Request-Method", "POST"),
            (
                "Access-Control-Request-Headers",
                "authorization, content-type",
            ),
        ],
        None,
    )
    .await;
    assert_eq!(preflight.status, 200, "raw: {}", preflight.raw);
    let allow_origin = preflight
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("access-control-allow-origin"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    assert_eq!(
        allow_origin, "http://localhost:5173",
        "the console origin is echoed; raw: {}",
        preflight.raw
    );
    assert!(
        preflight
            .raw
            .to_ascii_lowercase()
            .contains("access-control-allow-headers"),
        "authorization must be allowed; raw: {}",
        preflight.raw
    );

    // A Tauri production origin is allowed too (any port on localhost).
    for origin in [
        "http://tauri.localhost",
        "tauri://localhost",
        "http://localhost:5174",
    ] {
        let reply = raw_http(&daemon, "GET", "/healthz", &[("Origin", origin)], None).await;
        assert_eq!(reply.status, 200, "raw: {}", reply.raw);
        let echoed = reply
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("access-control-allow-origin"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        assert_eq!(
            echoed, origin,
            "origin {origin} must be allowed; raw: {}",
            reply.raw
        );
    }

    // A foreign website gets no CORS grant - its reads stay blocked.
    let foreign = raw_http(
        &daemon,
        "GET",
        "/healthz",
        &[("Origin", "https://evil.example")],
        None,
    )
    .await;
    assert_eq!(foreign.status, 200, "healthz answers; raw: {}", foreign.raw);
    assert!(
        !foreign
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("access-control-allow-origin")),
        "no CORS grant for foreign origins; raw: {}",
        foreign.raw
    );

    // Removing a machine rides DELETE - the preflight must allow it or the
    // webview's fetch dies (the webview-only failure raw TCP can't see).
    let preflight = raw_http(
        &daemon,
        "OPTIONS",
        "/machines",
        &[
            ("Origin", "http://localhost:5173"),
            ("Access-Control-Request-Method", "DELETE"),
            ("Access-Control-Request-Headers", "authorization"),
        ],
        None,
    )
    .await;
    assert_eq!(preflight.status, 200, "raw: {}", preflight.raw);
    let methods = preflight
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("access-control-allow-methods"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    assert!(
        methods
            .split(',')
            .any(|m| m.trim().eq_ignore_ascii_case("DELETE")),
        "DELETE must be allowed for the console; raw: {}",
        preflight.raw
    );
}

#[tokio::test]
async fn fast_mode_rides_the_session_and_the_capability_gates_on_the_cli() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));

    // The fixture answers the registry's --version probe (9.9.9 ≥ claude's
    // own 2.1.205 fast-mode minimum); a harness without a fast mode never
    // advertises one, whatever its version.
    let caps = call(&daemon, "GET", "/capabilities", None).await;
    let harnesses = caps.body["harnesses"].as_array().expect("harnesses");
    let claude = harnesses
        .iter()
        .find(|h| h["id"] == "claude")
        .expect("claude in capabilities")
        .clone();
    assert_eq!(claude["version"].as_str(), Some("9.9.9"));
    assert_eq!(claude["fast_supported"], true, "raw: {}", caps.raw);
    let grok = harnesses
        .iter()
        .find(|h| h["id"] == "grok")
        .expect("grok in capabilities");
    assert_eq!(
        grok["fast_supported"], false,
        "no fast mode to offer; raw: {}",
        caps.raw
    );

    // The choice rides the session it was made on.
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-create",
            "harness": "claude",
            "workspace": ws.path(),
            "fast": true
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    assert_eq!(created.body["fast"], true, "raw: {}", created.raw);

    let plain = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-plain", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(plain.status, 201, "raw: {}", plain.raw);
    assert_eq!(plain.body["fast"], false, "raw: {}", plain.raw);
}

#[tokio::test]
async fn an_effort_default_rides_the_session_record_verbatim() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));

    // The console's new-task default: the harness's own tier word, set
    // on the session exactly as given (a word the harness doesn't know
    // is the harness's own spawn error, never ours to rename).
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "r-effort",
            "harness": "claude",
            "workspace": ws.path(),
            "effort": "high"
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    assert_eq!(created.body["effort"], "high", "raw: {}", created.raw);

    // Without a default, the session carries none - the harness's own
    // config pairing stays the harness's business.
    let plain = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-none", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(plain.status, 201, "raw: {}", plain.raw);
    assert!(
        plain.body["effort"].is_null(),
        "no effort imposed; raw: {}",
        plain.raw
    );
}

#[tokio::test]
async fn a_giant_line_is_dropped_and_the_turn_still_completes() {
    // The fixture answers one prompt with an 8 MiB junk line and then a
    // line with invalid UTF-8 before the real frames:
    // the bounded reader drops the giant line and decodes the corrupt one
    // lossily, so the turn still completes. On the old read_line reader
    // the corrupt line was Err(InvalidData) - a fatal break with the
    // process still alive, so this same test dies waiting for the turn.
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("giant-line"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "r-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "r-prompt", "text": "hello giant"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "turn.started",
            "message.added",
            "message.added",
            "context.used",
            "usage.cost",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("turn.completed event");
    assert_eq!(
        completed.1["coarse"],
        "completed",
        "events:\n{}",
        dump(&events)
    );
}

#[tokio::test]
async fn receipts_wal_detects_payload_conflict_and_reports_diagnostics() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "wal-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let first = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "wal-prompt-1", "text": "hello"})),
    )
    .await;
    assert_eq!(first.status, 200, "raw: {}", first.raw);
    assert!(
        daemon.data_dir().join("receipts.wal").exists(),
        "fsynced receipt WAL must be written under data_dir"
    );

    // Same request_id with identical payload replays the completed receipt.
    let replay = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "wal-prompt-1", "text": "hello"})),
    )
    .await;
    assert_eq!(replay.status, 200, "raw: {}", replay.raw);
    assert_eq!(replay.body["status"], "completed");

    // Reusing the same request_id with different prompt text must return 409 Conflict.
    let conflict = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "wal-prompt-1", "text": "different payload"})),
    )
    .await;
    assert_eq!(conflict.status, 409, "raw: {}", conflict.raw);

    let diag = call(&daemon, "GET", "/diagnostics", None).await;
    assert_eq!(diag.status, 200, "raw: {}", diag.raw);
    assert_eq!(diag.body["counts"]["uncertain_receipts"], 0);
}

#[tokio::test]
async fn force_stop_immediately_settles_held_session_and_closes_turn() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("hold"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "fs-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;

    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "fs-prompt", "text": "hold forever"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.started"],
    )
    .await;

    let started = std::time::Instant::now();
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "fs-stop", "force": true})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    assert_eq!(stopped.body["status"], "stopped");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "force stop must bypass the 10s drain wait; elapsed {:?}",
        started.elapsed()
    );

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
    )
    .await;
    assert!(
        events.iter().any(|(_, p)| kind(p) == "turn.completed"),
        "force stop must close the open turn; events:\n{}",
        dump(&events)
    );
}

#[tokio::test]
async fn workspace_stream_emits_initial_and_bumped_revisions() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("plain"));

    let mut conn = tokio::net::TcpStream::connect(daemon.addr)
        .await
        .expect("connect");
    let req = format!(
        "GET /stream HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\n\r\n",
        daemon.addr, daemon.token
    );
    tokio::io::AsyncWriteExt::write_all(&mut conn, req.as_bytes())
        .await
        .unwrap();

    // Read the initial handshake SSE frame.
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let initial = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let n = tokio::io::AsyncReadExt::read(&mut conn, &mut tmp)
                .await
                .unwrap();
            assert!(n > 0, "stream closed before initial rev");
            buf.extend_from_slice(&tmp[..n]);
            let text = String::from_utf8_lossy(&buf);
            if let Some(pos) = text.find("\"rev\":") {
                let tail = &text[pos + 6..];
                let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(rev) = digits.parse::<u64>() {
                    return rev;
                }
            }
        }
    })
    .await
    .expect("initial workspace rev frame");
    assert!(initial >= 1);

    // Mutate workspace state (create a chat) and confirm a higher rev arrives.
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "ws-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);

    let bumped = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let n = tokio::io::AsyncReadExt::read(&mut conn, &mut tmp)
                .await
                .unwrap();
            assert!(n > 0, "stream closed before bumped rev");
            buf.extend_from_slice(&tmp[..n]);
            let text = String::from_utf8_lossy(&buf);
            let mut max_rev = 0u64;
            for part in text.split("\"rev\":").skip(1) {
                let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(r) = digits.parse::<u64>() {
                    max_rev = max_rev.max(r);
                }
            }
            if max_rev > initial {
                return max_rev;
            }
        }
    })
    .await
    .expect("bumped workspace rev frame");
    assert!(bumped > initial);
}

/// "Allow for this chat" gives Claude Code the rule it suggested and nothing
/// else, the chat lists that rule, and the grant ends with the process.
#[tokio::test]
async fn a_claude_grant_for_the_chat_is_the_suggested_rule_and_ends_with_its_process() {
    let daemon = start_daemon(&[("claude", fixture_agent())]).await;
    let ws = workspace(Some("approve-rule"));
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "g-create", "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    let id = created.body["id"].as_str().expect("session id").to_string();
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "g-p", "text": "run it"})),
    )
    .await;
    let path = format!("/sessions/{id}/events");
    until_count(&daemon, &path, "decision.requested", 1).await;
    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    let options: Vec<_> = decisions.body[0]["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|o| o["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(options, ["allow", "always", "deny"]);
    let decision = decisions.body[0]["id"].as_str().expect("id").to_string();
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "g-a", "choice": "always"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    until_count(&daemon, &path, "turn.completed", 1).await;
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["approved_tools"],
        json!(["Bash(echo fixture *)"])
    );
    let answers = std::fs::read_to_string(ws.path().join("fixture-claude-answers")).unwrap();
    let sent: serde_json::Value = serde_json::from_str(answers.trim()).unwrap();
    let updates = sent["updatedPermissions"].as_array().expect("the rule");
    assert_eq!(updates.len(), 1, "never the mode with it: {sent}");
    assert_eq!(updates[0]["destination"], "session");

    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/stop"),
        Some(json!({"request_id": "g-s"})),
    )
    .await;
    assert!(stopped.status < 300, "raw: {}", stopped.raw);
    let session = until_status(&daemon, &id, &["stopped"]).await;
    assert!(session.get("approved_tools").is_none(), "{session}");
}
