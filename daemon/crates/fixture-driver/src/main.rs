//! A plugin harness driver fixture. It is the smallest thing that speaks the
//! seam: one `--probe` line, one `--catalog` capture, then one scripted turn
//! per prompt.
//!
//! The e2e suite points a `HarnessSpec` at this binary so the whole path runs
//! for real - the daemon starts the process, writes `spawn` and `prompt`, and
//! the supervisor translates the events. A plugin author can read it beside
//! `docs/harness-plugins.md` for the shape of a driver that needs no harness
//! of its own.
//!
//! Two flags hold a chat in a state a test needs: `--hold` leaves a turn open,
//! and `--refuse-settings` answers a settings command with a refusal.
//! `--commands <folder>` prints the composer's lists, naming the folder it
//! was asked about; the `echo-spawn` argument makes a turn's reply name the
//! MCP servers and allowed tools the spawn command carried.
//!
//! The `pictures` argument records each prompt line in the chat's workspace
//! (`fixture-driver-prompts.jsonl`), answers with a tool result that carries
//! a picture and a thinking-token count, and says how many pictures the
//! prompt brought. The `closes-ask` argument opens an ask and closes it by
//! itself, the way a harness settles a request in its own window. The
//! `reuses-ask` argument closes an ask and opens a new one under the same
//! reference, and its answer names the reference and the choice it got.
//!
//! `account-login`, `account-status` and `account-logout` are the commands of a
//! manifest's `accounts`: they keep `login.json` in the folder that
//! `FIXTURE_ACCOUNT_HOME` names. The login is of whoever the file `next-login`
//! in the plugin folder names. The `echo-account` argument makes a turn's
//! reply name the account the chat runs on.
//!
//! `--plugin-rpc` makes it a process plugin's program instead: OpenRemote's
//! plugin protocol (JSON-RPC lines) with two agent tools - `echo`, which
//! names what it was handed, and `ask`, which asks OpenRemote for its chats
//! and answers what came back, and `env`, which says whether a variable
//! reached it - and one view request, `ping`.

use std::io::{BufRead, Write};

