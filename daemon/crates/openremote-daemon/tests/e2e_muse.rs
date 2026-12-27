//! Muse Code e2e: the real HTTP API and event stream driving the real
//! openremote-muse driver against the fixture's `muse serve`. One process a
//! chat, which takes a message sent mid-turn into the same turn.

mod common;

use common::*;
use serde_json::{Value, json};

struct Muse {
    daemon: TestDaemon,
    ws: tempfile::TempDir,
    id: String,
}

impl Muse {
    async fn new(scenario: &str) -> Self {
        Self::with(scenario, json!({})).await
    }

    /// A chat with `more` in the request that creates it.
    async fn with(scenario: &str, more: Value) -> Self {
        let daemon = start_daemon(&[("muse", fixture_agent())]).await;
        let ws = workspace(Some(scenario));
        let mut body = json!({"request_id": "m-create", "harness": "muse", "workspace": ws.path()});
        for (key, value) in more.as_object().unwrap() {
            body[key] = value.clone();
        }
        let created = call(&daemon, "POST", "/sessions", Some(body)).await;
        assert_eq!(created.status, 201, "{}", created.raw);
        let id = created.body["id"].as_str().expect("chat id").to_string();
        Self { daemon, ws, id }
    }

    async fn post(&self, what: &str, request: &str, mut body: Value) -> Reply {
        body["request_id"] = json!(request);
        let path = format!("/sessions/{}/{what}", self.id);
        let reply = call(&self.daemon, "POST", &path, Some(body)).await;
        assert!(reply.status < 300, "{what}: {}", reply.raw);
        reply
    }

    async fn say(&self, request: &str, text: &str) {
        self.post("prompts", request, json!({"text": text})).await;
    }

    async fn events(&self, kind: &str, count: usize) -> Vec<(u64, Value)> {
        let path = format!("/sessions/{}/events", self.id);
        until_count(&self.daemon, &path, kind, count).await
    }

    async fn answer(&self, decision: &Value, request: &str, choice: &str) {
        let id = decision["id"].as_str().expect("decision id");
        let reply = call(
            &self.daemon,
            "POST",
            &format!("/decisions/{id}/answer"),
            Some(json!({"request_id": request, "choice": choice})),
        )
        .await;
        assert_eq!(reply.status, 200, "{}", reply.raw);
    }

    async fn session(&self) -> Value {
        let path = format!("/sessions/{}", self.id);
        call(&self.daemon, "GET", &path, None).await.body
    }

    /// What the driver sent, as the fixture wrote it down.
    fn calls(&self, method: &str) -> Vec<Value> {
        let all = std::fs::read_to_string(self.ws.path().join("fixture-muse-calls")).unwrap();
        all.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|call| call["method"] == method)
            .map(|call| call["params"].clone())
            .collect()
    }
}

fn of<'a>(events: &'a [(u64, Value)], wanted: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|(_, event)| kind(event) == wanted)
        .map(|(_, event)| event)
        .collect()
}

