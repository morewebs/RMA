//! Agent teams under load: the shapes a power user's agents put a team in.
//! Wide teams whose workers start together and finish in the same instant,
//! an App retrying a start it gave up on, starts racing the user's limits,
//! several teams at once, and a lead stopped while its workers are still
//! starting. Every report arrives once, every limit holds exactly, and no
//! worker outlives a lead that took its workers with it.

mod common;

use std::time::Duration;

use common::*;
use futures_util::future::join_all;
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

async fn settings(daemon: &TestDaemon, patch: Value) {
    let set = call(daemon, "POST", "/agents/settings", Some(patch)).await;
    assert_eq!(set.status, 200, "raw: {}", set.raw);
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

fn alive(status: &str) -> bool {
    matches!(status, "starting" | "working" | "waiting" | "idle")
}

/// A lead in the middle of its own turn, waiting on the user: the state a
/// lead is in while it delegates, so reports are taken by its waits.
async fn busy_lead(daemon: &TestDaemon, ws: &tempfile::TempDir, tag: &str) -> String {
    std::fs::write(ws.path().join("fixture-scenario"), "approve").unwrap();
    let lead = chat(daemon, "claude", ws).await;
    let sent = call(
        daemon,
        "POST",
        &format!("/sessions/{lead}/prompts"),
        Some(json!({"request_id": format!("t-load-go-{tag}"), "text": "go"})),
    )
    .await;
    assert_eq!(sent.status, 200, "raw: {}", sent.raw);
    until_status(daemon, &lead, &["waiting"]).await;
    lead
}

async fn spawn_many(daemon: &TestDaemon, lead: &str, titles: &[String]) -> Vec<(bool, String)> {
    spawn_many_on(daemon, lead, "claude", titles).await
}

async fn spawn_many_on(
    daemon: &TestDaemon,
    lead: &str,
    harness: &str,
    titles: &[String],
) -> Vec<(bool, String)> {
    join_all(titles.iter().map(|title| {
        tool(
            daemon,
            lead,
            "agents_act",
            json!({"action": "spawn", "harness": harness, "brief": format!("task {title}"), "title": title}),
        )
    }))
    .await
}

/// The line a worker's final report opens with. A wait's answer also names
/// every worker in its team list, so a bare title proves nothing.
fn report_line(title: &str) -> String {
    format!("Report from your worker \"{title}\"")
}

/// Wait for every report, in as many waits as it takes, and return what
/// they said. A wait answers within 40 seconds, so a burst can span several.
async fn collect_reports(daemon: &TestDaemon, lead: &str, titles: &[String]) -> String {
    let mut heard = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(90);
    while titles.iter().any(|t| !heard.contains(&report_line(t))) {
        assert!(
            std::time::Instant::now() < deadline,
            "not every report arrived; heard:\n{heard}"
        );
        let (err, answer) = tool(
            daemon,
            lead,
            "agents_query",
            json!({"action": "wait", "wait_mode": "all", "timeout_s": 30}),
        )
        .await;
        assert!(!err, "{answer}");
        heard.push_str(&answer);
        heard.push('\n');
    }
    heard
}

#[tokio::test]
async fn a_wide_team_hears_every_report_once_when_all_finish_together() {
    let daemon = start_daemon(&[]).await;
    settings(&daemon, json!({"max_children": 8, "max_live": 16})).await;
    let ws = workspace(None);
    let lead = busy_lead(&daemon, &ws, "wide").await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();

    let titles: Vec<String> = (1..=8).map(|n| format!("Wide worker {n}")).collect();
    let starts = spawn_many(&daemon, &lead, &titles).await;
    let mut ids = Vec::new();
    for (err, text) in &starts {
        assert!(!err, "{text}");
        ids.push(spawned(text));
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 8, "eight starts, eight different workers");

    // The ninth is one past the user's limit, and says so.
    let (err, ninth) = tool(
        &daemon,
        &lead,
        "agents_act",
        json!({"action": "spawn", "harness": "claude", "brief": "one too many"}),
    )
    .await;
    assert!(err, "{ninth}");
    assert!(ninth.contains("the limit (8)"), "{ninth}");

    for id in &ids {
        until_status(&daemon, id, &["working"]).await;
    }
    // Every worker finishes in the same instant.
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    let heard = collect_reports(&daemon, &lead, &titles).await;

    // The waits handed over eight reports, one from each worker.
    let counted: usize = heard
        .lines()
        .filter_map(|line| line.strip_suffix(" report(s):"))
        .map(|n| n.parse::<usize>().expect("a count"))
        .sum();
    assert_eq!(counted, 8, "{heard}");
    for title in &titles {
        assert_eq!(
            heard.matches(&report_line(title)).count(),
            1,
            "{title} was not heard exactly once:\n{heard}"
        );
    }

    // Nothing is left over to arrive a second time.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let after = session(&daemon, &lead).await;
    let queued = after["queue"].as_array().map(Vec::len).unwrap_or(0);
    assert_eq!(
        queued, 0,
        "reports taken by a wait were queued again: {after}"
    );
}

#[tokio::test]
async fn retries_of_one_start_start_one_worker() {
    let daemon = start_daemon(&[]).await;
    let ws = workspace(Some("hold"));
    let lead = chat(&daemon, "claude", &ws).await;

    // An App that timed out a start and retried it, several times over,
    // some of the retries landing while the first is still starting.
    let tries = join_all((0..6).map(|_| {
        tool(
            &daemon,
            &lead,
            "agents_act",
            json!({"action": "spawn", "harness": "claude", "brief": "once only", "title": "Only once", "start_id": "retry-1"}),
        )
    }))
    .await;
    let mut ids = Vec::new();
    for (err, text) in &tries {
        assert!(!err, "{text}");
        ids.push(spawned(text));
    }
    ids.dedup();
    assert_eq!(
        ids.len(),
        1,
        "every retry names the first worker: {tries:?}"
    );
    assert_eq!(workers_of(&daemon, &lead).await.len(), 1);
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
}

#[tokio::test]
async fn a_burst_of_starts_past_the_limit_starts_exactly_the_limit() {
    let daemon = start_daemon(&[]).await;
    settings(&daemon, json!({"max_children": 3, "max_live": 8})).await;
    let ws = workspace(Some("hold"));
    let lead = chat(&daemon, "claude", &ws).await;

    let titles: Vec<String> = (1..=8).map(|n| format!("Burst worker {n}")).collect();
    let starts = spawn_many(&daemon, &lead, &titles).await;
    let started = starts.iter().filter(|(err, _)| !err).count();
    let refused: Vec<&String> = starts
        .iter()
        .filter(|(err, _)| *err)
        .map(|(_, text)| text)
        .collect();
    assert_eq!(started, 3, "{starts:?}");
    assert_eq!(refused.len(), 5, "{starts:?}");
    for text in refused {
        assert!(text.contains("the limit (3)"), "{text}");
    }
    let live = workers_of(&daemon, &lead)
        .await
        .into_iter()
        .filter(|w| alive(w["status"].as_str().unwrap_or("")))
        .count();
    assert_eq!(live, 3);
    std::fs::write(ws.path().join("fixture-release"), "").unwrap();
}

#[tokio::test]
async fn several_teams_at_once_keep_their_reports_apart() {
    let daemon = start_daemon(&[]).await;
    let spaces: Vec<tempfile::TempDir> = (0..3).map(|_| workspace(None)).collect();
    let mut leads = Vec::new();
    for (n, ws) in spaces.iter().enumerate() {
        leads.push(busy_lead(&daemon, ws, &format!("team-{n}")).await);
        std::fs::write(ws.path().join("fixture-scenario"), "hold").unwrap();
    }
    let titles: Vec<Vec<String>> = (0..3)
        .map(|t| (1..=4).map(|n| format!("Team {t} worker {n}")).collect())
        .collect();

    // Twelve workers start across three teams at once.
    let starts = join_all(
        leads
            .iter()
            .zip(&titles)
            .map(|(lead, names)| spawn_many(&daemon, lead, names)),
    )
    .await;
    for team in &starts {
        for (err, text) in team {
            assert!(!err, "{text}");
        }
    }
    for team in &starts {
        for (_, text) in team {
            until_status(&daemon, &spawned(text), &["working"]).await;
        }
    }
    for ws in &spaces {
        std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    }
    let heard = join_all(
        leads
            .iter()
            .zip(&titles)
            .map(|(lead, names)| collect_reports(&daemon, lead, names)),
    )
    .await;
    for (t, answer) in heard.iter().enumerate() {
        for (other, names) in titles.iter().enumerate() {
            if other == t {
                continue;
            }
            for name in names {
                assert!(
                    !answer.contains(name.as_str()),
                    "team {t} heard {name}:\n{answer}"
                );
            }
        }
    }
}

/// The lead is stopped while its workers' Apps are still starting: the
/// first one's start is held (the codex fixture's `hold-start`) and the
/// others wait their turn behind it. Whatever got started, nothing runs on
/// under a lead that took its workers with it, and no worker gets a brief.
#[tokio::test]
async fn a_lead_stopped_while_its_workers_start_leaves_none_running() {
    let daemon = start_daemon(&[]).await;
    settings(&daemon, json!({"max_children": 6, "max_live": 12})).await;
    let ws = workspace(None);
    let lead = chat(&daemon, "claude", &ws).await;
    std::fs::write(ws.path().join("fixture-scenario"), "hold-start").unwrap();

    let titles: Vec<String> = (1..=6).map(|n| format!("Orphan check {n}")).collect();
    let starts = spawn_many_on(&daemon, &lead, "codex", &titles);
    let stop = async {
        let held = ws.path().join("fixture-start-held");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !held.is_file() {
            assert!(std::time::Instant::now() < deadline, "no start began");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let stopped = call(
            &daemon,
            "POST",
            &format!("/sessions/{lead}/stop"),
            Some(json!({"request_id": "t-load-stop-mid-start"})),
        )
        .await;
        assert_eq!(stopped.status, 200, "raw: {}", stopped.raw);
        std::fs::write(ws.path().join("fixture-release"), "").unwrap();
    };
    let (starts, ()) = tokio::join!(starts, stop);
    until_status(&daemon, &lead, &["stopped"]).await;
    for (err, text) in &starts {
        assert!(err, "a start went through under a stopped lead: {text}");
    }

    // Nothing runs on, now or a moment later, and nothing had a turn.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let running: Vec<Value> = workers_of(&daemon, &lead)
            .await
            .into_iter()
            .filter(|w| alive(w["status"].as_str().unwrap_or("")))
            .collect();
        if running.is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "workers still running under a stopped lead: {running:?}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::time::sleep(Duration::from_millis(1000)).await;
    for worker in workers_of(&daemon, &lead).await {
        let status = worker["status"].as_str().unwrap_or("");
        assert!(!alive(status), "{worker}");
        assert_eq!(worker["next_turn"].as_u64().unwrap_or(0), 0, "{worker}");
    }
}
