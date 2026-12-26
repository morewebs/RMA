//! The commands OpenCode 2 has running for the chat, from its `shell.*`
//! events (seen on 2.5.1). Each names the session and the call that started
//! it. OpenCode keeps one that outlives its call and ends one on request.
//! OpenCode 1 says nothing of them.

use std::collections::HashMap;

use openremote_harness::tasks::{TaskOutcome, TaskReport, TaskStart};
use openremote_harness::{DriverError, DriverEvent};
use serde_json::Value;

use crate::http::HttpClient;
use crate::listen::Wire;
use crate::reader::EventReader;

/// How much of a command's output is read to find its last line in.
const TAIL: u64 = 4096;

/// The chat's own commands with no end yet.
#[derive(Default)]
pub(crate) struct Shells(HashMap<String, Shell>);

struct Shell {
    /// Commands are kept by folder.
    folder: Option<String>,
    call: Option<String>,
}

impl Shells {
    fn path(&self, id: &str, rest: &str, query: &str) -> Option<String> {
        let folder = self.0.get(id)?.folder.as_deref();
        Some(format!("/api/shell/{id}{rest}?{}{query}", place(folder)))
    }

    /// What a `shell.*` event says, when it is about this chat's command.
    fn read(
        &mut self,
        own: &str,
        kind: &str,
        properties: &Value,
        folder: Option<&str>,
    ) -> Option<TaskReport> {
        let word = |path: &str| properties.pointer(path).and_then(Value::as_str);
        match kind {
            "shell.created" if word("/info/metadata/sessionID") == Some(own) => {
                let id = word("/info/id")?;
                let call = word("/info/metadata/callID").map(String::from);
                self.0.insert(
                    id.to_string(),
                    Shell {
                        folder: folder.map(String::from),
                        call: call.clone(),
                    },
                );
                Some(TaskReport::Started(TaskStart {
                    id: id.to_string(),
                    call_id: call,
                    title: None,
                    command: word("/info/command").map(String::from),
                    started: properties
                        .pointer("/info/time/started")
                        .and_then(Value::as_i64),
                    background: properties.pointer("/info/metadata/background")
                        == Some(&Value::Bool(true)),
                    can_stop: true,
                }))
            }
            "shell.exited" => {
                let id = word("/id")?;
                self.0.remove(id)?;
                Some(TaskReport::Ended {
                    id: id.to_string(),
                    outcome: match (
                        word("/status"),
                        properties.get("exit").and_then(Value::as_i64),
                    ) {
                        (Some("killed"), _) => TaskOutcome::Stopped,
                        (Some("timeout"), _) => TaskOutcome::Failed,
                        (_, Some(code)) if code != 0 => TaskOutcome::Failed,
                        _ => TaskOutcome::Completed,
                    },
                })
            }
            "shell.deleted" => {
                let id = word("/id")?;
                self.0.remove(id)?;
                Some(TaskReport::Ended {
                    id: id.to_string(),
                    outcome: TaskOutcome::Stopped,
                })
            }
            // The call is answered and its command is not over: its time ran
            // out and OpenCode moved it to the background.
            "session.tool.success" => {
                let call = word("/id")?;
                let (id, _) = self
                    .0
                    .iter()
                    .find(|(_, shell)| shell.call.as_deref() == Some(call))?;
                Some(TaskReport::Left { id: id.clone() })
            }
            _ => None,
        }
    }
}

/// The folder a shell route is asked about, as its query.
fn place(folder: Option<&str>) -> String {
    let Some(folder) = folder else {
        return String::new();
    };
    let mut query = String::from("location%5Bdirectory%5D=");
    for byte in folder.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            query.push(char::from(byte));
        } else {
            query.push_str(&format!("%{byte:02X}"));
        }
    }
    query.push('&');
    query
}

impl EventReader {
    pub(crate) fn note_shells(&self, event: &Value, properties: &Value) -> Option<DriverEvent> {
        if self.wire != Wire::V2 {
            return None;
        }
        let kind = event.get("type").and_then(Value::as_str)?;
        let folder = event.pointer("/location/directory").and_then(Value::as_str);
        self.shells
            .lock()
            .expect("shells")
            .read(&self.session_id, kind, properties, folder)
            .map(DriverEvent::Task)
    }

