//! Antigravity's driver against the fixture's `agy acp`, and its fallback to
//! print mode when that does not start.

mod common;

use std::path::{Path, PathBuf};

use common::{fixture_agent, workspace};
use openremote_agy::Driver;
use openremote_core::TurnOutcome;
use openremote_harness::events::ApprovalRequest;
use openremote_harness::{
    DriverError, DriverEvent, McpServer, Prompt, Resolution, SessionSettings, SpawnOptions,
    ToolHook,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc::Receiver;

struct Chat {
    driver: Driver,
    events: Receiver<DriverEvent>,
    ws: TempDir,
    state: TempDir,
}

async fn start_with(
    program: PathBuf,
    scenario: &str,
    change: impl FnOnce(&mut SpawnOptions),
) -> Result<Chat, DriverError> {
    let ws = workspace(Some(scenario));
    let state = tempfile::tempdir().unwrap();
    let mut opts = SpawnOptions {
        cwd: ws.path().to_path_buf(),
        permission_mode: Some("manual".into()),
        state_dir: Some(state.path().to_path_buf()),
        extra_env: vec![("RMA_CHAT_ID".into(), "chat-1".into())],
        ..SpawnOptions::default()
    };
    change(&mut opts);
    let agy = Resolution::Executable(program);
    let (driver, events) = Driver::spawn_acp(&agy, opts).await?;
    Ok(Chat {
        driver,
        events,
        ws,
        state,
    })
}

async fn start(scenario: &str, change: impl FnOnce(&mut SpawnOptions)) -> Chat {
    start_with(fixture_agent(), scenario, change)
        .await
        .expect("starts")
}

fn mode(word: &str) -> impl FnOnce(&mut SpawnOptions) + use<'_> {
    move |opts| opts.permission_mode = Some(word.into())
}

impl Chat {
    async fn next(&mut self) -> DriverEvent {
        tokio::time::timeout(std::time::Duration::from_secs(20), self.events.recv())
            .await
            .expect("an event in time")
            .expect("an open channel")
    }

    async fn send(&mut self, text: &str) {
        self.driver.send_prompt(&Prompt::text(text)).await.unwrap();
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

    /// How the fixture was started: its arguments, and what opened the chat.
    fn opened(&self) -> Value {
        let record = std::fs::read_to_string(self.ws.path().join("fixture-agy-acp"))
            .expect("the fixture's record");
        serde_json::from_str(record.lines().last().expect("a start")).expect("a JSON line")
    }

    fn hooks_file(&self) -> PathBuf {
        self.state.path().join("chats/chat-1/.agents/hooks.json")
    }

    fn hooks(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.hooks_file()).expect("hooks")).unwrap()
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

fn asks(events: &[DriverEvent]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, DriverEvent::ApprovalRequested { .. }))
}

fn write(path: &Path) -> String {
    let args = json!({"Path": path, "Content": "new"});
    format!("write_file {args}")
}

#[tokio::test]
async fn manual_asks_before_an_edit_and_cleans_up_after_itself() {
    let mut chat = start("acp-tools", |opts| {
        opts.tool_hook = Some(ToolHook {
            command: "no-such-program-here".into(),
            args: Vec::new(),
        });
    })
    .await;
    assert!(chat.driver.is_acp() && chat.driver.rides_mcp() && chat.driver.runs_tool_hook());
    let folders = &chat.opened()["params"]["additionalDirectories"];
    let folder = Path::new(folders[0].as_str().expect("a hook folder"));
    assert!(folder.ends_with("chats/chat-1"));
    assert_eq!(chat.hooks()["rma"]["PostToolUse"][0]["matcher"], "*");

    let file = chat.ws.path().join("b.txt");
    chat.send(&write(&file)).await;
    let ask = chat.asked().await;
    assert_eq!(ask.spec.tool_name.as_deref(), Some("write_file"));
    chat.answer(&ask, "deny").await;
    let events = chat.turn().await;
    assert!(matches!(results(&events)[..], [("write_file", _, true)]));
    assert!(!file.exists());

    chat.send(&write(&file)).await;
    let ask = chat.asked().await;
    chat.answer(&ask, "allow").await;
    assert_eq!(
        results(&chat.turn().await),
        [("write_file", "Created file.", false)]
    );
    assert!(file.exists());

    chat.driver.shutdown().await.unwrap();
    assert!(!chat.hooks_file().exists());
}

