//! Subagents that work on after the agent has nothing left to do.
//!
//! OpenCode 2 starts a subagent and answers the call at once. The agent then
//! ends its run, and the session is idle until a subagent reports: the report
//! goes into the session's inbox and starts a new run. To the user that is
//! one piece of work, so the turn stays open until the last report is in.
//! Interrupting the idle session does nothing. A stop ends the subagents, and
//! the run that each cancelled one's report starts.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_harness::DriverEvent;
use serde_json::{Value, json};

use crate::driver::session_interrupt_path;
use crate::listen::Wire;
use crate::reader::EventReader;

/// How soon after a subagent's end its report has started a new run.
const REPORT_WAIT: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(crate) struct Background {
    /// The subagents' sessions that have not reported yet.
    pub(crate) running: HashSet<String>,
    /// The end of the turn, kept until they have.
    held: Option<DriverEvent>,
    /// The user stopped the turn while it waited for them.
    pub(crate) stopping: bool,
}

impl Background {
    /// The end of a run: the end of the turn too, unless a subagent is still
    /// to report.
    pub(crate) fn boundary(&mut self, end: DriverEvent) -> Option<DriverEvent> {
        let DriverEvent::TurnCompleted { coarse, .. } = &end else {
            return Some(end);
        };
        let waits = !self.running.is_empty();
        if waits && (self.stopping || *coarse == TurnOutcome::Completed) {
            self.held = Some(end);
            return None;
        }
        self.held = Some(end);
        self.take()
    }

    fn take(&mut self) -> Option<DriverEvent> {
        let end = self.held.take()?;
        if std::mem::take(&mut self.stopping) {
            return Some(DriverEvent::TurnCompleted {
                subtype: "aborted".into(),
                coarse: TurnOutcome::Interrupted,
                is_error: false,
                error_message: None,
            });
        }
        Some(end)
    }

    /// A new message: what the last turn waited for is not its end.
    pub(crate) fn new_turn(&mut self) {
        self.held = None;
        self.stopping = false;
    }

    /// The kept end, once nobody is left to report.
    fn release(&mut self) -> Option<DriverEvent> {
        if !self.running.is_empty() {
            return None;
        }
        self.take()
    }
}

pub(crate) fn is_end(kind: &str) -> bool {
    matches!(
        kind,
        "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted"
    )
}

impl EventReader {
    /// What an event of the chat's own session says of its subagents.
    pub(crate) async fn note_background(&mut self, kind: &str, properties: &Value) {
        let word = |path: &str| properties.pointer(path).and_then(Value::as_str);
        let stops = {
            let mut background = self.background.lock().expect("background");
            match kind {
                "session.tool.success" if word("/metadata/status") == Some("running") => {
                    if let Some(id) = word("/metadata/sessionID") {
                        background.running.insert(id.to_string());
                    }
                    false
                }
                "session.inbox.enqueued" => {
                    if let Some(id) = word("/item/payload/metadata/childID") {
                        background.running.remove(id);
                    }
                    false
                }
                "session.execution.started" => {
                    background.held = None;
                    background.stopping
                }
                _ => false,
            }
        };
        if stops {
            self.interrupt(&self.session_id).await;
        }
    }

    async fn interrupt(&self, session: &str) {
        let path = session_interrupt_path(self.wire, session);
        if let Err(e) = self.client.post(&path, json!({})).await {
            eprintln!("opencode: could not stop {session}: {e}");
        }
    }

    /// The turn waits for subagents. Make sure they are at work: a report
    /// that was missed would leave the chat waiting for good. Answers the end
    /// of the turn when nobody is.
    pub(crate) async fn check_background(&mut self) -> Option<DriverEvent> {
        if self.background.lock().expect("background").held.is_none() {
            return None;
        }
        let active = self.asked("/session/active").await?;
        let active = active.get("data")?.as_object()?;
        if active.contains_key(&self.session_id) {
            return None;
        }
        let end = {
            let mut background = self.background.lock().expect("background");
            background.running.retain(|id| active.contains_key(id));
            background.release()?
        };
        self.turn_open.swap(false, Ordering::SeqCst).then_some(end)
    }

