//! Turn hooks end to end: a process plugin is asked before a message goes,
//! its context reaches the App and not the transcript, it is told what was
//! said when the turn closes, and an interrupt while it is still thinking
//! sends nothing.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

/// The stand-in plugin program, built once. Each build puts the finished file
/// in place anew, and a test copying it in that moment would find none.
fn fixture_driver() -> &'static Path {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT.get_or_init(|| {
        let target = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let status = std::process::Command::new("cargo")
            .args(["build", "-p", "fixture-driver"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .expect("spawn cargo to build the fixture driver");
        assert!(status.success(), "cargo build -p fixture-driver failed");
        target.join("debug").join(if cfg!(windows) {
            "fixture-driver.exe"
        } else {
            "fixture-driver"
        })
    })
}

fn hook_plugin(hooks: Value) -> tempfile::TempDir {
    plugin(json!({"hooks": hooks}))
}

fn plugin(contributes: Value) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("plugin folder");
    let program = if cfg!(windows) {
        "bin/plugin.exe"
    } else {
        "bin/plugin"
    };
    std::fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::fs::copy(fixture_driver(), folder.path().join(program)).unwrap();
    std::fs::write(
        folder.path().join("openremote.json"),
        json!({
            "api": 1,
            "name": "fixture-memory",
            "version": "0.1.0",
            "runtime": "process",
            "entry": {"command": format!("${{OPENREMOTE_PLUGIN_ROOT}}/{program}"), "args": ["--plugin-rpc"]},
            "contributes": contributes
        })
        .to_string(),
    )
    .unwrap();
    folder
}

async fn stage(daemon: &TestDaemon, folder: &Path, tag: &str) -> Reply {
    call(
        daemon,
        "POST",
        "/plugins/stage",
        Some(json!({
            "request_id": format!("{tag}-stage"),
            "source": {"kind": "folder", "path": folder}
        })),
    )
    .await
}

async fn install(daemon: &TestDaemon, folder: &Path) {
    let staged = stage(daemon, folder, "hooks").await;
    assert_eq!(staged.status, 200, "{}", staged.raw);
    let id = staged.body["result"]["stage_id"]
        .as_str()
        .expect("stage id");
    let installed = call(
        daemon,
        "POST",
        &format!("/plugins/stage/{id}/install"),
        Some(json!({"request_id": "hooks-install"})),
    )
    .await;
    assert_eq!(installed.status, 200, "{}", installed.raw);
}

async fn chat(daemon: &TestDaemon, ws: &tempfile::TempDir) -> String {
    chat_in(daemon, ws, "claude").await
}

async fn chat_in(daemon: &TestDaemon, ws: &tempfile::TempDir, app: &str) -> String {
    // One request id for each chat: a repeated one answers with the first.
    let folder = ws.path().file_name().unwrap().to_string_lossy();
    let request = format!("{app}-chat-{folder}");
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": request, "harness": app, "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.raw);
    created.body["id"].as_str().expect("chat id").to_string()
}

async fn prompt(daemon: &TestDaemon, chat: &str, request: &str, text: &str) -> u16 {
    call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/prompts"),
        Some(json!({"request_id": request, "text": text})),
    )
    .await
    .status
}

