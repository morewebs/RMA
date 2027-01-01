//! Codex e2e: the real HTTP API + SSE driving the real openremote-codex
//! driver against the fixture's app-server mode. Every test drives the
//! same spawn path production takes (`codex app-server --listen stdio://`).

mod common;

use common::*;
use serde_json::{Value, json};

async fn codex_daemon(scenario: Option<&str>) -> (TestDaemon, tempfile::TempDir) {
    let daemon = start_daemon(&[("claude", fixture_agent()), ("codex", fixture_agent())]).await;
    let ws = workspace(scenario);
    (daemon, ws)
}

async fn create_codex(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": "c-create", "harness": "codex", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    created.body["id"].as_str().expect("session id").to_string()
}

#[tokio::test]
async fn codex_plan_with_bypass_proposes_a_plan_until_plan_is_unchecked() {
    let (daemon, ws) = codex_daemon(Some("plan")).await;
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": "create", "harness": "codex", "workspace": ws.path(),
            "permission_mode": "plan+bypass_permissions"
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap();
    let path = format!("/sessions/{id}/events");
    for (n, prompt) in ["fix it", "implement"].iter().enumerate() {
        if n == 1 {
            until_status(&daemon, id, &["idle"]).await;
            let changed = call(
                &daemon,
                "POST",
                &format!("/sessions/{id}/settings"),
                Some(json!({"request_id": "edit", "permission_mode": "bypass_permissions"})),
            )
            .await;
            assert_eq!(changed.status, 200, "{}", changed.raw);
        }
        let sent = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/prompts"),
            Some(json!({"request_id": format!("p{n}"), "text": prompt})),
        )
        .await;
        assert_eq!(sent.status, 200, "{}", sent.raw);
        let events = until_count(&daemon, &path, "turn.completed", n + 1).await;
        let (_, reply) = events
            .iter()
            .rfind(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
            .expect("assistant reply");
        if n == 0 {
            assert!(
                events
                    .iter()
                    .any(|(_, p)| kind(p) == "message.delta" && p["text"] == "Draft")
            );
            assert_eq!(reply["message"]["text"], "Proposed fix");
        } else {
            assert_eq!(reply["message"]["text"], "done: implement on gpt-5.1-codex");
        }
    }
}

#[tokio::test]
async fn codex_stop_before_started_ends_only_the_current_turn() {
    let (daemon, ws) = codex_daemon(Some("early-stop")).await;
    let id = create_codex(&daemon, &ws).await;
    for (route, body) in [
        ("prompts", json!({"request_id": "first", "text": "work"})),
        ("interrupt", json!({"request_id": "stop-first"})),
    ] {
        let reply = call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/{route}"),
            Some(body),
        )
        .await;
        assert_eq!(reply.status, 200, "{}", reply.raw);
    }
    let path = format!("/sessions/{id}/events");
    let events = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        until_kinds(&daemon, &path, &["turn.completed"]),
    )
    .await
    .expect("Stop did not end the active turn");
    let end = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .unwrap();
    assert_eq!(end.1["coarse"], "interrupted");
    let next = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "second", "text": "continue"})),
    )
    .await;
    assert_eq!(next.status, 200, "{}", next.raw);
    let later = until_kinds(
        &daemon,
        &format!("{path}?after={}", end.0),
        &["turn.completed"],
    )
    .await;
    assert!(
        later
            .iter()
            .any(|(_, p)| kind(p) == "turn.completed" && p["outcome"] == "completed")
    );
}

