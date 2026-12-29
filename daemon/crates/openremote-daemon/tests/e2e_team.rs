//! Agent teams: a chat's agent starts other chats as workers on any
//! harness, hears back from them, and stays inside the user's limits. The
//! fixture agent stands in for every harness; the tools are called as the
//! chat's MCP server calls them.

mod common;

use common::*;
use serde_json::{Value, json};

async fn chat(daemon: &TestDaemon, harness: &str, ws: &tempfile::TempDir) -> String {
    let created = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": format!("t-create-{}", uuid::Uuid::new_v4()), "harness": harness, "workspace": ws.path()})),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let id = created.body["id"].as_str().expect("session id").to_string();
    until_status(daemon, &id, &["idle"]).await;
    id
}

/// One team tool, as the chat's MCP server calls it: (is it an error, text).
async fn tool(daemon: &TestDaemon, chat: &str, name: &str, arguments: Value) -> (bool, String) {
    let reply = call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/agents/call"),
        Some(json!({"name": name, "arguments": arguments})),
    )
    .await;
    assert_eq!(reply.status, 200, "raw: {}", reply.raw);
    (
        reply.body["isError"].as_bool().unwrap_or(false),
        reply.body["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    )
}

/// The same call from outside the chat's own turn: a person or a script at
/// a terminal (`rma-cli team`).
async fn tool_from_a_terminal(
    daemon: &TestDaemon,
    chat: &str,
    name: &str,
    arguments: Value,
) -> (bool, String) {
    let reply = call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/agents/call"),
        Some(json!({"name": name, "arguments": arguments, "outside_turn": true})),
    )
    .await;
    assert_eq!(reply.status, 200, "raw: {}", reply.raw);
    (
        reply.body["isError"].as_bool().unwrap_or(false),
        reply.body["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    )
}

/// The id a spawn answers with: the first line is its JSON.
fn spawned(text: &str) -> String {
    let info: Value =
        serde_json::from_str(text.lines().next().unwrap_or("")).expect("a JSON first line");
    info["agent"].as_str().expect("agent id").to_string()
}

async fn session(daemon: &TestDaemon, id: &str) -> Value {
    call(daemon, "GET", &format!("/sessions/{id}"), None)
        .await
        .body
}

fn user_messages(events: &[(u64, Value)]) -> Vec<Value> {
    events
        .iter()
        .filter(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "user")
        .map(|(_, e)| e["message"].clone())
        .collect()
}

#[tokio::test]
async fn a_worker_on_another_harness_reports_and_wakes_an_idle_lead() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;

    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "say hello", "title": "Hello worker"}),
    )
    .await;
    assert!(!error, "{text}");
    let worker = spawned(&text);

    // The worker is a chat of the tree, under the lead, on the other harness.
    let w = session(&daemon, &worker).await;
    assert_eq!(w["harness"], "codex");
    assert_eq!(w["title"], "Hello worker");
    assert_eq!(w["parent"]["chat"], lead.as_str());
    assert_eq!(w["parent"]["depth"], 1);
    let events = until_count(
        &daemon,
        &format!("/sessions/{worker}/events"),
        "message.added",
        2,
    )
    .await;
    let brief = &user_messages(&events)[0];
    assert_eq!(brief["origin"]["kind"], "agent");
    assert_eq!(brief["origin"]["chat"], lead.as_str());
    let words = brief["text"].as_str().unwrap();
    assert!(
        words.starts_with("You are a worker in an OpenRemote team"),
        "{words}"
    );
    assert!(words.ends_with("Task:\nsay hello"), "{words}");

    // Its final message reaches the idle lead at once, as a message from the
    // agent - and the lead's harness read it behind the line saying so.
    let lead_events = until_count(
        &daemon,
        &format!("/sessions/{lead}/events"),
        "message.added",
        2,
    )
    .await;
    let report = &user_messages(&lead_events)[0];
    assert_eq!(report["origin"]["chat"], worker.as_str());
    assert_eq!(report["origin"]["report"], true);
    let body = report["text"].as_str().unwrap();
    assert!(
        body.starts_with("Report from your worker \"Hello worker\""),
        "{body}"
    );
    assert!(body.contains("finished its turn"), "{body}");
    let reply = lead_events
        .iter()
        .find(|(_, e)| kind(e) == "message.added" && e["message"]["role"] == "assistant")
        .map(|(_, e)| e["message"]["text"].as_str().unwrap().to_string())
        .expect("the lead answered");
    assert!(
        reply.starts_with("done: [Message from agent \"Hello worker\", not from the user]"),
        "{reply}"
    );
}

#[tokio::test]
async fn a_wait_takes_the_report_and_nothing_is_queued_for_it() {
    let daemon = start_daemon(&[]).await;
    // The lead's turn stays open on a pending approval while its worker works.
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-lead-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    // Each process reads its scenario as it starts: the worker's is slow.
    std::fs::write(ws.path().join("fixture-scenario"), "slow").unwrap();

    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "claude", "brief": "say hello", "title": "Slow worker"}),
    )
    .await;
    assert!(!error, "{text}");
    let worker = spawned(&text);

    let (error, answer) = tool(&daemon, &lead, "agents_wait", json!({"timeout_s": 25})).await;
    assert!(!error, "{answer}");
    assert!(
        answer.contains("Report from your worker \"Slow worker\""),
        "{answer}"
    );
    assert!(answer.contains("say hello"), "{answer}");
    assert!(answer.contains(&worker), "{answer}");

    // The wait had it: the lead's queue holds nothing, and once its own
    // turn is answered it has had exactly that one turn.
    assert!(session(&daemon, &lead).await["queue"].is_null());
    let decisions = call(&daemon, "GET", &format!("/sessions/{lead}/decisions"), None).await;
    let decision = decisions.body[0]["id"].as_str().unwrap().to_string();
    let answered = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "t-lead-allow", "choice": "allow"})),
    )
    .await;
    assert_eq!(answered.status, 200, "raw: {}", answered.raw);
    let after = until_status(&daemon, &lead, &["idle"]).await;
    assert_eq!(after["next_turn"], 1, "{after}");
    assert!(after["queue"].is_null(), "{after}");
}

/// The user's queued message is not kept behind a lead's long wait.
#[tokio::test]
async fn a_message_queued_for_the_lead_ends_its_wait() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-lead-busy", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!error, "{text}");
    assert!(text.contains("End your turn"), "{text}");
    until_status(&daemon, &spawned(&text), &["working"]).await;

    let started = std::time::Instant::now();
    let queue = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let queued = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/queue"),
            Some(json!({"request_id": "t-lead-queue", "text": "one more thing"})),
        )
        .await;
        assert_eq!(queued.status, 200, "raw: {}", queued.raw);
    };
    let ((error, answer), ()) = tokio::join!(
        tool(&daemon, &lead, "agents_wait", json!({"timeout_s": 40})),
        queue
    );
    assert!(!error, "{answer}");
    assert!(answer.contains("a message is queued for you"), "{answer}");
    assert!(answer.contains("1 working"), "{answer}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
}

#[tokio::test]
async fn the_users_limits_and_the_team_boundary_hold() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"max_depth": 1, "max_children": 1})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);

    // Refusals say what to do instead.
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "x", "workspace": "elsewhere"}),
    )
    .await;
    assert!(error && text.contains("inherit"), "{text}");
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "x", "permission": "bypassPermissions"}),
    )
    .await;
    assert!(error && text.contains("Leave permission out"), "{text}");

    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "first", "title": "One"}),
    )
    .await;
    assert!(!error, "{text}");
    let worker = spawned(&text);
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "second"}),
    )
    .await;
    // It names the tools the lead is listed: the compact pair by default.
    assert!(
        error && text.contains("agents_act(action:\"stop\")") && !text.contains("agents_stop"),
        "{text}"
    );

    // One level deep: the worker can only report up, and may not start more.
    let tools = call(
        &daemon,
        "GET",
        &format!("/sessions/{worker}/agents/tools"),
        None,
    )
    .await;
    let names: Vec<&str> = tools.body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["agents_report"]);
    let (error, text) = tool(
        &daemon,
        &worker,
        "agents_spawn",
        json!({"harness": "codex", "brief": "more"}),
    )
    .await;
    assert!(error && text.contains("cannot start workers"), "{text}");

    // Nobody outside a team is in it: a worker cannot read its lead, and a
    // lead cannot read a chat that is not its own.
    let (error, text) = tool(&daemon, &worker, "agents_read", json!({"agent": lead})).await;
    assert!(error && text == "no such agent in your team", "{text}");
    let stranger = chat(&daemon, "claude", &ws).await;
    let (error, text) = tool(&daemon, &lead, "agents_read", json!({"agent": stranger})).await;
    assert!(error && text == "no such agent in your team", "{text}");

    // The team's own reading works: the worker's final message, by its id.
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_read",
        json!({"agent": &worker[..8], "tail": 1}),
    )
    .await;
    assert!(!error && text.contains("Chat \"One\""), "{text}");

    // Stopping the lead takes down the worker still running under it.
    until_status(&daemon, &worker, &["idle"]).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/stop"),
        Some(json!({"request_id": "t-stop-lead"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    until_status(&daemon, &worker, &["stopped"]).await;
}

/// A depth-limited worker should get only the sibling tools it can use.
#[tokio::test]
async fn a_leaf_can_find_and_message_siblings_when_allowed() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let daemon = start_daemon(&[]).await;
    let set_classic = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"compact_tools": false})),
    )
    .await;
    assert_eq!(set_classic.status, 200, "raw: {}", set_classic.raw);
    std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"max_depth": 1, "sideways": true})),
    )
    .await;
    assert_eq!(set.status, 200, "{}", set.raw);
    let mut workers = Vec::new();
    for title in ["First", "Second"] {
        let (error, text) = tool(
            &daemon,
            &lead,
            "agents_spawn",
            json!({"harness": "claude", "brief": "say hello", "title": title}),
        )
        .await;
        assert!(!error, "{text}");
        workers.push(spawned(&text));
    }
    let (worker, sibling) = (&workers[0], &workers[1]);
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
        .args(["mcp-chat", "--session", worker, "--port"])
        .arg(daemon.addr.port().to_string())
        .arg("--data-dir")
        .arg(daemon.data_dir())
        .arg("--staged")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    for (id, method, params) in [
        (1, "initialize", json!({})),
        (2, "tools/list", json!({})),
        (3, "tools/call", json!({"name": "agents_list"})),
        (
            4,
            "tools/call",
            json!({"name": "agents_message", "arguments": {
                "agent": sibling, "text": "sibling handoff"
            }}),
        ),
    ] {
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
        let line = tokio::time::timeout(std::time::Duration::from_secs(15), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        match id {
            2 => {
                let names = reply["result"]["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| {
                        t["name"]
                            .as_str()
                            .filter(|name| name.starts_with("agents_"))
                    })
                    .collect::<Vec<_>>();
                assert_eq!(names, ["agents_list", "agents_report", "agents_message"]);
            }
            3 => assert!(
                reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains(sibling),
                "{reply}"
            ),
            4 => assert_ne!(reply["result"]["isError"], true, "{reply}"),
            _ => {}
        }
    }
    let events = until_count(
        &daemon,
        &format!("/sessions/{sibling}/events"),
        "message.added",
        4,
    )
    .await;
    let messages = user_messages(&events);
    assert_eq!(messages[1]["text"], "sibling handoff");
    assert_eq!(messages[1]["origin"]["chat"], worker.as_str());
    for action in ["agents_read", "agents_stop"] {
        let (error, text) = tool(&daemon, worker, action, json!({"agent": sibling})).await;
        assert!(error && text.contains("no such agent"), "{text}");
    }
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"sideways": false})),
    )
    .await;
    assert_eq!(set.status, 200, "{}", set.raw);
    let (error, text) = tool(
        &daemon,
        worker,
        "agents_message",
        json!({"agent": sibling, "text": "no longer allowed"}),
    )
    .await;
    assert!(error && text.contains("no such agent"), "{text}");
}

