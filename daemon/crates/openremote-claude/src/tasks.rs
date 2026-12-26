//! The commands Claude Code has running, from its `system` frames (seen on
//! 2.1.357). `background_tasks_changed` lists everything in the background,
//! `task_started` ties a task to the call that started it, and
//! `task_notification` says how it ended. Subagents, workflows and cloud
//! agents are in the same frames; they are not commands, and are left out.

use openremote_harness::tasks::{TaskOutcome, TaskReport, TaskStart};
use serde_json::Value;

/// What the CLI calls a command, and a script it watches. A word this does
/// not know may be an agent, so it is not shown.
fn is_command(task: &Value) -> bool {
    matches!(
        text(task, "task_type"),
        Some("local_bash" | "monitor_mcp" | "monitor_ws")
    ) && task.get("ambient") != Some(&Value::Bool(true))
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn start(task: &Value, background: bool) -> Option<TaskStart> {
    Some(TaskStart {
        id: text(task, "task_id")?.to_string(),
        call_id: text(task, "tool_use_id").map(String::from),
        title: text(task, "description").map(String::from),
        command: None,
        started: task.get("start_time").and_then(Value::as_i64),
        background,
        can_stop: true,
    })
}

pub(crate) fn report(frame: &Value) -> Option<TaskReport> {
    match text(frame, "subtype")? {
        "background_tasks_changed" => Some(TaskReport::Background(
            frame
                .get("tasks")?
                .as_array()?
                .iter()
                .filter(|task| is_command(task))
                .filter_map(|task| start(task, true))
                .collect(),
        )),
        "task_started" if is_command(frame) => {
            let background = frame.get("is_backgrounded") == Some(&Value::Bool(true));
            // What a subagent itself waits for is that subagent's work.
            if !background && text(frame, "parent_task_id").is_some() {
                return None;
            }
            start(frame, background).map(TaskReport::Started)
        }
        "task_updated" if frame.pointer("/patch/is_backgrounded") == Some(&Value::Bool(true)) => {
            Some(TaskReport::Left {
                id: text(frame, "task_id")?.to_string(),
            })
        }
        // It names no kind. An agent's id matches no command that is known.
        "task_notification" => Some(TaskReport::Ended {
            id: text(frame, "task_id")?.to_string(),
            outcome: match text(frame, "status")? {
                "failed" => TaskOutcome::Failed,
                "completed" => TaskOutcome::Completed,
                _ => TaskOutcome::Stopped,
            },
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed(tasks: Value) -> Vec<String> {
        let frame =
            json!({"type": "system", "subtype": "background_tasks_changed", "tasks": tasks});
        match report(&frame) {
            Some(TaskReport::Background(tasks)) => tasks.into_iter().map(|t| t.id).collect(),
            other => panic!("not a list: {other:?}"),
        }
    }

    #[test]
    fn agents_are_not_tasks() {
        let task =
            |id: &str, kind: &str| json!({"task_id": id, "task_type": kind, "description": "x"});
        assert_eq!(
            listed(json!([
                task("b1", "local_bash"),
                task("a1", "local_agent"),
                task("w1", "local_workflow"),
                task("t1", "in_process_teammate"),
                task("r1", "remote_agent"),
                task("m1", "monitor_ws"),
                task("n1", "a_kind_of_a_later_version"),
                {"task_id": "h1", "task_type": "local_bash", "ambient": true},
            ])),
            ["b1", "m1"]
        );
        assert!(listed(json!([])).is_empty());
        let agent = json!({"type": "system", "subtype": "task_started", "task_id": "a1",
            "task_type": "local_agent", "is_backgrounded": true});
        assert_eq!(report(&agent), None);
    }

    #[test]
    fn a_command_is_tied_to_its_call_and_its_end_is_told() {
        // As Claude Code 2.1.357 sends them.
        let started = json!({"type": "system", "subtype": "task_started", "task_id": "bp92",
            "tool_use_id": "toolu_1", "description": "Start the dev server",
            "is_backgrounded": true, "task_type": "local_bash"});
        let Some(TaskReport::Started(start)) = report(&started) else {
            panic!("no start");
        };
        assert_eq!(start.call_id.as_deref(), Some("toolu_1"));
        assert_eq!(start.title.as_deref(), Some("Start the dev server"));
        assert!(start.background && start.can_stop);
        for (status, outcome) in [
            ("completed", TaskOutcome::Completed),
            ("failed", TaskOutcome::Failed),
            ("stopped", TaskOutcome::Stopped),
        ] {
            let end = json!({"type": "system", "subtype": "task_notification",
                "task_id": "bp92", "status": status, "output_file": ""});
            assert_eq!(
                report(&end),
                Some(TaskReport::Ended {
                    id: "bp92".into(),
                    outcome
                })
            );
        }
    }

    #[test]
    fn a_waiting_command_can_move_to_the_background() {
        let mut waiting = json!({"type": "system", "subtype": "task_started", "task_id": "b2",
            "tool_use_id": "toolu_2", "is_backgrounded": false, "task_type": "local_bash"});
        let Some(TaskReport::Started(start)) = report(&waiting) else {
            panic!("no start");
        };
        assert!(!start.background);
        waiting["parent_task_id"] = json!("a1");
        assert_eq!(report(&waiting), None, "a subagent waits for this one");
        let moved = json!({"type": "system", "subtype": "task_updated", "task_id": "b2",
            "patch": {"is_backgrounded": true}});
        assert_eq!(report(&moved), Some(TaskReport::Left { id: "b2".into() }));
        let ended = json!({"type": "system", "subtype": "task_updated", "task_id": "b2",
            "patch": {"status": "failed"}});
        assert_eq!(report(&ended), None, "its notification says so");
    }
}
