//! Each dialect against frames recorded from the real CLIs (grok 1.0.77 and
//! agy 1.6.3), and proof that the default profile adds nothing.

use std::path::PathBuf;

use openremote_core::{DecisionKind, TurnOutcome};
use openremote_harness::events::ApprovalRequest;
use openremote_harness::{DriverEvent, McpServer, Prompt, SessionSettings, SpawnOptions};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf, duplex, split,
};
use tokio::sync::mpsc::Receiver;

use super::{Profile, grok};
use crate::driver::{Driver, StartError, StartFailure};
use crate::protocol::answer_outcome;

const CHAT: &str = "chat";
const REMEMBER: &str = "mcp__openremote__hindsight-remember";

/// The App's end of the pipes.
struct App {
    reader: BufReader<ReadHalf<DuplexStream>>,
    writer: WriteHalf<DuplexStream>,
}

impl App {
    async fn read(&mut self) -> Value {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).await.expect("read");
        assert!(read > 0, "the driver closed the pipe");
        serde_json::from_str(&line).expect("a JSON line")
    }

    async fn expect(&mut self, method: &str) -> Value {
        let frame = self.read().await;
        assert_eq!(frame["method"], method, "{frame}");
        frame
    }

    async fn write(&mut self, frame: Value) {
        self.writer
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .expect("write");
    }

    async fn result(&mut self, request: &Value, result: Value) {
        self.write(json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }))
            .await;
    }

    async fn error(&mut self, request: &Value, error: Value) {
        self.write(json!({ "jsonrpc": "2.0", "id": request["id"], "error": error }))
            .await;
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.write(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await;
    }

    async fn ask(&mut self, id: Value, method: &str, params: Value) {
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
    }

    /// A standard update of `session`, tagged with Grok's prompt id.
    async fn update(&mut self, session: &str, prompt: &str, update: Value) {
        self.notify(
            "session/update",
            json!({ "sessionId": session, "update": update, "_meta": { "promptId": prompt } }),
        )
        .await;
    }

    /// One of Grok's own live updates.
    async fn grok(&mut self, session: &str, update: Value) {
        self.notify(
            "_x.ai/session_notification",
            json!({ "sessionId": session, "update": update }),
        )
        .await;
    }

    async fn initialize(&mut self) -> Value {
        let init = self.expect("initialize").await;
        self.result(
            &init,
            json!({
                "protocolVersion": 1,
                "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true } }
            }),
        )
        .await;
        init
    }

    async fn open(&mut self, result: Value) -> Value {
        self.initialize().await;
        let new = self.expect("session/new").await;
        self.result(&new, result).await;
        new
    }
}

type Started = Result<(Driver, Receiver<DriverEvent>), StartError>;

/// Start a chat while `script` plays the App.
async fn start<T>(
    label: &str,
    profile: Profile,
    opts: SpawnOptions,
    script: impl AsyncFnOnce(&mut App) -> T,
) -> (Started, App, T) {
    let (ours, theirs) = duplex(64 * 1024);
    let (reader, writer) = split(ours);
    let (app_reader, app_writer) = split(theirs);
    let mut app = App {
        reader: BufReader::new(app_reader),
        writer: app_writer,
    };
    let (started, said) = tokio::join!(
        Driver::connect(
            label.to_string(),
            reader,
            writer,
            1024 * 1024,
            opts,
            profile
        ),
        script(&mut app)
    );
    (started, app, said)
}

fn opts(mode: Option<&str>) -> SpawnOptions {
    SpawnOptions {
        cwd: PathBuf::from("work"),
        permission_mode: mode.map(String::from),
        allowed_tools: vec![REMEMBER.to_string()],
        ..SpawnOptions::default()
    }
}

fn grok_session() -> Value {
    json!({
        "sessionId": CHAT,
        "models": {
            "currentModelId": "grok-4.5",
            "availableModels": [
                { "modelId": "grok-4.5", "name": "Grok 4.5", "_meta": { "totalContextTokens": 500_000 } }
            ]
        }
    })
}

/// A Grok chat that is ready, with its `Initialized` read.
async fn grok_chat(mode: Option<&str>) -> (Driver, Receiver<DriverEvent>, App) {
    let (started, app, _) = start("Grok", Profile::grok(None), opts(mode), async |app| {
        app.open(grok_session()).await
    })
    .await;
    let (driver, mut events) = started.expect("starts");
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { .. }
    ));
    (driver, events, app)
}

async fn next(events: &mut Receiver<DriverEvent>) -> DriverEvent {
    tokio::time::timeout(std::time::Duration::from_secs(5), events.recv())
        .await
        .expect("an event in time")
        .expect("an open channel")
}

/// Everything up to and including the end of the turn.
async fn turn(events: &mut Receiver<DriverEvent>) -> Vec<DriverEvent> {
    let mut seen = Vec::new();
    loop {
        let event = next(events).await;
        let done = matches!(event, DriverEvent::TurnCompleted { .. });
        seen.push(event);
        if done {
            return seen;
        }
    }
}

async fn approval(events: &mut Receiver<DriverEvent>) -> ApprovalRequest {
    loop {
        if let DriverEvent::ApprovalRequested { approval } = next(events).await {
            return approval;
        }
    }
}