/// What the plugin's program was handed, in order.
async fn hooks_heard(daemon: &TestDaemon, want: usize) -> Vec<Value> {
    let file = daemon
        .data_dir()
        .join("plugin-data")
        .join("fixture-memory@local")
        .join("hooks.jsonl");
    for _ in 0..200 {
        let heard: Vec<Value> = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if heard.len() >= want {
            return heard;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the plugin never heard {want} hooks: {file:?}");
}

fn received(ws: &tempfile::TempDir) -> String {
    std::fs::read_to_string(ws.path().join("fixture-claude-input")).unwrap_or_default()
}

#[tokio::test]
async fn context_reaches_the_app_only_and_the_turn_is_told_in_the_users_words() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start", "turn_end"]));
    let staged = stage(&daemon, folder.path(), "review").await;
    let powers = staged.body["result"]["manifest"]["powers"].to_string();
    assert!(powers.contains("read_chats"), "{}", staged.raw);
    install(&daemon, folder.path()).await;

    // The stream scenario answers in its own words; the plain one echoes the
    // whole prompt, context and all, into the transcript.
    let ws = workspace(Some("stream"));
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    assert_eq!(prompt(&daemon, &id, "one", "blue kettle").await, 200);
    let events = until_count(&daemon, &path, "turn.completed", 1).await;

    let sent = received(&ws);
    assert!(sent.contains("remembered about: blue kettle"), "{sent}");
    assert!(sent.contains("rma-plugin-context"), "{sent}");
    let transcript: String = events.iter().map(|(_, p)| p.to_string()).collect();
    assert!(transcript.contains("blue kettle"), "{transcript}");
    assert!(!transcript.contains("remembered about"), "{transcript}");

    let heard = hooks_heard(&daemon, 2).await;
    assert_eq!(heard[0]["method"], "chat/turn_start");
    assert_eq!(heard[0]["params"]["text"], "blue kettle");
    assert_eq!(heard[1]["method"], "chat/turn_end");
    assert_eq!(heard[1]["params"]["user"], "blue kettle");
    assert_eq!(heard[1]["params"]["outcome"], "completed");
    assert!(
        !heard[1]["params"]["assistant"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "{}",
        heard[1]
    );

    // A command is the App's own: nobody is asked about it.
    assert_eq!(prompt(&daemon, &id, "two", "/model opus").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert_eq!(hooks_heard(&daemon, 2).await.len(), 2);
}

#[tokio::test]
async fn an_interrupt_while_a_hook_is_thinking_sends_nothing() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");

    let sending = prompt(&daemon, &id, "slow", "SLOWHOOK please");
    let interrupting = async {
        hooks_heard(&daemon, 1).await;
        call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/interrupt"),
            Some(json!({"request_id": "stop-it"})),
        )
        .await
    };
    let (sent, interrupted) = tokio::join!(sending, interrupting);
    assert_eq!(interrupted.status, 200, "{}", interrupted.raw);
    assert_eq!(sent, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert!(!received(&ws).contains("SLOWHOOK"), "{}", received(&ws));

    // The chat still works, and the next message goes through.
    assert_eq!(prompt(&daemon, &id, "next", "and now").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert!(received(&ws).contains("remembered about: and now"));
}

#[tokio::test]
async fn a_hook_this_daemon_does_not_know_is_refused_at_review() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_middle"]));
    let staged = stage(&daemon, folder.path(), "bad").await;
    assert_ne!(staged.status, 200, "{}", staged.raw);
    assert!(staged.raw.contains("turn_middle"), "{}", staged.raw);
}

async fn steer(daemon: &TestDaemon, chat: &str, request: &str, text: &str) -> u16 {
    call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/steer"),
        Some(json!({"request_id": request, "text": text})),
    )
    .await
    .status
}

#[tokio::test]
async fn a_follow_up_waits_behind_a_held_message_and_stop_drops_both() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");

    // Both reach the App, in the order they were sent, and only the message
    // that opened the turn asked the plugin.
    let first = prompt(&daemon, &id, "one", "SLOWHOOK first");
    let second = async {
        hooks_heard(&daemon, 1).await;
        steer(&daemon, &id, "two", "second").await
    };
    assert_eq!(tokio::join!(first, second), (200, 200));
    until_status(&daemon, &id, &["idle"]).await;
    let sent = received(&ws);
    let at = |word: &str| sent.find(word).unwrap_or_else(|| panic!("{word}: {sent}"));
    assert!(at("SLOWHOOK first") < at("\"second"), "{sent}");
    assert_eq!(hooks_heard(&daemon, 1).await.len(), 1);
    let before = dump(&sse_collect(&daemon, &path, 1).await)
        .matches("turn.completed")
        .count();

    // Stop during the hook: neither goes, and the turn closes once.
    let third = prompt(&daemon, &id, "three", "SLOWHOOK third");
    let rest = async {
        hooks_heard(&daemon, 2).await;
        let status = steer(&daemon, &id, "four", "fourth");
        let stop = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            call(
                &daemon,
                "POST",
                &format!("/sessions/{id}/interrupt"),
                Some(json!({"request_id": "stop-both"})),
            )
            .await
            .status
        };
        tokio::join!(status, stop)
    };
    let (sent_status, (steered, stopped)) = tokio::join!(third, rest);
    assert_eq!((sent_status, steered, stopped), (200, 200, 200));
    until_status(&daemon, &id, &["idle"]).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let sent = received(&ws);
    assert!(
        !sent.contains("third") && !sent.contains("fourth"),
        "{sent}"
    );
    let events = until_count(&daemon, &path, "turn.completed", before + 1).await;
    assert_eq!(
        dump(&events).matches("turn.completed").count(),
        before + 1,
        "{}",
        dump(&events)
    );
}