#[tokio::test]
async fn codex_async_questions_steer_the_running_turn_without_waiting_or_queuing() {
    let (daemon, ws) = codex_daemon(Some("async-question")).await;
    let id = create_codex(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "ask", "text": "ask while working"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    let events = until_count(&daemon, &path, "decision.requested", 1).await;
    let decision = &events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .unwrap()
        .1["decision"];
    assert_eq!(decision["kind"], "question");
    let request = &decision["harness_request"];
    assert_eq!(request["method"], "request_user_input_async");
    assert_eq!(request["openremote_nonblocking_question"], true);
    assert_eq!(request["input"]["questions"][0]["isOther"], true);
    assert_eq!(
        request["input"]["questions"][0]["options"][1]["label"],
        "Remote"
    );
    until_status(&daemon, &id, &["working"]).await;

    let decision_id = decision["id"].as_str().unwrap();
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "respond", "reply": {
            "kind": "answers", "answers": [["Local"], ["My project"]]
        }})),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.raw);
    let events = until_count(&daemon, &path, "turn.completed", 1).await;
    assert!(events.iter().any(|(_, p)| kind(p) == "decision.responded"));
    assert_eq!(
        events
            .iter()
            .filter(|(_, p)| kind(p) == "turn.started")
            .count(),
        1
    );
    assert!(!events.iter().any(|(_, p)| {
        kind(p) == "message.added"
            && p["message"]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("Which scope?")
    }));
}

#[tokio::test]
async fn codex_can_close_a_decision_without_a_user_answer() {
    let (daemon, ws) = codex_daemon(Some("question-closed")).await;
    let id = create_codex(&daemon, &ws).await;
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-question", "text": "reconcile a closed request"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
    let decision = events
        .iter()
        .find(|(_, event)| kind(event) == "decision.requested")
        .unwrap();
    let closed = events
        .iter()
        .find(|(_, event)| kind(event) == "decision.retired")
        .unwrap();
    let turn = events
        .iter()
        .find(|(_, event)| kind(event) == "turn.completed")
        .unwrap();
    assert!(decision.0 < closed.0 && closed.0 < turn.0);
    assert_eq!(closed.1["decision_id"], decision.1["decision"]["id"]);
    let decisions = call(&daemon, "GET", &format!("/sessions/{id}/decisions"), None).await;
    assert_eq!(decisions.body[0]["state"], "retired");
    assert!(decisions.body[0]["answer"].is_null());
    let decision_id = closed.1["decision_id"].as_str().unwrap();
    let late = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "c-late", "choice": "Local"})),
    )
    .await;
    assert_eq!(late.status, 409, "{}", late.raw);
}

#[tokio::test]
async fn a_codex_prompt_runs_a_real_turn_end_to_end() {
    let (daemon, ws) = codex_daemon(Some("plain")).await;
    let id = create_codex(&daemon, &ws).await;

    // The app-server handshake names the conversation.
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
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["harness_session_ref"].as_str(),
        Some("thread-fixture-1"),
        "the codex thread id is the session ref: {}",
        session.raw
    );

    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-prompt", "text": "ship the notes"})),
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
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("turn.completed");
    assert_eq!(
        completed.1["outcome"],
        "completed",
        "codex's own word; events:\n{}",
        dump(&events)
    );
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

#[tokio::test]
async fn codex_approvals_flow_through_decisions_with_codex_words() {
    let (daemon, ws) = codex_daemon(Some("approve")).await;
    let id = create_codex(&daemon, &ws).await;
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
        Some(json!({"request_id": "c-prompt", "text": "run the thing"})),
    )
    .await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision_event = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .expect("decision.requested");
    let decision = &decision_event.1["decision"];
    assert_eq!(decision["kind"], "approval");
    assert_eq!(
        decision["harness_request"]["command"], "echo fixture",
        "the codex request rides verbatim"
    );
    let options: Vec<&str> = decision["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|o| o["id"].as_str().expect("option id"))
        .collect();
    // Codex's own decision words, in the schema's order.
    assert_eq!(
        options,
        vec!["accept", "acceptForSession", "decline", "cancel"]
    );
    let decision_id = decision["id"].as_str().expect("decision id").to_string();

    // Answer accept; the turn continues and the tool result lands.
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "c-answer", "choice": "accept"})),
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
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let tool = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .expect("tool.result");
    assert_eq!(tool.1["name"], "commandExecution");
    assert_eq!(tool.1["is_error"], false);
    // The result answers the call that started it, by the harness's own id.
    let started = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.started")
        .expect("tool.started");
    assert!(
        started.1["call_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty()),
        "the start carries the harness's id: {}",
        started.1
    );
    assert_eq!(started.1["call_id"], tool.1["call_id"]);
    // A running command's output is the card's, never the assistant's words:
    // it used to ride the reply stream, so raw stdout showed as agent text.
    assert!(
        !events.iter().any(|(_, p)| kind(p) == "message.delta"
            && p["text"]
                .as_str()
                .is_some_and(|t| t.contains("fixture output"))),
        "command output leaked into the reply stream: {events:?}"
    );
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "completed");
}