/// What RMA itself said in the chat.
fn told(events: &[(u64, Value)]) -> String {
    of(events, "daemon.error")
        .into_iter()
        .map(|event| event["message"].as_str().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn replies(events: &[(u64, Value)]) -> Vec<String> {
    of(events, "message.added")
        .into_iter()
        .filter(|event| event["message"]["role"] == "assistant")
        .map(|event| event["message"]["text"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_reply_streams_in_and_the_turn_ends() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "ship the notes").await;
    let events = muse.events("turn.completed", 1).await;
    assert_eq!(
        replies(&events),
        ["You said: ship the notes"],
        "{}",
        dump(&events)
    );
    let ended = of(&events, "turn.completed")[0];
    assert_eq!(ended["coarse"], "completed", "{ended}");
    let context = of(&events, "context.used")[0];
    assert_eq!(context["used"], 1200, "{context}");

    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    let session = muse.session().await;
    let conversation = session["harness_session_ref"].as_str().unwrap_or_default();
    assert!(conversation.starts_with("muse-fixture-"), "{session}");
    // Manual is what a chat starts in, and RMA's own tools come along.
    let start = &muse.calls("session/start")[0];
    assert_eq!(start["permissionProfile"], ":ask-me", "{start}");
    let own = &start["config"]["mcpServers"]["openremote"];
    assert_eq!(own["automaticYield"], false, "{start}");
}

#[tokio::test]
async fn commands_file_changes_and_subagents_are_shown() {
    let muse = Muse::new("tools").await;
    muse.say("m-1", "go").await;
    let events = muse.events("turn.completed", 1).await;
    let started = of(&events, "tool.started");
    let names: Vec<&str> = started
        .iter()
        .filter_map(|event| event["name"].as_str())
        .collect();
    assert_eq!(
        names,
        ["bash", "edit_file", "subagent"],
        "{}",
        dump(&events)
    );
    assert_eq!(started[0]["input"]["command"], "ls");
    assert_eq!(started[1]["input"]["path"], "notes.md");
    let ended = of(&events, "tool.result");
    assert_eq!(ended.len(), 3, "{}", dump(&events));
    assert!(ended.iter().all(|event| event["is_error"] == false));
}

#[tokio::test]
async fn a_message_sent_mid_turn_joins_it() {
    let muse = Muse::new("hold").await;
    muse.say("m-1", "first").await;
    muse.events("tool.started", 1).await;
    muse.post("steer", "m-2", json!({"text": "second"})).await;
    std::fs::write(muse.ws.path().join("fixture-release"), "").unwrap();
    let events = muse.events("turn.completed", 1).await;
    assert_eq!(
        replies(&events),
        ["You said: first | second"],
        "{}",
        dump(&events)
    );
    assert_eq!(of(&events, "turn.started").len(), 1, "{}", dump(&events));
}

#[tokio::test]
async fn stop_ends_the_turn_and_the_chat_goes_on() {
    let muse = Muse::new("hold").await;
    muse.say("m-1", "first").await;
    muse.events("tool.started", 1).await;
    muse.post("interrupt", "m-stop", json!({})).await;
    let events = muse.events("turn.completed", 1).await;
    let ended = of(&events, "turn.completed")[0];
    assert_eq!(ended["coarse"], "interrupted", "{ended}");
    until_status(&muse.daemon, &muse.id, &["idle"]).await;

    std::fs::write(muse.ws.path().join("fixture-release"), "").unwrap();
    muse.say("m-2", "again").await;
    let events = muse.events("turn.completed", 2).await;
    assert_eq!(replies(&events), ["You said: again"], "{}", dump(&events));
}

#[tokio::test]
async fn an_approval_offers_muses_own_choices() {
    let muse = Muse::new("approve").await;
    muse.say("m-1", "install it").await;
    let events = muse.events("decision.requested", 1).await;
    let decision = of(&events, "decision.requested")[0]["decision"].clone();
    let labels: Vec<&str> = decision["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["Allow once", "Allow for this session: npm", "Reject"]
    );
    muse.answer(&decision, "m-yes", "allow_once").await;
    let events = muse.events("turn.completed", 1).await;
    // The request and its notification are one card.
    assert_eq!(
        of(&events, "decision.requested").len(),
        1,
        "{}",
        dump(&events)
    );
    let result = of(&events, "tool.result")[0];
    assert_eq!(result["is_error"], false, "{result}");
}

#[tokio::test]
async fn each_part_of_a_command_is_asked_by_itself() {
    let muse = Muse::new("approve-parts").await;
    muse.say("m-1", "install and test").await;
    let events = muse.events("decision.requested", 1).await;
    let first = of(&events, "decision.requested")[0]["decision"].clone();
    muse.answer(&first, "m-yes", "allow_once").await;
    let events = muse.events("decision.requested", 2).await;
    let second = of(&events, "decision.requested")[1]["decision"].clone();
    assert_ne!(first["id"], second["id"]);
    assert!(
        second.to_string().contains("Part 2 of 2: npm test"),
        "{second}"
    );
    muse.answer(&second, "m-no", "abort").await;
    let events = muse.events("turn.completed", 1).await;
    let result = of(&events, "tool.result")[0];
    assert_eq!(result["is_error"], true, "{}", dump(&events));
    let asked: Vec<Value> = muse
        .calls("approval/decide")
        .iter()
        .map(|call| call["requirementId"]["sourceIndex"].clone())
        .collect();
    assert_eq!(asked, [json!(0), json!(1)]);
}

#[tokio::test]
async fn a_question_takes_a_choice_and_several() {
    let muse = Muse::new("question").await;
    muse.say("m-1", "set it up").await;
    let events = muse.events("decision.requested", 1).await;
    let decision = of(&events, "decision.requested")[0]["decision"].clone();
    assert_eq!(decision["kind"], "question", "{decision}");
    let questions = &decision["harness_request"]["questions"];
    assert_eq!(questions[0]["multiple"], false, "{decision}");
    assert_eq!(questions[1]["multiple"], true, "{decision}");
    let picked = "\0or-question/1:{\"answers\":[[\"Postgres\"],[\"Cache\",\"Queue\"]]}";
    muse.answer(&decision, "m-pick", picked).await;
    muse.events("turn.completed", 1).await;
    assert_eq!(
        muse.calls("userInput/answer")[0]["answers"],
        json!([
            {"questionId": "db", "selectedLabel": "Postgres"},
            {"questionId": "extras", "selectedLabels": ["Cache", "Queue"]},
        ])
    );
}

#[tokio::test]
async fn a_stopped_chat_resumes_the_same_conversation() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "first").await;
    muse.events("turn.completed", 1).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    let conversation = muse.session().await["harness_session_ref"].clone();
    muse.post("stop", "m-stop", json!({})).await;
    until_status(&muse.daemon, &muse.id, &["stopped"]).await;
    muse.post("resume", "m-resume", json!({})).await;
    muse.say("m-2", "second").await;
    muse.events("turn.completed", 2).await;
    let resumed = &muse.calls("session/resume")[0];
    assert_eq!(resumed["sessionId"], conversation, "{resumed}");
    assert_eq!(muse.calls("session/start").len(), 1);
    assert_eq!(muse.session().await["harness_session_ref"], conversation);
}

#[tokio::test]
async fn a_model_and_an_effort_change_in_the_running_chat() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "first").await;
    muse.events("turn.completed", 1).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    let picked = json!({"model": "muse-ember-1.1", "effort": "high"});
    muse.post("settings", "m-set", picked).await;
    muse.say("m-2", "second").await;
    muse.events("turn.completed", 2).await;
    assert_eq!(
        muse.calls("session/setModel")[0]["model"]["modelId"],
        "muse-ember-1.1"
    );
    assert_eq!(
        muse.calls("session/setReasoningEffort")[0]["reasoningEffort"],
        "high"
    );
    assert!(
        muse.calls("session/resume").is_empty(),
        "the same Muse goes on"
    );
}