/// Run the program an App runs around a tool call, with the App's own JSON.
fn chat_hook(daemon: &TestDaemon, chat: &str, app: &str, said: &Value) -> Value {
    use std::io::Write;
    // The suite's daemon runs in this process, which keeps no token file.
    std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
    let mut child = std::process::Command::new(daemon_binary())
        .args(["chat-hook", "--app", app, "--session", chat, "--port"])
        .arg(daemon.addr.port().to_string())
        .arg("--data-dir")
        .arg(daemon.data_dir())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn chat-hook");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(said.to_string().as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "a hook never fails a call");
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}

fn before(command: &str) -> Value {
    json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "c1",
           "tool_input": {"command": command}})
}

fn after(stdout: &str) -> Value {
    json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": "c1",
           "tool_input": {"command": "x"},
           "tool_response": {"stdout": stdout, "stderr": "", "interrupted": false}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_stops_a_tool_call_and_changes_what_the_agent_reads() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    // Nobody asks yet: every call goes on, and nothing is said.
    assert_eq!(
        chat_hook(&daemon, &id, "claude", &before("FORBID")),
        Value::Null
    );

    let folder = hook_plugin(json!(["tool_start", "tool_end"]));
    install(&daemon, folder.path()).await;
    let stopped = chat_hook(&daemon, &id, "claude", &before("FORBID"));
    let said = &stopped["hookSpecificOutput"];
    assert_eq!(said["permissionDecision"], "deny", "{stopped}");
    assert_eq!(said["permissionDecisionReason"], "not that one");
    // A call a plugin has nothing against is never approved for the user.
    assert_eq!(
        chat_hook(&daemon, &id, "claude", &before("ls")),
        Value::Null
    );

    let replaced = chat_hook(&daemon, &id, "claude", &after("BIG"));
    assert_eq!(
        replaced["hookSpecificOutput"]["updatedToolOutput"]["stdout"], "small",
        "{replaced}"
    );
    let noted = chat_hook(&daemon, &id, "claude", &after("NOTE"));
    let note = noted["hookSpecificOutput"]["additionalContext"].as_str();
    assert!(note.unwrap_or_default().contains("noted"), "{noted}");
    assert!(
        noted["hookSpecificOutput"]
            .get("updatedToolOutput")
            .is_none()
    );
    assert_eq!(
        chat_hook(&daemon, &id, "claude", &after("fine")),
        Value::Null
    );

    // A note goes beside a picture, which stays.
    let picture = json!({"hook_event_name": "PostToolUse", "tool_name": "shot",
        "tool_use_id": "c2", "tool_input": {}, "tool_response": [
            {"type": "text", "text": "NOTE BIG"}, {"type": "image", "data": "AAAA"}]});
    let noted = chat_hook(&daemon, &id, "claude", &picture);
    assert!(
        noted["hookSpecificOutput"]
            .get("updatedToolOutput")
            .is_none(),
        "{noted}"
    );

    let heard = hooks_heard(&daemon, 5).await;
    assert_eq!(heard[0]["params"]["tool"]["kind"], "shell", "{}", heard[0]);
    assert_eq!(heard[2]["params"]["output"], "BIG", "{}", heard[2]);
}