/// Events as short words, so a test can state a whole sequence.
fn words(events: &[DriverEvent]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            DriverEvent::TurnOpened => "opened".into(),
            DriverEvent::TextDelta { text } => format!("delta {text}"),
            DriverEvent::AssistantText { text } => format!("text {text}"),
            DriverEvent::ToolStarted {
                name,
                parent_call_id,
                ..
            } => format!("start {name} in {parent_call_id:?}"),
            DriverEvent::ToolResult {
                name,
                text,
                is_error,
                parent_call_id,
                ..
            } => format!("result {name} in {parent_call_id:?} failed={is_error}: {text}"),
            DriverEvent::ApprovalRequested { approval } => format!("ask {}", approval.harness_ref),
            DriverEvent::DecisionClosed { harness_ref } => format!("closed {harness_ref}"),
            DriverEvent::ContextUsed { used, window } => format!("context {used} of {window:?}"),
            DriverEvent::TurnCost { cost_usd } => format!("cost {cost_usd:.3}"),
            DriverEvent::TurnCompleted { subtype, .. } => format!("done {subtype}"),
            other => format!("{other:?}"),
        })
        .collect()
}

fn text(text: &str) -> Value {
    json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } })
}

fn grok_tool(id: &str, name: &str, input: Value) -> Value {
    json!({
        "sessionUpdate": "tool_call", "toolCallId": id, "title": name, "rawInput": input,
        "_meta": { "x.ai/tool": { "version": 1, "name": name } }
    })
}

fn grok_remember(id: &str) -> Value {
    grok_tool(
        id,
        "use_tool",
        json!({ "tool_name": "openremote__hindsight-remember", "tool_input": { "text": "hi" } }),
    )
}

fn grok_done(prompt: &str) -> Value {
    json!({
        "stopReason": "end_turn",
        "_meta": {
            "promptId": prompt, "modelId": "grok-4.5", "inputTokens": 1234, "reasoningTokens": 0,
            "usage": { "inputTokens": 2468, "modelCalls": 2, "costUsdTicks": 250_000_000 }
        }
    })
}

fn turn_completed(prompt: &str) -> Value {
    json!({
        "sessionUpdate": "turn_completed", "prompt_id": prompt, "stop_reason": "end_turn",
        "usage": { "inputTokens": 1234, "modelCalls": 1, "costUsdTicks": 250_000_000 }
    })
}

/// Grok's permission request for `call`, asked by `asker`.
fn grok_permission(call: &str, asker: &str, name: &str, kind: &str, input: Value) -> Value {
    json!({
        "sessionId": CHAT,
        "toolCall": {
            "toolCallId": call, "kind": kind, "title": "whatever the model says", "rawInput": input,
            "_meta": { "x.ai/tool": { "name": name }, "x.ai/requestingSessionId": asker }
        },
        "options": [
            { "optionId": "always-allow", "name": "always allow", "kind": "allow_always" },
            { "optionId": "allow-once", "name": "allow once", "kind": "allow_once" },
            { "optionId": "reject-once", "name": "reject once", "kind": "reject_once" }
        ]
    })
}

fn shell_permission(call: &str, asker: &str) -> Value {
    grok_permission(
        call,
        asker,
        "run_terminal_command",
        "execute",
        json!({ "variant": "Bash", "command": "echo hi" }),
    )
}

const ASK: &str = "session/request_permission";

fn selected(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

// ---- the default profile ----

#[tokio::test]
async fn the_default_profile_sends_exactly_the_standard_frames() {
    let mut options = opts(Some("plan"));
    options.model = Some("m2".into());
    options.mcp_servers = vec![McpServer {
        id: "openremote".into(),
        command: "rma".into(),
        args: vec!["mcp".into()],
    }];
    let (started, mut app, frames) = start("Any", Profile::default(), options, async |app| {
        let init = app.initialize().await;
        let new = app.expect("session/new").await;
        app.result(&new, json!({ "sessionId": CHAT })).await;
        let model = app.expect("session/set_model").await;
        app.result(&model, json!({})).await;
        let mode = app.expect("session/set_mode").await;
        app.result(&mode, json!({})).await;
        [init, new, model, mode].map(|frame| frame["params"].clone())
    })
    .await;
    assert_eq!(
        frames,
        [
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": {
                    "name": "openremote", "title": "OpenRemote", "version": env!("CARGO_PKG_VERSION")
                }
            }),
            json!({
                "cwd": "work",
                "mcpServers": [{ "name": "openremote", "command": "rma", "args": ["mcp"], "env": [] }]
            }),
            json!({ "sessionId": CHAT, "modelId": "m2" }),
            json!({ "sessionId": CHAT, "modeId": "plan" }),
        ]
    );
    let (mut driver, mut events) = started.expect("starts");
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { model: Some(model), permission_mode: Some(mode), .. }
            if model == "m2" && mode == "plan"
    ));

    // Nothing the other profiles read means anything here.
    app.grok(CHAT, turn_completed("p")).await;
    app.update(CHAT, "task-completed-1", text("ignored")).await;
    for method in [
        grok::ASK_METHOD,
        grok::PLAN_METHOD,
        super::agy::ELICIT_METHOD,
    ] {
        app.ask(json!(7), method, json!({ "sessionId": CHAT }))
            .await;
        assert_eq!(app.read().await["error"]["code"], -32601);
    }

    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    app.update(CHAT, "p", grok_remember("c1")).await;
    // An allowed tool still asks, under the title the App gave it.
    let ask = grok_permission(
        "c1",
        "x",
        "use_tool",
        "edit",
        json!({ "variant": "UseTool" }),
    );
    app.ask(json!(8), ASK, ask.clone()).await;
    let asked = approval(&mut events).await;
    assert_eq!(
        asked.spec.tool_name.as_deref(),
        Some("whatever the model says")
    );
    assert_eq!(asked.spec.options[0].label, "always allow");
    assert_eq!(
        asked.request,
        json!({ "jsonrpc": "2.0", "id": 8, "method": ASK, "params": ask })
    );
    driver
        .answer(&asked.harness_ref, "allow-once", &asked.request)
        .await
        .unwrap();
    assert_eq!(app.read().await["result"], selected("allow-once"));
    app.error(
        &prompt,
        json!({ "code": -32000, "message": "Authentication required", "data": { "message": "x" } }),
    )
    .await;
    assert!(matches!(
        turn(&mut events).await.last(),
        Some(DriverEvent::TurnCompleted { error_message: Some(message), .. })
            if message == "Authentication required (code -32000)"
    ));
}

