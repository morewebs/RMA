//! A chat's running tasks: the commands its App left in the background, and
//! those it has waited for a while. Kept in memory only, and forgotten with
//! the App's process, so nothing is shown that the App has not said since.
//! Native subagents can be background tasks. RMA workers are separate chats
//! and belong in the team menu instead.

use std::time::Duration;

use openremote_core::{Event, EventPayload, SessionId, SessionStatus, TurnOutcome, now_ms};
use openremote_harness::tasks::{TaskOutcome, TaskReport, TaskStart, keep_tail, last_line};
use serde::Serialize;
use serde_json::Value;

use super::{Supervisor, SupervisorError, lock_recovering};

/// How long the agent waits for a command before that is a task.
const LONG_WAIT_MS: i64 = 30_000;
/// Failed tasks kept for the user to see.
const FAILED_KEPT: usize = 10;
/// The most of a command's text that is passed on.
const COMMAND_CHARS: usize = 2_000;
/// An App that has not answered about a task by now will not.
const ANSWER_WAIT: Duration = Duration::from_secs(2);
const STOP_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskView {
    pub id: String,
    /// The App's words for it, where it has some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub state: TaskState,
    /// How long it has run, or ran. Not a time of day, because the reader's
    /// clock can be another one.
    pub for_ms: i64,
    /// Its latest line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub can_stop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    Failed,
}

#[derive(Debug, Default)]
pub(super) struct TaskBoard {
    tasks: Vec<Task>,
}

#[derive(Debug)]
struct Task {
    start: TaskStart,
    started: i64,
    /// The App itself reported it, so it can be asked about.
    reported: bool,
    /// The chat waits for an answer, and the command may be what it is about.
    held: bool,
    /// The user stopped it, so its end is no failure.
    stopping: bool,
    /// Begun in the turn that is open.
    this_turn: bool,
    written: String,
    failed_at: Option<i64>,
}

impl Task {
    fn shows(&self, now: i64) -> bool {
        self.failed_at.is_some()
            || self.start.background
            || (!self.held && now - self.started >= LONG_WAIT_MS)
    }
}