#[tokio::test]
async fn discovery_and_unsolicited_reports_are_compact_but_details_remain_available() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let (error, catalog) = tool(&daemon, &lead, "agents_harnesses", json!({})).await;
    assert!(
        !error && catalog.contains("- claude") && catalog.contains("- codex"),
        "{catalog}"
    );
    assert!(!catalog.contains("models:"), "{catalog}");
    assert!(catalog.contains(", limit: "), "{catalog}");
    let (error, catalog) = tool(
        &daemon,
        &lead,
        "agents_harnesses",
        json!({"harness": "codex"}),
    )
    .await;
    assert!(
        !error && catalog.contains("- codex") && catalog.contains("models:"),
        "{catalog}"
    );
    assert!(!catalog.contains("- claude"), "{catalog}");

    let brief = format!("EARLY DATA {} final conclusion", "x".repeat(7_000));
    let (error, result) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "claude", "brief": brief, "title": "Compact worker"}),
    )
    .await;
    assert!(!error, "{result}");
    let worker = spawned(&result);
    let events = until_count(
        &daemon,
        &format!("/sessions/{lead}/events"),
        "message.added",
        2,
    )
    .await;
    let reports = user_messages(&events);
    let report = reports[0]["text"].as_str().unwrap();
    assert!(
        report.chars().count() < 4_350,
        "report was {} characters",
        report.chars().count()
    );
    assert!(
        report.contains("final conclusion")
            && report.contains("agents_query(action:\"read\", agent:"),
        "{report}"
    );
    assert!(!report.contains("EARLY DATA"));
    let (error, detail) = tool(
        &daemon,
        &lead,
        "agents_read",
        json!({"agent": worker, "before": 3, "tail": 1}),
    )
    .await;
    assert!(report.contains("before:3, tail:1"), "{report}");
    assert!(!error && detail.contains("EARLY DATA") && detail.contains("final conclusion"));
}

/// OpenRemote's MCP server, as a chat's harness starts it, lists the team
/// tools that chat can use and runs them through the daemon.
#[tokio::test]
async fn a_chats_mcp_server_carries_only_the_team_tools_it_can_use() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let daemon = start_daemon(&[]).await;
    // The server reads the token from the data folder, as a harness's does.
    std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let (error, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "x", "title": "One"}),
    )
    .await;
    assert!(!error, "{text}");
    let worker = spawned(&text);

    async fn tools_of(daemon: &TestDaemon, chat: &str, call_list: bool) -> (Vec<String>, String) {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
            .args([
                "mcp-chat",
                "--session",
                chat,
                "--port",
                &daemon.addr.port().to_string(),
                "--data-dir",
            ])
            .arg(daemon.data_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut rpc = async |id: u64, method: &str, params: Value| -> Value {
            let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            stdin
                .write_all(format!("{frame}\n").as_bytes())
                .await
                .unwrap();
            stdin.flush().await.unwrap();
            let line = tokio::time::timeout(std::time::Duration::from_secs(60), lines.next_line())
                .await
                .expect("the server answers")
                .unwrap()
                .unwrap();
            serde_json::from_str(&line).unwrap()
        };
        rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"})).await;
        let listed = rpc(2, "tools/list", json!({})).await;
        let names = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect();
        let called = if call_list {
            let answer = rpc(
                3,
                "tools/call",
                json!({"name": "agents_list", "arguments": {}}),
            )
            .await;
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        } else {
            String::new()
        };
        (names, called)
    }

    // Default compact mode: lead sees only agents_query + agents_act (2 tools instead of 7).
    let (compact_names, compact_listing) = tools_of(&daemon, &lead, true).await;
    assert!(
        compact_names.contains(&"agents_query".to_string())
            && compact_names.contains(&"agents_act".to_string()),
        "{compact_names:?}"
    );
    assert!(
        !compact_names.contains(&"agents_spawn".to_string())
            && !compact_names.contains(&"agents_report".to_string()),
        "{compact_names:?}"
    );
    assert!(compact_listing.contains("\"One\""), "{compact_listing}");
    // A worker that may lead workers of its own keeps its note tool beside
    // the pair, so a note runs without asking, as a leaf's does.
    let (names, _) = tools_of(&daemon, &worker, false).await;
    for wanted in ["agents_query", "agents_act", "agents_report"] {
        assert!(names.contains(&wanted.to_string()), "{names:?}");
    }

    // Classic 8-tool surface when compact_tools is turned off.
    let set_classic = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"compact_tools": false})),
    )
    .await;
    assert_eq!(set_classic.status, 200, "raw: {}", set_classic.raw);

    let (names, listing) = tools_of(&daemon, &lead, true).await;
    for wanted in [
        "agents_harnesses",
        "agents_spawn",
        "agents_list",
        "agents_read",
        "agents_wait",
        "agents_message",
        "agents_stop",
    ] {
        assert!(names.contains(&wanted.to_string()), "{names:?}");
    }
    assert!(!names.contains(&"agents_report".to_string()), "{names:?}");
    assert!(listing.contains("\"One\""), "{listing}");

    // One level down and the user's depth is 2: the worker may still start
    // workers and may report up.
    let (names, _) = tools_of(&daemon, &worker, false).await;
    assert!(names.contains(&"agents_report".to_string()), "{names:?}");
    assert!(names.contains(&"agents_spawn".to_string()), "{names:?}");

    // Turned off, nothing is listed.
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"tools": false})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    let (names, _) = tools_of(&daemon, &lead, false).await;
    assert!(names.iter().all(|n| !n.starts_with("agents_")), "{names:?}");
}

/// A Claude chat's server is staged: the tools that manage workers are
/// listed once the chat has one, and the server says the list changed the
/// moment it does, so the next request carries them.
#[tokio::test]
async fn a_staged_server_lists_the_manage_tools_once_the_chat_has_a_worker() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let daemon = start_daemon(&[]).await;
    let set_classic = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"compact_tools": false})),
    )
    .await;
    assert_eq!(set_classic.status, 200, "raw: {}", set_classic.raw);
    std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let gates = call(
        &daemon,
        "GET",
        &format!("/sessions/{lead}/tools/gates"),
        None,
    )
    .await;
    assert_eq!(
        gates.body,
        json!({"browser": false, "team": false}),
        "{}",
        gates.raw
    );

    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
        .args([
            "mcp-chat",
            "--session",
            &lead,
            "--port",
            &daemon.addr.port().to_string(),
            "--data-dir",
        ])
        .arg(daemon.data_dir())
        .arg("--staged")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    // Every line up to and including the answer to `id`.
    let mut rpc = async |id: u64, method: &str, params: Value| -> Vec<Value> {
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        let mut seen = Vec::new();
        loop {
            let line = tokio::time::timeout(std::time::Duration::from_secs(60), lines.next_line())
                .await
                .expect("the server answers")
                .unwrap()
                .unwrap();
            let value: Value = serde_json::from_str(&line).unwrap();
            let done = value["id"] == json!(id);
            seen.push(value);
            if done {
                return seen;
            }
        }
    };
    let names = |lines: &[Value]| -> Vec<String> {
        lines.last().unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let hello = rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"})).await;
    assert_eq!(
        hello[0]["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    let before = names(&rpc(2, "tools/list", json!({})).await);
    assert!(before.contains(&"agents_spawn".to_string()), "{before:?}");
    assert!(!before.contains(&"agents_wait".to_string()), "{before:?}");

    let spawned_lines = rpc(
        3,
        "tools/call",
        json!({"name": "agents_spawn", "arguments": {"harness": "codex", "brief": "x", "title": "One"}}),
    )
    .await;
    assert!(
        spawned_lines.last().unwrap()["result"]["isError"].is_null(),
        "{spawned_lines:?}"
    );
    // The change comes right after the answer, before anything else is asked.
    let changed = rpc(4, "ping", json!({})).await;
    assert_eq!(
        changed[0]["method"], "notifications/tools/list_changed",
        "{changed:?}"
    );
    let after = names(&rpc(5, "tools/list", json!({})).await);
    for wanted in [
        "agents_list",
        "agents_read",
        "agents_wait",
        "agents_message",
        "agents_stop",
    ] {
        assert!(after.contains(&wanted.to_string()), "{after:?}");
    }
    let gates = call(
        &daemon,
        "GET",
        &format!("/sessions/{lead}/tools/gates"),
        None,
    )
    .await;
    assert_eq!(gates.body["team"], true, "{}", gates.raw);
}

/// A chat's MCP server as its App runs it: newline-delimited JSON-RPC over
/// stdio, read one frame at a time, in the order the server writes them.
struct ChatServer {
    _child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl ChatServer {
    async fn start(daemon: &TestDaemon, chat: &str) -> Self {
        use tokio::io::AsyncBufReadExt;
        std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
            .args(["mcp-chat", "--session", chat, "--port"])
            .arg(daemon.addr.port().to_string())
            .arg("--data-dir")
            .arg(daemon.data_dir())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut server = Self {
            _child: child,
            stdin,
            lines,
        };
        server
            .send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}))
            .await;
        let hello = server.next(std::time::Duration::from_secs(30)).await;
        assert_eq!(hello.map(|h| h["id"].clone()), Some(json!(1)));
        server
    }

    async fn send(&mut self, frame: Value) {
        use tokio::io::AsyncWriteExt;
        self.stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
        self.stdin.flush().await.unwrap();
    }

    /// The next frame the server writes, or None when it writes nothing
    /// within `limit`.
    async fn next(&mut self, limit: std::time::Duration) -> Option<Value> {
        let line = tokio::time::timeout(limit, self.lines.next_line())
            .await
            .ok()?
            .unwrap()?;
        Some(serde_json::from_str(&line).unwrap())
    }
}

/// The server answers each request as it can: a wait that runs for
/// seconds holds up nothing else the App asks meanwhile (Apps run reading
/// tools side by side).
#[tokio::test]
async fn a_chats_mcp_server_answers_other_requests_while_a_wait_runs() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    let mut server = ChatServer::start(&daemon, &lead).await;
    server
        .send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "agents_query", "arguments": {"action": "wait", "timeout_s": 10}}}))
        .await;
    server
        .send(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "agents_query", "arguments": {"action": "list"}}}))
        .await;
    server
        .send(json!({"jsonrpc": "2.0", "id": 5, "method": "ping"}))
        .await;
    let mut answered = Vec::new();
    while answered.len() < 2 {
        let frame = server
            .next(std::time::Duration::from_secs(5))
            .await
            .expect("the list and the ping are answered while the wait runs");
        answered.push(frame);
    }
    let ids: Vec<Value> = answered.iter().map(|f| f["id"].clone()).collect();
    assert!(
        ids.contains(&json!(4)) && ids.contains(&json!(5)),
        "{answered:?}"
    );
    let listed = answered.iter().find(|f| f["id"] == 4).unwrap();
    assert!(
        listed["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Held worker"),
        "{listed}"
    );
    // The wait still ends with the report it waited for.
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    let waited = server
        .next(std::time::Duration::from_secs(30))
        .await
        .expect("the wait answers");
    assert_eq!(waited["id"], 3, "{waited}");
    assert!(
        waited["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Report from your worker \"Held worker\""),
        "{waited}"
    );
}