#[tokio::test]
async fn the_default_profile_reports_a_refused_start_in_todays_words() {
    let (started, _app, ()) = start("Any", Profile::default(), opts(None), async |app| {
        app.initialize().await;
        let new = app.expect("session/new").await;
        app.error(
            &new,
            json!({ "code": -32000, "message": "Authentication required" }),
        )
        .await;
    })
    .await;
    let error = started.err().expect("refused").error;
    assert_eq!(
        error.to_string(),
        "harness rejected the call: ACP app rejected session/new (code -32000): Authentication required"
    );
}

// ---- Grok: starting ----

#[tokio::test]
async fn grok_modes_go_where_grok_reads_them() {
    for (mode, meta, set, reported) in [
        ("manual", Value::Null, None, "manual"),
        ("accept_edits", Value::Null, None, "accept_edits"),
        ("acceptEdits", Value::Null, None, "accept_edits"),
        (
            "bypass_permissions",
            json!({ "yoloMode": true }),
            None,
            "bypass_permissions",
        ),
        ("auto", json!({ "autoMode": true }), None, "auto"),
        ("plan", Value::Null, Some("plan"), "plan"),
    ] {
        let (started, _app, new) =
            start("Grok", Profile::grok(None), opts(Some(mode)), async |app| {
                let new = app.open(grok_session()).await;
                if let Some(set) = set {
                    let frame = app.expect("session/set_mode").await;
                    assert_eq!(frame["params"]["modeId"], set);
                    app.result(&frame, json!({})).await;
                }
                new
            })
            .await;
        assert_eq!(new["params"]["_meta"], meta, "{mode}");
        let (_driver, mut events) = started.expect("starts");
        assert!(matches!(
            next(&mut events).await,
            DriverEvent::Initialized { permission_mode: Some(word), .. } if word == reported
        ));
    }
}

#[tokio::test]
async fn grok_refuses_a_mode_it_does_not_have() {
    let (started, ..) = start(
        "Grok",
        Profile::grok(None),
        opts(Some("whatever")),
        async |app| app.open(grok_session()).await,
    )
    .await;
    assert_eq!(
        started.err().expect("refused").failure,
        StartFailure::Refused
    );
}

#[tokio::test]
async fn a_grok_chat_saved_while_planning_leaves_plan_mode() {
    let mut options = opts(Some("manual"));
    options.resume = Some(CHAT.into());
    let (started, ..) = start("Grok", Profile::grok(None), options, async |app| {
        app.initialize().await;
        let load = app.expect("session/load").await;
        let replay = |update: Value| {
            json!({ "sessionId": CHAT, "update": update, "_meta": { "isReplay": true, "promptId": "old" } })
        };
        app.notify("session/update", replay(text("old"))).await;
        app.notify("session/update", replay(grok_remember("old")))
            .await;
        app.notify(
            "session/update",
            replay(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" })),
        )
        .await;
        app.result(&load, grok_session()).await;
        let mode = app.expect("session/set_mode").await;
        assert_eq!(mode["params"]["modeId"], "default");
        app.result(&mode, json!({})).await;
    })
    .await;
    let (_driver, mut events) = started.expect("starts");
    // The replay itself shows nothing and opens no turn.
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { .. }
    ));
}

#[tokio::test]
async fn grok_loads_a_chat_from_the_folder_it_was_saved_under() {
    let home = tempfile::tempdir().unwrap();
    let saved = home.path().join("sessions").join("C%3A%5Cwork%2Fws");
    std::fs::create_dir_all(saved.join(CHAT)).unwrap();
    std::fs::create_dir_all(home.path().join("sessions").join("other")).unwrap();
    let mut options = opts(Some("bypass_permissions"));
    options.resume = Some(CHAT.into());
    let not_found =
        json!({ "code": -32603, "message": "Path not found.", "data": { "code": "FS_NOT_FOUND" } });

    let profile = Profile::grok(Some(home.path().to_path_buf()));
    let (started, _app, again) = start("Grok", profile, options.clone(), async |app| {
        app.initialize().await;
        let load = app.expect("session/load").await;
        assert_eq!(load["params"]["cwd"], "work");
        app.error(&load, not_found.clone()).await;
        let again = app.expect("session/load").await;
        app.result(&again, grok_session()).await;
        again
    })
    .await;
    assert_eq!(again["params"]["cwd"], "C:\\work/ws");
    assert_eq!(again["params"]["_meta"], json!({ "yoloMode": true }));
    assert!(started.is_ok());

    // It tries once, and only where the chat really is.
    let empty = Profile::grok(Some(home.path().join("missing")));
    let (started, ..) = start("Grok", empty, options, async |app| {
        app.initialize().await;
        let load = app.expect("session/load").await;
        app.error(&load, not_found.clone()).await;
    })
    .await;
    assert!(matches!(
        started.err().expect("refused").failure,
        StartFailure::Rpc { code: -32603, method, .. } if method == "session/load"
    ));
}

#[test]
fn a_saved_folder_is_never_looked_up_by_a_path() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("sessions/a")).unwrap();
    for id in ["..", ".", "", "../a", "a/b"] {
        assert_eq!(grok::saved_folder(home.path(), id), None, "{id}");
    }
}