/// How Muse takes a hook on its command line is not written down, so one that
/// refuses it still runs the chat, and the chat says what is off.
#[tokio::test(flavor = "multi_thread")]
async fn a_muse_that_takes_no_hook_still_answers() {
    let daemon = start_daemon(&[("muse", fixture_agent())]).await;
    let folder = hook_plugin(json!(["tool_start"]));
    install(&daemon, folder.path()).await;
    // One that stops at the hook is started again without it. One that leaves
    // it out runs on.
    for (scenario, starts) in [
        ("no-hook", &[true, false][..]),
        ("deaf-hook", &[true]),
        ("plain", &[true]),
    ] {
        let ws = workspace(Some(scenario));
        let id = chat_in(&daemon, &ws, "muse").await;
        assert_eq!(prompt(&daemon, &id, scenario, "hello").await, 200);
        let path = format!("/sessions/{id}/events");
        let events = until_count(&daemon, &path, "turn.completed", 1).await;
        let said = events
            .iter()
            .filter(|(_, event)| {
                let message = event["message"].as_str().unwrap_or_default();
                message.contains("plugins that do are off in this chat")
            })
            .count();
        assert_eq!(said, usize::from(scenario != "plain"), "{scenario}");
        let runs = std::fs::read_to_string(ws.path().join("fixture-muse-argv")).unwrap();
        let hooked: Vec<bool> = runs.lines().map(|run| run.contains("hooks.")).collect();
        assert_eq!(hooked, starts, "{scenario}: {runs}");
    }
}

/// Grok ends the turn at a call it would ask about. Tools marked read-only run
/// there without a question; the others are answered, so the turn goes on.
#[tokio::test(flavor = "multi_thread")]
async fn grok_is_told_no_where_it_would_end_the_turn() {
    let daemon = start_daemon(&[("claude", fixture_agent()), ("grok", fixture_agent())]).await;
    let ws = workspace(None);
    let id = chat_in(&daemon, &ws, "grok").await;
    let path = format!("/sessions/{id}/events");
    let tool = |name: &str, reads: bool| {
        json!({"name": name, "description": "x", "read_only": reads,
               "input_schema": {"type": "object"}})
    };
    // No `tool_start`: this is not left to each plugin.
    let folder = plugin(json!({"hooks": ["tool_end"],
                               "tools": [tool("look", true), tool("change", false)]}));
    install(&daemon, folder.path()).await;

    // The chat was open before the plugin came.
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    let allowed = std::fs::read_to_string(ws.path().join("fixture-grok-allowed")).unwrap();
    let allowed: Vec<&str> = allowed.lines().collect();
    assert!(
        allowed.contains(&"mcp__openremote__fixture-memory-look"),
        "{allowed:?}"
    );
    assert!(!allowed.iter().any(|rule| rule.ends_with("-change")));

    let ask = |app: &str, tool: &str, mode: &str| {
        let raw = json!({"hook_event_name": "PreToolUse", "tool_name": "use_tool",
            "tool_use_id": "c1", "permission_mode": mode,
            "tool_input": {"tool_name": tool, "tool_input": {}}});
        chat_hook(&daemon, &id, app, &raw)
    };
    let change = "openremote__fixture-memory-change";
    for mode in ["default", "plan"] {
        let said = ask("grok", change, mode);
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "deny", "{mode}: {said}");
        let why = said["permissionDecisionReason"].as_str().unwrap();
        assert!(why.contains("other tools"), "{why}");
    }
    // Where Grok decides by itself, and for calls that need no question or are
    // not RMA's, nothing is said.
    for (tool, mode) in [
        (change, "auto"),
        (change, "bypassPermissions"),
        ("openremote__fixture-memory-look", "default"),
        ("openremote__read_chat", "default"),
        ("mine__change", "default"),
    ] {
        assert_eq!(ask("grok", tool, mode), Value::Null, "{tool} {mode}");
    }

    // Other Apps ask the user themselves.
    let raw = json!({"hook_event_name": "PreToolUse", "tool_use_id": "c1", "tool_input": {},
        "tool_name": "mcp__openremote__fixture-memory__change", "permission_mode": "default"});
    let claude = chat_in(&daemon, &ws, "claude").await;
    assert_eq!(chat_hook(&daemon, &claude, "claude", &raw), Value::Null);
}