/// The capture `--catalog` prints and writes. The number is fixed so a test
/// can assert the row's capture time, and the two models differ from the
/// shipped list the fixture plugin's manifest declares.
const CATALOG: &str = r#"{"captured_at":1699999999000,"default":"fixture-model-b","models":[{"model":"fixture-model-a","display_name":"Fixture A","detail":"3x · Recommended","note":"May use data for AI training","is_default":false},{"model":"fixture-model-b","display_name":"Fixture B","is_default":true}]}"#;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|argument| argument == "--plugin-rpc") {
        plugin_rpc();
        return;
    }
    if let Some(command) = args.last().and_then(|word| word.strip_prefix("account-")) {
        std::process::exit(i32::from(!account(command)));
    }
    if args.iter().any(|argument| argument == "--probe") {
        // A probe is one line and an exit: no chat, no account reached.
        println!(r#"{{"available":true,"version":"0.0.1","signed_in":true,"reason":null}}"#);
        return;
    }
    if args.iter().any(|argument| argument == "--catalog") {
        // The real driver writes its capture beside itself, where the
        // daemon's next probe reads it, and answers the same line.
        let _ = std::fs::write("models.json", CATALOG);
        println!("{CATALOG}");
        return;
    }
    if let Some(index) = args.iter().position(|argument| argument == "--commands") {
        // One line and an exit, like the probe. The agent's description is
        // the folder the daemon asked about, so a test can see it arrive.
        let folder = args.get(index + 1).cloned().unwrap_or_default();
        println!(
            "{}",
            serde_json::json!({
                "commands": [{
                    "name": "fixture-review",
                    "description": "Review with the fixture",
                    "argument_hint": "<path>",
                    "aliases": ["fr"]
                }],
                "agents": [{"name": "fixture-planner", "description": folder}]
            })
        );
        return;
    }
    let hold = args.iter().any(|argument| argument == "--hold");
    let echo_spawn = args.iter().any(|argument| argument == "echo-spawn");
    let echo_account = args.iter().any(|argument| argument == "echo-account");
    let mut spawned = serde_json::Value::Null;
    let refuse_settings = args.iter().any(|argument| argument == "--refuse-settings");

    // The e2e's HarnessSpec passes args through the plugin seam. The
    // approval scenario asks once and waits; plain stays the default.
    let approval_scenario = std::env::args().any(|argument| argument == "approval");
    let pictures = args.iter().any(|argument| argument == "pictures");
    let closes_ask = args.iter().any(|argument| argument == "closes-ask");
    let reuses_ask = args.iter().any(|argument| argument == "reuses-ask");

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            eprintln!("fixture-driver: not JSON: {line}");
            continue;
        };
        let kind = value
            .get("type")
            .and_then(|kind| kind.as_str())
            .unwrap_or_default();
        match kind {
            "spawn" => {
                spawned = value.clone();
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "initialized",
                        "session_ref": "fixture-1",
                        "model": null,
                        "permission_mode": null
                    }),
                );
            }
            "prompt" if echo_spawn => {
                let ids: Vec<&str> = spawned["mcp_servers"]
                    .as_array()
                    .map(|servers| {
                        servers
                            .iter()
                            .filter_map(|server| server["id"].as_str())
                            .collect()
                    })
                    .unwrap_or_default();
                // Each list as `[a,b]`, or `missing` when the key was absent.
                let allowed = spawned["allowed_tools"]
                    .as_array()
                    .map(|tools| {
                        let names: Vec<&str> =
                            tools.iter().filter_map(|tool| tool.as_str()).collect();
                        format!("[{}]", names.join(","))
                    })
                    .unwrap_or_else(|| "missing".into());
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!("fixture spawn: mcp=[{}] allowed={allowed}", ids.join(","))
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false
                    }),
                );
            }
            "prompt" if echo_account => {
                let who = account_login().and_then(|login| std::fs::read_to_string(login).ok());
                let removed = std::env::var_os("CARGO_PKG_NAME").is_none();
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!(
                            "fixture account: {} removed:{removed}",
                            who.as_deref().unwrap_or("none")
                        )
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false
                    }),
                );
            }
            "prompt" if pictures => {
                // The line as it arrived, for the test to read back.
                let cwd = spawned["cwd"].as_str().unwrap_or(".");
                let record = std::path::Path::new(cwd).join("fixture-driver-prompts.jsonl");
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(record)
                    .expect("record the prompt");
                writeln!(file, "{value}").expect("write the prompt");
                let images = value["images"].as_array().cloned().unwrap_or_default();
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "tool_started",
                        "tool_use_id": "shot-1",
                        "name": "screenshot",
                        "input": {}
                    }),
                );
                // The prompt's own pictures come back as the tool's, so the
                // test can find the same bytes kept under the tool result.
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "tool_result",
                        "tool_use_id": "shot-1",
                        "name": "screenshot",
                        "text": "took a screenshot",
                        "is_error": false,
                        "images": images
                            .iter()
                            .map(|image| serde_json::json!({
                                "mimeType": image["mime"],
                                "data": image["data"],
                            }))
                            .collect::<Vec<_>>(),
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({"type": "thinking_tokens", "tokens": 7}),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!("fixture saw {} picture(s)", images.len())
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false
                    }),
                );
            }
            "prompt" if reuses_ask => {
                for (summary, event) in [
                    ("Write c.py", "approval_requested"),
                    ("", "decision_closed"),
                    ("Write d.py", "approval_requested"),
                ] {
                    let line = if event == "decision_closed" {
                        serde_json::json!({"type": event, "harness_ref": "fixture-reused"})
                    } else {
                        serde_json::json!({
                            "type": event,
                            "harness_ref": "fixture-reused",
                            "tool_name": "write_file",
                            "summary": summary,
                            "kind": "approval",
                            "options": [{"id": "allow"}, {"id": "deny"}],
                            "request": {"summary": summary}
                        })
                    };
                    emit(&mut stdout, line);
                }
            }
            "answer" if reuses_ask => {
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!(
                            "fixture answered {} with {}",
                            value["harness_ref"].as_str().unwrap_or_default(),
                            value["choice"].as_str().unwrap_or_default()
                        )
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false
                    }),
                );
            }
            "prompt" if closes_ask => {
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "approval_requested",
                        "harness_ref": "fixture-closing-1",
                        "tool_name": "write_file",
                        "summary": "Write b.py",
                        "kind": "approval",
                        "options": [{"id": "allow"}, {"id": "deny"}],
                        "request": {"path": "b.py"}
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "decision_closed",
                        "harness_ref": "fixture-closing-1"
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": "fixture settled its own ask"
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false
                    }),
                );
            }
            "prompt" if approval_scenario => {
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "approval_requested",
                        "harness_ref": "fixture-approval-1",
                        "tool_name": "write_file",
                        "summary": "Write a.py",
                        "kind": "approval",
                        "options": [
                            {"id": "allow", "label": "Allow"},
                            {"id": "deny", "label": "Deny"},
                            {"id": "always", "label": "Allow for this chat"}
                        ],
                        "session_grant": ["always"],
                        "request": {"path": "a.py"}
                    }),
                );
            }
            "prompt" if hold => {
                // A turn that never ends, so a test can hold a session in
                // Working while it asks the daemon for a settings change.
                let text = value
                    .get("text")
                    .and_then(|text| text.as_str())
                    .unwrap_or_default();
                eprintln!("fixture-driver: holding the turn open for '{text}'");
            }
            "prompt" => {
                let text = value
                    .get("text")
                    .and_then(|text| text.as_str())
                    .unwrap_or_default();
                // Tool events first, then the reply: the console's stream
                // ends on the message the turn completed with, the way the
                // real drivers order theirs.
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "tool_started",
                        "tool_use_id": "call-1",
                        "name": "read_files",
                        "input": {"paths": ["a.py"]}
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "tool_result",
                        "tool_use_id": "call-1",
                        "name": "read_files",
                        "text": "print(1)",
                        "is_error": false
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!("fixture heard: {text}")
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false,
                        "error_message": null
                    }),
                );
            }
            "interrupt" => emit(
                &mut stdout,
                serde_json::json!({
                    "type": "turn_completed",
                    "subtype": "interrupted",
                    "coarse": "interrupted",
                    "is_error": false
                }),
            ),
            "settings" if refuse_settings => emit(
                &mut stdout,
                serde_json::json!({
                    "type": "settings_refused",
                    "message": "fixture-driver has no model by that name"
                }),
            ),
            "settings" => eprintln!("fixture-driver: settings are not applied live"),
            "answer" if approval_scenario => {
                let choice = value
                    .get("choice")
                    .and_then(|choice| choice.as_str())
                    .unwrap_or_default();
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "text",
                        "text": format!("fixture answered: {choice}")
                    }),
                );
                emit(
                    &mut stdout,
                    serde_json::json!({
                        "type": "turn_completed",
                        "subtype": "finished",
                        "coarse": "completed",
                        "is_error": false,
                        "error_message": null
                    }),
                );
            }
            "answer" => eprintln!("fixture-driver: asks no approvals"),
            "shutdown" => break,
            other => eprintln!("fixture-driver: unknown command '{other}'"),
        }
    }
}