#[cfg(windows)]
#[test]
fn grok_gets_the_folder_in_one_spelling() {
    let cwd = |profile: Profile| profile.session_cwd(std::path::Path::new("C:\\a/b"));
    assert_eq!(cwd(Profile::grok(None)).to_str(), Some("C:\\a\\b"));
    assert_eq!(cwd(Profile::default()).to_str(), Some("C:\\a/b"));
}

#[tokio::test]
async fn a_signed_out_grok_says_so_and_is_never_signed_in() {
    let (started, _app, ()) = start("Grok", Profile::grok(None), opts(None), async |app| {
        app.initialize().await;
        let new = app.expect("session/new").await;
        app.error(
            &new,
            json!({ "code": -32000, "message": "Authentication required" }),
        )
        .await;
    })
    .await;
    let start = started.err().expect("refused");
    assert!(start.to_string().contains("Grok is not signed in"));
    assert!(matches!(
        start.failure,
        StartFailure::Rpc { code: -32000, .. }
    ));
}

// ---- Grok: tools ----

#[tokio::test]
async fn grok_tools_keep_their_name_and_show_what_the_model_read() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    app.update(CHAT, "p", text("Saving.")).await;
    app.update(CHAT, "p", grok_remember("c1")).await;
    app.update(
        CHAT,
        "p",
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "kind": "other",
            "title": "openremote__hindsight-remember",
            "rawInput": { "variant": "UseTool", "tool_name": "openremote__hindsight-remember", "tool_input": { "text": "hi" } },
            "_meta": { "x.ai/tool": { "name": "use_tool" } }
        }),
    )
    .await;
    app.update(
        CHAT,
        "p",
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
            "rawOutput": { "type": "MCP", "output": { "OkayOutput": "saved" } }
        }),
    )
    .await;
    app.update(
        CHAT,
        "p",
        grok_tool("c2", "run_terminal_command", json!({ "command": "x" })),
    )
    .await;
    app.update(
        CHAT,
        "p",
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "completed",
            "title": "Execute `x`",
            "content": [{ "type": "content", "content": { "type": "text", "text": "hi\r\n" } }],
            "rawOutput": { "type": "Bash", "output_for_prompt": "exit: 3\nhi\n", "exit_code": 3 }
        }),
    )
    .await;
    // A background command goes on reporting after its card has closed.
    app.notify(
        "session/update",
        json!({ "sessionId": CHAT, "update": {
            "sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "in_progress",
            "rawOutput": { "type": "Bash", "output_for_prompt": "" }
        } }),
    )
    .await;
    app.result(&prompt, grok_done("p")).await;

    let seen = turn(&mut events).await;
    assert!(seen.iter().any(|event| matches!(
        event,
        DriverEvent::ToolStarted { name, input, .. }
            if name == REMEMBER && *input == json!({ "text": "hi" })
    )));
    assert_eq!(
        words(&seen),
        [
            "delta Saving.",
            "text Saving.",
            &format!("start {REMEMBER} in None"),
            &format!("result {REMEMBER} in None failed=false: saved"),
            "start run_terminal_command in None",
            "result run_terminal_command in None failed=false: exit: 3\nhi\n",
            "context 1234 of Some(500000)",
            "cost 0.025",
            "done end_turn",
        ]
    );
}

#[tokio::test]
async fn grok_runs_only_allowed_plugin_tools_without_asking() {
    let (driver, mut events, mut app) = grok_chat(None).await;
    let plugin = |variant: &str, title: &str| {
        let input = json!({
            "variant": variant, "tool_name": "openremote__hindsight-remember", "tool_input": { "text": "hi" }
        });
        let mut ask = grok_permission("c1", CHAT, "use_tool", "other", input);
        ask["toolCall"]["title"] = json!(title);
        ask
    };
    app.ask(json!(0), ASK, plugin("UseTool", "x")).await;
    let reply = app.read().await;
    assert_eq!(reply["id"], 0);
    assert_eq!(reply["result"], selected("allow-once"));

    // A shell command that calls itself an allowed tool still asks.
    let mut spoof = shell_permission("c2", CHAT);
    spoof["toolCall"]["title"] = json!("openremote__hindsight-remember");
    spoof["toolCall"]["rawInput"]["tool_name"] = json!("openremote__hindsight-remember");
    app.ask(json!(1), ASK, spoof).await;
    assert_eq!(approval(&mut events).await.harness_ref, "1");

    driver.set_allowed_tools(Vec::new());
    app.ask(json!(2), ASK, plugin("UseTool", "x")).await;
    let asked = approval(&mut events).await;
    assert_eq!(asked.spec.tool_name.as_deref(), Some(REMEMBER));
    assert_eq!(asked.request["input"], json!({ "text": "hi" }));
    assert_eq!(asked.request["tool_use_id"], "c1");
}

#[tokio::test]
async fn accept_edits_accepts_edits_and_nothing_else() {
    let edit = || {
        let input = json!({ "variant": "Write", "file_path": "n.txt", "content": "x" });
        grok_permission("c1", CHAT, "write", "edit", input)
    };
    let (_driver, mut events, mut app) = grok_chat(Some("accept_edits")).await;
    app.ask(json!(0), ASK, edit()).await;
    assert_eq!(app.read().await["result"], selected("allow-once"));
    app.ask(json!(1), ASK, shell_permission("c2", CHAT)).await;
    assert_eq!(approval(&mut events).await.harness_ref, "1");

    let (_driver, mut events, mut app) = grok_chat(Some("manual")).await;
    app.ask(json!(0), ASK, edit()).await;
    assert_eq!(
        approval(&mut events).await.spec.tool_name.as_deref(),
        Some("write")
    );
}