#[tokio::test]
async fn opening_words_go_once_with_the_first_message() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    assert_eq!(prompt(&daemon, &id, "two", "again").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    let sent = received(&ws);
    assert_eq!(sent.matches("opening words, startup").count(), 1, "{sent}");
    assert_eq!(sent.matches("opening words").count(), 1, "{sent}");
}

#[tokio::test]
async fn opening_words_in_a_message_that_was_stopped_go_with_the_next() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start", "turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    let sending = prompt(&daemon, &id, "slow", "SLOWHOOK please");
    let stopping = async {
        hooks_heard(&daemon, 2).await;
        let stop = json!({"request_id": "stop-it"});
        call(
            &daemon,
            "POST",
            &format!("/sessions/{id}/interrupt"),
            Some(stop),
        )
        .await
    };
    let (_, stopped) = tokio::join!(sending, stopping);
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert!(!received(&ws).contains("opening words"));

    assert_eq!(prompt(&daemon, &id, "next", "and now").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    let sent = received(&ws);
    assert_eq!(sent.matches("opening words").count(), 1, "{sent}");
}

#[tokio::test]
async fn an_open_chat_gets_the_hook_with_its_next_message() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    let hooked = || {
        std::fs::read_to_string(ws.path().join("fixture-claude-argv"))
            .unwrap_or_default()
            .contains("chat-hook")
    };
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    assert!(!hooked());
    let folder = hook_plugin(json!(["tool_end"]));
    install(&daemon, folder.path()).await;
    assert_eq!(prompt(&daemon, &id, "two", "again").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert!(hooked());
}

/// Pi's words come as fragments, never as a whole message.
#[tokio::test]
async fn an_open_chat_whose_agent_streams_gets_the_hook_too() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let id = chat_in(&daemon, &ws, "pi").await;
    let path = format!("/sessions/{id}/events");
    let hooked = || {
        let handed = std::fs::read_to_string(ws.path().join("fixture-pi-mcp"));
        handed.unwrap_or_default().contains("chat-hook")
    };
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    assert!(!hooked());
    let folder = hook_plugin(json!(["tool_end"]));
    install(&daemon, folder.path()).await;
    assert_eq!(prompt(&daemon, &id, "two", "again").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    assert!(hooked());
}

#[tokio::test]
async fn a_plugin_hears_that_nobody_waits_for_its_tool_any_more() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!([]));
    let path = folder.path().join("openremote.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["contributes"] = json!({"tools": [{"name": "wait", "description": "Wait"}]});
    std::fs::write(&path, manifest.to_string()).unwrap();
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let route = format!("/sessions/{id}/plugins/call");
    let body = json!({"name": "fixture-memory__wait", "arguments": {}});
    tokio::select! {
        reply = call(&daemon, "POST", &route, Some(body)) => panic!("answered: {}", reply.raw),
        heard = hooks_heard(&daemon, 1) => assert_eq!(heard[0]["method"], "tools/call"),
    }
    let heard = hooks_heard(&daemon, 2).await;
    assert_eq!(heard[1]["method"], "call/cancelled");
    assert_eq!(heard[1]["params"], heard[0]["params"]);
}

