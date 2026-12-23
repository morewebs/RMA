//! Grok over ACP: the real `openremote_grok::AcpDriver` and the ACP crate's
//! Grok profile, against the fixture's `grok agent stdio`.

mod common;

use common::{fixture_agent, workspace};
use openremote_core::TurnOutcome;
use openremote_core::model::QuestionReply;
use openremote_grok::AcpDriver;
use openremote_harness::events::ApprovalRequest;
use openremote_harness::question::encode;
use openremote_harness::{
    DriverError, DriverEvent, Image, Prompt, Resolution, SessionSettings, SpawnOptions, ToolHook,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc::Receiver;

const CHANGE: &str = "mcp__openremote__fixture-memory-change";
const LOOK: &str = "mcp__openremote__fixture-memory-look";

struct Chat {
    driver: AcpDriver,
    events: Receiver<DriverEvent>,
    ws: TempDir,
}

fn options(ws: &TempDir) -> SpawnOptions {
    SpawnOptions {
        cwd: ws.path().to_path_buf(),
        allowed_tools: vec![LOOK.to_string()],
        ..SpawnOptions::default()
    }
}

async fn start(ws: TempDir, opts: SpawnOptions) -> Result<Chat, DriverError> {
    let grok = Resolution::Executable(fixture_agent());
    let (driver, events) = AcpDriver::spawn(&grok, opts).await?;
    Ok(Chat { driver, events, ws })
}

/// A chat in `scenario` that has been sent one message.
async fn prompted(scenario: &str) -> Chat {
    let ws = workspace(Some(scenario));
    let opts = options(&ws);
    let mut chat = start(ws, opts).await.expect("starts");
    chat.driver.send_prompt(&Prompt::text("go")).await.unwrap();
    chat
}

impl Chat {
    async fn next(&mut self) -> DriverEvent {
        tokio::time::timeout(std::time::Duration::from_secs(20), self.events.recv())
            .await
            .expect("an event in time")
            .expect("an open channel")
    }

    /// Everything up to and including the end of the turn.
    async fn turn(&mut self) -> Vec<DriverEvent> {
        let mut seen = Vec::new();
        loop {
            seen.push(self.next().await);
            if matches!(seen.last(), Some(DriverEvent::TurnCompleted { .. })) {
                return seen;
            }
        }
    }

    async fn asked(&mut self) -> ApprovalRequest {
        loop {
            match self.next().await {
                DriverEvent::ApprovalRequested { approval } => return approval,
                DriverEvent::TurnCompleted { .. } => panic!("the turn ended without a question"),
                _ => {}
            }
        }
    }

    async fn answer(&mut self, approval: &ApprovalRequest, choice: &str) {
        self.driver
            .answer(&approval.harness_ref, choice, &approval.request)
            .await
            .expect("answers");
    }

    /// What the fixture wrote down, one JSON value a line.
    fn heard(&self) -> Vec<Value> {
        std::fs::read_to_string(self.ws.path().join("fixture-grok-acp"))
            .expect("the fixture's record")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a JSON line"))
            .collect()
    }

    fn params(&self, method: &str) -> Vec<Value> {
        self.heard()
            .into_iter()
            .filter(|frame| frame["method"] == method)
            .map(|frame| frame["params"].clone())
            .collect()
    }
}

fn results(events: &[DriverEvent]) -> Vec<(&str, &str, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            DriverEvent::ToolResult {
                name,
                text,
                is_error,
                ..
            } => Some((name.as_str(), text.as_str(), *is_error)),
            _ => None,
        })
        .collect()
}