/// A wait the App cancelled (the user interrupted the lead) is dropped:
/// it takes no report, the report reaches the lead the usual way, and the
/// cancelled request gets no answer.
#[tokio::test]
async fn a_cancelled_wait_leaves_the_report_for_the_lead() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    let mut server = ChatServer::start(&daemon, &lead).await;
    server
        .send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "agents_query", "arguments": {"action": "wait", "timeout_s": 25}}}))
        .await;
    // The daemon has the wait before the App gives up on it.
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    server
        .send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 3, "reason": "interrupted"}}))
        .await;
    // Nothing says when the daemon has let the wait go, so the test gives
    // the closed request a moment to reach it before the report exists.
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_status(&daemon, &worker, &["idle"]).await;

    // The idle lead is woken with the report, as if no wait had run.
    let events = until_count(
        &daemon,
        &format!("/sessions/{lead}/events"),
        "message.added",
        1,
    )
    .await;
    let report = user_messages(&events)
        .into_iter()
        .find(|m| m["origin"]["report"] == true)
        .expect("the report reached the lead");
    assert_eq!(report["origin"]["chat"], worker.as_str());
    // And the cancelled wait never answers.
    let late = server.next(std::time::Duration::from_secs(1)).await;
    assert!(late.is_none(), "{late:?}");
}

/// A worker start the App cancels (the user interrupted the lead) is let
/// finish: the worker runs under its lead, and the cancelled request gets
/// no answer.
#[tokio::test]
async fn a_cancelled_worker_start_still_finishes() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();
    let mut server = ChatServer::start(&daemon, &lead).await;
    server
        .send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "agents_act", "arguments": {"action": "spawn", "harness": "codex", "brief": "slow start", "title": "Slow worker"}}}))
        .await;
    let held = ws.path().join("fixture-start-held");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !held.is_file() {
        assert!(
            std::time::Instant::now() < deadline,
            "the start never began"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    server
        .send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 3, "reason": "interrupted"}}))
        .await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();

    // The start finishes: the worker is there, under its lead, and running.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let sessions = call(&daemon, "GET", "/sessions", None).await.body;
        let started = sessions.as_array().into_iter().flatten().any(|s| {
            s["title"] == "Slow worker"
                && s["parent"]["chat"] == lead.as_str()
                && matches!(s["status"].as_str(), Some("idle" | "working"))
        });
        if started {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the worker never started: {sessions}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    // And the App, which gave up on the start, hears nothing of it.
    let late = server.next(std::time::Duration::from_secs(2)).await;
    assert!(late.is_none(), "{late:?}");
}

/// A line that is not UTF-8 is skipped like any other line the server
/// cannot read: the server stays up and answers the next request.
#[tokio::test]
async fn a_chats_mcp_server_skips_a_line_that_is_not_utf8() {
    use tokio::io::AsyncWriteExt;
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let mut server = ChatServer::start(&daemon, &lead).await;
    server.stdin.write_all(b"\xff\xfe\n").await.unwrap();
    server
        .send(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}))
        .await;
    let pong = server
        .next(std::time::Duration::from_secs(5))
        .await
        .expect("the server answers after the unreadable line");
    assert_eq!(pong["id"], 2, "{pong}");
    assert_eq!(pong["result"], json!({}), "{pong}");
}

#[tokio::test]
async fn compact_team_tools_support_idempotent_spawn_worktree_diff_clean_and_lifecycle() {
    let daemon = start_daemon(&[]).await;
    let repo_dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(repo_dir.path())
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    std::fs::write(repo_dir.path().join("README.md"), "base\n").unwrap();
    std::fs::write(repo_dir.path().join(".gitignore"), FIXTURE_IGNORES).unwrap();
    git(&["add", "README.md", ".gitignore"]);
    git(&["commit", "-m", "initial"]);

    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-wt-lead-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": repo_dir.path(),
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["idle"]).await;

    // 1. Spawn a worker in an isolated git worktree with an idempotent start_id.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "codex",
            "workspace": "worktree",
            "branch": "feat/worker-one",
            "start_id": "idem-1",
            "title": "Worktree worker",
            "brief": "edit a file in your own worktree"
        }),
    )
    .await;
    assert!(!err, "{text}");
    let info: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(info["workspace_mode"], "worktree");
    assert_eq!(info["branch"], "feat/worker-one");
    let worker = info["agent"].as_str().unwrap().to_string();
    let wt_path = std::path::PathBuf::from(info["workspace"].as_str().unwrap());
    assert!(wt_path.is_dir(), "worktree should exist at {wt_path:?}");
    assert_ne!(wt_path, repo_dir.path());

    // 2. Replaying the same start_id returns the exact same worker without spawning a duplicate.
    let (err, replay_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "codex",
            "workspace": "worktree",
            "start_id": "idem-1",
            "brief": "edit a file in your own worktree"
        }),
    )
    .await;
    assert!(!err, "{replay_text}");
    let replay: Value = serde_json::from_str(&replay_text).unwrap();
    assert_eq!(replay["agent"], worker);
    assert_eq!(replay["replayed"], true);

    // Wait for worker's first turn to settle, then modify a file in its worktree.
    until_status(&daemon, &worker, &["idle"]).await;
    std::fs::write(wt_path.join("worker_file.txt"), "hello from worktree\n").unwrap();

    // 3. Inspect diff via agents_query and HTTP route.
    let (err, diff_text) = tool(
        &daemon,
        &lead,
        "agents_query",
        json!({"action": "diff", "agent": worker, "stat": true}),
    )
    .await;
    assert!(!err, "{diff_text}");
    assert!(diff_text.contains("feat/worker-one"), "{diff_text}");
    assert!(diff_text.contains("worker_file.txt"), "{diff_text}");
    // A file git does not track yet counts in the stat, not only in the status.
    assert!(diff_text.contains("worker_file.txt |"), "{diff_text}");
    assert!(diff_text.contains("?? worker_file.txt"), "{diff_text}");

    // The full diff shows what the new file says.
    let (err, full_diff) = tool(
        &daemon,
        &lead,
        "agents_query",
        json!({"action": "diff", "agent": worker}),
    )
    .await;
    assert!(!err, "{full_diff}");
    assert!(full_diff.contains("+hello from worktree"), "{full_diff}");
    // Looking did not stage it: the worktree's own index is as it was.
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&wt_path)
        .args(["status", "--porcelain"])
        .output()
        .expect("git runs");
    assert_eq!(
        String::from_utf8_lossy(&status.stdout).trim(),
        "?? worker_file.txt"
    );

    let http_diff = call(
        &daemon,
        "GET",
        &format!("/sessions/{lead}/team/diff/{worker}?stat=true"),
        None,
    )
    .await;
    assert_eq!(http_diff.status, 200, "{}", http_diff.raw);
    assert_eq!(http_diff.body["branch"], "feat/worker-one");

    // 4. Clean removes the worktree directory while preserving the branch; stop + resume works.
    let (err, stop_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "stop", "agent": worker}),
    )
    .await;
    assert!(!err, "{stop_text}");
    until_status(&daemon, &worker, &["stopped"]).await;

    // The worker never committed its file: a clean would discard it, so it
    // is refused, by the tool and by the console's route alike.
    let (err, refused) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(err, "{refused}");
    assert!(refused.contains("1 uncommitted change(s)"), "{refused}");
    assert!(wt_path.join("worker_file.txt").is_file(), "{refused}");
    let http_refused = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/team/clean/{worker}"),
        None,
    )
    .await;
    assert_eq!(http_refused.status, 409, "{}", http_refused.raw);
    assert_eq!(http_refused.body["code"], "uncommitted_changes");
    assert_eq!(http_refused.body["uncommitted"], 1);
    assert!(wt_path.join("worker_file.txt").is_file());

    // Forced, it goes, and says what it discarded.
    let (err, clean_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker, "force": true}),
    )
    .await;
    assert!(!err, "{clean_text}");
    assert!(!wt_path.exists(), "worktree folder should be removed");
    assert!(
        clean_text.contains("1 uncommitted change(s) discarded"),
        "{clean_text}"
    );
    assert!(
        clean_text.contains("branch feat/worker-one preserved"),
        "{clean_text}"
    );

    // A second clean finds nothing left to do, and the list says so too.
    let (err, again) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(!err, "{again}");
    assert!(again.contains("already removed"), "{again}");
    let (err, list) = tool(&daemon, &lead, "agents_query", json!({"action": "list"})).await;
    assert!(!err, "{list}");
    assert!(
        list.contains("[worktree removed, branch feat/worker-one]"),
        "{list}"
    );
}

#[tokio::test]
async fn cleaning_an_idle_worker_stops_it_and_takes_its_worktree_whole() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-idle-clean-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": repo.path(),
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["idle"]).await;

    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "codex",
            "workspace": "worktree",
            "title": "Idle worker",
            "brief": "nothing to change"
        }),
    )
    .await;
    assert!(!err, "{text}");
    let info: Value = serde_json::from_str(&text).unwrap();
    let worker = info["agent"].as_str().unwrap().to_string();
    let wt_path = std::path::PathBuf::from(info["workspace"].as_str().unwrap());
    // Its turn is over, and its App still runs in the worktree.
    until_status(&daemon, &worker, &["idle"]).await;

    let (err, clean_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(!err, "{clean_text}");
    assert!(
        clean_text.contains("the worker was stopped first"),
        "{clean_text}"
    );
    assert!(
        !wt_path.exists(),
        "{wt_path:?} should be gone: {clean_text}"
    );
    assert_eq!(session(&daemon, &worker).await["status"], "stopped");
    // Git no longer lists the worktree, and nothing half-deleted is left.
    let listed = std::process::Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["worktree", "list", "--porcelain"])
        .output()
        .expect("git runs");
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert_eq!(listed.matches("worktree ").count(), 1, "{listed}");
    let leftovers: Vec<_> = std::fs::read_dir(wt_path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn agents_query_wait_all_collects_parallel_workers() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-wait-all-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    std::fs::write(ws.path().join("fixture-scenario"), "slow").unwrap();

    let (err, t1) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "one", "title": "Alpha"}),
    )
    .await;
    assert!(!err, "{t1}");
    let (err, t2) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "brief": "two", "title": "Beta"}),
    )
    .await;
    assert!(!err, "{t2}");

    let (err, answer) = tool(
        &daemon,
        &lead,
        "agents_query",
        json!({"action": "wait", "wait_mode": "all", "timeout_s": 25}),
    )
    .await;
    assert!(!err, "{answer}");
    assert!(
        answer.contains("Alpha") && answer.contains("Beta"),
        "{answer}"
    );
    assert!(answer.contains("2 report(s):"), "{answer}");
}

/// What the fixture agent leaves in the folder it runs in: not work a
/// worker did, so a test repository ignores it. The scenario file is one a
/// test may commit.
const FIXTURE_IGNORES: &str = "fixture-*\n!fixture-scenario\n";

/// A git repository in a temporary folder, with one commit of `files`.
fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    std::fs::write(dir.path().join(".gitignore"), FIXTURE_IGNORES).unwrap();
    for (path, text) in files {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    git(&["add", "-A"]);
    git(&["commit", "-m", "initial"]);
    dir
}