#[tokio::test]
async fn accept_edits_neither_asks_nor_adds_a_folder() {
    let mut chat = start("acp-tools", mode("accept_edits")).await;
    assert!(!chat.driver.runs_tool_hook());
    let params = &chat.opened()["params"];
    assert!(params.get("additionalDirectories").is_none(), "{params}");
    let file = chat.ws.path().join("b.txt");
    chat.send(&write(&file)).await;
    assert!(!asks(&chat.turn().await));
    assert!(file.exists());
}

#[tokio::test]
async fn without_auto_the_chat_really_is_in_manual() {
    let mut chat = start("acp-no-auto", mode("auto")).await;
    assert!(matches!(
        chat.next().await,
        DriverEvent::Initialized { permission_mode: Some(mode), .. } if mode == "manual"
    ));
    assert!(matches!(chat.next().await, DriverEvent::Note { .. }));
    assert!(chat.hooks().get("rma-ask").is_some());

    // With Auto on offer nothing asks.
    let chat = start("plain", mode("auto")).await;
    assert_eq!(chat.hooks(), json!({}));
}

#[tokio::test]
async fn manual_that_cannot_ask_says_so() {
    let mut chat = start("plain", |opts| opts.state_dir = None).await;
    assert!(chat.driver.is_acp());
    assert!(matches!(
        chat.next().await,
        DriverEvent::Note { text } if text.contains("without asking")
    ));
    assert!(matches!(chat.next().await, DriverEvent::Initialized { .. }));
}

#[tokio::test]
async fn plugin_tools_reach_the_agent_and_allowed_ones_do_not_ask() {
    let mut chat = start("acp-tools", |opts| {
        opts.mcp_servers = vec![McpServer {
            id: "openremote".into(),
            command: "rma".into(),
            args: vec!["mcp".into()],
        }];
        opts.allowed_tools = vec!["mcp__openremote__recall".into()];
    })
    .await;
    let servers = &chat.opened()["params"]["mcpServers"];
    assert_eq!(servers[0]["name"], "openremote");

    let call = |tool: &str| {
        let args = json!({"ServerName": "openremote", "ToolName": tool, "Arguments": {"q": "x"}});
        format!("call_mcp_tool {args}")
    };
    chat.send(&call("recall")).await;
    let events = chat.turn().await;
    assert!(!asks(&events));
    let result = r#"MCPRESULT {"q":"x"}"#;
    assert_eq!(
        results(&events),
        [("mcp__openremote__recall", result, false)]
    );

    chat.send(&call("forget")).await;
    let ask = chat.asked().await;
    assert_eq!(
        ask.spec.tool_name.as_deref(),
        Some("mcp__openremote__forget")
    );
    chat.answer(&ask, "allow").await;
    chat.turn().await;

    chat.driver
        .set_allowed_tools(vec!["mcp__openremote__forget".into()]);
    chat.send(&call("forget")).await;
    assert!(!asks(&chat.turn().await));
}