fn said(events: &[DriverEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            DriverEvent::AssistantText { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn outcome(events: &[DriverEvent]) -> TurnOutcome {
    match events.last() {
        Some(DriverEvent::TurnCompleted { coarse, .. }) => *coarse,
        other => panic!("no end of turn: {other:?}"),
    }
}

#[tokio::test]
async fn one_process_carries_the_chat_and_its_hook() {
    let ws = workspace(Some("plain"));
    let state = tempfile::tempdir().unwrap();
    let mut opts = options(&ws);
    opts.state_dir = Some(state.path().to_path_buf());
    opts.model = Some("grok-4.7".into());
    opts.permission_mode = Some("bypass_permissions".into());
    opts.tool_hook = Some(ToolHook {
        command: "rma".into(),
        args: vec!["chat-hook".into()],
    });
    let mut chat = start(ws, opts).await.expect("starts");
    // The list of commands may come first.
    let opened = loop {
        let event = chat.next().await;
        if !matches!(event, DriverEvent::CommandsListed { .. }) {
            break event;
        }
    };
    assert!(matches!(
        opened,
        DriverEvent::Initialized { session_ref, model: Some(model), permission_mode: Some(mode) }
            if session_ref.starts_with("grok-fixture-")
                && model == "grok-4.7"
                && mode == "bypass_permissions"
    ));

    for text in ["--help me", "again"] {
        chat.driver.send_prompt(&Prompt::text(text)).await.unwrap();
        let seen = chat.turn().await;
        assert_eq!(said(&seen), format!("done: {text}"));
        assert_eq!(outcome(&seen), TurnOutcome::Completed);
        assert!(seen.iter().any(|event| matches!(
            event,
            DriverEvent::ContextUsed {
                used: 10,
                window: Some(500_000)
            }
        )));
        assert!(seen.iter().any(|event| matches!(
            event,
            DriverEvent::TurnCost { cost_usd } if (cost_usd - 0.02).abs() < 1e-9
        )));
    }
    let runs = std::fs::read_to_string(chat.ws.path().join("fixture-grok-runs")).unwrap();
    assert_eq!(runs.lines().collect::<Vec<_>>(), ["bypassPermissions"]);

    let start = &chat.heard()[0];
    assert!(!start["argv"].to_string().contains("help me"));
    assert_eq!(
        start["hooks"]["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        "rma"
    );
    let hooks = state.path().join("tool-hooks");
    assert_eq!(std::fs::read_dir(&hooks).unwrap().count(), 1);
    chat.driver.shutdown().await.unwrap();
    assert_eq!(std::fs::read_dir(&hooks).unwrap().count(), 0);
}

#[tokio::test]
async fn a_plugins_tool_asks_and_then_runs() {
    let mut chat = prompted("ask").await;
    let approval = chat.asked().await;
    assert_eq!(approval.spec.tool_name.as_deref(), Some(CHANGE));
    chat.answer(&approval, "allow-once").await;
    let seen = chat.turn().await;
    assert_eq!(results(&seen), [(CHANGE, "RAN change", false)]);
    assert_eq!(outcome(&seen), TurnOutcome::Completed);
}

#[tokio::test]
async fn a_refused_tool_ends_the_turn_and_the_chat_goes_on() {
    let mut chat = prompted("ask").await;
    let approval = chat.asked().await;
    chat.answer(&approval, "reject-once").await;
    let seen = chat.turn().await;
    assert!(matches!(results(&seen)[..], [(CHANGE, _, true)]));
    assert_eq!(outcome(&seen), TurnOutcome::Interrupted);

    std::fs::write(chat.ws.path().join("fixture-scenario"), "plain").unwrap();
    chat.driver
        .send_prompt(&Prompt::text("next"))
        .await
        .unwrap();
    assert_eq!(said(&chat.turn().await), "done: next");
}

#[tokio::test]
async fn a_tool_that_only_reads_runs_without_a_question() {
    let mut chat = prompted("read-only").await;
    let seen = chat.turn().await;
    assert_eq!(results(&seen), [(LOOK, "RAN look", false)]);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, DriverEvent::ApprovalRequested { .. }))
    );
}

#[tokio::test]
async fn an_edit_asks_unless_edits_are_accepted() {
    let mut chat = prompted("edit").await;
    let approval = chat.asked().await;
    assert_eq!(approval.spec.tool_name.as_deref(), Some("write"));
    assert!(!chat.ws.path().join("fixture-edit.txt").exists());
    chat.answer(&approval, "allow-once").await;
    chat.turn().await;
    assert!(chat.ws.path().join("fixture-edit.txt").exists());

    let ws = workspace(Some("edit"));
    let mut opts = options(&ws);
    opts.permission_mode = Some("accept_edits".into());
    let mut chat = start(ws, opts).await.expect("starts");
    chat.driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let seen = chat.turn().await;
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, DriverEvent::ApprovalRequested { .. }))
    );
    assert!(chat.ws.path().join("fixture-edit.txt").exists());
}