#[tokio::test]
async fn a_worktree_worker_starts_where_its_lead_works_and_cleans_up_whole() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n"), ("packages/web/app.txt", "v1\n")]);
    let lead_ws = repo.path().join("packages").join("web");
    // The lead has changed a file it has not committed.
    std::fs::write(lead_ws.join("app.txt"), "v2, not committed\n").unwrap();
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-sub-lead-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": lead_ws,
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["idle"]).await;

    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "codex",
            "workspace": "worktree",
            "start_id": "sub-1",
            "title": "Subfolder worker",
            "brief": "look at app.txt"
        }),
    )
    .await;
    assert!(!err, "{text}");
    let info: Value = serde_json::from_str(&text).unwrap();
    let worker = info["agent"].as_str().unwrap().to_string();

    // It starts in the same subfolder of its own worktree, at the commit.
    let start = std::path::PathBuf::from(info["workspace"].as_str().unwrap());
    assert!(
        start.ends_with(std::path::Path::new("packages").join("web")),
        "{start:?}"
    );
    // (Git may check the file out with CRLF line ends on Windows.)
    let checked_out = std::fs::read_to_string(start.join("app.txt")).unwrap();
    assert_eq!(checked_out.trim_end(), "v1");
    let w = session(&daemon, &worker).await;
    assert_eq!(
        std::path::PathBuf::from(w["workspace"].as_str().unwrap()),
        start
    );
    // The lead hears that its uncommitted change is not in the worktree.
    let note = info["note"].as_str().unwrap_or_default();
    assert!(note.contains("uncommitted"), "{text}");

    until_status(&daemon, &worker, &["idle"]).await;
    let (err, stop_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "stop", "agent": worker}),
    )
    .await;
    assert!(!err, "{stop_text}");
    until_status(&daemon, &worker, &["stopped"]).await;

    // A retry of the same start says the worker it already started has stopped.
    let (err, replay_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "codex",
            "workspace": "worktree",
            "start_id": "sub-1",
            "brief": "look at app.txt"
        }),
    )
    .await;
    assert!(!err, "{replay_text}");
    let replay: Value = serde_json::from_str(&replay_text).unwrap();
    assert_eq!(replay["agent"], worker);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["status"], "stopped", "{replay_text}");

    // Cleaning removes the whole worktree, not only the folder it started in.
    let (err, clean_text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(!err, "{clean_text}");
    let root = start.parent().unwrap().parent().unwrap();
    assert!(!root.exists(), "{root:?} should be gone: {clean_text}");
}

#[tokio::test]
async fn a_wait_from_outside_the_leads_turn_waits_for_the_report() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    // The lead is idle: the wait comes from a script or a terminal.
    let lead = chat(&daemon, "claude", &ws).await;
    // The worker's turn runs until the test releases it.
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    let release = async {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    };
    let ((err, answer), ()) = tokio::join!(
        tool(
            &daemon,
            &lead,
            "agents_query",
            json!({"action": "wait", "timeout_s": 25})
        ),
        release
    );
    assert!(!err, "{answer}");
    assert!(
        answer.contains("Report from your worker \"Held worker\""),
        "{answer}"
    );
    // The wait took the report: the idle lead was not woken for it.
    let after = session(&daemon, &lead).await;
    assert!(after["queue"].is_null(), "{after}");
    assert_eq!(after["next_turn"].as_u64().unwrap_or(0), 0, "{after}");
}

/// A worker in a worktree of a project's repository still works on that
/// project: its App is handed the project's MCP servers, as its lead's is.
#[tokio::test]
async fn a_worktree_worker_gets_its_projects_mcp_servers() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let project = call(
        &daemon,
        "POST",
        "/projects",
        Some(json!({"request_id": uuid::Uuid::new_v4().to_string(), "folders": [repo.path()]})),
    )
    .await;
    assert_eq!(project.status, 201, "{}", project.raw);
    let machines = call(&daemon, "GET", "/machines", None).await;
    let machine = machines
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["machine"]["this_machine"] == true)
        .unwrap()["machine"]["id"]
        .clone();
    let added = call(
        &daemon,
        "POST",
        "/mcp-servers",
        Some(json!({
            "request_id": uuid::Uuid::new_v4().to_string(),
            "machine": machine,
            "name": "ProjectNotes",
            "detail": "Notes",
            "command": "npx",
            "connection": {
                "transport": "stdio",
                "args": ["-y", "notes"],
                "timeout_ms": 30000,
                "project": project.body["id"],
            },
        })),
    )
    .await;
    assert_eq!(added.status, 201, "{}", added.raw);
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-project-lead-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": repo.path(),
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["idle"]).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "claude",
            "workspace": "worktree",
            "brief": "say hello",
            "title": "Worktree worker"
        }),
    )
    .await;
    assert!(!err, "{text}");
    let info: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    let worker = info["agent"].as_str().unwrap().to_string();
    let worker_ws = std::path::PathBuf::from(info["workspace"].as_str().unwrap());
    until_status(&daemon, &worker, &["idle"]).await;

    let lead_argv = std::fs::read_to_string(repo.path().join("fixture-claude-argv")).unwrap();
    assert!(lead_argv.contains("mcp-bridge"), "{lead_argv}");
    let worker_argv = std::fs::read_to_string(worker_ws.join("fixture-claude-argv")).unwrap();
    assert!(worker_argv.contains("mcp-bridge"), "{worker_argv}");
}

#[tokio::test]
async fn a_wait_from_a_terminal_outlasts_a_turn_of_the_leads_own() {
    let daemon = start_daemon(&[]).await;
    // Lead and worker each hold their turn until their own folder says to
    // let go: the worker gets a worktree, so the test ends them apart.
    let repo = repository(&[("fixture-scenario", "hold")]);
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-terminal-wait-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": repo.path(),
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let lead = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["idle"]).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({
            "action": "spawn",
            "harness": "claude",
            "workspace": "worktree",
            "brief": "hold on",
            "title": "Held worker"
        }),
    )
    .await;
    assert!(!err, "{text}");
    let info: Value = serde_json::from_str(&text).unwrap();
    let worker = info["agent"].as_str().unwrap().to_string();
    let worker_ws = std::path::PathBuf::from(info["workspace"].as_str().unwrap());
    until_status(&daemon, &worker, &["working"]).await;
    // The lead is busy with a turn of its own (a report that reached it as a
    // message starts one), and a script waits for the worker meanwhile.
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-terminal-wait-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["working"]).await;

    let the_rest = async {
        // The lead's turn ends first, with the worker still at it.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        std::fs::write(repo.path().join("fixture-release"), "").unwrap();
        until_status(&daemon, &lead, &["idle"]).await;
        assert_eq!(session(&daemon, &worker).await["status"], "working");
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        std::fs::write(worker_ws.join("fixture-release"), "").unwrap();
    };
    let ((err, answer), ()) = tokio::join!(
        tool_from_a_terminal(
            &daemon,
            &lead,
            "agents_query",
            json!({"action": "wait", "timeout_s": 25})
        ),
        the_rest
    );
    assert!(!err, "{answer}");
    assert!(
        answer.contains("Report from your worker \"Held worker\""),
        "{answer}"
    );
}

/// A session read again until `done` says it has what the test waits for.
async fn until_session(daemon: &TestDaemon, id: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let now = session(daemon, id).await;
        if done(&now) {
            return now;
        }
        assert!(std::time::Instant::now() < deadline, "gave up on: {now}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_report_for_a_stopped_lead_waits_in_its_queue_held() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    // The user lets workers run on when their lead stops.
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"stop_with_lead": false})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/stop"),
        Some(json!({"request_id": "t-stopped-lead-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    until_status(&daemon, &lead, &["stopped"]).await;
    assert_eq!(session(&daemon, &worker).await["status"], "working");
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_status(&daemon, &worker, &["idle"]).await;

    // The report waits in the stopped lead's queue, held for the user like
    // anything queued when a chat stops.
    let held = until_session(&daemon, &lead, |s| !s["queue"].is_null()).await;
    let queue = held["queue"].as_array().unwrap();
    assert_eq!(queue.len(), 1, "{held}");
    assert_eq!(queue[0]["origin"]["chat"], worker.as_str());
    assert_eq!(queue[0]["origin"]["report"], true);
    assert!(
        queue[0]["text"]
            .as_str()
            .unwrap()
            .contains("Report from your worker \"Held worker\""),
        "{held}"
    );
    assert_eq!(held["queue_paused"], true, "{held}");

    // Resuming the chat does not send it by itself.
    let resumed = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/resume"),
        Some(json!({"request_id": "t-stopped-lead-resume"})),
    )
    .await;
    assert_eq!(resumed.status, 200, "raw: {}", resumed.raw);
    let idle = until_status(&daemon, &lead, &["idle"]).await;
    assert_eq!(idle["queue"].as_array().map(Vec::len), Some(1), "{idle}");
    assert_eq!(idle["next_turn"].as_u64().unwrap_or(0), 0, "{idle}");

    // Releasing the queue hands the report to the lead.
    let released = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/queue/resume"),
        Some(json!({"request_id": "t-stopped-lead-release"})),
    )
    .await;
    assert_eq!(released.status, 200, "raw: {}", released.raw);
    let events = until_count(
        &daemon,
        &format!("/sessions/{lead}/events"),
        "message.added",
        2,
    )
    .await;
    let report = &user_messages(&events)[0];
    assert_eq!(report["origin"]["chat"], worker.as_str());
    assert_eq!(report["origin"]["report"], true);
}

#[tokio::test]
async fn stopping_a_lead_with_its_workers_queues_no_reports_for_it() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    // The user stops the lead, and with it (the default) its worker: a
    // stopped lead's queue gets no report of a stop the user made.
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/stop"),
        Some(json!({"request_id": "t-team-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    until_status(&daemon, &worker, &["stopped"]).await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let after = session(&daemon, &lead).await;
    assert_eq!(after["status"], "stopped", "{after}");
    assert!(after["queue"].is_null(), "{after}");
}

#[tokio::test]
async fn a_slow_worker_start_holds_up_only_its_own_team() {
    let daemon = start_daemon(&[]).await;
    let ws_a = workspace(None);
    let ws_b = workspace(None);
    let lead_a = chat(&daemon, "claude", &ws_a).await;
    let lead_b = chat(&daemon, "claude", &ws_b).await;
    // Team A's worker hangs in its start until the test lets go.
    std::fs::write(ws_a.path().join("fixture-scenario"), "hold-start").unwrap();

    let start_a = tool(
        &daemon,
        &lead_a,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "brief": "slow start", "title": "Slow worker"}),
    );
    let the_rest = async {
        let held = ws_a.path().join("fixture-start-held");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !held.is_file() {
            assert!(
                std::time::Instant::now() < deadline,
                "team A's start never began"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // Another team starts a worker meanwhile, and does not wait for A's.
        let start_b = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tool(
                &daemon,
                &lead_b,
                "agents_act",
                json!({"action": "spawn", "harness": "claude", "brief": "say hello", "title": "Quick worker"}),
            ),
        )
        .await;
        std::fs::write(ws_a.path().join("fixture-release"), "").unwrap();
        start_b
    };
    let ((err_a, text_a), start_b) = tokio::join!(start_a, the_rest);
    let (err_b, text_b) = start_b.expect("team B's start waited for team A's");
    assert!(!err_b, "{text_b}");
    assert!(!err_a, "{text_a}");
}

/// Every chat the daemon knows whose lead is `lead`.
async fn workers_of(daemon: &TestDaemon, lead: &str) -> Vec<Value> {
    let index = call(daemon, "GET", "/sessions", None).await;
    index
        .body
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s["parent"]["chat"] == lead)
        .collect()
}

/// Wait until a worker's App (the codex fixture on `hold-start`) has begun
/// its start in `ws` and holds it there.
async fn until_start_held(ws: &tempfile::TempDir) {
    let held = ws.path().join("fixture-start-held");
    until("the worker's start", || held.is_file()).await;
}