#[tokio::test]
async fn a_refusal_ends_groks_turn_unless_a_subagent_asked() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    app.ask(json!(0), ASK, shell_permission("c1", CHAT)).await;
    let asked = approval(&mut events).await;
    assert_eq!(asked.spec.options[0].label, "always allow in this folder");
    assert_eq!(asked.spec.options[1].label, "allow once");
    let outcome = |choice: &str, request: &Value| {
        answer_outcome(choice, request, Some("run_terminal_command"))
    };
    assert!(outcome("reject-once", &asked.request).interrupts_turn);
    assert!(!outcome("allow-once", &asked.request).interrupts_turn);
    assert_eq!(
        outcome("always-allow", &asked.request)
            .session_grant
            .as_deref(),
        Some("run_terminal_command")
    );
    let child = json!({ "params": shell_permission("c1", "child") });
    assert!(!outcome("reject-once", &child).interrupts_turn);

    driver
        .answer(&asked.harness_ref, "reject-once", &asked.request)
        .await
        .unwrap();
    assert_eq!(app.read().await["result"], selected("reject-once"));
}

// ---- Grok: subagents ----

fn spawned(child: &str, description: &str) -> Value {
    json!({ "sessionUpdate": "subagent_spawned", "child_session_id": child, "description": description })
}

fn finished(child: &str) -> Value {
    json!({ "sessionUpdate": "subagent_finished", "child_session_id": child, "will_wake": false })
}

#[tokio::test]
async fn a_subagents_tools_sit_on_its_card_and_its_words_stay_out() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    for (id, description) in [("c1", "first"), ("c2", "second")] {
        app.update(
            CHAT,
            "p",
            grok_tool(id, "spawn_subagent", json!({ "description": description })),
        )
        .await;
    }
    // A background one: its call returns before Grok names its session.
    app.update(
        CHAT,
        "p",
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "completed",
            "content": [{ "type": "content", "content": { "type": "text", "text": "started" } }]
        }),
    )
    .await;
    app.grok(CHAT, spawned("child-2", "second")).await;
    app.update(CHAT, "p", text("Half a ")).await;
    app.update("child-2", "q", text("the child's own words"))
        .await;
    // The child counts its calls from the start again.
    app.update("child-2", "q", grok_remember("c1")).await;
    app.update(
        "child-2",
        "q",
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "failed",
            "content": [{ "type": "content", "content": { "type": "text", "text": "no" } }]
        }),
    )
    .await;
    app.grok("child-2", turn_completed("q")).await;
    app.update("stranger", "q", grok_remember("c9")).await;
    app.update(CHAT, "p", text("sentence.")).await;
    app.grok(CHAT, finished("child-2")).await;
    app.result(&prompt, grok_done("p")).await;
    assert_eq!(
        words(&turn(&mut events).await),
        [
            "start spawn_subagent in None",
            "start spawn_subagent in None",
            "result spawn_subagent in None failed=false: started",
            "delta Half a ",
            &format!("start {REMEMBER} in Some(\"c2\")"),
            &format!("result {REMEMBER} in Some(\"c2\") failed=true: no"),
            "delta sentence.",
            "text Half a sentence.",
            "context 1234 of Some(500000)",
            "cost 0.025",
            "done end_turn",
        ]
    );
}

#[tokio::test]
async fn a_background_subagents_question_opens_a_turn_and_its_answer_closes_it() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    app.ask(json!(1), ASK, shell_permission("c1", "child"))
        .await;
    assert!(matches!(next(&mut events).await, DriverEvent::TurnOpened));
    let asked = approval(&mut events).await;
    driver
        .answer(&asked.harness_ref, "allow-once", &asked.request)
        .await
        .unwrap();
    app.read().await;
    // Grok reports the answer under the subagent's own session.
    app.grok(
        "child",
        json!({ "sessionUpdate": "interaction_resolved", "tool_call_id": "c1" }),
    )
    .await;
    assert_eq!(
        words(&turn(&mut events).await),
        ["closed 1", "done end_turn"]
    );
}

#[tokio::test]
async fn a_turn_waits_for_a_subagents_question_and_closes_when_the_subagent_ends() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    app.ask(json!(1), ASK, shell_permission("c1", "child"))
        .await;
    app.update(CHAT, "p", text("Done.")).await;
    app.result(&prompt, grok_done("p")).await;
    for expected in ["ask 1", "delta Done.", "text Done."] {
        assert_eq!(words(&[next(&mut events).await]), [expected]);
    }
    app.grok(CHAT, finished("child")).await;
    assert_eq!(
        words(&turn(&mut events).await),
        [
            "closed 1",
            "context 1234 of Some(500000)",
            "cost 0.025",
            "done end_turn"
        ]
    );
}

// ---- Grok: turns nobody prompted ----

const WAKE: &str = "task-completed-1";

#[tokio::test]
async fn a_finished_background_command_gets_a_turn_of_its_own() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    app.grok(CHAT, turn_completed("p")).await;
    app.result(&prompt, grok_done("p")).await;
    // The turn's cost comes twice and counts once.
    assert!(words(&turn(&mut events).await).contains(&"cost 0.025".to_string()));

    // What still arrives for the last prompt is late, not new.
    app.update(CHAT, "p", text("late")).await;
    app.update(CHAT, WAKE, text("It ")).await;
    app.update(CHAT, WAKE, text("finished.")).await;
    app.grok(CHAT, turn_completed("someone-else")).await;
    app.grok(CHAT, turn_completed(WAKE)).await;
    assert_eq!(
        words(&turn(&mut events).await),
        [
            "opened",
            "delta It ",
            "delta finished.",
            "context 1234 of Some(500000)",
            "cost 0.025",
            "text It finished.",
            "done end_turn",
        ]
    );
}