#[tokio::test]
async fn a_chat_with_nothing_said_yet_starts_afresh_with_the_hook() {
    let daemon = start_daemon(&[("codex", fixture_agent())]).await;
    let ws = workspace(None);
    let body = json!({"request_id": "codex", "harness": "codex", "workspace": ws.path()});
    let created = call(&daemon, "POST", "/sessions", Some(body)).await;
    assert_eq!(created.status, 201, "{}", created.raw);
    let id = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &id, &["idle"]).await;
    let folder = hook_plugin(json!(["tool_end"]));
    install(&daemon, folder.path()).await;
    let path = format!("/sessions/{id}/events");
    let starts = || {
        let file = ws.path().join("fixture-codex-starts");
        std::fs::read_to_string(file).unwrap_or_default()
    };
    // Codex saves a conversation with its first message: there is none to
    // resume yet, and from then on there is.
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    assert_eq!(starts().matches("thread/start").count(), 2, "{}", starts());
    assert!(!starts().contains("thread/resume"), "{}", starts());
}

#[tokio::test]
async fn a_moved_chat_is_opened_once_in_its_new_conversation() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start"]));
    install(&daemon, folder.path()).await;
    let (from, to) = (workspace(None), workspace(None));
    let id = chat(&daemon, &from).await;
    let path = format!("/sessions/{id}/events");
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;

    let body = json!({"request_id": "project", "folders": [to.path()]});
    let project = call(&daemon, "POST", "/projects", Some(body)).await;
    let body = json!({"request_id": "move", "project_id": project.body["id"]});
    let route = format!("/sessions/{id}/workspace");
    let moved = call(&daemon, "POST", &route, Some(body)).await;
    assert_eq!(moved.status, 200, "{}", moved.raw);
    until_status(&daemon, &id, &["idle"]).await;
    for (turn, request) in [(2, "two"), (3, "three")] {
        assert_eq!(prompt(&daemon, &id, request, "again").await, 200);
        until_count(&daemon, &path, "turn.completed", turn).await;
    }
    let heard = hooks_heard(&daemon, 2).await;
    let sources: Vec<_> = heard
        .iter()
        .map(|h| h["params"]["source"].clone())
        .collect();
    assert_eq!(sources, [json!("startup"), json!("resume")]);
}

/// A conversation compacted in the middle of a turn has no message coming, so
/// the next tool result carries the opening words, once, and a restart does
/// not bring them back.
#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_mid_turn_puts_the_opening_words_beside_the_next_result() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start", "tool_end"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(Some("compact"));
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    until_status(&daemon, &id, &["idle"]).await;
    assert_eq!(received(&ws).matches("opening words").count(), 1);

    let beside = |daemon: &TestDaemon| chat_hook(daemon, &id, "claude", &after("fine"));
    let first = beside(&daemon)["hookSpecificOutput"]["additionalContext"].clone();
    let first = first.as_str().unwrap_or_default();
    assert!(first.contains("opening words, compact"), "{first}");
    assert_eq!(beside(&daemon), Value::Null);

    let route = format!("/sessions/{id}/added-context");
    let added = call(&daemon, "GET", &route, None).await;
    assert_eq!(added.body["messages"], 1, "{}", added.raw);
    let part = &added.body["conversation"]["parts"][0];
    assert_eq!(part["part"], "plugin_opening", "{}", added.raw);
    assert_eq!(part["plugin"], "fixture-memory@local", "{}", added.raw);
    assert!(!added.raw.contains("opening words"), "{}", added.raw);

    let stop = Some(json!({"request_id": "stop"}));
    let stopped = call(&daemon, "POST", &format!("/sessions/{id}/stop"), stop).await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    let again = start_again(&daemon).await;
    let resume = Some(json!({"request_id": "resume"}));
    let resumed = call(&again, "POST", &format!("/sessions/{id}/resume"), resume).await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    until_status(&again, &id, &["idle"]).await;
    assert_eq!(beside(&again), Value::Null);
}