#[tokio::test]
async fn codex_cancel_interrupts_the_turn_instead_of_continuing() {
    let (daemon, ws) = codex_daemon(Some("approve")).await;
    let id = create_codex(&daemon, &ws).await;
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
        Some(json!({"request_id": "c-prompt", "text": "needs approval"})),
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

    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "c-cancel", "choice": "cancel"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);

    // The cancel answer must NOT move the session to working (its own
    // interrupt settles it); the turn completes as interrupted.
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "decision.responded",
            "tool.result",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let responded_at = events
        .iter()
        .position(|(_, p)| kind(p) == "decision.responded")
        .expect("decision.responded");
    let post_answer: Vec<Value> = events[responded_at + 1..]
        .iter()
        .filter(|(_, p)| kind(p) == "session.status_changed")
        .map(|(_, p)| p["status"].clone())
        .collect();
    assert!(
        !post_answer.iter().any(|s| s == "working"),
        "cancel interrupts, it does not resume work; post-answer statuses: {post_answer:?}; events:\n{}",
        dump(&events)
    );
    let completed = events
        .iter()
        .find(|(_, p)| kind(p) == "turn.completed")
        .expect("completed");
    assert_eq!(completed.1["outcome"], "interrupted", "codex's own word");
    assert_eq!(completed.1["coarse"], "interrupted");
}

#[tokio::test]
async fn codex_models_endpoint_speaks_codex_words() {
    let (daemon, _ws) = codex_daemon(None).await;
    let models = call(&daemon, "GET", "/harnesses/codex/models", None).await;
    assert_eq!(models.status, 200, "raw: {}", models.raw);
    let list = models.body.as_array().expect("models array");
    let ids: Vec<&str> = list
        .iter()
        .map(|m| m["model"].as_str().expect("model id"))
        .collect();
    assert_eq!(
        ids,
        vec!["gpt-5.1-codex", "gpt-5.1", "o4-mini"],
        "models: {models:?}"
    );
    let efforts: Vec<&str> = list[0]["reasoning_efforts"]
        .as_array()
        .expect("efforts")
        .iter()
        .map(|e| e.as_str().expect("effort"))
        .collect();
    assert_eq!(efforts, vec!["low", "medium", "high"]);

    // Claude's slot speaks the fixture agent's own initialize catalog -
    // the same shapes the real CLI serves, so the folding is e2e-covered:
    // the description's opening versions the row name ("Sonnet" ->
    // "Fixture Sonnet 9.9"), and the resolved id rides its own field.
    let claude_models = call(&daemon, "GET", "/harnesses/claude/models", None).await;
    assert_eq!(claude_models.status, 200, "raw: {}", claude_models.raw);
    let claude_list = claude_models.body.as_array().expect("claude models array");
    let by_id: std::collections::HashMap<&str, &Value> = claude_list
        .iter()
        .map(|m| (m["model"].as_str().expect("model id"), m))
        .collect();
    assert_eq!(
        by_id["sonnet"]["display_name"].as_str(),
        Some("Sonnet 9.9"),
        "the description's opening versions the row: {claude_list:?}"
    );
    assert_eq!(
        by_id["sonnet"]["resolved_model"].as_str(),
        Some("fixture-sonnet")
    );
    // The default alias shortens Claude's "Default (recommended)" wire
    // label to "Default" - its description names the resolved model, not
    // the default label.
    assert_eq!(by_id["default"]["display_name"].as_str(), Some("Default"));
}