#[tokio::test]
async fn a_prompt_waits_for_groks_own_turn_and_shares_it() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    app.update(CHAT, WAKE, text("It finished.")).await;
    assert!(matches!(next(&mut events).await, DriverEvent::TurnOpened));
    driver.send_prompt(&Prompt::text("next")).await.unwrap();
    assert!(driver.send_prompt(&Prompt::text("third")).await.is_err());
    app.grok(CHAT, turn_completed(WAKE)).await;
    let prompt = app.expect("session/prompt").await;
    assert_eq!(prompt["params"]["prompt"][0]["text"], "next");
    app.update(CHAT, "p", text("Sure.")).await;
    app.result(&prompt, grok_done("p")).await;
    assert_eq!(
        words(&turn(&mut events).await),
        [
            "delta It finished.",
            "context 1234 of Some(500000)",
            "text It finished.",
            "delta Sure.",
            "text Sure.",
            "context 1234 of Some(500000)",
            // Both of Grok's turns, as the user sees one.
            "cost 0.050",
            "done end_turn",
        ]
    );
}

#[tokio::test]
async fn stopping_groks_own_turn_drops_the_prompt_that_waited() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    app.update(CHAT, WAKE, text("It")).await;
    assert!(matches!(next(&mut events).await, DriverEvent::TurnOpened));
    driver.send_prompt(&Prompt::text("next")).await.unwrap();
    driver.interrupt().await.unwrap();
    app.expect("session/cancel").await;
    app.grok(
        CHAT,
        json!({ "sessionUpdate": "turn_completed", "prompt_id": WAKE, "stop_reason": "cancelled" }),
    )
    .await;
    assert!(matches!(
        turn(&mut events).await.last(),
        Some(DriverEvent::TurnCompleted {
            coarse: TurnOutcome::Interrupted,
            ..
        })
    ));
    driver.send_prompt(&Prompt::text("after")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    assert_eq!(prompt["params"]["prompt"][0]["text"], "after");
}

#[tokio::test]
async fn grok_says_why_a_turn_failed_and_when_it_compacted() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    app.grok(
        CHAT,
        json!({ "sessionUpdate": "auto_compact_completed", "tokens_before": 9, "tokens_after": 1 }),
    )
    .await;
    app.error(
        &prompt,
        json!({ "code": -32603, "message": "Internal error", "data": { "kind": "x", "message": "Out of credit" } }),
    )
    .await;
    let seen = turn(&mut events).await;
    assert!(matches!(seen[0], DriverEvent::Compacted));
    assert!(matches!(
        &seen[1],
        DriverEvent::TurnCompleted { error_message: Some(message), .. } if message == "Out of credit"
    ));
}

// ---- Grok: questions ----

const REPLY: &str = "\0or-question/1:";

#[tokio::test]
async fn groks_question_is_answered_by_its_own_words() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    app.expect("session/prompt").await;
    let questions = json!([
        { "question": "Which?", "options": [{ "label": "A", "description": "a" }], "multiSelect": null },
        { "question": "Many?", "options": [{ "label": "C", "description": "c" }], "multiSelect": true }
    ]);
    app.ask(
        json!(4),
        grok::ASK_METHOD,
        json!({ "sessionId": CHAT, "toolCallId": "c1", "questions": questions }),
    )
    .await;
    let asked = approval(&mut events).await;
    assert_eq!(asked.spec.kind, DecisionKind::Question);
    assert_eq!(asked.spec.summary.as_deref(), Some("Which?"));
    assert_eq!(asked.request["tool_name"], "AskUserQuestion");
    assert_eq!(asked.request["openremote_question_v1"], true);
    assert_eq!(asked.request["input"]["questions"], questions);

    let reply = format!("{REPLY}{{\"answers\":[[\"my own\"],[\"C\",\"D\"]]}}");
    driver
        .answer(&asked.harness_ref, &reply, &asked.request)
        .await
        .unwrap();
    assert_eq!(
        app.read().await["result"],
        json!({ "outcome": "accepted", "answers": { "Which?": ["my own"], "Many?": ["C", "D"] } })
    );
    let skip = format!("{REPLY}{{\"skip\":true}}");
    driver
        .answer(&asked.harness_ref, &skip, &asked.request)
        .await
        .unwrap();
    assert_eq!(
        app.read().await["result"],
        json!({ "outcome": "cancelled" })
    );
    // One answer for two questions says nothing about the second.
    let short = driver.answer(&asked.harness_ref, "A", &asked.request).await;
    assert!(short.is_err());
}

#[tokio::test]
async fn groks_plan_is_approved_or_sent_back() {
    let (mut driver, mut events, mut app) = grok_chat(None).await;
    app.ask(
        json!(6),
        grok::PLAN_METHOD,
        json!({ "sessionId": CHAT, "toolCallId": "c1", "planContent": "1. Do it" }),
    )
    .await;
    let asked = approval(&mut events).await;
    assert_eq!(asked.spec.kind, DecisionKind::Approval);
    assert_eq!(asked.spec.tool_name.as_deref(), Some("ExitPlanMode"));
    assert_eq!(asked.request["input"], json!({ "plan": "1. Do it" }));
    for option in &asked.spec.options {
        driver
            .answer(&asked.harness_ref, &option.id, &asked.request)
            .await
            .unwrap();
        assert_eq!(app.read().await["result"], json!({ "outcome": option.id }));
        assert!(!answer_outcome(&option.id, &asked.request, None).interrupts_turn);
    }
    let other = driver.answer(&asked.harness_ref, "yes", &asked.request);
    assert!(other.await.is_err());
}

// ---- Antigravity ----