/// The login of the account this process was started on, if it was.
fn account_login() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("FIXTURE_ACCOUNT_HOME")?;
    Some(std::path::Path::new(&home).join("login.json"))
}

/// One of the manifest's account commands. Answers whether it worked.
fn account(command: &str) -> bool {
    let Some(login) = account_login() else {
        return false;
    };
    match command {
        "login" => {
            println!("Open https://example.invalid/sign-in to sign in.");
            std::fs::read_to_string("next-login").is_ok_and(|who| {
                let who = serde_json::json!({ "who": who.trim() });
                std::fs::write(login, who.to_string()).is_ok()
            })
        }
        "status" => {
            let who = std::fs::read_to_string(login)
                .ok()
                .and_then(|login| serde_json::from_str::<serde_json::Value>(&login).ok());
            let answer = serde_json::json!({
                "signed_in": who.is_some(),
                "identity": who.map(|who| who["who"].clone())
            });
            println!("{answer}");
            true
        }
        "logout" => std::fs::remove_file(&login).is_ok() || !login.exists(),
        _ => false,
    }
}

fn emit(stdout: &mut impl Write, value: serde_json::Value) {
    writeln!(stdout, "{value}").expect("write an event");
    stdout.flush().expect("flush an event");
}

/// Append one hook call to `hooks.jsonl` in the plugin's data folder.
fn keep_hook(method: &str, params: &serde_json::Value) {
    let Some(data) = std::env::var_os("OPENREMOTE_PLUGIN_DATA") else {
        return;
    };
    let data = std::path::PathBuf::from(data);
    let _ = std::fs::create_dir_all(&data);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(data.join("hooks.jsonl"))
    {
        let _ = writeln!(
            file,
            "{}",
            serde_json::json!({"method": method, "params": params})
        );
    }
}