    /// A subagent came to its end. Its report follows at once and starts the
    /// next run; without one, there is nothing more to wait for.
    pub(crate) async fn background_ended(
        &mut self,
        kind: &str,
        session: &str,
    ) -> Option<DriverEvent> {
        let waits = {
            let background = self.background.lock().expect("background");
            background.held.is_some() && background.running.contains(session)
        };
        if self.wire != Wire::V2 || !waits || !(is_end(kind) || kind == "session.deleted") {
            return None;
        }
        tokio::time::sleep(REPORT_WAIT).await;
        self.check_background().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::missed::tests::{Answers, answer, connect, event, served, short};

    fn working(answers: &Answers, sessions: &[&str]) {
        let active: serde_json::Map<_, _> = sessions
            .iter()
            .map(|id| (id.to_string(), json!({"type": "running"})))
            .collect();
        answer(answers, "/session/active", Value::Object(active));
    }

    async fn own(reader: &mut EventReader, kind: &str, more: Value) -> Vec<String> {
        let mut data = json!({"sessionID": "ses_1"});
        for (name, value) in more.as_object().unwrap() {
            data[name] = value.clone();
        }
        let events = reader.read(event(kind, data)).await;
        events.iter().map(short).collect()
    }

    async fn start(reader: &mut EventReader, child: &str) {
        let created = json!({"sessionID": child, "parentID": "ses_1"});
        reader.read(event("session.created", created)).await;
        let started = json!({"id": child, "assistantMessageID": "m1", "content": [],
            "metadata": {"sessionID": child, "status": "running"}});
        assert_eq!(own(reader, "session.tool.success", started).await.len(), 1);
    }

    async fn report(reader: &mut EventReader, child: &str) {
        let item = json!({"type": "synthetic", "payload": {"metadata":
            {"source": "subagent", "childID": child, "state": "completed"}}});
        let told = own(reader, "session.inbox.enqueued", json!({"item": item})).await;
        assert!(told.is_empty());
        let told = own(reader, "session.execution.started", json!({})).await;
        assert!(told.is_empty());
    }

    const DONE: &str = "session.execution.succeeded";

    #[tokio::test]
    async fn the_turn_lasts_until_the_last_subagent_has_reported() {
        let (mut reader, answers) = served().await;
        start(&mut reader, "ses_2").await;
        start(&mut reader, "ses_3").await;
        working(&answers, &["ses_2", "ses_3"]);
        assert!(own(&mut reader, DONE, json!({})).await.is_empty());
        report(&mut reader, "ses_2").await;
        working(&answers, &["ses_3"]);
        assert!(own(&mut reader, DONE, json!({})).await.is_empty());
        report(&mut reader, "ses_3").await;
        working(&answers, &[]);
        assert_eq!(own(&mut reader, DONE, json!({})).await, ["Completed"]);
    }

    #[tokio::test]
    async fn a_failed_run_ends_the_turn_whoever_is_still_at_work() {
        let (mut reader, _) = served().await;
        start(&mut reader, "ses_2").await;
        let error = json!({"error": {"message": "no credit"}});
        let told = own(&mut reader, "session.execution.failed", error).await;
        assert_eq!(told, ["Failed"]);
    }

    #[tokio::test]
    async fn a_subagent_that_ends_without_a_report_holds_nothing_up() {
        // It was gone before the run ended.
        let (mut reader, answers) = served().await;
        start(&mut reader, "ses_2").await;
        working(&answers, &[]);
        assert_eq!(own(&mut reader, DONE, json!({})).await, ["Completed"]);
        // It ends while the turn waits for it.
        let (mut reader, answers) = served().await;
        start(&mut reader, "ses_2").await;
        working(&answers, &["ses_2"]);
        assert!(own(&mut reader, DONE, json!({})).await.is_empty());
        working(&answers, &[]);
        let gone = event("session.deleted", json!({"sessionID": "ses_2"}));
        let told: Vec<_> = reader.read(gone).await.iter().map(short).collect();
        assert_eq!(told, ["Completed"]);
        // Nobody listened when it ended.
        let (mut reader, answers) = served().await;
        start(&mut reader, "ses_2").await;
        working(&answers, &["ses_2"]);
        assert!(own(&mut reader, DONE, json!({})).await.is_empty());
        assert!(connect(&mut reader).await.is_empty());
        working(&answers, &[]);
        assert_eq!(connect(&mut reader).await, ["Completed"]);
    }

    #[tokio::test]
    async fn a_stopped_turn_ends_as_stopped_once_all_are_gone() {
        let (mut reader, answers) = served().await;
        start(&mut reader, "ses_2").await;
        working(&answers, &["ses_2"]);
        assert!(own(&mut reader, DONE, json!({})).await.is_empty());
        reader.background.lock().unwrap().stopping = true;
        report(&mut reader, "ses_2").await;
        // The run its report started can be over before it is stopped.
        assert_eq!(own(&mut reader, DONE, json!({})).await, ["Interrupted"]);
        assert!(!reader.background.lock().unwrap().stopping);
    }
}