#[tokio::test]
async fn codex_sessions_resume_on_the_same_thread() {
    let (daemon, ws) = codex_daemon(Some("plain")).await;
    let id = create_codex(&daemon, &ws).await;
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
        Some(json!({"request_id": "c-p1", "text": "first"})),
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
        Some(json!({"request_id": "c-stop"})),
    )
    .await;
    assert_eq!(stopped.body["status"], "stopped", "raw: {}", stopped.raw);

    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/resume"),
        Some(json!({"request_id": "c-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);

    // The resumed process answers on the same thread id.
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["harness_session_ref"].as_str(),
        Some("thread-fixture-1"),
        "resume rides the same codex thread"
    );

    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-p2", "text": "second"})),
    )
    .await;
    let events = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        2,
    )
    .await;
    assert_eq!(
        events
            .iter()
            .filter(|(_, p)| kind(p) == "turn.started")
            .count(),
        2,
        "both turns in the log; events:\n{}",
        dump(&events)
    );
}

#[tokio::test]
async fn accept_for_session_grants_the_tool_for_the_chat() {
    let (daemon, ws) = codex_daemon(Some("approve")).await;
    let id = create_codex(&daemon, &ws).await;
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
        Some(json!({"request_id": "c-prompt", "text": "run the thing"})),
    )
    .await;

    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["decision.requested", "session.status_changed"],
    )
    .await;
    let decision_event = events
        .iter()
        .find(|(_, p)| kind(p) == "decision.requested")
        .expect("decision.requested");
    let decision_id = decision_event.1["decision"]["id"]
        .as_str()
        .expect("decision id")
        .to_string();
    // The tool the harness asked about rides the decision in its own
    // vocabulary - the grant names it back.
    assert_eq!(
        decision_event.1["decision"]["tool_name"],
        "commandExecution",
        "events:\n{}",
        dump(&events)
    );

    // Codex's own session-scope word.
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "c-answer", "choice": "acceptForSession"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);

    // The grant lands as a session fact between the answer and the turn's
    // own completion; the suffix waits the turn out like every other test
    // (session.updated slots in right after the answer).
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &[
            "session.updated",
            "session.status_changed",
            "tool.result",
            "message.added",
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let updated = events
        .iter()
        .rev()
        .find(|(_, p)| kind(p) == "session.updated")
        .expect("session.updated after the grant");
    assert_eq!(
        updated.1["session"]["approved_tools"],
        json!(["commandExecution"]),
        "the grant is a session fact; events:\n{}",
        dump(&events)
    );

    // And the session endpoint agrees - the facts row renders from this.
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["approved_tools"],
        json!(["commandExecution"]),
        "raw: {}",
        session.raw
    );
}

#[tokio::test]
async fn a_live_model_change_lands_on_the_running_thread() {
    let (daemon, ws) = codex_daemon(Some("plain")).await;
    let id = create_codex(&daemon, &ws).await;

    // A first turn completes on the fixture's default model.
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-p1", "text": "first turn"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed", "session.status_changed"],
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
            .contains("done: first turn on gpt-5.1-codex"),
        "the fixture's default model; events:\n{}",
        dump(&events)
    );

    // The live change: the daemon drives thread/settings/update on the
    // running thread - not a staged turn param.
    let settings = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/settings"),
        Some(json!({"request_id": "c-model", "model": "gpt-5.1-codex-max"})),
    )
    .await;
    assert_eq!(settings.status, 200, "raw: {}", settings.raw);
    assert_eq!(
        settings.body["model"], "gpt-5.1-codex-max",
        "raw: {}",
        settings.raw
    );

    // The next turn answers on the changed model - the fixture echoes the
    // model the settings call carried into its turn answer.
    let second = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-p2", "text": "second turn"})),
    )
    .await;
    assert_eq!(second.status, 200, "raw: {}", second.raw);
    // Both turns' completions - the suffix would match the first turn's
    // tail before the second even lands.
    let events = until_count(
        &daemon,
        &format!("/sessions/{id}/events"),
        "turn.completed",
        2,
    )
    .await;
    let agent = events
        .iter()
        .rfind(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .expect("second agent message");
    assert!(
        agent.1["message"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("done: second turn on gpt-5.1-codex-max"),
        "the changed model answered; events:\n{}",
        dump(&events)
    );

    // The session record agrees - the facts row renders from this.
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["model"], "gpt-5.1-codex-max",
        "raw: {}",
        session.raw
    );
}