#[tokio::test]
async fn questions_and_plans_reach_the_user_and_the_answers_reach_grok() {
    let mut chat = prompted("question").await;
    let approval = chat.asked().await;
    assert_eq!(approval.spec.tool_name.as_deref(), Some("AskUserQuestion"));
    let reply = QuestionReply::Answers {
        answers: vec![vec!["A".into()], vec!["C".into(), "D".into()]],
    };
    chat.answer(&approval, &encode(&reply).unwrap()).await;
    chat.turn().await;
    let answered = chat
        .heard()
        .into_iter()
        .find(|frame| frame["result"]["outcome"] == "accepted")
        .expect("an answer");
    assert_eq!(
        answered["result"]["answers"],
        json!({"Which one?": ["A"], "Which of these?": ["C", "D"]})
    );

    let mut chat = prompted("plan-exit").await;
    let approval = chat.asked().await;
    assert_eq!(approval.spec.tool_name.as_deref(), Some("ExitPlanMode"));
    assert_eq!(approval.request["input"]["plan"], "1. Do the thing.");
    chat.answer(&approval, "approved").await;
    let seen = chat.turn().await;
    assert_eq!(
        results(&seen),
        [("exit_plan_mode", "Plan mode exited.", false)]
    );
}

#[tokio::test]
async fn a_subagents_tool_asks_and_stays_on_its_card() {
    let mut chat = prompted("subagent").await;
    let approval = chat.asked().await;
    assert_eq!(approval.spec.tool_name.as_deref(), Some(CHANGE));
    // Its refusal does not end the chat's turn.
    chat.answer(&approval, "reject-once").await;
    let seen = chat.turn().await;
    assert_eq!(outcome(&seen), TurnOutcome::Completed);
    assert_eq!(said(&seen), "done: go");
    assert!(seen.iter().any(|event| matches!(
        event,
        DriverEvent::ToolResult { name, parent_call_id: Some(card), is_error: true, .. }
            if name == CHANGE && card == "call-prompt-1"
    )));
}

#[tokio::test]
async fn grok_works_on_by_itself_and_a_message_waits_for_it() {
    let mut chat = prompted("wake").await;
    assert_eq!(said(&chat.turn().await), "done: go");
    std::fs::write(chat.ws.path().join("fixture-scenario"), "plain").unwrap();
    std::fs::write(chat.ws.path().join("fixture-release"), "").unwrap();
    while !matches!(chat.next().await, DriverEvent::TurnOpened) {}
    chat.driver
        .send_prompt(&Prompt::text("meanwhile"))
        .await
        .unwrap();
    let seen = chat.turn().await;
    assert_eq!(said(&seen), "The command finished.done: meanwhile");
    assert_eq!(chat.params("session/prompt").len(), 2);
}

#[tokio::test]
async fn a_compaction_is_marked_and_a_failure_says_why() {
    let mut chat = prompted("compact").await;
    let seen = chat.turn().await;
    let marks = seen
        .iter()
        .filter(|event| matches!(event, DriverEvent::Compacted));
    assert_eq!(marks.count(), 1);

    let mut chat = prompted("fail").await;
    let seen = chat.turn().await;
    assert!(matches!(
        seen.last(),
        Some(DriverEvent::TurnCompleted { error_message: Some(why), is_error: true, .. })
            if why == "the fixture's model refused"
    ));
}