/// The user stops a lead while its worker's App is still starting, and the
/// worker goes with it (the default): it never gets its brief, and nothing
/// of it runs on once its start ends. The spawn says so.
async fn stop_a_lead_while_its_worker_starts(force: bool) {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();
    let start = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "brief": "do the task", "title": "Late worker"}),
    );
    let stop = async {
        until_start_held(&ws).await;
        let stopped = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/stop"),
            Some(json!({"request_id": format!("t-stop-mid-start-{force}"), "force": force})),
        )
        .await;
        assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
        std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    };
    let ((err, text), ()) = tokio::join!(start, stop);
    assert!(err, "{text}");
    assert!(text.contains("stopped while its App started"), "{text}");
    let workers = workers_of(&daemon, &lead).await;
    assert_eq!(workers.len(), 1, "{workers:?}");
    let worker = workers[0]["id"].as_str().unwrap().to_string();
    // A moment after its start ended it is still stopped, it never had a
    // turn, and no App answers for it.
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
    let now = session(&daemon, &worker).await;
    assert_eq!(now["status"], "stopped", "{now}");
    assert_eq!(now["next_turn"].as_u64().unwrap_or(0), 0, "{now}");
    let prompt = call(
        &daemon,
        "POST",
        &format!("/sessions/{worker}/prompts"),
        Some(json!({"request_id": format!("t-prompt-stopped-{force}"), "text": "go on"})),
    )
    .await;
    assert_ne!(prompt.status, 200, "raw: {}", prompt.raw);
}

#[tokio::test]
async fn a_lead_stopped_while_its_worker_starts_takes_the_worker_with_it() {
    stop_a_lead_while_its_worker_starts(false).await;
}

#[tokio::test]
async fn a_lead_force_stopped_while_its_worker_starts_takes_the_worker_with_it() {
    stop_a_lead_while_its_worker_starts(true).await;
}

/// The team stop takes a whole branch down, the chat itself first, a
/// worker still starting included, and names each member's outcome. No
/// stop it makes reports "was stopped" to anyone.
#[tokio::test]
async fn a_team_stop_takes_down_a_worker_still_starting_and_names_each_member() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Running worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let running = spawned(&text);
    // Its App has read its scenario once it is in its held tool call: the
    // next worker's can be written then.
    until_count(
        &daemon,
        &format!("/sessions/{running}/events"),
        "tool.started",
        1,
    )
    .await;

    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();
    let start = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "brief": "do the task", "title": "Starting worker"}),
    );
    let stop = async {
        until_start_held(&ws).await;
        let stopped = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/team/stop"),
            Some(json!({"include_self": true, "request_id": "t-team-stop-mid-start"})),
        )
        .await;
        std::fs::write(ws.path().join("fixture-release"), "").unwrap();
        stopped
    };
    let ((err, text), stopped) = tokio::join!(start, stop);
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    assert!(err, "{text}");
    assert!(text.contains("stopped while its App started"), "{text}");

    let members = stopped.body["members"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(members.len(), 3, "{}", stopped.raw);
    assert_eq!(
        members[0]["id"],
        lead.as_str(),
        "roots first: {}",
        stopped.raw
    );
    for member in &members {
        assert_eq!(member["outcome"], "stopped", "{}", stopped.raw);
    }
    assert_eq!(stopped.body["stopped"], 3, "{}", stopped.raw);
    let starting = workers_of(&daemon, &lead)
        .await
        .into_iter()
        .find(|w| w["title"] == "Starting worker")
        .expect("the worker that was starting");
    assert!(
        members.iter().any(|m| m["id"] == starting["id"]),
        "{}",
        stopped.raw
    );

    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    for worker in workers_of(&daemon, &lead).await {
        let now = session(&daemon, worker["id"].as_str().unwrap()).await;
        assert_eq!(now["status"], "stopped", "{now}");
    }
    let after = session(&daemon, &lead).await;
    assert_eq!(after["status"], "stopped", "{after}");
    assert!(after["queue"].is_null(), "{after}");
}

/// A start whose caller gave up on it (an App's timeout, its MCP server
/// killed, a terminal's patience) still runs to its end: the worker gets
/// its brief, and the same start asked again names that worker.
#[tokio::test]
async fn a_start_its_caller_gave_up_on_still_briefs_its_worker() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();
    let args = json!({"action": "spawn", "harness": "codex", "brief": "do the task", "title": "Abandoned", "start_id": "k1"});
    {
        // The connection closes with the request still running, as the
        // caller's own timeout closes it.
        let asked = tool(&daemon, &lead, "agents_act", args.clone());
        tokio::pin!(asked);
        tokio::select! {
            reply = &mut asked => panic!("the start answered before it was held: {reply:?}"),
            () = until_start_held(&ws) => {}
        }
    }
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let worker = loop {
        let briefed = workers_of(&daemon, &lead)
            .await
            .into_iter()
            .find(|w| w["next_turn"].as_u64().unwrap_or(0) > 0);
        if let Some(worker) = briefed {
            break worker["id"].as_str().unwrap().to_string();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the worker never got its brief: {:?}",
            workers_of(&daemon, &lead).await
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    let (err, text) = tool(&daemon, &lead, "agents_act", args).await;
    assert!(!err, "{text}");
    let replay: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(replay["agent"], worker.as_str(), "{text}");
    assert_eq!(replay["replayed"], true, "{text}");
    assert_eq!(workers_of(&daemon, &lead).await.len(), 1);
}

/// An App that retries a start without a start_id, while the first is
/// still starting or just after, in the same turn of its lead, gets the
/// same worker rather than a second.
#[tokio::test]
async fn a_start_asked_again_without_a_start_id_starts_one_worker() {
    let daemon = start_daemon(&[]).await;
    // The lead stays in its turn (on a pending approval), as a lead that
    // retries a call is: a worker's report then waits for it.
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-retry-lead-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();
    let args = json!({"action": "spawn", "harness": "codex", "brief": "the same task", "title": "Asked twice"});
    let first = tool(&daemon, &lead, "agents_act", args.clone());
    let second = async {
        until_start_held(&ws).await;
        let release = async {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            std::fs::write(ws.path().join("fixture-release"), "").unwrap();
        };
        tokio::join!(tool(&daemon, &lead, "agents_act", args.clone()), release).0
    };
    let ((err_a, text_a), (err_b, text_b)) = tokio::join!(first, second);
    assert!(!err_a, "{text_a}");
    assert!(!err_b, "{text_b}");
    assert_eq!(spawned(&text_a), spawned(&text_b), "{text_a}\n{text_b}");
    // Asked once more after it started, it is still the one worker.
    let (err, text) = tool(&daemon, &lead, "agents_act", args).await;
    assert!(!err, "{text}");
    assert_eq!(spawned(&text), spawned(&text_a), "{text}");
    assert_eq!(workers_of(&daemon, &lead).await.len(), 1);
}

/// A repository whose `git worktree add` holds in its checkout hook until
/// the test creates `checkout-release` in `gate`, having written
/// `checkout-held` there: a start held while it is its team's turn.
fn hold_checkouts(repo: &std::path::Path, gate: &std::path::Path) {
    let hook = repo.join(".git").join("hooks").join("post-checkout");
    let held = forward(&gate.join("checkout-held"));
    let release = forward(&gate.join("checkout-release"));
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\ntouch '{held}'\nn=0\nwhile [ ! -f '{release}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A worktree start whose caller gave up while git checked the worktree
/// out still ends with a worker that records it: no folder or branch is
/// left behind that no chat knows about.
#[tokio::test]
async fn a_worktree_start_its_caller_gave_up_on_leaves_no_orphan_worktree() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let gate = tempfile::tempdir().unwrap();
    hold_checkouts(repo.path(), gate.path());
    let lead = chat(&daemon, "claude", &repo).await;
    {
        let asked = tool(
            &daemon,
            &lead,
            "agents_act",
            json!({"action": "spawn", "harness": "claude", "workspace": "worktree", "brief": "look around", "title": "Cut off"}),
        );
        tokio::pin!(asked);
        let held = gate.path().join("checkout-held");
        tokio::select! {
            reply = &mut asked => panic!("the start answered before its checkout held: {reply:?}"),
            () = until("the worktree's checkout", || held.is_file()) => {}
        }
    }
    std::fs::write(gate.path().join("checkout-release"), "").unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let worker = loop {
        let recorded = workers_of(&daemon, &lead)
            .await
            .into_iter()
            .find(|w| w["parent"]["worktree_branch"].is_string());
        if let Some(worker) = recorded {
            break worker;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no worker recorded the worktree"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    // Every worktree folder is that worker's, and so is every branch made.
    let folders: Vec<std::path::PathBuf> = std::fs::read_dir(daemon.data_dir().join("worktrees"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("w-"))
        })
        .collect();
    assert_eq!(folders.len(), 1, "{folders:?}");
    let workspace = worker["workspace"].as_str().unwrap();
    assert!(
        std::path::Path::new(workspace).starts_with(&folders[0]),
        "{workspace} is not in {:?}",
        folders[0]
    );
    let branch = worker["parent"]["worktree_branch"].as_str().unwrap();
    let made = git(repo.path(), &["branch", "--list", "rma/w-*"]);
    let made: Vec<&str> = made
        .lines()
        .map(|l| l.trim_start_matches(['*', '+', ' ']))
        .collect();
    assert_eq!(made, [branch], "{made:?}");
}

/// The worktree folders in a daemon's data folder.
fn worktree_folders(daemon: &TestDaemon) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(daemon.data_dir().join("worktrees"))
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// A worktree start whose checkout fails takes back all it made: the
/// folder, git's record of it and the branch. Here a post-checkout hook
/// fails, as Git LFS's does when git-lfs is on the user's PATH but not the
/// daemon's; git keeps the whole worktree and the branch when it does.
#[tokio::test]
async fn a_worktree_start_that_fails_leaves_no_folder_record_or_branch() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let hook = repo.path().join(".git").join("hooks").join("post-checkout");
    std::fs::write(
        &hook,
        "#!/bin/sh\necho 'git-lfs was not found' >&2\nexit 1\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let lead = chat(&daemon, "claude", &repo).await;
    // Asked again with the same branch, it fails for the same reason, not
    // because the first try left the branch behind.
    for (attempt, branch) in [Some("feat/hooked"), Some("feat/hooked"), None]
        .into_iter()
        .enumerate()
    {
        let mut args =
            json!({"action": "spawn", "harness": "codex", "workspace": "worktree", "brief": "x"});
        if let Some(branch) = branch {
            args["branch"] = json!(branch);
        }
        let (err, text) = tool(&daemon, &lead, "agents_act", args).await;
        assert!(err, "attempt {attempt}: {text}");
        assert!(text.contains("git-lfs was not found"), "{text}");
        assert!(!text.contains("already exists"), "{text}");
        let listed = git(repo.path(), &["worktree", "list", "--porcelain"]);
        assert_eq!(listed.matches("worktree ").count(), 1, "{listed}");
        assert_eq!(git(repo.path(), &["branch", "--list", "feat/*"]), "");
        assert_eq!(git(repo.path(), &["branch", "--list", "rma/*"]), "");
        let folders = worktree_folders(&daemon);
        assert!(folders.is_empty(), "attempt {attempt}: {folders:?}");
    }
    // A branch that was there before is the user's: a start that fails on
    // it leaves it be.
    git(repo.path(), &["branch", "feat/mine"]);
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "workspace": "worktree", "branch": "feat/mine", "brief": "x"}),
    )
    .await;
    assert!(err, "{text}");
    assert_eq!(
        git(repo.path(), &["branch", "--list", "feat/mine"]),
        "feat/mine"
    );
}