/// A process plugin's program: answers `initialize`, `tools/call` and
/// `ui/request`; `ask` makes its own call to OpenRemote and waits for it.
fn plugin_rpc() {
    use serde_json::{Value, json};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut lines = stdin.lock().lines();
    let mut settings = Value::Null;
    let mut powers = Value::Null;
    while let Some(Ok(line)) = lines.next() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            // settings/changed and other notifications.
            if message["method"] == "settings/changed" {
                settings = message["params"]["settings"].clone();
            }
            if message["method"] == "call/cancelled" {
                keep_hook("call/cancelled", &message["params"]);
            }
            continue;
        };
        let params = &message["params"];
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                settings = params["settings"].clone();
                powers = params["powers"].clone();
                json!({"protocol": 1})
            }
            "tools/call" if params["name"] == "ask" => {
                emit(
                    &mut stdout,
                    json!({"jsonrpc": "2.0", "id": "ask-1", "method": "chats/list", "params": {}}),
                );
                let mut answer = Value::Null;
                for line in lines.by_ref() {
                    let Ok(line) = line else { break };
                    let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if reply["id"] == "ask-1" {
                        answer = reply;
                        break;
                    }
                }
                json!(format!("asked: {answer}"))
            }
            // Never answered: the test stops waiting.
            "tools/call" if params["name"] == "wait" => {
                keep_hook("tools/call", &json!({"id": id}));
                continue;
            }
            "tools/call" if params["name"] == "env" => json!(format!(
                "{}:{} path:{}",
                params["arguments"]["name"].as_str().unwrap_or_default(),
                std::env::var_os(params["arguments"]["name"].as_str().unwrap_or("-")).is_some(),
                std::env::var_os("PATH").is_some()
            )),
            "tools/call" => json!({"content": [{"type": "text", "text": format!(
                "echo {} token:{} powers:{} chat:{}",
                params["arguments"],
                if settings["token"].as_str().is_some_and(|t| !t.is_empty()) { "yes" } else { "no" },
                powers,
                params["chat"]["id"],
            )}]}),
            "ui/request" => json!({"pong": params["name"]}),
            // Turn hooks: the context names the words it was asked about, a
            // message saying SLOWHOOK is held, and what each hook was handed
            // is kept in the plugin's own folder.
            method @ ("chat/turn_start" | "chat/turn_end") => {
                keep_hook(method, params);
                let text = params["text"].as_str().unwrap_or_default();
                if text.contains("SLOWHOOK") {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
                if method == "chat/turn_start" {
                    json!({"context": format!("remembered about: {text}")})
                } else {
                    json!({})
                }
            }
            // Tool hooks: FORBID in a command stops it, BIG in an output is
            // made small, NOTE is answered with a note, and SLOWBOTH with both
            // after a while.
            method @ ("chat/session_start" | "chat/tool_start" | "chat/tool_end") => {
                keep_hook(method, params);
                let output = params["output"].as_str().unwrap_or_default();
                match method {
                    "chat/session_start" => {
                        json!({"context": format!("opening words, {}", params["source"].as_str().unwrap_or_default())})
                    }
                    "chat/tool_start" if params["tool"]["input"].to_string().contains("FORBID") => {
                        json!({"deny": "not that one"})
                    }
                    "chat/tool_end" if output.contains("SLOWBOTH") => {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                        json!({"output": "small", "context": "noted"})
                    }
                    "chat/tool_end" if output.contains("BIG") => json!({"output": "small"}),
                    "chat/tool_end" if output.contains("NOTE") => json!({"context": "noted"}),
                    _ => json!({}),
                }
            }
            other => {
                emit(
                    &mut stdout,
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no {other}")}}),
                );
                continue;
            }
        };
        emit(
            &mut stdout,
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        );
    }
}