#[tokio::test]
async fn a_stop_ends_a_running_turn_and_a_question() {
    let mut chat = prompted("hold").await;
    chat.driver.interrupt().await.unwrap();
    assert_eq!(outcome(&chat.turn().await), TurnOutcome::Interrupted);

    let mut chat = prompted("ask").await;
    chat.asked().await;
    chat.driver.interrupt().await.unwrap();
    let seen = chat.turn().await;
    assert_eq!(outcome(&seen), TurnOutcome::Interrupted);
    assert!(
        seen.iter()
            .any(|event| matches!(event, DriverEvent::DecisionClosed { .. }))
    );
}

#[tokio::test]
async fn a_resumed_chat_loads_without_showing_itself_again() {
    let ws = workspace(Some("plain"));
    let mut opts = options(&ws);
    opts.resume = Some("a-print-chat".into());
    opts.permission_mode = Some("plan".into());
    let mut chat = start(ws, opts).await.expect("starts");
    assert_eq!(chat.params("session/load")[0]["sessionId"], "a-print-chat");
    assert_eq!(chat.params("session/set_mode")[0]["modeId"], "plan");
    chat.driver.send_prompt(&Prompt::text("on")).await.unwrap();
    let seen = chat.turn().await;
    assert!(seen.iter().any(|event| matches!(
        event,
        DriverEvent::Initialized { session_ref, .. } if session_ref == "a-print-chat"
    )));
    assert_eq!(said(&seen), "done: on");
}

#[tokio::test]
async fn a_chat_that_cannot_open_says_why() {
    let ws = workspace(Some("signed-out"));
    let opts = options(&ws);
    let error = start(ws, opts).await.err().expect("refused");
    assert!(
        error
            .to_string()
            .contains("Grok Build is not signed in on this computer"),
        "{error}"
    );

    let ws = workspace(Some("moved"));
    let mut opts = options(&ws);
    opts.resume = Some("no-such-chat-in-any-folder".into());
    let error = start(ws, opts).await.err().expect("refused");
    assert!(error.to_string().contains("Path not found"), "{error}");
}

#[tokio::test]
async fn a_new_model_keeps_the_chats_own_effort() {
    let ws = workspace(Some("plain"));
    let mut opts = options(&ws);
    opts.effort = Some("low".into());
    let mut chat = start(ws, opts).await.expect("starts");
    let change = |model: Option<&str>, effort: Option<&str>| SessionSettings {
        model: model.map(String::from),
        effort: effort.map(String::from),
        ..SessionSettings::default()
    };
    chat.driver
        .apply_settings(&change(Some("grok-other"), None))
        .await
        .unwrap();
    chat.driver
        .apply_settings(&change(None, Some("xhigh")))
        .await
        .unwrap();
    chat.driver
        .apply_settings(&change(Some("grok-third"), None))
        .await
        .unwrap();
    let set: Vec<String> = chat
        .params("session/set_config_option")
        .iter()
        .map(|params| params["value"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        set,
        ["low", "grok-other", "low", "xhigh", "grok-third", "xhigh"]
    );
}

#[tokio::test]
async fn pictures_reach_grok_and_other_files_do_not() {
    let ws = workspace(Some("plain"));
    let opts = options(&ws);
    let mut chat = start(ws, opts).await.expect("starts");
    let with = |mime: &str| Prompt {
        text: "look".into(),
        images: vec![Image {
            mime: mime.into(),
            data: "iVBORw0KGgo=".into(),
            path: None,
        }],
    };
    let refused = chat.driver.send_prompt(&with("application/pdf")).await;
    assert!(refused.is_err());
    chat.driver.send_prompt(&with("image/png")).await.unwrap();
    chat.turn().await;
    let sent = std::fs::read_to_string(chat.ws.path().join("fixture-grok-input")).unwrap();
    let sent: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(
        sent[1],
        json!({"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="})
    );
}