/// The command a tool call runs, by the shape of its input: every App calls
/// its shell tool something else. A file tool can have a `command` too.
fn command_of(input: &Value) -> Option<String> {
    if ["path", "file_path", "filePath"]
        .iter()
        .any(|key| input.get(key).is_some())
    {
        return None;
    }
    ["command", "cmd", "CommandLine", "command_line"]
        .iter()
        .filter_map(|key| input.get(key))
        .find_map(|command| match command {
            Value::String(text) => Some(text.clone()),
            Value::Array(words) => Some(
                words
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        })
        .filter(|command| !command.trim().is_empty())
}

impl TaskBoard {
    fn is_waited_for(&self) -> bool {
        self.tasks
            .iter()
            .any(|task| task.failed_at.is_none() && !task.held && !task.start.background)
    }

    fn at(&self, id: &str) -> Option<usize> {
        self.tasks.iter().position(|task| {
            task.failed_at.is_none()
                && (task.start.id == id || task.start.call_id.as_deref() == Some(id))
        })
    }

    /// The agent's own call to a command began.
    fn called(&mut self, call: &str, input: &Value, now: i64) {
        let Some(command) = command_of(input) else {
            return;
        };
        let title = input
            .get("description")
            .and_then(Value::as_str)
            .filter(|title| !title.trim().is_empty())
            .map(String::from);
        if let Some(at) = self.at(call) {
            let known = &mut self.tasks[at].start;
            known.command.get_or_insert(command);
            known.title = known.title.take().or(title);
            return;
        }
        let start = TaskStart {
            id: call.to_string(),
            call_id: Some(call.to_string()),
            title,
            command: Some(command),
            ..TaskStart::default()
        };
        self.add(start, false, now);
    }

    fn add(&mut self, start: TaskStart, reported: bool, now: i64) {
        self.tasks.push(Task {
            started: start.started.unwrap_or(now).min(now),
            start,
            reported,
            held: false,
            stopping: false,
            this_turn: true,
            written: String::new(),
            failed_at: None,
        });
    }

    /// The agent's call was answered. A command it left running goes on.
    fn answered(&mut self, call: &str, output: &str, is_error: bool, now: i64) {
        let Some(at) = self.at(call).filter(|at| !self.tasks[*at].start.background) else {
            return;
        };
        if !output.trim().is_empty() {
            self.tasks[at].written.clear();
            keep_tail(&mut self.tasks[at].written, output);
        }
        let outcome = if is_error {
            TaskOutcome::Failed
        } else {
            TaskOutcome::Completed
        };
        self.end(at, outcome, now);
    }

    /// Only a failure of a task the user could see is kept.
    fn end(&mut self, at: usize, outcome: TaskOutcome, now: i64) {
        let task = &mut self.tasks[at];
        if outcome == TaskOutcome::Failed && !task.stopping && task.shows(now) {
            task.failed_at = Some(now);
            let failed = |task: &Task| task.failed_at.is_some();
            if self.tasks.iter().filter(|task| failed(task)).count() > FAILED_KEPT {
                if let Some(oldest) = self.tasks.iter().position(failed) {
                    self.tasks.remove(oldest);
                }
            }
        } else {
            self.tasks.remove(at);
        }
    }

    pub(super) fn report(&mut self, report: TaskReport, now: i64) {
        match report {
            TaskReport::Started(start) => self.started(start, now),
            TaskReport::Background(running) => {
                let gone: Vec<String> = self
                    .tasks
                    .iter()
                    .filter(|task| {
                        task.failed_at.is_none()
                            && task.reported
                            && task.start.background
                            && !running.iter().any(|other| other.id == task.start.id)
                    })
                    .map(|task| task.start.id.clone())
                    .collect();
                for id in gone {
                    if let Some(at) = self.at(&id) {
                        self.end(at, TaskOutcome::Completed, now);
                    }
                }
                for start in running {
                    self.started(start, now);
                }
            }
            TaskReport::Left { id } => {
                if let Some(at) = self.at(&id) {
                    self.tasks[at].start.background = true;
                }
            }
            TaskReport::Tail { id, text } => {
                if let Some(at) = self.at(&id) {
                    self.tasks[at].written.clear();
                    keep_tail(&mut self.tasks[at].written, &text);
                }
            }
            TaskReport::Ended { id, outcome } => {
                if let Some(at) = self.at(&id) {
                    self.end(at, outcome, now);
                }
            }
        }
    }

    /// The App named a command. The call that began it, and an earlier word
    /// of the same command, become one task with it.
    fn started(&mut self, start: TaskStart, now: i64) {
        let call = start.call_id.as_deref().and_then(|call| self.at(call));
        let known = self.at(&start.id);
        // Told by its id first, and by its call only now.
        if let (Some(call), Some(known)) = (call, known) {
            if call != known {
                let call = self.tasks.remove(call);
                if let Some(at) = self.at(&start.id) {
                    let task = &mut self.tasks[at];
                    task.start.command = task.start.command.take().or(call.start.command);
                    task.start.title = task.start.title.take().or(call.start.title);
                    task.started = task.started.min(call.started);
                }
            }
        }
        match self
            .at(&start.id)
            .or_else(|| start.call_id.as_deref().and_then(|call| self.at(call)))
        {
            Some(at) => {
                let task = &mut self.tasks[at];
                task.reported = true;
                task.start.id = start.id;
                task.start.call_id = start.call_id.or(task.start.call_id.take());
                task.start.title = start.title.or(task.start.title.take());
                task.start.command = start.command.or(task.start.command.take());
                task.start.background |= start.background;
                task.start.can_stop = start.can_stop;
            }
            None => self.add(start, true, now),
        }
    }

    /// A command nobody has said is running may be what the user is asked
    /// about, so its wait counts from the answer.
    fn hold(&mut self, now: i64) {
        for task in &mut self.tasks {
            task.held |= !task.shows(now);
        }
    }

    fn go_on(&mut self, now: i64) {
        for task in &mut self.tasks {
            if std::mem::take(&mut task.held) {
                task.started = now;
            }
        }
    }

    /// Nothing waits for a command once the turn is over. What a stopped turn
    /// took with it has not failed.
    fn turn_over(&mut self, interrupted: bool) {
        self.tasks.retain_mut(|task| {
            let begun_now = std::mem::take(&mut task.this_turn);
            if interrupted && begun_now {
                task.stopping = true;
            }
            if task.start.background {
                return true;
            }
            task.failed_at.is_some() && !(interrupted && begun_now)
        });
    }

    fn views(&self, now: i64) -> Vec<TaskView> {
        self.tasks
            .iter()
            .filter(|task| task.shows(now))
            .map(|task| TaskView {
                id: task.start.id.clone(),
                title: task.start.title.clone(),
                command: task
                    .start
                    .command
                    .as_ref()
                    .map(|command| command.chars().take(COMMAND_CHARS).collect()),
                state: if task.failed_at.is_some() {
                    TaskState::Failed
                } else {
                    TaskState::Running
                },
                for_ms: (task.failed_at.unwrap_or(now) - task.started).max(0),
                output: last_line(&task.written),
                can_stop: task.start.can_stop && task.failed_at.is_none(),
            })
            .collect()
    }

    /// The running tasks the App can be asked about.
    fn askable(&self, now: i64) -> Vec<String> {
        self.tasks
            .iter()
            .filter(|task| task.reported && task.failed_at.is_none() && task.shows(now))
            .map(|task| task.start.id.clone())
            .collect()
    }

    /// What the transcript says of commands.
    fn note(&mut self, payload: &EventPayload, now: i64) {
        match payload {
            EventPayload::ToolStarted {
                input,
                call_id: Some(call),
                parent_call_id: None,
                ..
            } => self.called(call, input, now),
            EventPayload::ToolResult {
                output,
                is_error,
                call_id: Some(call),
                ..
            } => self.answered(call, output.as_str().unwrap_or_default(), *is_error, now),
            EventPayload::TurnCompleted { coarse, .. } => {
                self.turn_over(*coarse == TurnOutcome::Interrupted);
            }
            EventPayload::SessionStatusChanged { status, .. } => match status {
                SessionStatus::Waiting => self.hold(now),
                SessionStatus::Working => self.go_on(now),
                SessionStatus::Idle => {}
                // The process is gone, or a new one starts.
                _ => self.tasks.clear(),
            },
            _ => {}
        }
    }
}

impl Supervisor {
    /// Whether the chat's agent waits for a command it runs. One it left in
    /// the background, such as a server, does not count.
    pub(super) fn waits_for_command(&self, id: &SessionId) -> bool {
        lock_recovering(&self.tasks)
            .get(id)
            .is_some_and(TaskBoard::is_waited_for)
    }

    pub(super) fn note_tasks(&self, id: &SessionId, events: &[Event]) {
        let mut boards = lock_recovering(&self.tasks);
        for event in events {
            let begins = matches!(event.payload, EventPayload::ToolStarted { .. });
            if begins || boards.contains_key(id) {
                boards
                    .entry(*id)
                    .or_default()
                    .note(&event.payload, now_ms());
            }
        }
        if boards.get(id).is_some_and(|board| board.tasks.is_empty()) {
            boards.remove(id);
        }
    }

    pub(super) fn task_report(&self, id: &SessionId, report: TaskReport) {
        lock_recovering(&self.tasks)
            .entry(*id)
            .or_default()
            .report(report, now_ms());
    }

    pub(super) fn forget_tasks(&self, id: &SessionId) {
        lock_recovering(&self.tasks).remove(id);
    }

    fn task_views(&self, id: &SessionId) -> Vec<TaskView> {
        lock_recovering(&self.tasks)
            .get(id)
            .map(|board| board.views(now_ms()))
            .unwrap_or_default()
    }

    /// What runs in a chat, oldest first. With `output`, the App is asked for
    /// each task's latest line where it does not send that by itself.
    pub async fn running_tasks(
        &self,
        id: &SessionId,
        output: bool,
    ) -> Result<Vec<TaskView>, SupervisorError> {
        self.ensure_here(id)?;
        if output {
            self.read_outputs(id).await;
        }
        Ok(self.task_views(id))
    }

    async fn read_outputs(&self, id: &SessionId) {
        let ids = lock_recovering(&self.tasks)
            .get(id)
            .map(|board| board.askable(now_ms()))
            .unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let Ok(entry) = self.entry(id).await else {
            return;
        };
        let mut asked = Vec::new();
        {
            // Let go before the wait: a message must not queue behind it.
            let mut driver = entry.driver.lock().await;
            for task in ids {
                if let Some(answer) = driver.ask_task_output(&task).await {
                    asked.push((task, answer));
                }
            }
        }
        let until = tokio::time::Instant::now() + ANSWER_WAIT;
        for (task, answer) in asked {
            if let Ok(Ok(Ok(text))) = tokio::time::timeout_at(until, answer).await {
                self.task_report(id, TaskReport::Tail { id: task, text });
            }
        }
    }

    /// Stop one task and leave the chat as it is.
    pub async fn stop_task(
        &self,
        id: &SessionId,
        task: &str,
    ) -> Result<Vec<TaskView>, SupervisorError> {
        self.ensure_here(id)?;
        let can_stop = self
            .task_views(id)
            .iter()
            .find(|view| view.id == task && view.state == TaskState::Running)
            .map(|view| view.can_stop);
        match can_stop {
            // It ended while the user reached for the button.
            None => return Ok(self.task_views(id)),
            Some(false) => {
                return Err(SupervisorError::Conflict(
                    "this chat's App does not let RMA stop one task".into(),
                ));
            }
            Some(true) => {}
        }
        let entry = self.entry(id).await?;
        self.mark_stopping(id, task, true);
        let sent = entry.driver.lock().await.stop_task(task).await;
        let stopped = match sent {
            Ok(None) => Ok(()),
            Ok(Some(answer)) => match tokio::time::timeout(STOP_WAIT, answer).await {
                Ok(Ok(answer)) => answer.map(|_| ()),
                _ => Err("the App did not answer".into()),
            },
            // It ended first.
            Err(openremote_harness::DriverError::NotFound(_)) => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        if let Err(why) = stopped {
            self.mark_stopping(id, task, false);
            return Err(SupervisorError::Conflict(format!(
                "could not stop the task: {why}"
            )));
        }
        Ok(self.task_views(id))
    }

    fn mark_stopping(&self, id: &SessionId, task: &str, stopping: bool) {
        if let Some(board) = lock_recovering(&self.tasks).get_mut(id) {
            if let Some(at) = board.at(task) {
                board.tasks[at].stopping = stopping;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shell(board: &mut TaskBoard, call: &str, now: i64) {
        board.called(call, &json!({"command": "npm test"}), now);
    }

    #[test]
    fn a_command_the_agent_waits_for_is_told_from_one_left_running() {
        let mut board = TaskBoard::default();
        assert!(!board.is_waited_for());
        shell(&mut board, "c1", 0);
        assert!(board.is_waited_for());
        board.report(TaskReport::Left { id: "c1".into() }, 10);
        assert!(!board.is_waited_for());
        shell(&mut board, "c2", 20);
        board.hold(30);
        assert!(!board.is_waited_for(), "it waits for the user's answer");
    }

    fn background(id: &str, call: &str) -> TaskStart {
        TaskStart {
            id: id.into(),
            call_id: Some(call.into()),
            background: true,
            can_stop: true,
            ..TaskStart::default()
        }
    }

    fn ids(board: &TaskBoard, now: i64) -> Vec<String> {
        board.views(now).into_iter().map(|view| view.id).collect()
    }

    fn end(id: &str, outcome: TaskOutcome) -> TaskReport {
        TaskReport::Ended {
            id: id.into(),
            outcome,
        }
    }

    #[test]
    fn a_command_is_a_task_once_it_was_waited_for_30_seconds() {
        let mut board = TaskBoard::default();
        shell(&mut board, "c1", 0);
        assert!(ids(&board, 29_999).is_empty());
        assert_eq!(ids(&board, 30_000), ["c1"]);
        let view = &board.views(30_000)[0];
        assert_eq!(view.command.as_deref(), Some("npm test"));
        assert!(!view.can_stop, "nobody said it can be stopped");
        board.answered("c1", "ok", false, 40_000);
        assert!(ids(&board, 90_000).is_empty());
    }

    #[test]
    fn only_commands_are_tasks() {
        let mut board = TaskBoard::default();
        board.called(
            "a",
            &json!({"prompt": "look", "subagent_type": "Explore"}),
            0,
        );
        board.called("b", &json!({"command": "create", "path": "/a"}), 0);
        board.called("c", &json!({"command": ""}), 0);
        board.called("d", &json!({"command": ["make", "all"]}), 0);
        assert_eq!(ids(&board, 60_000), ["d"]);
        assert_eq!(board.views(60_000)[0].command.as_deref(), Some("make all"));
    }

    #[test]
    fn a_background_command_is_one_task_from_the_first_word_of_it() {
        // Claude Code lists it before it ties it to the call.
        let mut board = TaskBoard::default();
        shell(&mut board, "toolu_1", 0);
        let mut listed = background("b1", "");
        listed.call_id = None;
        listed.title = Some("Start the dev server".into());
        board.report(TaskReport::Background(vec![listed.clone()]), 10);
        board.report(TaskReport::Started(background("b1", "toolu_1")), 11);
        board.answered("toolu_1", "running in background", false, 12);
        let views = board.views(1_000);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].id, "b1");
        assert_eq!(views[0].command.as_deref(), Some("npm test"));
        assert_eq!(views[0].title.as_deref(), Some("Start the dev server"));
        assert!(views[0].can_stop);
        // The turn's end is not its end.
        board.turn_over(false);
        assert_eq!(ids(&board, 2_000), ["b1"]);
        board.report(TaskReport::Background(vec![listed]), 2_500);
        assert_eq!(ids(&board, 3_000), ["b1"]);
        board.report(TaskReport::Background(Vec::new()), 3_000);
        assert!(board.tasks.is_empty(), "one that finished leaves quietly");
    }

    #[test]
    fn a_failure_stays_and_a_stop_is_no_failure() {
        let mut board = TaskBoard::default();
        for id in ["b1", "b2", "b3"] {
            board.report(TaskReport::Started(background(id, id)), 0);
        }
        board.report(
            TaskReport::Tail {
                id: "b1".into(),
                text: "port in use\n".into(),
            },
            1,
        );
        board.report(end("b1", TaskOutcome::Failed), 5_000);
        let at = board.at("b2").unwrap();
        board.tasks[at].stopping = true;
        board.report(end("b2", TaskOutcome::Failed), 5_000);
        board.report(end("b3", TaskOutcome::Stopped), 5_000);
        // The list that follows leaves the failure alone.
        board.report(TaskReport::Background(Vec::new()), 5_001);
        let views = board.views(60_000);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].state, TaskState::Failed);
        assert_eq!(views[0].for_ms, 5_000);
        assert_eq!(views[0].output.as_deref(), Some("port in use"));
        assert!(!views[0].can_stop);
    }

    #[test]
    fn a_short_command_that_fails_is_not_a_failed_task() {
        let mut board = TaskBoard::default();
        shell(&mut board, "c1", 0);
        board.answered("c1", "no match", true, 500);
        assert!(board.tasks.is_empty());
        shell(&mut board, "c2", 0);
        board.answered("c2", "3 failed", true, 45_000);
        assert_eq!(ids(&board, 46_000), ["c2"]);
        // The next turn's end does not take it away, a stop of its own does.
        board.turn_over(false);
        assert_eq!(ids(&board, 46_000), ["c2"]);
        shell(&mut board, "c3", 50_000);
        board.answered("c3", "interrupted", true, 90_000);
        board.turn_over(true);
        assert_eq!(ids(&board, 91_000), ["c2"]);
    }

    #[test]
    fn a_command_that_waits_for_an_answer_is_not_running() {
        let mut board = TaskBoard::default();
        shell(&mut board, "c1", 0);
        board.hold(100);
        assert!(ids(&board, 100_000).is_empty());
        board.go_on(100_000);
        assert!(ids(&board, 129_999).is_empty());
        assert_eq!(ids(&board, 130_000), ["c1"]);
        // One that is shown already goes on while something else is asked.
        board.hold(131_000);
        assert_eq!(ids(&board, 132_000), ["c1"]);
    }

    #[test]
    fn nothing_outlives_the_process() {
        let mut board = TaskBoard::default();
        board.report(TaskReport::Started(background("b1", "c1")), 0);
        for status in [SessionStatus::Idle, SessionStatus::Working] {
            board.note(
                &EventPayload::SessionStatusChanged {
                    status,
                    reason: None,
                },
                1,
            );
            assert_eq!(ids(&board, 2), ["b1"]);
        }
        board.note(
            &EventPayload::SessionStatusChanged {
                status: SessionStatus::Stopped,
                reason: None,
            },
            3,
        );
        assert!(board.tasks.is_empty());
    }
}