/// An approval answer carrying a server request id in the old host-id
/// range must still route to the approval: the old
/// driver numbered its own calls from 1, so its first turn/start held
/// id 3 - and an approval answered with server id 3 could resolve a
/// host call waiter instead of the parked turn. The fixture pins its
/// approval at exactly 3 and the turn parks on the answer, so this
/// flow exercises the small-server-id shape end to end; the driver's
/// unit test pins the wire-level collision (a frame with the old id
/// finding no host call waiter) directly.
#[tokio::test]
async fn an_approval_answer_routes_correctly_at_the_old_host_id_range() {
    let (daemon, ws) = codex_daemon(Some("approve")).await;
    let id = create_codex(&daemon, &ws).await;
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
        Some(json!({"request_id": "c-p1", "text": "run the thing"})),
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
    assert_eq!(
        decision["harness_ref"].as_str().expect("harness ref"),
        "3",
        "the fixture pins its approval id at the old turn/start id"
    );
    let decision_id = decision["id"].as_str().expect("decision id").to_string();

    // The answer carries server id 3 - a number the old host calls
    // occupied. It must reach the fixture's parked turn, not any call
    // waiter, and the turn must finish on the approval's own words.
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision_id}/answer"),
        Some(json!({"request_id": "c-answer", "choice": "accept"})),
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
            "turn.completed",
            "session.status_changed",
        ],
    )
    .await;
    let tool = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .expect("tool.result");
    assert_eq!(tool.1["is_error"], false, "events:\n{}", dump(&events));
    let agent = events
        .iter()
        .find(|(_, p)| kind(p) == "message.added" && p["message"]["role"] == "assistant")
        .expect("agent message");
    assert!(
        agent.1["message"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("ran the command for:"),
        "the approval answer reached the fixture's turn; events:\n{}",
        dump(&events)
    );
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(
        session.body["status"], "idle",
        "the turn settled; raw: {}",
        session.raw
    );
}

/// A CLI that dies at boot must fail create in seconds, not after the
/// 60-120s the unraced handshake calls used to burn:
/// the exit status was available in the first second.
#[tokio::test]
async fn a_boot_crashed_codex_fails_create_in_seconds_not_minutes() {
    let started = std::time::Instant::now();
    let (daemon, ws) = codex_daemon(Some("boot-crash")).await;
    let id = create_codex(&daemon, &ws).await;

    // The session lands failed with the exit status and the CLI's dying
    // words - never a hang, never a Working-forever create.
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["session.status_changed"],
    )
    .await;
    let failure = events
        .iter()
        .find(|(_, p)| kind(p) == "session.status_changed")
        .expect("the terminal status");
    assert_eq!(failure.1["status"], "failed", "events:\n{}", dump(&events));
    let reason = failure.1["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains("exited during initialize"),
        "the failure names the handshake step; got: {reason}"
    );
    assert!(
        reason.contains("crashed at boot"),
        "the CLI's dying stderr rides the failure; got: {reason}"
    );
    // The patience bound: the old code burned the full 60s call timeout
    // (120s for codex's two stacked calls). Fail in seconds.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "create took {:?} - the death race did not fire",
        started.elapsed()
    );
    let session = call(&daemon, "GET", &format!("/sessions/{id}"), None).await;
    assert_eq!(session.body["status"], "failed", "raw: {}", session.raw);
}

