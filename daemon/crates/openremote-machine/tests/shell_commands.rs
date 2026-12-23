//! Running commands, on real processes.

mod shell_support;

use std::time::{Duration, Instant};

use serde_json::json;
use shell_support::*;

const SOON: Duration = Duration::from_millis(700);

#[tokio::test(flavor = "multi_thread")]
async fn a_result_is_the_output_and_nothing_else() {
    let s = patient();
    let (out, silent, bad, quiet_bad) = tokio::join!(
        s.bash("echo one; echo two >&2; echo three"),
        s.bash("true"),
        s.bash("echo oops >&2; exit 3"),
        s.bash("exit 4"),
    );
    assert_eq!(
        out,
        json!({ "content": [{ "type": "text", "text": "one\ntwo\nthree" }] })
    );
    assert_eq!(text(&silent), "(no output)");
    assert_eq!(text(&bad), "Exit code 3\noops");
    assert!(failed(&bad));
    assert_eq!(text(&quiet_bad), "Exit code 4\n(no output)");
    let ends = s.seen.ends.lock().unwrap();
    assert!(
        ends.iter()
            .any(|end| end.exit_code == Some(3) && end.failed)
    );
    drop(ends);
    // Nothing is left of commands that ended in time.
    assert!(s.engine.tasks().is_empty());
    let left = || {
        std::fs::read_dir(s.dir.path().join("engine"))
            .unwrap()
            .count()
    };
    assert_eq!(left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_reaches_the_shell_as_it_was_written() {
    let s = patient();
    let command = "printf '%s\\n' \"a  b\" 'c\"d' \\$HOME 'back\\slash' *.none '日本 🎉'\ncat <<'END'\n  $x `y` \"z\"\nEND";
    let result = s.bash(command).await;
    assert_eq!(
        text(&result),
        "a  b\nc\"d\n$HOME\nback\\slash\n*.none\n日本 🎉\n  $x `y` \"z\""
    );
    // Longer than a Windows command line can be.
    let long = format!("x={}\necho ${{#x}}", "y".repeat(120_000));
    assert_eq!(text(&s.bash(&long).await), "120000");
    // What was passed to start it is not left lying around.
    assert_eq!(text(&s.bash("echo \"[$__c|$#|$1]\"").await), "[|0|]");
    let syntax = s.bash("echo (").await;
    assert!(failed(&syntax));
    assert!(text(&syntax).contains("syntax error"), "{}", text(&syntax));
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_begin_in_the_start_folder_unless_told_otherwise() {
    let s = patient();
    std::fs::create_dir_all(s.path("sub dir")).unwrap();
    std::fs::write(s.path("sub dir/here.txt"), "found").unwrap();
    std::fs::write(s.path("file.txt"), "").unwrap();
    assert_eq!(text(&s.bash("cd 'sub dir' && ls").await), "here.txt");
    assert_eq!(text(&s.bash("cat 'sub dir/here.txt'").await), "found");
    for cwd in [json!("sub dir"), json!(s.path("sub dir"))] {
        let result = s
            .call("Bash", json!({ "cmd": "cat here.txt", "cwd": cwd }))
            .await;
        assert_eq!(text(&result), "found");
    }
    let missing = s
        .call(
            "Bash",
            json!({ "command": "ls", "cwd": "sub dir/no/where" }),
        )
        .await;
    assert!(failed(&missing));
    let message = text(&missing);
    assert!(message.contains("does not exist"), "{message}");
    assert!(
        message.trim_end_matches('.').ends_with("sub dir"),
        "{message}"
    );
    let file = s
        .call("Bash", json!({ "command": "ls", "cwd": "file.txt" }))
        .await;
    assert!(text(&file).contains("is a file"), "{}", text(&file));
    let empty = s.call("Bash", json!({ "command": " " })).await;
    assert!(failed(&empty));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_waits_for_input() {
    let s = patient();
    let begun = Instant::now();
    let result = s.bash("read -r x; echo \"got [$x]\"; cat; git config --get core.pager; echo $GIT_TERMINAL_PROMPT$PAGER").await;
    assert_eq!(text(&result), "got []\n0cat");
    assert!(begun.elapsed() < Duration::from_secs(20));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_left_behind_does_not_hold_up_the_call() {
    let s = patient();
    let begun = Instant::now();
    let result = s
        .bash("(sleep 2; echo late; touch late.txt; sleep 60) & echo started")
        .await;
    assert!(
        begun.elapsed() < Duration::from_secs(15),
        "waited for the child"
    );
    assert!(!failed(&result));
    let message = text(&result);
    assert!(message.starts_with("started\n\n[Something this command started is still running."));
    let (_, log) = message.split_once("goes to ").unwrap();
    let log = std::path::PathBuf::from(log.trim_end_matches(']'));
    until("late output", || s.path("late.txt").exists()).await;
    until("late output in the log", || {
        std::fs::read_to_string(&log).unwrap() == "started\nlate\n"
    })
    .await;
    s.engine.stop_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timeout_ends_the_whole_tree() {
    let s = patient();
    let command = format!("echo begun; bash -c '{}' & {}", beat("one"), beat("two"));
    let result = s
        .call("Bash", json!({ "command": command, "timeout": "4000" }))
        .await;
    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "Stopped: the command ran longer than its timeout of 4000 ms.\nbegun"
    );
    assert!(s.path("one").exists() && s.path("two").exists());
    assert!(still(&s.path("one")).await && still(&s.path("two")).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_command_becomes_a_task() {
    let s = setup(Duration::from_secs(3));
    let result = s
        .bash("echo first; while [ ! -f go ]; do sleep 0.1; done; echo second; exit 7")
        .await;
    assert!(!failed(&result));
    assert!(text(&result).starts_with("first\n\nStill running after 3 seconds"));
    let id = task_id(&result);
    let ask = |wait: u64| s.call("TaskOutput", json!({ "task_id": id, "wait": wait }));

    let nothing = ask(0).await;
    assert!(text(&nothing).contains("is still running"));
    assert!(text(&nothing).ends_with("(no new output)"));

    let begun = Instant::now();
    let (end, ()) = tokio::join!(ask(40), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::write(s.path("go"), "").unwrap();
    });
    assert!(
        begun.elapsed() < Duration::from_secs(20),
        "did not return at the end"
    );
    assert!(
        text(&end).contains("has ended: exit code 7"),
        "{}",
        text(&end)
    );
    assert!(text(&end).ends_with("\n\nsecond"), "{}", text(&end));
    assert!(!failed(&end), "reading a failed task is not a failure");

    let again = ask(40).await;
    assert!(text(&again).ends_with("(no new output)"));
    assert_eq!(
        std::fs::read_to_string(log(&again)).unwrap(),
        "first\nsecond\n"
    );

    let tasks = s.engine.tasks();
    assert_eq!(tasks.len(), 1);
    assert_eq!((tasks[0].running, tasks[0].exit_code), (false, Some(7)));
    s.seen.wait_for("task ended Some(7) stopped=false").await;
    let events = s.seen.lines();
    assert_eq!(events[1], "ended task");
    assert_eq!(
        events
            .iter()
            .filter(|e| e.starts_with("task ended"))
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_command_returns_at_once_and_waiting_ends_with_new_output() {
    let s = patient();
    let begun = Instant::now();
    let result = s
        .call(
            "Bash",
            json!({ "command": "sleep 3; echo listening; sleep 300", "run_in_background": true }),
        )
        .await;
    assert!(begun.elapsed() < Duration::from_secs(3));
    let id = task_id(&result);
    let news = s
        .call("TaskOutput", json!({ "task_id": id, "wait": 45 }))
        .await;
    assert!(begun.elapsed() < Duration::from_secs(30));
    assert!(text(&news).contains("is still running"));
    assert!(text(&news).ends_with("listening"), "{}", text(&news));

    let stopped = s.call("TaskStop", json!({ "task_id": id })).await;
    assert!(text(&stopped).contains("has ended: stopped"));
    let again = s.call("TaskStop", json!({ "task_id": id })).await;
    assert!(text(&again).contains("had already ended"));
    s.seen.wait_for("task ended None stopped=true").await;
    let unknown = s.call("TaskOutput", json!({ "task_id": "nope" })).await;
    assert!(failed(&unknown));
    assert!(text(&unknown).contains(&id), "names the tasks there are");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_command_that_fails_at_once_says_so() {
    let s = patient();
    // Starting the shell can take longer than the first look.
    for _ in 0..5 {
        let result = s
            .call(
                "Bash",
                json!({ "command": "echo broken >&2; exit 3", "run_in_background": true }),
            )
            .await;
        if failed(&result) {
            assert!(text(&result).contains("has already ended: exit code 3"));
            assert!(text(&result).ends_with("broken"));
            return;
        }
    }
    panic!("never reported at once");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_task_ends_everything_it_started() {
    let s = setup(SOON);
    let command = format!("bash -c '{}' & {}", beat("one"), beat("two"));
    let id = task_id(&s.bash(&command).await);
    beating(&s.path("one")).await;
    beating(&s.path("two")).await;
    assert!(s.engine.stop_task(&id).await);
    assert!(still(&s.path("one")).await && still(&s.path("two")).await);
    assert!(!s.engine.stop_task(&id).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_sixteen_commands_run_at_once() {
    let s = patient();
    let start = || {
        s.call(
            "Bash",
            json!({ "command": "sleep 300", "run_in_background": true }),
        )
    };
    let mut ids = Vec::new();
    for _ in 0..4 {
        let (a, b, c, d) = tokio::join!(start(), start(), start(), start());
        ids.extend([a, b, c, d].iter().map(task_id));
    }
    let refused = s.bash("echo hi").await;
    assert!(failed(&refused));
    assert!(text(&refused).contains("16 commands are already running"));
    assert!(ids.iter().all(|id| text(&refused).contains(id.as_str())));
    s.call("TaskStop", json!({ "task_id": ids[0] })).await;
    assert_eq!(text(&s.bash("echo hi").await), "hi");
    s.engine.stop_all().await;
    assert!(s.engine.tasks().iter().all(|task| !task.running));
}

#[tokio::test(flavor = "multi_thread")]
async fn long_output_keeps_its_ends_and_names_the_log() {
    let s = patient();
    let result = s.bash("seq 1 200000").await;
    let shown = text(&result);
    assert!(shown.chars().count() < 30_300);
    assert!(shown.starts_with("1\n2\n") && shown.ends_with("\n199999\n200000"));
    let full = std::fs::read_to_string(log(&result)).unwrap();
    assert_eq!(full.lines().count(), 200_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn output_is_plain_text() {
    let s = patient();
    let result = s
        .bash("printf '\\033[32mok\\033[0m caf\\303\\251\\n10%%\\r50%%\\r100%%\\n日本語 🎉\\n'")
        .await;
    assert_eq!(text(&result), "ok café\n100%\n日本語 🎉");
}

#[cfg(windows)]
mod windows {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn windows_programs_are_readable_from_bash() {
        let s = patient();
        let result = s
            .bash("powershell.exe -NoProfile -Command \"[Console]::OutputEncoding=[Text.Encoding]::Unicode; 'grün'; 'zwei'\"; echo end")
            .await;
        assert_eq!(text(&result), "grün\nzwei\nend");
        let result = s.bash("cmd.exe //c \"echo größe\"").await;
        assert_eq!(text(&result), "größe");
        assert_eq!(text(&s.bash("command -v ls git").await).lines().count(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn power_shell_works_the_same_way() {
        let s = patient();
        let engine = s.engine.clone().with_power_shell();
        assert!(engine.shell_name().contains("PowerShell"));
        let run = |command: &str| s.call("PowerShell", json!({ "command": command }));
        let (out, native, thrown, exit, syntax) = tokio::join!(
            run("Write-Output \"it's größe 🎉\"; Get-Location | Split-Path -Leaf"),
            run("cmd /c exit 5"),
            run("Write-Output before; Get-Item C:\\no\\such\\thing"),
            run("exit 9"),
            run("if ("),
        );
        assert_eq!(text(&out), "it's größe 🎉\nstart here");
        assert_eq!(text(&native), "Exit code 5\n(no output)");
        assert!(
            text(&thrown).starts_with("Exit code 1\nbefore\n"),
            "{}",
            text(&thrown)
        );
        assert!(text(&thrown).contains("C:\\no\\such\\thing"));
        assert_eq!(text(&exit), "Exit code 9\n(no output)");
        assert!(failed(&syntax));
        let missing = s.bash("echo hi").await;
        assert!(failed(&missing) && text(&missing).contains("PowerShell"));
    }
}