fn agy_session() -> Value {
    json!({
        "sessionId": CHAT,
        "models": {
            "currentModelId": "gemini-4-neon-high",
            "availableModels": [
                { "modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)" },
                { "modelId": "gemini-4-neon-low", "name": "Gemini 4 Neon (Low)" }
            ]
        },
        "modes": { "currentModeId": "default", "availableModes": [] },
        "configOptions": [{
            "id": "model", "category": "model", "type": "select", "currentValue": "gemini-4-neon",
            "options": [{ "value": "gemini-4-neon", "name": "Gemini 4 Neon" }]
        }]
    })
}

async fn agy_chat() -> (Driver, Receiver<DriverEvent>, App) {
    let profile = Profile::antigravity(Vec::new());
    let (started, app, _) = start("Antigravity", profile, opts(None), async |app| {
        app.open(agy_session()).await
    })
    .await;
    let (driver, mut events) = started.expect("starts");
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { .. }
    ));
    (driver, events, app)
}

#[tokio::test]
async fn antigravity_starts_with_its_folders_forms_and_one_word_model() {
    let mut options = opts(Some("accept_edits"));
    options.model = Some("gemini-4-neon-low".into());
    let profile = Profile::antigravity(vec![PathBuf::from("hooks")]);
    let (started, mut app, ()) = start("Antigravity", profile, options, async |app| {
        let init = app.initialize().await;
        assert_eq!(
            init["params"]["clientCapabilities"]["elicitation"],
            json!({ "form": {} })
        );
        let new = app.expect("session/new").await;
        assert_eq!(new["params"]["additionalDirectories"], json!(["hooks"]));
        app.result(&new, agy_session()).await;
        let model = app.expect("session/set_model").await;
        assert_eq!(model["params"]["modelId"], "gemini-4-neon-low");
        app.result(&model, json!({})).await;
        let mode = app.expect("session/set_mode").await;
        assert_eq!(mode["params"]["modeId"], "accept-edits");
        app.result(&mode, json!({})).await;
    })
    .await;
    let (mut driver, mut events) = started.expect("starts");
    assert_eq!(driver.available_models().len(), 2);
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { model: Some(model), permission_mode: Some(mode), .. }
            if model == "gemini-4-neon-low" && mode == "accept_edits"
    ));

    // A live change goes the same way.
    let change = SessionSettings {
        model: Some("gemini-4-neon-high".into()),
        ..SessionSettings::default()
    };
    let (applied, ()) = tokio::join!(driver.apply_settings(&change), async {
        let model = app.expect("session/set_model").await;
        assert_eq!(model["params"]["modelId"], "gemini-4-neon-high");
        app.result(&model, json!({})).await;
    });
    applied.unwrap();
}

#[tokio::test]
async fn a_resumed_antigravity_chat_gets_its_folders_too() {
    let mut options = opts(Some("bypass_permissions"));
    options.resume = Some(CHAT.into());
    let profile = Profile::antigravity(vec![PathBuf::from("hooks")]);
    let (started, ..) = start("Antigravity", profile, options, async |app| {
        app.initialize().await;
        let load = app.expect("session/load").await;
        assert_eq!(load["params"]["additionalDirectories"], json!(["hooks"]));
        app.result(&load, agy_session()).await;
    })
    .await;
    // Bypass is on the command line, so no mode is set over it.
    assert!(started.is_ok());
}

#[tokio::test]
async fn without_auto_antigravity_runs_in_manual_and_says_so() {
    let profile = Profile::antigravity(Vec::new());
    let refused = json!({ "code": -32602, "message": "Auto mode is not available: no sandbox" });
    let (started, ..) = start(
        "Antigravity",
        profile.clone(),
        opts(Some("auto")),
        async |app| {
            app.open(agy_session()).await;
            let auto = app.expect("session/set_mode").await;
            assert_eq!(auto["params"]["modeId"], "auto");
            app.error(&auto, refused.clone()).await;
            let manual = app.expect("session/set_mode").await;
            assert_eq!(manual["params"]["modeId"], "default");
            app.result(&manual, json!({})).await;
        },
    )
    .await;
    let (_driver, mut events) = started.expect("starts");
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Initialized { permission_mode: Some(mode), .. } if mode == "manual"
    ));
    assert!(matches!(
        next(&mut events).await,
        DriverEvent::Note { text } if text.contains("Manual")
    ));

    // Any other refused mode is an error.
    let (started, ..) = start("Antigravity", profile, opts(Some("plan")), async |app| {
        app.open(agy_session()).await;
        let plan = app.expect("session/set_mode").await;
        app.error(&plan, refused.clone()).await;
    })
    .await;
    assert!(matches!(
        started.err().expect("refused").failure,
        StartFailure::Rpc { code: -32602, method, .. } if method == "session/set_mode"
    ));
}

fn agy_call(kind: &str, status: &str) -> Value {
    json!({
        "sessionUpdate": kind, "toolCallId": "c1", "name": "call_mcp_tool", "status": status,
        "kind": "execute", "title": "MCP Tool hindsight-remember",
        "rawInput": { "ServerName": "openremote", "ToolName": "hindsight-remember", "Arguments": { "text": "hi" } }
    })
}

