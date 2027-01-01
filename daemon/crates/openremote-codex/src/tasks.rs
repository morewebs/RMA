//! The commands and subagents Codex has running. A command's item stays open until its
//! process ends, also when the agent went on without it and after the turn is
//! over (seen on 0.179.0). Its output keeps arriving meanwhile, and
//! `thread/backgroundTerminals/terminate` ends it by its process id.

use std::collections::HashMap;

use openremote_harness::tasks::{TaskOutcome, TaskReport, TaskStart, keep_tail};
use serde_json::Value;

/// A completed "started" item acknowledges the launch, not the agent's end.
/// Each lifecycle item has a different call id; the thread stays the same.
pub(crate) fn subagent_activity(item: &Value) -> Option<TaskReport> {
    if item["type"] != "subAgentActivity" {
        return None;
    }
    let id = format!("subagent:{}", item["agentThreadId"].as_str()?);
    match item["kind"].as_str()? {
        "started" => {
            let path = item["agentPath"].as_str().unwrap_or_default().trim();
            let name = path.strip_prefix("/root/").unwrap_or(path);
            Some(TaskReport::Started(TaskStart {
                id,
                call_id: item["id"].as_str().map(String::from),
                title: Some(if name.is_empty() {
                    "Subagent".into()
                } else {
                    format!("Subagent: {name}")
                }),
                background: true,
                ..Default::default()
            }))
        }
        "completed" => Some(TaskReport::Ended {
            id,
            outcome: TaskOutcome::Completed,
        }),
        "interrupted" => Some(TaskReport::Ended {
            id,
            outcome: TaskOutcome::Stopped,
        }),
        _ => None,
    }
}

/// A child can take several turns. Neither its turn end nor the parent's
/// ends the agent. Only an already listed agent can receive these updates.
pub(crate) fn child_reports(thread: &str, method: &str, params: &Value) -> Vec<TaskReport> {
    match method {
        "thread/closed" => vec![TaskReport::Ended {
            id: format!("subagent:{thread}"),
            outcome: TaskOutcome::Stopped,
        }],
        "item/completed" if params["item"]["type"] == "commandExecution" => {
            let Some(output) = params["item"]["aggregatedOutput"].as_str() else {
                return Vec::new();
            };
            let mut text = String::new();
            keep_tail(&mut text, output);
            vec![TaskReport::Tail {
                id: format!("subagent:{thread}"),
                text,
            }]
        }
        _ => Vec::new(),
    }
}

/// The chat's own commands with no end yet, by item id.
#[derive(Default)]
pub(crate) struct Commands(HashMap<String, Running>);

struct Running {
    /// Codex's id for the process, which ends it.
    process: Option<String>,
    /// The end of what it wrote. Codex sends output in many small pieces, so
    /// it is kept here until someone asks.
    written: String,
}

impl Commands {
    pub(crate) fn process(&self, item: &str) -> Option<String> {
        self.0.get(item)?.process.clone()
    }

    pub(crate) fn written(&self, item: &str) -> Option<String> {
        Some(self.0.get(item)?.written.clone())
    }