/// A start that waited its turn is held to the limits the user set while
/// it waited, not to the ones it found when it asked.
#[tokio::test]
async fn a_start_that_waited_its_turn_meets_the_limits_set_meanwhile() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let gate = tempfile::tempdir().unwrap();
    hold_checkouts(repo.path(), gate.path());
    let lead = chat(&daemon, "claude", &repo).await;

    let first = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "workspace": "worktree", "brief": "one", "title": "First"}),
    );
    let second = async {
        let held = gate.path().join("checkout-held");
        until("the first start's checkout", || held.is_file()).await;
        let change = async {
            // The second start is waiting its turn by now.
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let set = call(
                &daemon,
                "POST",
                "/agents/settings",
                Some(json!({"max_children": 1})),
            )
            .await;
            assert_eq!(set.status, 200, "raw: {}", set.raw);
            std::fs::write(gate.path().join("checkout-release"), "").unwrap();
        };
        tokio::join!(
            tool(
                &daemon,
                &lead,
                "agents_act",
                json!({"action": "spawn", "harness": "claude", "brief": "two", "title": "Second"}),
            ),
            change
        )
        .0
    };
    let ((err_a, text_a), (err_b, text_b)) = tokio::join!(first, second);
    assert!(!err_a, "{text_a}");
    assert!(err_b, "{text_b}");
    assert!(text_b.contains("the limit (1)"), "{text_b}");
    assert_eq!(workers_of(&daemon, &lead).await.len(), 1);
}

/// A stop that finds the lead already down still takes its team, when the
/// user's setting says a lead takes its workers with it: a first stop cut
/// short, or made under the other setting, is not the last word.
#[tokio::test]
async fn stopping_a_stopped_lead_again_takes_its_workers() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"stop_with_lead": false})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;
    let stopped = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/stop"),
        Some(json!({"request_id": "t-first-stop"})),
    )
    .await;
    assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
    assert_eq!(session(&daemon, &worker).await["status"], "working");

    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"stop_with_lead": true})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/stop"),
        Some(json!({"request_id": "t-second-stop"})),
    )
    .await;
    until_status(&daemon, &worker, &["stopped"]).await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
}

/// An App that restarts for other settings or in another folder is not
/// stopped, and neither is its team.
#[tokio::test]
async fn moving_a_lead_to_another_folder_leaves_its_workers_at_work() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;
    let before = session(&daemon, &lead).await["workspace"].clone();
    let moved = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/workspace"),
        Some(json!({"request_id": "t-move", "project_id": null})),
    )
    .await;
    assert_eq!(moved.status, 200, "raw: {}", moved.raw);
    let after = until_status(&daemon, &lead, &["idle"]).await;
    assert_ne!(after["workspace"], before, "it moved");
    assert_eq!(session(&daemon, &worker).await["status"], "working");
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_status(&daemon, &worker, &["idle"]).await;
}

/// Whether a queued item is `worker`'s final report.
fn final_report_from(item: &Value, worker: &str) -> bool {
    item["origin"]["chat"] == worker
        && item["text"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Report from your worker")
}

#[tokio::test]
async fn a_note_never_replaces_a_final_report_waiting_in_the_queue() {
    let daemon = start_daemon(&[]).await;
    // The lead's turn stays open on a pending approval, so what its worker
    // sends waits in its queue.
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-note-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    std::fs::write(ws.path().join("fixture-scenario"), "plain").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "say hello", "title": "Noted worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_session(&daemon, &lead, |s| {
        s["queue"]
            .as_array()
            .is_some_and(|q| q.iter().any(|m| final_report_from(m, &worker)))
    })
    .await;

    // The worker's next turn opens with a note: the lead hears both.
    let (err, sent) = tool(
        &daemon,
        &worker,
        "agents_report",
        json!({"text": "progress note"}),
    )
    .await;
    assert!(!err, "{sent}");
    let after = session(&daemon, &lead).await;
    let queue = after["queue"].as_array().cloned().unwrap_or_default();
    assert!(
        queue.iter().any(|m| final_report_from(m, &worker)),
        "{after}"
    );
    assert!(
        queue.iter().any(|m| m["text"]
            .as_str()
            .unwrap_or_default()
            .contains("progress note")),
        "{after}"
    );
}

#[tokio::test]
async fn reports_queued_behind_a_long_turn_reach_the_lead_in_one_turn() {
    let daemon = start_daemon(&[]).await;
    // The lead's own turn runs until the test lets it go.
    let ws = workspace(Some("hold"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-batch-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["working"]).await;
    std::fs::write(ws.path().join("fixture-scenario"), "plain").unwrap();

    // Three workers finish one after another, well apart.
    let titles: Vec<String> = (1..=3).map(|n| format!("Queued worker {n}")).collect();
    for title in &titles {
        let (err, text) = tool(
            &daemon,
            &lead,
            "agents_act",
            json!({"action": "spawn", "harness": "claude", "brief": "say hello", "title": title}),
        )
        .await;
        assert!(!err, "{text}");
        let worker = spawned(&text);
        until_session(&daemon, &lead, |s| {
            s["queue"]
                .as_array()
                .is_some_and(|q| q.iter().any(|m| final_report_from(m, &worker)))
        })
        .await;
    }

    // The lead's turn ends, and it reads the three reports in one turn.
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    let events = until_count(
        &daemon,
        &format!("/sessions/{lead}/events"),
        "turn.completed",
        2,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let after = session(&daemon, &lead).await;
    assert_eq!(after["status"], "idle", "{after}");
    assert!(after["queue"].is_null(), "{after}");
    assert_eq!(after["next_turn"], 2, "{after}");
    let heard = user_messages(&events);
    let batch = heard.last().expect("the reports").clone();
    let words = batch["text"].as_str().unwrap_or_default();
    for title in &titles {
        assert_eq!(
            words
                .matches(&format!("Report from your worker \"{title}\""))
                .count(),
            1,
            "{words}"
        );
    }
    assert_eq!(batch["origin"]["report"], true, "{batch}");
}

#[tokio::test]
async fn a_wait_cut_short_by_an_interrupt_gives_back_the_reports_it_took() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(Some("approve"));
    let lead = chat(&daemon, "claude", &ws).await;
    let sent = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": "t-cut-go", "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(&daemon, &lead, &["waiting"]).await;
    // One worker has finished and its report waits in the lead's queue;
    // the other is still at it.
    std::fs::write(ws.path().join("fixture-scenario"), "plain").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "say hello", "title": "Quick worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let quick = spawned(&text);
    until_session(&daemon, &lead, |s| {
        s["queue"]
            .as_array()
            .is_some_and(|q| q.iter().any(|m| final_report_from(m, &quick)))
    })
    .await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "hold on", "title": "Held worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let held = spawned(&text);
    until_status(&daemon, &held, &["working"]).await;

    // The lead waits for both, and the user interrupts it meanwhile.
    let interrupt = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let cut = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/interrupt"),
            Some(json!({"request_id": "t-cut-interrupt"})),
        )
        .await;
        assert_eq!(cut.status, 200, "raw: {}", cut.raw);
    };
    let ((err, answer), ()) = tokio::join!(
        tool(
            &daemon,
            &lead,
            "agents_query",
            json!({"action": "wait", "wait_mode": "all", "timeout_s": 25})
        ),
        interrupt
    );
    assert!(!err, "{answer}");
    assert!(answer.starts_with("Your turn ended"), "{answer}");

    // The report the wait had taken is back in the queue, held as an
    // interrupt holds what is queued.
    let after = until_session(&daemon, &lead, |s| {
        s["queue"]
            .as_array()
            .is_some_and(|q| q.iter().any(|m| final_report_from(m, &quick)))
    })
    .await;
    assert_eq!(after["queue_paused"], true, "{after}");
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_status(&daemon, &held, &["idle"]).await;
}

#[tokio::test]
async fn steering_a_worker_on_a_per_prompt_app_sends_its_lead_one_report() {
    let daemon = start_daemon(&[("grok", fixture_agent())]).await;
    // The worker's turn runs until the test lets it go; the lead is idle.
    let ws = workspace(Some("hold"));
    let lead = chat(&daemon, "claude", &ws).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "grok", "brief": "first", "title": "Steered worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["working"]).await;

    // The user steers the worker. Grok runs one process per prompt, so its
    // turn is cut short and the steered message runs next: the worker goes
    // on, and its lead hears from it when that turn ends.
    let steered = call(
        &daemon,
        "POST",
        &format!("/sessions/{worker}/steer"),
        Some(json!({"request_id": "t-steer-worker", "text": "second"})),
    )
    .await;
    assert_eq!(steered.status, 200, "raw: {}", steered.raw);
    // The steered turn outlasts the moment in which reports that arrive
    // together are merged, so a report of the cut-short turn would stand
    // on its own.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    until_count(
        &daemon,
        &format!("/sessions/{worker}/events"),
        "turn.completed",
        2,
    )
    .await;
    until_status(&daemon, &worker, &["idle"]).await;

    let from_worker = |events: &[(u64, Value)]| -> Vec<String> {
        user_messages(events)
            .into_iter()
            .filter(|m| m["origin"]["chat"] == worker.as_str())
            .map(|m| m["text"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let path = format!("/sessions/{lead}/events");
    let mut want = 1;
    let heard = loop {
        let events = until_count(&daemon, &path, "message.added", want).await;
        let heard = from_worker(&events);
        if heard.iter().any(|t| t.contains("finished its turn")) {
            break heard;
        }
        want = events
            .iter()
            .filter(|(_, e)| kind(e) == "message.added")
            .count()
            + 1;
    };
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(
        !heard.iter().any(|t| t.contains("was interrupted")),
        "{heard:?}"
    );
    let after = until_session(&daemon, &lead, |s| s["status"] == "idle").await;
    assert!(after["queue"].is_null(), "{after}");
}

/// Git in a folder, as a person at a terminal runs it: what it printed, and
/// a failed test when it fails.
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A path as git and its shell read it on every platform.
fn forward(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A worktree worker's spawn answer: its id and the folder it works in.
fn spawned_worktree(text: &str) -> (String, std::path::PathBuf) {
    let info: Value =
        serde_json::from_str(text.lines().next().unwrap_or("")).expect("a JSON first line");
    (
        info["agent"].as_str().expect("agent id").to_string(),
        std::path::PathBuf::from(info["workspace"].as_str().expect("workspace")),
    )
}

/// Wait for what the daemon does after it has answered.
async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !done() {
        assert!(
            std::time::Instant::now() < deadline,
            "{what} never happened"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// The report a worker's turn sent its lead, once it is in the lead's chat.
async fn report_to(daemon: &TestDaemon, lead: &str, worker: &str) -> String {
    let path = format!("/sessions/{lead}/events");
    for count in 1..=8 {
        let events = until_count(daemon, &path, "message.added", count).await;
        let found = user_messages(&events).into_iter().find(|m| {
            m["origin"]["chat"] == worker
                && m["origin"]["report"] == true
                && m["text"].as_str().is_some()
        });
        if let Some(report) = found {
            return report["text"].as_str().unwrap().to_string();
        }
    }
    panic!("no report from {worker} reached {lead}");
}

/// Grok runs one process per prompt, so between turns no program holds a
/// worker's worktree open: what keeps the folder is the daemon's own care.
#[tokio::test]
async fn auto_clean_leaves_a_live_workers_worktree_and_takes_it_once_the_worker_stops() {
    let daemon = start_daemon(&[]).await;
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"auto_clean_worktrees": true})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    let repo = repository(&[("README.md", "base\n")]);
    let lead = chat(&daemon, "claude", &repo).await;

    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "grok", "workspace": "worktree", "title": "Reader", "brief": "read, change nothing"}),
    )
    .await;
    assert!(!err, "{text}");
    let (worker, wt) = spawned_worktree(&text);
    let report = report_to(&daemon, &lead, &worker).await;
    assert!(report.contains("finished its turn"), "{report}");
    until_status(&daemon, &worker, &["idle"]).await;
    // An idle worker is alive: its lead may give it more to do, in that folder.
    assert!(
        wt.is_dir(),
        "{wt:?} was removed under a live worker: {report}"
    );
    let (err, sent) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "once more"}),
    )
    .await;
    assert!(!err, "{sent}");
    let path = format!("/sessions/{worker}/events");
    let events = until_count(&daemon, &path, "turn.completed", 2).await;
    let (_, last) = events
        .iter()
        .rev()
        .find(|(_, e)| kind(e) == "turn.completed")
        .unwrap();
    assert_eq!(last["coarse"], "completed", "{}", dump(&events));

    // Stopped, it no longer uses the folder, and nothing in it is new: the
    // folder goes and the branch stays.
    let branch = session(&daemon, &worker).await["parent"]["worktree_branch"]
        .as_str()
        .unwrap()
        .to_string();
    let (err, stopped) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "stop", "agent": worker}),
    )
    .await;
    assert!(!err, "{stopped}");
    // The folder is set aside first and git forgets it after.
    until("the stopped worker's unchanged worktree is removed", || {
        !wt.exists() && !git(repo.path(), &["worktree", "list"]).contains(&branch)
    })
    .await;
    assert_eq!(git(repo.path(), &["branch", "--list", &branch]), branch);

    // A lead that wants the worker back learns where its work went instead
    // of starting it in a folder that is gone.
    let (err, resumed) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "resume", "agent": worker}),
    )
    .await;
    assert!(err, "{resumed}");
    assert!(resumed.contains("worktree was removed"), "{resumed}");
    assert!(resumed.contains(&branch), "{resumed}");
    assert_eq!(session(&daemon, &worker).await["status"], "stopped");
}