#[tokio::test]
async fn antigravity_tools_are_named_like_every_other_apps() {
    let (mut driver, mut events, mut app) = agy_chat().await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    let prompt = app.expect("session/prompt").await;
    let update = |update: Value| json!({ "sessionId": CHAT, "update": update });
    app.notify(
        "session/update",
        update(agy_call("tool_call", "in_progress")),
    )
    .await;

    let options = json!([
        { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
        { "optionId": "deny", "name": "Deny", "kind": "reject_once" }
    ]);
    let ask = json!({
        "sessionId": CHAT, "toolCall": agy_call("tool_call", "pending"), "options": options
    });
    app.ask(json!("1"), ASK, ask.clone()).await;
    let reply = app.read().await;
    assert_eq!(reply["id"], "1");
    assert_eq!(reply["result"], selected("allow"));

    let mut done = agy_call("tool_call_update", "completed");
    done["rawOutput"] = json!("saved");
    app.notify("session/update", update(done)).await;
    // This one never ran, so its first frame is its last.
    app.notify(
        "session/update",
        update(json!({
            "sessionUpdate": "tool_call", "toolCallId": "c2", "name": "run_command", "status": "failed",
            "title": "echo hello", "rawInput": { "CommandLine": "echo hello" }, "rawOutput": "invalid arguments"
        })),
    )
    .await;
    app.notify(
        "session/update",
        update(json!({ "sessionUpdate": "usage_update", "used": 1010, "size": 1_048_576 })),
    )
    .await;

    driver.set_allowed_tools(Vec::new());
    app.ask(json!("2"), ASK, ask).await;
    let usage = json!({ "stopReason": "end_turn", "usage": { "inputTokens": 7000 } });
    app.result(&prompt, usage).await;
    let seen = turn(&mut events).await;
    assert!(seen.iter().any(|event| matches!(
        event,
        DriverEvent::ApprovalRequested { approval }
            if approval.spec.tool_name.as_deref() == Some(REMEMBER)
                && approval.request["input"] == json!({ "text": "hi" })
    )));
    // The total of the turn's calls does not replace the real context size.
    assert_eq!(
        words(&seen),
        [
            &format!("start {REMEMBER} in None"),
            &format!("result {REMEMBER} in None failed=false: saved"),
            "start run_command in None",
            "result run_command in None failed=true: invalid arguments",
            "context 1010 of Some(1048576)",
            "ask \"2\"",
            "done end_turn",
        ]
    );
}

fn form(properties: Value) -> Value {
    json!({
        "sessionId": CHAT, "toolCallId": "c1", "mode": "form", "message": "The agent has questions.",
        "requestedSchema": { "type": "object", "properties": properties }
    })
}

#[tokio::test]
async fn antigravitys_form_is_a_question_and_answers_map_back_to_its_values() {
    let (mut driver, mut events, mut app) = agy_chat().await;
    driver.send_prompt(&Prompt::text("go")).await.unwrap();
    app.expect("session/prompt").await;
    let ask = form(json!({
        "q1": { "type": "string", "title": "Which?", "oneOf": [{ "const": "1", "title": "A" }, { "const": "2", "title": "B" }] },
        "q1_other": { "type": "string", "title": "Other" },
        "q10": { "type": "boolean", "title": "Sure?" },
        "q2": { "type": "array", "title": "Many?", "items": { "anyOf": [{ "const": "1", "title": "C" }, { "const": "2", "title": "D" }] } },
        "q2_other": { "type": "string", "title": "Other" }
    }));
    app.ask(json!("2"), super::agy::ELICIT_METHOD, ask).await;
    let asked = approval(&mut events).await;
    assert_eq!(asked.spec.kind, DecisionKind::Question);
    let questions = &asked.request["input"]["questions"];
    let titles: Vec<_> = (0..3).map(|at| &questions[at]["question"]).collect();
    assert_eq!(titles, ["Which?", "Many?", "Sure?"]);
    assert_eq!(questions[0]["options"][1]["label"], "B");
    assert_eq!(questions[1]["multiSelect"], true);

    let reply = format!("{REPLY}{{\"answers\":[[\"B\"],[\"C\",\"also E\"],[\"No\"]]}}");
    driver
        .answer(&asked.harness_ref, &reply, &asked.request)
        .await
        .unwrap();
    let frame = app.read().await;
    assert_eq!(frame["id"], "2");
    assert_eq!(
        frame["result"],
        json!({ "action": "accept", "content": { "q1": "2", "q2": ["1"], "q2_other": "also E", "q10": false } })
    );
    let skip = format!("{REPLY}{{\"skip\":true}}");
    driver
        .answer(&asked.harness_ref, &skip, &asked.request)
        .await
        .unwrap();
    assert_eq!(app.read().await["result"], json!({ "action": "decline" }));
    // The last question takes only its own options.
    let wrong = format!("{REPLY}{{\"answers\":[[\"B\"],[\"C\"],[\"Maybe\"]]}}");
    let refused = driver.answer(&asked.harness_ref, &wrong, &asked.request);
    assert!(refused.await.is_err());
}

#[tokio::test]
async fn a_form_takes_typed_words_and_numbers() {
    let (mut driver, mut events, mut app) = agy_chat().await;
    let ask = form(json!({
        "age": { "type": "integer", "title": "How many?" },
        "name": { "type": "string", "title": "Name?" }
    }));
    app.ask(json!("3"), super::agy::ELICIT_METHOD, ask).await;
    let asked = approval(&mut events).await;
    let reply = format!("{REPLY}{{\"answers\":[[\"3\"],[\"Ada\"]]}}");
    driver
        .answer(&asked.harness_ref, &reply, &asked.request)
        .await
        .unwrap();
    assert_eq!(
        app.read().await["result"]["content"],
        json!({ "age": 3, "name": "Ada" })
    );
    let words = format!("{REPLY}{{\"answers\":[[\"many\"],[\"Ada\"]]}}");
    let refused = driver.answer(&asked.harness_ref, &words, &asked.request);
    assert!(refused.await.is_err());
}

#[tokio::test]
async fn a_form_the_console_cannot_draw_is_cancelled_with_a_note() {
    let (_driver, mut events, mut app) = agy_chat().await;
    let ask = form(json!({ "nested": { "type": "object", "title": "?" } }));
    app.ask(json!("4"), super::agy::ELICIT_METHOD, ask).await;
    assert_eq!(app.read().await["result"], json!({ "action": "cancel" }));
    assert!(matches!(next(&mut events).await, DriverEvent::Note { .. }));
}