    /// What a notification of the chat's own thread says of its commands.
    pub(crate) fn read(&mut self, method: &str, params: &Value) -> Vec<TaskReport> {
        let word = |path: &str| params.pointer(path).and_then(Value::as_str);
        let command = word("/item/type") == Some("commandExecution");
        match method {
            "item/started" if command => {
                let Some(id) = word("/item/id") else {
                    return Vec::new();
                };
                let process = word("/item/processId").map(String::from);
                let can_stop = process.is_some();
                self.0.insert(
                    id.to_string(),
                    Running {
                        process,
                        written: String::new(),
                    },
                );
                vec![TaskReport::Started(TaskStart {
                    id: id.to_string(),
                    call_id: Some(id.to_string()),
                    title: None,
                    // The command without the shell it was handed to.
                    command: word("/item/commandActions/0/command")
                        .filter(|_| params.pointer("/item/commandActions/1").is_none())
                        .or_else(|| word("/item/command"))
                        .map(String::from),
                    started: params.pointer("/item/startedAtMs").and_then(Value::as_i64),
                    background: false,
                    can_stop,
                })]
            }
            "item/commandExecution/outputDelta" => {
                if let (Some(id), Some(more)) = (word("/itemId"), word("/delta")) {
                    if let Some(running) = self.0.get_mut(id) {
                        keep_tail(&mut running.written, more);
                    }
                }
                Vec::new()
            }
            "item/completed" if command => {
                let Some(id) = word("/item/id") else {
                    return Vec::new();
                };
                let mut told = Vec::new();
                if let Some(running) = self.0.remove(id) {
                    told.push(TaskReport::Tail {
                        id: id.to_string(),
                        text: running.written,
                    });
                }
                let exit = params.pointer("/item/exitCode").and_then(Value::as_i64);
                told.push(TaskReport::Ended {
                    id: id.to_string(),
                    outcome: match (word("/item/status"), exit) {
                        // Turned down, so it never ran.
                        (Some("declined"), _) => TaskOutcome::Stopped,
                        (Some("failed"), _) => TaskOutcome::Failed,
                        (_, Some(code)) if code != 0 => TaskOutcome::Failed,
                        _ => TaskOutcome::Completed,
                    },
                });
                told
            }
            // The turn is over and these are not: the agent left them running.
            "turn/completed" => self
                .0
                .keys()
                .map(|id| TaskReport::Left { id: id.clone() })
                .collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn started(process: Value) -> Value {
        json!({"threadId": "main", "item": {"type": "commandExecution", "id": "c1",
            "command": "\"pwsh.exe\" -Command 'npm run dev'", "processId": process,
            "commandActions": [{"type": "unknown", "command": "npm run dev"}],
            "status": "inProgress", "startedAtMs": 5}})
    }

    fn ended(status: &str, exit: Value) -> Value {
        json!({"threadId": "main", "item": {"type": "commandExecution", "id": "c1",
            "status": status, "exitCode": exit}})
    }

    #[test]
    fn a_command_left_running_is_told_until_its_process_ends() {
        let mut commands = Commands::default();
        let told = commands.read("item/started", &started(json!("72009")));
        let [TaskReport::Started(start)] = told.as_slice() else {
            panic!("{told:?}");
        };
        assert_eq!(start.command.as_deref(), Some("npm run dev"));
        assert_eq!(start.started, Some(5));
        assert!(start.can_stop && !start.background);
        assert_eq!(commands.process("c1").as_deref(), Some("72009"));

        let delta = json!({"itemId": "c1", "delta": "ready\n"});
        assert!(
            commands
                .read("item/commandExecution/outputDelta", &delta)
                .is_empty()
        );
        assert_eq!(commands.written("c1").as_deref(), Some("ready\n"));
        assert_eq!(
            commands.read("turn/completed", &json!({"turn": {"status": "completed"}})),
            [TaskReport::Left { id: "c1".into() }]
        );
        assert_eq!(
            commands.read("item/completed", &ended("failed", json!(3))),
            [
                TaskReport::Tail {
                    id: "c1".into(),
                    text: "ready\n".into()
                },
                TaskReport::Ended {
                    id: "c1".into(),
                    outcome: TaskOutcome::Failed
                }
            ]
        );
        assert_eq!(commands.process("c1"), None);
        assert_eq!(commands.written("c1"), None);
        assert!(commands.read("turn/completed", &json!({})).is_empty());
    }

    #[test]
    fn a_command_with_no_process_id_cannot_be_stopped_and_other_items_are_not_tasks() {
        let mut commands = Commands::default();
        let told = commands.read("item/started", &started(Value::Null));
        assert!(matches!(
            told.as_slice(),
            [TaskReport::Started(TaskStart {
                can_stop: false,
                ..
            })]
        ));
        for kind in ["collabAgentToolCall", "subAgentActivity", "mcpToolCall"] {
            let item = json!({"item": {"type": kind, "id": "x"}});
            assert!(commands.read("item/started", &item).is_empty(), "{kind}");
        }
        assert!(matches!(
            commands
                .read("item/completed", &ended("declined", Value::Null))
                .as_slice(),
            [
                TaskReport::Tail { .. },
                TaskReport::Ended {
                    outcome: TaskOutcome::Stopped,
                    ..
                }
            ]
        ));
    }
}