#[tokio::test]
async fn a_codex_mcp_tool_call_gets_a_card_named_like_claudes_and_keeps_its_picture() {
    let (daemon, ws) = codex_daemon(Some("mcp-tool")).await;
    let id = create_codex(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    until_kinds(&daemon, &path, &["session.status_changed"]).await;

    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-mcp", "text": "take a screenshot"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "raw: {}", prompt.raw);
    let events = until_kinds(&daemon, &path, &["turn.completed"]).await;

    let started = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.started")
        .unwrap_or_else(|| panic!("no tool.started:\n{}", dump(&events)));
    assert_eq!(started.1["name"], "mcp__openremote__browser_screenshot");
    assert_eq!(started.1["input"], json!({"tab": 1}));

    let result = events
        .iter()
        .find(|(_, p)| kind(p) == "tool.result")
        .unwrap_or_else(|| panic!("no tool.result:\n{}", dump(&events)));
    assert_eq!(result.1["name"], "mcp__openremote__browser_screenshot");
    assert_eq!(result.1["output"], "captured");
    assert_eq!(result.1["is_error"], false);
    // The screenshot is kept in the blob store and only named here.
    let sha = "6076df256f61bd37cc8e3436e6f867089063b58ae62726f2af3809bbf4afc52c";
    assert_eq!(
        result.1["images"],
        json!([{"blob": sha, "mime": "image/png"}]),
        "{}",
        dump(&events)
    );
    assert!(!dump(&events).contains("iVBORw0KGgpzY3JlZW5zaG90"));
    let blob = raw_http(&daemon, "GET", &format!("/blobs/{sha}"), &[], None).await;
    assert_eq!(blob.status, 200, "{}", blob.raw);
    assert_eq!(blob.header("content-type"), Some("image/png"));
}

/// The chats this daemon knows, as the list route gives them.
async fn chats(daemon: &TestDaemon) -> Vec<Value> {
    let list = call(daemon, "GET", "/sessions", None).await;
    assert_eq!(list.status, 200, "{}", list.raw);
    list.body
        .as_array()
        .or_else(|| list.body["sessions"].as_array())
        .cloned()
        .unwrap_or_else(|| panic!("no chat list in {}", list.raw))
}

#[tokio::test]
async fn a_chat_whose_create_request_was_abandoned_still_finishes_starting() {
    use tokio::io::AsyncWriteExt;

    let (daemon, ws) = codex_daemon(Some("slow-start")).await;
    // A client that gives up on a slow start: it asks, waits a little, and
    // closes the connection while Codex is still answering `thread/start`.
    let body = json!({"request_id": "c-abandoned", "harness": "codex", "workspace": ws.path()})
        .to_string();
    let request = format!(
        "POST /sessions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        daemon.token,
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(daemon.addr)
        .await
        .expect("connect");
    stream.write_all(request.as_bytes()).await.expect("request");
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    drop(stream);

    // The chat was recorded before the start began, so it is listed. The
    // start it asked for runs to its end without the caller.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let id = loop {
        if let Some(chat) = chats(&daemon).await.first() {
            break chat["id"].as_str().expect("chat id").to_string();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the abandoned create left no chat"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    let settled = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        until_status(&daemon, &id, &["idle"]),
    )
    .await
    .expect("the chat never left `starting` after its caller went away");
    assert_eq!(settled["status"], "idle");

    // And it is a working chat, not a record without a process behind it.
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "c-after", "text": "hello"})),
    )
    .await;
    assert_eq!(prompt.status, 200, "{}", prompt.raw);
    until_kinds(
        &daemon,
        &format!("/sessions/{id}/events"),
        &["turn.completed"],
    )
    .await;
}

#[tokio::test]
async fn a_codex_that_logs_heavily_while_starting_still_starts() {
    let (daemon, ws) = codex_daemon(Some("noisy-start")).await;
    let created = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        call(
            &daemon,
            "POST",
            "/sessions",
            Some(json!({"request_id": "c-noisy", "harness": "codex", "workspace": ws.path()})),
        ),
    )
    .await
    .expect("the start stalled on Codex's own log output");
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id");
    until_status(&daemon, id, &["idle"]).await;
}