#[tokio::test]
async fn auto_clean_never_deletes_a_worktree_git_cannot_read() {
    let daemon = start_daemon(&[]).await;
    let set = call(
        &daemon,
        "POST",
        "/agents/settings",
        Some(json!({"auto_clean_worktrees": true})),
    )
    .await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
    let repo = repository(&[("README.md", "base\n"), ("fixture-scenario", "hold")]);
    // The lead's own turns go straight through; its workers' wait for the test.
    std::fs::write(repo.path().join("fixture-release"), "").unwrap();
    let lead = chat(&daemon, "claude", &repo).await;

    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "grok", "workspace": "worktree", "title": "Unreadable", "brief": "write a file"}),
    )
    .await;
    assert!(!err, "{text}");
    let (broken, broken_wt) = spawned_worktree(&text);
    until_status(&daemon, &broken, &["working"]).await;
    let keep = broken_wt.join("keep.txt");
    std::fs::write(&keep, "work no commit holds\n").unwrap();
    // The repository moved, or its record of the worktree went: every git
    // call in the worktree now fails.
    let nowhere = forward(&repo.path().join("no-such-admin-folder"));
    std::fs::write(broken_wt.join(".git"), format!("gitdir: {nowhere}\n")).unwrap();
    std::fs::write(broken_wt.join("fixture-release"), "").unwrap();
    let report = report_to(&daemon, &lead, &broken).await;
    assert!(keep.is_file(), "the worker's file was deleted: {report}");
    assert!(report.contains("could not be read"), "{report}");
    until_status(&daemon, &broken, &["idle"]).await;

    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "grok", "workspace": "worktree", "title": "Unchanged", "brief": "change nothing"}),
    )
    .await;
    assert!(!err, "{text}");
    let (clean, clean_wt) = spawned_worktree(&text);
    until_status(&daemon, &clean, &["working"]).await;
    std::fs::write(clean_wt.join("fixture-release"), "").unwrap();
    report_to(&daemon, &lead, &clean).await;
    until_status(&daemon, &clean, &["idle"]).await;

    // Both stop. The worktrees are looked at in the order the workers
    // started, so once the unchanged one is gone the unreadable one has had
    // its turn, and it stays, file and all.
    let (err, stopped) = tool(&daemon, &lead, "agents_act", json!({"action": "stop_all"})).await;
    assert!(!err, "{stopped}");
    until("the unchanged worktree is removed", || !clean_wt.exists()).await;
    assert!(keep.is_file(), "the unreadable worktree was removed");
}

#[tokio::test]
async fn a_clean_keeps_commits_no_branch_holds_and_names_the_branch_that_does() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[("README.md", "base\n")]);
    let lead = chat(&daemon, "claude", &repo).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "codex", "workspace": "worktree", "branch": "feat/d", "title": "Detached worker", "brief": "commit a fix"}),
    )
    .await;
    assert!(!err, "{text}");
    let (worker, wt) = spawned_worktree(&text);
    until_status(&daemon, &worker, &["idle"]).await;

    // The worker leaves its branch and commits on a detached HEAD, as a
    // rebase or a bisect stopped half way does.
    git(&wt, &["checkout", "--detach"]);
    std::fs::write(wt.join("x.txt"), "a fix\n").unwrap();
    git(&wt, &["add", "x.txt"]);
    git(&wt, &["commit", "-m", "a fix on no branch"]);
    let sha = git(&wt, &["rev-parse", "HEAD"]);

    let (err, refused) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(err, "{refused}");
    assert!(refused.contains(&sha[..7]), "{refused}");
    assert!(wt.join("x.txt").is_file(), "{refused}");
    // A refusal before anything was removed leaves the worker as it was.
    assert_eq!(session(&daemon, &worker).await["status"], "idle");
    let http = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/team/clean/{worker}"),
        None,
    )
    .await;
    assert_eq!(http.status, 409, "{}", http.raw);
    assert_eq!(http.body["code"], "uncommitted_changes", "{}", http.raw);
    assert_eq!(http.body["unreachable"], 1, "{}", http.raw);

    // On a branch the commit is safe, and the answer names that branch.
    git(&wt, &["switch", "-c", "rescued"]);
    let (err, cleaned) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "clean", "agent": worker}),
    )
    .await;
    assert!(!err, "{cleaned}");
    assert!(cleaned.contains("rescued"), "{cleaned}");
    assert!(!wt.exists(), "{cleaned}");
    assert!(
        git(repo.path(), &["branch", "--contains", &sha]).contains("rescued"),
        "{cleaned}"
    );
}

/// A clean reads the worktree before it stops the worker. A turn that
/// starts while git reads must hold the clean back, not be killed by it.
#[tokio::test]
async fn a_clean_holds_back_when_its_worker_starts_a_turn_while_git_looks() {
    let daemon = start_daemon(&[]).await;
    let repo = repository(&[
        ("README.md", "base\n"),
        ("slow.txt", "slow\n"),
        (".gitattributes", "slow.txt filter=slow\n"),
        ("fixture-scenario", "hold"),
    ]);
    // Git reads slow.txt through this filter, slowly, whenever the file
    // looks touched. Reading the worktree's own index, as a clean does,
    // also leaves the marker; the snapshot taken as a turn opens reads
    // through an index of its own, so a new turn is numbered seconds before
    // its chat says it is working, as in a big repository.
    let marker = repo.path().join("fixture-git-looked");
    git(
        repo.path(),
        &[
            "config",
            "filter.slow.clean",
            &format!(
                "test -n \"$GIT_INDEX_FILE\" || touch '{}'; sleep 4; cat",
                forward(&marker)
            ),
        ],
    );
    std::fs::write(repo.path().join("fixture-release"), "").unwrap();
    let lead = chat(&daemon, "claude", &repo).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "workspace": "worktree", "title": "Busy worker", "brief": "start"}),
    )
    .await;
    assert!(!err, "{text}");
    let (worker, wt) = spawned_worktree(&text);
    until_status(&daemon, &worker, &["working"]).await;
    std::fs::write(wt.join("fixture-release"), "").unwrap();
    report_to(&daemon, &lead, &worker).await;
    until_status(&daemon, &worker, &["idle"]).await;
    // Its next turn holds until the test lets it go.
    std::fs::remove_file(wt.join("fixture-release")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(wt.join("slow.txt"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
    let _ = std::fs::remove_file(&marker);

    let clean_path = format!("/sessions/{lead}/team/clean/{worker}");
    let cleaning = call(&daemon, "POST", &clean_path, None);
    let meanwhile = async {
        until("the clean's git began", || marker.is_file()).await;
        let (err, sent) = tool(
            &daemon,
            &lead,
            "agents_act",
            json!({"action": "message", "agent": worker, "text": "go on"}),
        )
        .await;
        assert!(!err, "{sent}");
        until_status(&daemon, &worker, &["working"]).await;
    };
    let (answer, ()) = tokio::join!(cleaning, meanwhile);
    assert_eq!(answer.status, 409, "{}", answer.raw);
    assert!(wt.is_dir(), "{}", answer.raw);
    assert_eq!(
        session(&daemon, &worker).await["status"],
        "working",
        "{}",
        answer.raw
    );
    std::fs::write(wt.join("fixture-release"), "").unwrap();
    until_status(&daemon, &worker, &["idle"]).await;
}

/// The user's team settings, changed as the console changes them.
async fn set_team(daemon: &TestDaemon, patch: Value) {
    let set = call(daemon, "POST", "/agents/settings", Some(patch)).await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
}

/// Resuming a worker brings it back only within what the user allows now:
/// the limit on running workers, the Apps workers may use, and the
/// permission workers on its App run with.
#[tokio::test]
async fn a_resumed_worker_keeps_to_the_users_limits_apps_and_permission() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    set_team(&daemon, json!({"max_children": 1})).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "first", "title": "First"}),
    )
    .await;
    assert!(!err, "{text}");
    let first = spawned(&text);
    until_status(&daemon, &first, &["idle"]).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "stop", "agent": first}),
    )
    .await;
    assert!(!err, "{text}");
    until_status(&daemon, &first, &["stopped"]).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "second", "title": "Second"}),
    )
    .await;
    assert!(!err, "{text}");
    let second = spawned(&text);

    // One worker runs, which is the limit: the stopped one stays stopped.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "resume", "agent": first}),
    )
    .await;
    assert!(err, "{text}");
    assert!(text.contains("the limit (1)"), "{text}");
    assert_eq!(session(&daemon, &first).await["status"], "stopped");

    // Room again, but the user no longer lets workers run on its App.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "stop", "agent": second}),
    )
    .await;
    assert!(!err, "{text}");
    until_status(&daemon, &second, &["stopped"]).await;
    set_team(&daemon, json!({"harnesses": ["codex"]})).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "resume", "agent": first}),
    )
    .await;
    assert!(err, "{text}");
    assert!(text.contains("claude"), "{text}");
    assert_eq!(session(&daemon, &first).await["status"], "stopped");

    // Allowed again, it comes back with the permission the user now sets
    // for workers on its App.
    set_team(
        &daemon,
        json!({"harnesses": null, "permissions": {"claude": "plan"}}),
    )
    .await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "resume", "agent": first}),
    )
    .await;
    assert!(!err, "{text}");
    let back = until_status(&daemon, &first, &["idle"]).await;
    assert_eq!(back["permission_mode"], "plan", "{back}");
}

/// Workers run at the level of the chat that starts them, and go with it when
/// the user changes that. A permission the user set for workers on that App
/// comes first.
#[tokio::test]
async fn a_worker_runs_with_its_leads_permission_unless_the_user_set_one() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    // Codex runs on Accept edits by itself, which is between these two.
    let mut workers = Vec::new();
    for word in ["manual", "bypass_permissions"] {
        let chosen = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/settings"),
            Some(json!({"request_id": format!("t-lead-{word}"), "permission_mode": word})),
        )
        .await;
        assert_eq!(chosen.status, 200, "raw: {}", chosen.raw);
        let (err, text) = tool(
            &daemon,
            &lead,
            "agents_spawn",
            json!({"harness": "codex", "brief": "work", "title": word}),
        )
        .await;
        assert!(!err, "{text}");
        workers.push(spawned(&text));
        for id in &workers {
            let worker = session(&daemon, id).await;
            assert_eq!(worker["permission_mode"], word, "{worker}");
        }
    }

    set_team(&daemon, json!({"permissions": {"codex": "accept_edits"}})).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_spawn",
        json!({"harness": "codex", "brief": "second", "title": "Second"}),
    )
    .await;
    assert!(!err, "{text}");
    let second = session(&daemon, &spawned(&text)).await;
    assert_eq!(second["permission_mode"], "accept_edits", "{second}");
}