#[tokio::test]
async fn a_question_is_answered_in_the_apps_own_values() {
    let mut chat = start("acp-tools", mode("bypass_permissions")).await;
    chat.send(r#"ask_question {"question":"Which?"}"#).await;
    let ask = chat.asked().await;
    assert_eq!(ask.request["input"]["questions"][0]["question"], "Which?");
    chat.answer(&ask, "B").await;
    let events = chat.turn().await;
    let answer: Value = serde_json::from_str(results(&events)[0].1).unwrap();
    assert_eq!(answer, json!({"action": "accept", "content": {"q1": "2"}}));
}

#[tokio::test]
async fn a_chat_is_resumed_with_bypass_on_the_command_line() {
    let mut chat = start("plain", |opts| {
        opts.permission_mode = Some("bypass_permissions".into());
        opts.resume = Some("from-print-mode".into());
        opts.model = Some("gemini-3.8-flash-high".into());
    })
    .await;
    let opened = chat.opened();
    assert_eq!(
        opened["args"],
        json!(["acp", "--dangerously-skip-permissions"])
    );
    assert_eq!(opened["method"], "session/load");
    assert_eq!(opened["params"]["sessionId"], "from-print-mode");
    assert!(matches!(
        chat.next().await,
        DriverEvent::Initialized { session_ref, model: Some(model), .. }
            if session_ref == "from-print-mode" && model == "gemini-3.8-flash-high"
    ));

    let change = SessionSettings {
        model: Some("claude-sonnet-4-6".into()),
        ..SessionSettings::default()
    };
    chat.driver.apply_settings(&change).await.unwrap();
    chat.send("go").await;
    let events = chat.turn().await;
    assert_eq!(said(&events), "done: go", "the old replies stay out");
}

#[tokio::test]
async fn a_running_turn_can_be_stopped() {
    let mut chat = start("hold", |_| {}).await;
    chat.send("go").await;
    assert!(
        chat.driver
            .send_prompt(&Prompt::text("more"))
            .await
            .is_err()
    );
    chat.driver.interrupt().await.unwrap();
    assert!(matches!(
        chat.turn().await.last(),
        Some(DriverEvent::TurnCompleted {
            coarse: TurnOutcome::Interrupted,
            ..
        })
    ));
}

/// The chat is in print mode, says why, and works.
async fn assert_fell_back(mut chat: Chat, why: &str) {
    assert!(!chat.driver.is_acp() && !chat.driver.rides_mcp() && !chat.driver.runs_tool_hook());
    let DriverEvent::Note { text } = chat.next().await else {
        panic!("no note");
    };
    assert_eq!(
        text,
        format!("Antigravity started without RMA's tools: {why}.")
    );
    assert!(!chat.hooks_file().exists());
    chat.send("go").await;
    assert_eq!(said(&chat.turn().await), "done: go");
}

#[tokio::test]
async fn print_mode_takes_over_when_acp_does_not_start() {
    let chat = start("acp-crash", |_| {}).await;
    assert_fell_back(chat, "it stopped while it was starting").await;
    let chat = start("acp-signed-out", |_| {}).await;
    assert_fell_back(chat, "it is not signed in on this computer").await;
    let chat = start("acp-lost-chat", |opts| opts.resume = Some("old".into())).await;
    assert_fell_back(chat, "it did not find this chat").await;
}

#[tokio::test]
async fn an_acp_server_that_hangs_is_waited_for_once() {
    // Its own copy: the driver remembers the program for good.
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join(fixture_agent().file_name().unwrap());
    std::fs::copy(fixture_agent(), &program).unwrap();
    let hang = || start_with(program.clone(), "acp-hang", |_| {});
    let chat = hang().await.expect("starts");
    assert_fell_back(chat, "it did not answer in time").await;
    let again = tokio::time::timeout(std::time::Duration::from_secs(20), hang());
    let chat = again.await.expect("no second wait").expect("starts");
    assert_fell_back(chat, "it did not answer in time earlier").await;
}

#[tokio::test]
async fn a_model_antigravity_does_not_have_is_an_error() {
    let started = start_with(fixture_agent(), "plain", |opts| {
        opts.model = Some("no-such-model".into());
    })
    .await;
    let error = started.err().expect("refused").to_string();
    assert!(error.contains("no-such-model"), "{error}");
}

#[tokio::test]
async fn print_mode_shows_its_tool_calls() {
    let ws = workspace(Some("mcp-tool"));
    let opts = SpawnOptions {
        cwd: ws.path().to_path_buf(),
        ..SpawnOptions::default()
    };
    let agy = Resolution::Executable(fixture_agent());
    let (driver, events) = Driver::spawn(&agy, opts).unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut chat = Chat {
        driver,
        events,
        ws,
        state,
    };
    chat.send("go").await;
    let events = chat.turn().await;
    assert_eq!(
        results(&events),
        [("read_file", "1 lines, 12 bytes", false)]
    );
    let started = events
        .iter()
        .position(|event| matches!(event, DriverEvent::ToolStarted { .. }));
    let ended = events
        .iter()
        .position(|event| matches!(event, DriverEvent::ToolResult { .. }));
    assert!(started.expect("a card") < ended.expect("a result"));
}