/// The chat's own reply and turn end stay its own while a subagent works, and
/// what the subagent asks after that turn is still answered.
#[tokio::test]
async fn a_codex_subagent_outlives_the_turn_and_its_approval_is_still_answered() {
    let (daemon, ws) = codex_daemon(Some("subagent")).await;
    let id = create_codex(&daemon, &ws).await;
    until_status(&daemon, &id, &["idle"]).await;
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "sub-1", "text": "hand it on"})),
    )
    .await;
    let path = format!("/sessions/{id}/events");
    let events = until_count(&daemon, &path, "decision.requested", 1).await;
    let of = |wanted: &str| -> Vec<Value> {
        events
            .iter()
            .filter(|(_, p)| kind(p) == wanted)
            .map(|(_, p)| p.clone())
            .collect()
    };
    assert_eq!(of("turn.completed").len(), 1, "{}", dump(&events));
    let said = of("message.added");
    assert!(
        said.iter().all(|m| m["message"]["text"] != "child words"),
        "{said:?}"
    );
    let context: Vec<_> = of("context.used")
        .iter()
        .map(|c| c["used"].clone())
        .collect();
    assert_eq!(context, [json!(300)], "only the chat's own");
    let command = of("tool.started")
        .into_iter()
        .find(|t| t["name"] == "commandExecution")
        .expect("the subagent's command");
    assert_eq!(command["parent_call_id"], "call-1");

    // Asked with no turn open: the chat waits for the user, then rests.
    let waiting = until_status(&daemon, &id, &["waiting"]).await;
    assert_eq!(waiting["status"], "waiting");
    let tasks = format!("/sessions/{id}/tasks");
    let listed = call(&daemon, "GET", &tasks, None).await;
    let running = listed.body["tasks"].as_array().unwrap();
    assert_eq!(running.len(), 1, "the agent, not its commands");
    assert_eq!(running[0]["title"], "Subagent: a");
    assert_eq!(running[0]["state"], "running");
    assert_eq!(running[0]["output"], "child output");
    assert_eq!(running[0]["can_stop"], false);
    let decision = of("decision.requested")[0]["decision"]["id"]
        .as_str()
        .expect("decision id")
        .to_string();
    let answer = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "sub-a", "choice": "accept"})),
    )
    .await;
    assert_eq!(answer.status, 200, "raw: {}", answer.raw);
    until_status(&daemon, &id, &["idle"]).await;
    let calls = std::fs::read_to_string(ws.path().join("fixture-codex-calls")).unwrap();
    assert!(calls.contains("child accept"), "{calls}");
    let listed = call(&daemon, "GET", &tasks, None).await;
    assert_eq!(listed.body["tasks"], json!([]));

    // A second one, still open when the user goes on: the message starts a
    // turn of its own, and Stop turns the request down.
    call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "sub-2", "text": "again"})),
    )
    .await;
    until_count(&daemon, &path, "decision.requested", 2).await;
    until_status(&daemon, &id, &["waiting"]).await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/prompts"),
        Some(json!({"request_id": "sub-3", "text": "meanwhile"})),
    )
    .await;
    assert!(sent.status < 300, "raw: {}", sent.raw);
    let events = until_count(&daemon, &path, "turn.completed", 3).await;
    let turns = events.iter().filter(|(_, p)| kind(p) == "turn.started");
    assert_eq!(turns.count(), 3, "{}", dump(&events));
    until_status(&daemon, &id, &["waiting"]).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{id}/interrupt"),
        Some(json!({"request_id": "sub-i"})),
    )
    .await;
    assert!(stopped.status < 300, "raw: {}", stopped.raw);
    until_status(&daemon, &id, &["idle"]).await;
    let calls = std::fs::read_to_string(ws.path().join("fixture-codex-calls")).unwrap();
    assert!(calls.contains("child cancel"), "{calls}");
}