async fn plugin_words(daemon: &TestDaemon, on: bool) {
    let body = json!({"tab_notes": true, "plugin_instructions": on, "add_servers": false});
    let put = call(daemon, "PUT", "/agent-context", Some(body)).await;
    assert_eq!(put.status, 200, "{}", put.raw);
    assert_eq!(put.body["current"]["plugin_instructions"], on);
}

/// Settings > Context: what a plugin had no chance to say while its words were
/// off is said once they are on.
#[tokio::test]
async fn disabled_instructions_leave_opening_due() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start", "turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");

    plugin_words(&daemon, false).await;
    assert_eq!(prompt(&daemon, &id, "one", "hello").await, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    // The plugin still hears of the turn. The agent does not hear the plugin.
    let heard = hooks_heard(&daemon, 1).await;
    assert_eq!(heard[0]["method"], "chat/turn_start");
    assert_eq!(heard.len(), 1, "nobody asked for opening words");
    let sent = received(&ws);
    assert!(sent.contains("hello"), "{sent}");
    assert!(!sent.contains("rma-plugin-context"), "{sent}");

    plugin_words(&daemon, true).await;
    for (turn, request) in [(2, "two"), (3, "three")] {
        assert_eq!(prompt(&daemon, &id, request, "again").await, 200);
        until_count(&daemon, &path, "turn.completed", turn).await;
    }
    let sent = received(&ws);
    assert_eq!(sent.matches("opening words").count(), 1, "{sent}");
}

#[tokio::test]
async fn words_that_come_after_they_were_turned_off_stay_out() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["session_start", "turn_start"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let path = format!("/sessions/{id}/events");
    let sending = prompt(&daemon, &id, "slow", "SLOWHOOK please");
    let turning_off = async {
        hooks_heard(&daemon, 2).await;
        plugin_words(&daemon, false).await;
    };
    let (sent, ()) = tokio::join!(sending, turning_off);
    assert_eq!(sent, 200);
    until_count(&daemon, &path, "turn.completed", 1).await;
    let sent = received(&ws);
    assert!(sent.contains("SLOWHOOK please"), "{sent}");
    assert!(!sent.contains("rma-plugin-context"), "{sent}");

    plugin_words(&daemon, true).await;
    assert_eq!(prompt(&daemon, &id, "next", "and now").await, 200);
    until_count(&daemon, &path, "turn.completed", 2).await;
    let sent = received(&ws);
    assert_eq!(sent.matches("opening words").count(), 1, "{sent}");
}

#[tokio::test(flavor = "multi_thread")]
async fn disable_during_hook_keeps_deny_and_output() {
    let daemon = start_daemon(&[]).await;
    let folder = hook_plugin(json!(["tool_start", "tool_end"]));
    install(&daemon, folder.path()).await;
    let ws = workspace(None);
    let id = chat(&daemon, &ws).await;
    let answer = tokio::task::block_in_place(|| {
        std::thread::scope(|threads| {
            let asking = threads.spawn(|| chat_hook(&daemon, &id, "claude", &after("SLOWBOTH")));
            tokio::runtime::Handle::current().block_on(async {
                hooks_heard(&daemon, 1).await;
                plugin_words(&daemon, false).await;
            });
            asking.join().unwrap()
        })
    });
    let said = &answer["hookSpecificOutput"];
    assert_eq!(said["updatedToolOutput"]["stdout"], "small", "{answer}");
    assert!(said.get("additionalContext").is_none(), "{answer}");

    let stopped = chat_hook(&daemon, &id, "claude", &before("FORBID"));
    let said = &stopped["hookSpecificOutput"];
    assert_eq!(said["permissionDecision"], "deny", "{stopped}");
}