/// A worker's queue that an interrupt, a stop or a failed turn holds runs
/// nothing more until it is released: a lead's message says so rather than
/// that it started, and the lead can release it.
#[tokio::test]
async fn a_message_to_a_worker_whose_queue_is_held_says_so_and_can_release_it() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    // The worker's turns park on an approval, so a message waits.
    std::fs::write(ws.path().join("fixture-scenario"), "approve").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "look", "title": "Parked worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["waiting"]).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "first"}),
    )
    .await;
    assert!(!err && text.contains("is working"), "{text}");

    // The interrupt holds what was queued for the worker, and says so.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "interrupt", "agent": worker}),
    )
    .await;
    assert!(!err, "{text}");
    assert!(text.contains("held"), "{text}");
    let held = until_session(&daemon, &worker, |s| s["status"] == "idle").await;
    assert_eq!(held["queue_paused"], true, "{held}");

    // A message queued behind the hold would never run: it is not sent,
    // and the answer says how to send it.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "second"}),
    )
    .await;
    assert!(err, "{text}");
    assert!(!text.contains("started on your message"), "{text}");
    assert!(text.contains("\"release\""), "{text}");
    let still = session(&daemon, &worker).await;
    assert_eq!(still["queue"].as_array().map(Vec::len), Some(1), "{still}");
    assert_eq!(still["next_turn"], 1, "{still}");

    // Released, the held message runs and the new one waits behind it.
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "second", "mode": "release"}),
    )
    .await;
    assert!(!err, "{text}");
    let running = until_session(&daemon, &worker, |s| s["next_turn"] == 2).await;
    let queue = running["queue"].as_array().expect("a queue");
    assert_eq!(queue.len(), 1, "{running}");
    assert_eq!(queue[0]["text"], "second", "{running}");
    assert_ne!(running["queue_paused"], true, "{running}");
    let path = format!("/sessions/{worker}/events");
    let mut count = 2;
    let first = loop {
        let events = until_count(&daemon, &path, "message.added", count).await;
        if let Some(m) = user_messages(&events)
            .into_iter()
            .find(|m| m["text"] == "first")
        {
            break m;
        }
        count += 1;
    };
    assert_eq!(first["origin"]["chat"], lead.as_str());
}

/// One agent may keep only a few messages waiting in a worker's queue: each
/// is a whole turn of the worker's, so a lead in a loop cannot pile them up.
#[tokio::test]
async fn a_lead_keeps_only_a_few_messages_waiting_for_one_worker() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "approve").unwrap();
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "look", "title": "Busy worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["waiting"]).await;
    for n in 1..=3 {
        let (err, text) = tool(
            &daemon,
            &lead,
            "agents_act",
            json!({"action": "message", "agent": worker, "text": format!("note {n}")}),
        )
        .await;
        assert!(!err && text.contains("is working"), "{text}");
    }
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "note 4"}),
    )
    .await;
    assert!(err, "{text}");
    assert!(text.contains("already wait"), "{text}");
    assert!(text.contains("\"steer\""), "{text}");
    let queued = session(&daemon, &worker).await;
    assert_eq!(
        queued["queue"].as_array().map(Vec::len),
        Some(3),
        "{queued}"
    );
}

/// A chat that may change nothing (plan mode, as a scheduled Look Around or
/// Memory Upkeep run is) is offered no way to start or message workers, and
/// is refused when it asks anyway: a worker would run with more permission
/// than its lead.
#[tokio::test]
async fn a_read_only_lead_cannot_start_or_message_workers() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let created = call(
        &daemon,
        "POST",
        "/sessions",
        Some(json!({
            "request_id": format!("t-plan-lead-{}", uuid::Uuid::new_v4()),
            "harness": "claude",
            "workspace": ws.path(),
            "permission_mode": "plan",
        })),
    )
    .await;
    assert_eq!(created.status, 201, "raw: {}", created.raw);
    let planner = created.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &planner, &["idle"]).await;
    let tools = call(
        &daemon,
        "GET",
        &format!("/sessions/{planner}/agents/tools"),
        None,
    )
    .await;
    assert_eq!(tools.body["tools"], json!([]), "{}", tools.raw);
    for (name, args) in [
        (
            "agents_act",
            json!({"action": "spawn", "harness": "claude", "brief": "x"}),
        ),
        ("agents_spawn", json!({"harness": "claude", "brief": "x"})),
    ] {
        let (err, text) = tool(&daemon, &planner, name, args).await;
        assert!(err && text.contains("read-only"), "{text}");
    }
    assert!(
        workers_of(&daemon, &planner).await.is_empty(),
        "a read-only chat started a worker"
    );

    // A lead the user turns to plan mode keeps reading its workers, and may
    // no longer set them to work.
    let lead = chat(&daemon, "claude", &ws).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "y", "title": "Worker"}),
    )
    .await;
    assert!(!err, "{text}");
    let worker = spawned(&text);
    until_status(&daemon, &worker, &["idle"]).await;
    let changed = call(
        &daemon,
        "POST",
        &format!("/sessions/{lead}/settings"),
        Some(json!({"request_id": "t-lead-to-plan", "permission_mode": "plan"})),
    )
    .await;
    assert_eq!(changed.status, 200, "raw: {}", changed.raw);
    let tools = call(
        &daemon,
        "GET",
        &format!("/sessions/{lead}/agents/tools"),
        None,
    )
    .await;
    let names: Vec<&str> = tools.body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["agents_query"], "{}", tools.raw);
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "message", "agent": worker, "text": "go on"}),
    )
    .await;
    assert!(err && text.contains("read-only"), "{text}");
    let (err, text) = tool(&daemon, &lead, "agents_query", json!({"action": "list"})).await;
    assert!(!err && text.contains("\"Worker\""), "{text}");
}

/// The machines answer lists here only the Apps the user lets workers use, and
/// no machine that was only written down: a worker cannot get there. What the
/// others say is tested in `e2e_far_workers.rs`.
#[tokio::test]
async fn the_machines_answer_offers_only_what_a_worker_can_start_on() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let added = call(
        &daemon,
        "POST",
        "/machines",
        Some(json!({"request_id": "t-team-machine", "name": "Build Box", "platform": "macos"})),
    )
    .await;
    assert_eq!(added.status, 201, "raw: {}", added.raw);
    set_team(&daemon, json!({"harnesses": ["claude"]})).await;
    let (err, text) = tool(
        &daemon,
        &lead,
        "agents_query",
        json!({"action": "machines"}),
    )
    .await;
    assert!(!err, "{text}");
    let here = text
        .lines()
        .find(|l| l.contains("(local, "))
        .unwrap_or_else(|| panic!("no local line in {text}"));
    assert!(here.contains("claude") && !here.contains("codex"), "{text}");
    assert!(!text.to_lowercase().contains("build-box"), "{text}");
    let nowhere =
        json!({"action": "spawn", "harness": "claude", "brief": "go", "machine": "Build Box"});
    let (err, text) = tool(&daemon, &lead, "agents_act", nowhere).await;
    assert!(err && text.contains("no machine"), "{text}");
    let tools = call(
        &daemon,
        "GET",
        &format!("/sessions/{lead}/agents/tools?detail=true"),
        None,
    )
    .await;
    let spawn = tools.body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "agents_spawn")
        .expect("agents_spawn explained");
    let machine = spawn["inputSchema"]["properties"]["machine"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(machine.contains("local"), "{spawn}");
}

/// The compact team tools list few words; the schema lookup gives an agent
/// the rest: what each argument means, and the classic tool of each action.
#[tokio::test]
async fn the_schema_lookup_gives_the_details_the_compact_team_tools_leave_out() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let daemon = start_daemon(&[]).await;
    std::fs::write(daemon.data_dir().join("token"), &daemon.token).unwrap();
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_openremote-daemon"))
        .args([
            "mcp-chat",
            "--session",
            &lead,
            "--port",
            &daemon.addr.port().to_string(),
            "--data-dir",
        ])
        .arg(daemon.data_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut rpc = async |id: u64, method: &str, params: Value| -> Value {
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        let line = tokio::time::timeout(std::time::Duration::from_secs(60), lines.next_line())
            .await
            .expect("the server answers")
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    };
    rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"})).await;
    let mut lookup = async |id: u64, name: &str| -> (bool, String) {
        let answer = rpc(
            id,
            "tools/call",
            json!({"name": "rma_tool_schema", "arguments": {"name": name}}),
        )
        .await;
        (
            answer["result"]["isError"] == true,
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        )
    };
    let (err, act) = lookup(2, "agents_act").await;
    assert!(!err, "{act}");
    assert!(
        act.contains("start_id") && act.contains("Retry key"),
        "{act}"
    );
    assert!(act.contains("agents_spawn"), "{act}");
    let (err, query) = lookup(3, "agents_query").await;
    assert!(!err, "{query}");
    assert!(
        query.contains("240 on Codex, 110 on Claude Code"),
        "{query}"
    );
    let (err, spawn) = lookup(4, "agents_spawn").await;
    assert!(!err, "{spawn}");
    assert!(spawn.contains("Retry key"), "{spawn}");
}

/// The lead of a rule's run starts a worker and ends its turn. The run was
/// over with that, and the rule started another team beside the first.
#[tokio::test]
async fn a_rules_run_is_not_over_while_a_worker_is_at_it() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(Some("approve"));
    let machines = call(&daemon, "GET", "/machines", None).await.body;
    let machine = machines
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["machine"]["this_machine"] == true)
        .unwrap()["machine"]["id"]
        .clone();
    let rule = json!({"request_id": "t-rule", "name": "Triage", "harness": "claude",
                      "trigger": {"kind": "schedule", "time": "09:00"},
                      "workspace": ws.path(), "machine": machine, "task": "Start a worker."});
    let saved = call(&daemon, "POST", "/automations", Some(rule)).await;
    assert_eq!(saved.status, 201, "raw: {}", saved.raw);
    let run = format!("/automations/{}/run", saved.body["id"].as_str().unwrap());
    let ran = call(&daemon, "POST", &run, Some(json!({"request_id": "t-run"}))).await;
    assert_eq!(ran.status, 200, "raw: {}", ran.raw);
    let lead = ran.body["id"].as_str().unwrap().to_string();
    until_status(&daemon, &lead, &["waiting"]).await;

    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    let brief = json!({"harness": "claude", "brief": "hold on", "title": "Held worker"});
    let (error, text) = tool(&daemon, &lead, "agents_spawn", brief).await;
    assert!(!error, "{text}");
    until_status(&daemon, &spawned(&text), &["working"]).await;
    let events = until_kinds(
        &daemon,
        &format!("/sessions/{lead}/events"),
        &["decision.requested"],
    )
    .await;
    let asked = events
        .iter()
        .find(|(_, e)| kind(e) == "decision.requested")
        .unwrap();
    let decision = asked.1["decision"]["id"].as_str().unwrap();
    let answered = call(
        &daemon,
        "POST",
        &format!("/decisions/{decision}/answer"),
        Some(json!({"request_id": "t-allow", "choice": "allow"})),
    )
    .await;
    assert_eq!(answered.status, 200, "raw: {}", answered.raw);
    until_status(&daemon, &lead, &["idle"]).await;

    let rules = call(&daemon, "GET", "/automations", None).await.body;
    assert_eq!(rules[0]["runs"][0]["status"], "running", "{rules}");
    let second = call(
        &daemon,
        "POST",
        &run,
        Some(json!({"request_id": "t-run-2"})),
    )
    .await;
    assert_eq!(second.status, 409, "raw: {}", second.raw);
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
}