    /// The commands that ended while nobody listened.
    pub(crate) async fn missed_shells(&self) -> Vec<DriverEvent> {
        let known: Vec<(String, Option<String>)> = self
            .shells
            .lock()
            .expect("shells")
            .0
            .iter()
            .map(|(id, shell)| (id.clone(), shell.folder.clone()))
            .collect();
        let mut events = Vec::new();
        for (id, folder) in known {
            let path = format!("/shell/{id}?{}", place(folder.as_deref()));
            let runs = self.asked(&path).await.is_some_and(|info| {
                info.pointer("/data/status").and_then(Value::as_str) == Some("running")
            });
            if !runs {
                self.shells.lock().expect("shells").0.remove(&id);
                events.push(DriverEvent::Task(TaskReport::Ended {
                    id,
                    // How it ended was not heard.
                    outcome: TaskOutcome::Completed,
                }));
            }
        }
        events
    }
}

/// Where to ask for the output of a command, and where to end it.
pub(crate) fn output_path(shells: &Shells, id: &str) -> Option<String> {
    shells.path(id, "/output", "")
}

pub(crate) fn stop_path(shells: &Shells, id: &str) -> Option<String> {
    shells.path(id, "", "")
}

/// The end of what a command wrote. The first answer says how much there is.
pub(crate) async fn tail(client: &HttpClient, path: &str) -> Result<String, DriverError> {
    let size = client
        .get(&format!("{path}limit=1"))
        .await?
        .pointer("/data/size")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let from = size.saturating_sub(TAIL);
    let answer = client
        .get(&format!("{path}cursor={from}&limit={TAIL}"))
        .await?;
    Ok(answer
        .pointer("/data/output")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn created(session: &str, background: bool) -> Value {
        json!({"info": {"id": "sh_1", "status": "running", "command": "npm run dev",
            "metadata": {"sessionID": session, "callID": "c1", "background": background},
            "time": {"started": 7}}})
    }

    fn read(shells: &mut Shells, kind: &str, properties: &Value) -> Option<TaskReport> {
        shells.read("ses_1", kind, properties, Some("C:\\my work"))
    }

    #[test]
    fn a_background_command_is_told_from_start_to_end() {
        let mut shells = Shells::default();
        assert_eq!(
            read(&mut shells, "shell.created", &created("ses_2", true)),
            None,
            "another session's"
        );
        let Some(TaskReport::Started(start)) =
            read(&mut shells, "shell.created", &created("ses_1", true))
        else {
            panic!("no start");
        };
        assert!(start.background && start.can_stop);
        assert_eq!(start.call_id.as_deref(), Some("c1"));
        assert_eq!(
            output_path(&shells, "sh_1").as_deref(),
            Some("/api/shell/sh_1/output?location%5Bdirectory%5D=C%3A%5Cmy%20work&")
        );
        for (end, outcome) in [
            (
                json!({"id": "sh_1", "status": "exited", "exit": 0}),
                TaskOutcome::Completed,
            ),
            (
                json!({"id": "sh_1", "status": "exited", "exit": 3}),
                TaskOutcome::Failed,
            ),
            (
                json!({"id": "sh_1", "status": "timeout"}),
                TaskOutcome::Failed,
            ),
            (
                json!({"id": "sh_1", "status": "killed"}),
                TaskOutcome::Stopped,
            ),
        ] {
            read(&mut shells, "shell.created", &created("ses_1", true));
            assert_eq!(
                read(&mut shells, "shell.exited", &end),
                Some(TaskReport::Ended {
                    id: "sh_1".into(),
                    outcome
                })
            );
        }
        assert_eq!(stop_path(&shells, "sh_1"), None);
        assert_eq!(
            read(&mut shells, "shell.deleted", &json!({"id": "sh_1"})),
            None
        );
    }

    #[test]
    fn a_command_that_outlives_its_answered_call_was_left_running() {
        let mut shells = Shells::default();
        read(&mut shells, "shell.created", &created("ses_1", false));
        assert_eq!(
            read(&mut shells, "session.tool.success", &json!({"id": "other"})),
            None
        );
        assert_eq!(
            read(&mut shells, "session.tool.success", &json!({"id": "c1"})),
            Some(TaskReport::Left { id: "sh_1".into() })
        );
    }
}