#[tokio::test]
async fn a_new_permission_mode_takes_the_conversation_along() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "first").await;
    muse.events("turn.completed", 1).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    let conversation = muse.session().await["harness_session_ref"].clone();
    let plan = json!({"permission_mode": "plan"});
    muse.post("settings", "m-plan", plan).await;
    muse.say("m-2", "second").await;
    muse.events("turn.completed", 2).await;
    let resumed = muse.calls("session/resume");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["sessionId"], conversation);
    assert_eq!(resumed[0]["permissionProfile"], ":read-only");
    assert_eq!(muse.session().await["permission_mode"], "plan");
}

#[tokio::test]
async fn compact_goes_through_muses_own_call() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "first").await;
    muse.events("turn.completed", 1).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    muse.say("m-2", "/compact").await;
    muse.events("turn.completed", 2).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    muse.say("m-3", "/compact keep the API notes").await;
    muse.events("turn.completed", 3).await;
    let calls = muse.calls("session/compact");
    assert_eq!(calls.len(), 2);
    assert!(calls[0].get("instructions").is_none(), "{}", calls[0]);
    assert_eq!(calls[1]["instructions"], "keep the API notes");
    assert_eq!(muse.calls("turn/start").len(), 1, "never sent as words");
}

#[tokio::test]
async fn a_skill_is_named_to_muse_with_its_arguments() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "/review-notes notes.md").await;
    muse.events("turn.completed", 1).await;
    assert_eq!(
        muse.calls("turn/start")[0]["input"],
        json!([{"type": "skill", "selector": "review-notes", "arguments": "notes.md"}])
    );
}

#[tokio::test]
async fn a_picture_reaches_muse() {
    let muse = Muse::new("plain").await;
    let picture =
        json!([{"kind": "image", "mime": "image/png", "data": "iVBORw0KGgoAAAANSUhEUg=="}]);
    let body = json!({"text": "what is this?", "attachments": picture});
    muse.post("prompts", "m-1", body).await;
    muse.events("turn.completed", 1).await;
    assert_eq!(
        muse.calls("turn/start")[0]["input"],
        json!([
            {"type": "text", "text": "what is this?"},
            {"type": "image", "mediaType": "image/png", "base64Data": "iVBORw0KGgoAAAANSUhEUg=="},
        ])
    );
}

