//! What holds for every call, whatever the tool.

mod shell_support;

use std::time::{Duration, Instant};

use openremote_machine::Access;
use serde_json::{Value, json};
use shell_support::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_repeated_call_runs_once() {
    let s = patient();
    let call = s.request(
        "a",
        "Bash",
        json!({ "command": "echo x >> ran; sleep 1; echo $RANDOM$RANDOM" }),
    );
    let run = |call| s.engine.call(&s.computer, Access::Full, call);
    let (first, joined) = tokio::join!(run(call.clone()), run(call.clone()));
    let stored = run(call.clone()).await;
    assert_eq!(first, joined);
    assert_eq!(first, stored);
    assert_eq!(std::fs::read_to_string(s.path("ran")).unwrap(), "x\n");
    assert_eq!(s.seen.lines().len(), 2);

    // Another agent with the same id gets its own answer.
    let mut other = call;
    other.agent_id = "b".into();
    assert_ne!(run(other).await, first);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repeat_is_answered_without_starting_anything() {
    let s = patient();
    let call = s.request(
        "a",
        "Bash",
        json!({ "command": "echo x >> ran; until [ -f go ]; do sleep 0.1; done; echo answer" }),
    );
    let id = call.call_id.clone();
    assert_eq!(s.engine.join("a", &id).await, None, "it has not been made");
    let repeat = async {
        until("the command", || s.path("ran").exists()).await;
        assert_eq!(s.engine.join("b", &id).await, None, "not b's call");
        let go = async { std::fs::write(s.path("go"), "").unwrap() };
        // It runs, so it is too late to say that it cannot start.
        let (joined, refused, ()) = tokio::join!(
            s.engine.join("a", &id),
            s.engine.refuse("a", &id, "No folder."),
            go
        );
        (joined.unwrap(), refused)
    };
    let (first, (joined, refused)) =
        tokio::join!(s.engine.call(&s.computer, Access::Full, call), repeat);
    assert_eq!(text(&first), "answer");
    assert_eq!((&joined, &refused), (&first, &first));
    assert_eq!(std::fs::read_to_string(s.path("ran")).unwrap(), "x\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_call_does_not_run_after_all() {
    let s = patient();
    let call = s.request("a", "Bash", json!({ "command": "echo x >> ran" }));
    let refused = s.engine.refuse("a", &call.call_id, "No folder.").await;
    assert!(failed(&refused));
    assert_eq!(text(&refused), "No folder.");
    let late = s.engine.call(&s.computer, Access::Full, call).await;
    assert_eq!(late, refused);
    assert!(!s.path("ran").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_outlives_whoever_waits_for_it() {
    let s = patient();
    let call = s.request(
        "a",
        "Bash",
        json!({ "command": "sleep 1; echo x >> ran; echo answer" }),
    );
    let run = |call| s.engine.call(&s.computer, Access::Full, call);
    let gone = tokio::time::timeout(Duration::from_millis(200), run(call.clone())).await;
    assert!(gone.is_err());
    assert_eq!(text(&run(call).await), "answer");
    assert_eq!(std::fs::read_to_string(s.path("ran")).unwrap(), "x\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_ends_the_command_for_its_own_agent_only() {
    let s = patient();
    let call = s.request(
        "a",
        "Bash",
        json!({ "command": format!("echo begun; {}", beat("one")) }),
    );
    let id = call.call_id.clone();
    let cancel = async {
        beating(&s.path("one")).await;
        assert!(!s.engine.cancel("b", &id).await);
        let begun = Instant::now();
        assert!(s.engine.cancel("a", &id).await);
        assert!(begun.elapsed() < Duration::from_secs(10));
        assert!(still(&s.path("one")).await);
    };
    let (result, ()) = tokio::join!(s.engine.call(&s.computer, Access::Full, call), cancel);
    assert!(failed(&result));
    assert_eq!(text(&result), "Stopped before it finished.\nbegun");
    assert_eq!(s.seen.lines().last().unwrap(), "ended stopped");
    assert!(s.engine.tasks().is_empty());
    assert!(!s.engine.cancel("a", &id).await, "it is over");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_that_comes_first_still_counts() {
    let s = patient();
    let call = s.request("a", "Bash", json!({ "command": "echo x >> ran" }));
    let run = |call| s.engine.call(&s.computer, Access::Full, call);
    assert!(!s.engine.cancel("a", &call.call_id).await);
    // The second is a repeat, which must not start it either.
    for _ in 0..2 {
        let result = run(call.clone()).await;
        assert!(failed(&result));
        assert_eq!(text(&result), "Stopped before it started.");
    }
    assert!(!s.path("ran").exists());
    assert!(s.seen.lines().is_empty());

    let mut other = call;
    other.agent_id = "b".into();
    assert!(!failed(&run(other).await));
    assert!(s.path("ran").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_refuses_calls_that_were_let_in_before_it() {
    let s = patient();
    let mut early = s.request("a", "Bash", json!({ "command": "echo x >> ran" }));
    early.admission = Some(s.engine.admit());
    s.engine.stop_all().await;
    let run = |call| s.engine.call(&s.computer, Access::Full, call);
    assert_eq!(
        text(&run(early.clone()).await),
        "Stopped before it started."
    );
    // A repeat is let in anew, but it is still the same call.
    early.admission = Some(s.engine.admit());
    assert!(failed(&run(early).await));
    assert!(!s.path("ran").exists());

    let mut later = s.request("a", "Bash", json!({ "command": "echo on" }));
    later.admission = Some(s.engine.admit());
    assert_eq!(text(&run(later).await), "on");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_wait_leaves_the_task_running() {
    let s = setup(Duration::from_millis(500));
    let id = task_id(&s.bash("sleep 300").await);
    let wait = s.request("a", "TaskOutput", json!({ "task_id": id, "wait": 45 }));
    let wait_id = wait.call_id.clone();
    let (result, cancelled) = tokio::join!(s.engine.call(&s.computer, Access::Full, wait), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        s.engine.cancel("a", &wait_id).await
    });
    assert!(cancelled && failed(&result));
    assert!(s.engine.tasks()[0].running);
    s.engine.stop_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_ends_calls_tasks_and_what_they_left_behind() {
    let s = setup(Duration::from_secs(3));
    // Its loop stays when the command itself is done.
    s.bash(&format!("({}) > /dev/null 2>&1 &", beat("left")))
        .await;
    let task = task_id(&s.bash(&beat("task")).await);
    let slow = beat("call");
    let running = s.bash(&slow);
    let stop = async {
        for name in ["left", "task", "call"] {
            beating(&s.path(name)).await;
        }
        let tasks = s.engine.tasks();
        assert_eq!(tasks.iter().filter(|task| task.running).count(), 3);
        assert!(s.engine.stop_all().await);
        for name in ["left", "task", "call"] {
            assert!(still(&s.path(name)).await, "{name} still runs");
        }
    };
    let (result, ()) = tokio::join!(running, stop);
    assert!(text(&result).starts_with("Stopped before it finished."));
    let tasks = s.engine.tasks();
    assert!(tasks.iter().any(|t| t.id == task) && tasks.iter().all(|t| !t.running));
    assert_eq!(text(&s.bash("echo on").await), "on");
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_work_at_the_same_time() {
    let s = patient();
    let run = |agent: &'static str, command: &str| {
        let call = s.request(agent, "Bash", json!({ "command": command }));
        s.engine.call(&s.computer, Access::Full, call)
    };
    // Each waits for the other, so one after the other would never end.
    let (a, b) = tokio::join!(
        run(
            "a",
            "touch a; until [ -f b ]; do sleep 0.1; done; echo from a"
        ),
        run(
            "b",
            "touch b; until [ -f a ]; do sleep 0.1; done; echo from b"
        ),
    );
    assert_eq!((text(&a), text(&b)), ("from a", "from b"));
}

#[tokio::test(flavor = "multi_thread")]
async fn access_decides_what_is_listed_and_what_runs() {
    let s = patient();
    let mut listed = Vec::new();
    for access in [Access::Read, Access::Edit, Access::Full] {
        let about = s.engine.describe(&s.computer, access).await;
        let names: Vec<String> = about
            .tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect();
        for tool in &about.tools {
            let notes = &tool["annotations"];
            for hint in [
                "readOnlyHint",
                "destructiveHint",
                "idempotentHint",
                "openWorldHint",
            ] {
                assert!(notes[hint].is_boolean(), "{} lacks {hint}", tool["name"]);
            }
            assert!(tool["title"].is_string());
            assert_eq!(tool["inputSchema"]["type"], "object");
            let about = tool["description"].as_str().unwrap();
            assert!(about.contains("the user's computer"), "{about}");
        }
        listed.push(names);
    }
    let read = ["OpenProject", "Read", "Glob", "Grep"];
    let edit = [&read[..], &["Write", "Edit"]].concat();
    let full = [&edit[..], &["Bash", "TaskOutput", "TaskStop"]].concat();
    assert_eq!(listed, [read.to_vec(), edit, full]);

    for (access, tool, arguments) in [
        (Access::Read, "Bash", json!({ "command": "touch made" })),
        (Access::Edit, "Bash", json!({ "command": "touch made" })),
        (Access::Edit, "TaskStop", json!({ "task_id": "x" })),
        (
            Access::Read,
            "Write",
            json!({ "file_path": "made", "content": "" }),
        ),
    ] {
        let call = s.request("a", tool, arguments);
        let result = s.engine.call(&s.computer, access, call).await;
        assert!(failed(&result));
        assert!(
            text(&result).contains("ask the user to allow")
                && text(&result).contains("in RMA on that computer, under Settings, Machine MCP"),
            "{}",
            text(&result)
        );
    }
    assert!(!s.path("made").exists());

    let unknown = s.call("Frobnicate", Value::Null).await;
    assert!(failed(&unknown));
    assert!(text(&unknown).contains("Bash, TaskOutput, TaskStop"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_told_where_it_is() {
    let mut s = patient();
    s.computer.projects = (0..12).map(|n| s.path(&format!("project-{n}"))).collect();
    let about = s.engine.describe(&s.computer, Access::Full).await;
    let told = &about.instructions;
    let start = s.computer.start_in.to_str().unwrap();
    for part in [
        "\"Desk\"",
        start,
        "OpenProject",
        "sandbox",
        &s.engine.shell_name(),
    ] {
        assert!(told.contains(part), "{part} is missing in:\n{told}");
    }
    assert!(told.contains("project-7") && !told.contains("project-8"));
    let date = told
        .split_once("Today's date: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    assert_eq!(date, text(&s.bash("date +%F").await));
    let shell = about
        .tools
        .iter()
        .find(|tool| tool["name"] == "Bash")
        .unwrap();
    let hint = shell["description"].as_str().unwrap();
    assert!(hint.contains(start) && hint.contains(&s.engine.shell_name()));
    let all = format!("{told}{}", json!(about.tools));
    assert!(!all.contains("RMA") && !all.contains('\u{2014}'));
}

#[tokio::test(flavor = "multi_thread")]
async fn project_rules_come_with_the_first_command_there() {
    let s = patient();
    let project = s.path("app");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(project.join("AGENTS.md"), "Always use tabs.").unwrap();
    let run = |agent: &'static str, arguments: Value| {
        let call = s.request(agent, "Bash", arguments);
        s.engine.call(&s.computer, Access::Full, call)
    };
    let there = json!({ "command": "echo hi", "cwd": "app" });
    let first = run("a", there.clone()).await;
    assert_eq!(text(&first), "hi");
    assert!(
        first["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("Always use tabs.")
    );
    assert_eq!(
        run("a", there).await["content"].as_array().unwrap().len(),
        1
    );
    // The habit of going there within the command counts too.
    let other = run("b", json!({ "command": "cd app && echo hi" })).await;
    assert!(other.to_string().contains("Always use tabs."));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_sees_calls_begin_and_end() {
    let s = patient();
    s.bash("echo   one\necho two").await;
    s.call("Bash", json!({})).await;
    assert_eq!(
        s.seen.lines(),
        [
            "started a Bash: echo one echo two",
            "ended done",
            "started a Bash: Bash",
            "ended failed"
        ]
    );
}