#[tokio::test]
async fn a_fork_goes_on_in_a_conversation_of_its_own() {
    let muse = Muse::new("plain").await;
    for (nth, text) in ["Keep the blue header", "Add a footer"].iter().enumerate() {
        muse.say(&format!("m-{nth}"), text).await;
        muse.events("turn.completed", nth + 1).await;
        until_status(&muse.daemon, &muse.id, &["idle"]).await;
    }
    let events = muse.events("turn.completed", 2).await;
    let second = of(&events, "message.added")
        .into_iter()
        .filter(|event| event["message"]["role"] == "user")
        .nth(1)
        .expect("the second message")["message"]["id"]
        .clone();
    let forked = muse
        .post("fork", "m-fork", json!({"before_message_id": second}))
        .await;
    let fork = forked.body["session"]["id"].as_str().expect("fork id");
    let resumed = call(
        &muse.daemon,
        "POST",
        &format!("/sessions/{fork}/resume"),
        Some(json!({"request_id": "m-fork-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    let sent = call(
        &muse.daemon,
        "POST",
        &format!("/sessions/{fork}/prompts"),
        Some(json!({"request_id": "m-other", "text": "Go another way"})),
    )
    .await;
    assert!(sent.status < 300, "{}", sent.raw);
    let path = format!("/sessions/{fork}/events");
    until_count(&muse.daemon, &path, "message.added", 4).await;
    let starts = muse.calls("session/start");
    assert_eq!(starts.len(), 2, "{starts:?}");
    let inputs = muse.calls("turn/start");
    let last = inputs.last().unwrap().to_string();
    assert!(last.contains("Go another way"), "{last}");
    assert!(last.contains("Keep the blue header"), "{last}");
    assert!(!last.contains("Add a footer"), "{last}");
}

#[tokio::test]
async fn a_login_that_ran_out_says_where_to_sign_in() {
    let muse = Muse::new("signed-out").await;
    muse.say("m-1", "hello").await;
    let events = muse.events("daemon.error", 1).await;
    let ended = of(&events, "turn.completed")[0];
    assert_eq!(ended["coarse"], "failed", "{ended}");
    let said = told(&events);
    assert!(said.contains("Muse Code is signed out"), "{said}");

    // Settings > Apps offers the sign-in only for an App it knows is out.
    let row = async || {
        let caps = call(&muse.daemon, "GET", "/capabilities", None).await.body;
        let mut rows = caps["harnesses"].as_array().unwrap().iter();
        rows.find(|row| row["id"] == "muse").unwrap().clone()
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while row().await["signed_in"] != false {
        assert!(tokio::time::Instant::now() < deadline, "{}", row().await);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    // The next message starts a Muse that reads the new login.
    std::fs::write(muse.ws.path().join("fixture-scenario"), "plain").unwrap();
    muse.say("m-2", "again").await;
    let events = muse.events("turn.completed", 2).await;
    assert_eq!(replies(&events), ["You said: again"], "{}", dump(&events));
    assert_eq!(muse.calls("initialize").len(), 2);
}

#[tokio::test]
async fn a_request_nobody_knows_is_refused_and_shown_once() {
    let muse = Muse::new("unknown-ask").await;
    muse.say("m-1", "hello").await;
    let events = muse.events("turn.completed", 1).await;
    let said = told(&events);
    assert_eq!(said.matches("admission/request").count(), 1, "{said}");
    assert!(of(&events, "decision.requested").is_empty());
}

#[tokio::test]
async fn a_chat_open_in_another_muse_says_so() {
    let muse = Muse::new("plain").await;
    muse.say("m-1", "first").await;
    muse.events("turn.completed", 1).await;
    until_status(&muse.daemon, &muse.id, &["idle"]).await;
    muse.post("stop", "m-stop", json!({})).await;
    until_status(&muse.daemon, &muse.id, &["stopped"]).await;
    std::fs::write(muse.ws.path().join("fixture-scenario"), "in-use").unwrap();
    let path = format!("/sessions/{}/resume", muse.id);
    let body = json!({"request_id": "m-resume"});
    let refused = call(&muse.daemon, "POST", &path, Some(body)).await;
    let session = muse.session().await;
    assert!(
        format!("{} {session}", refused.raw).contains("open in another Muse Code"),
        "{} {session}",
        refused.raw
    );
}
