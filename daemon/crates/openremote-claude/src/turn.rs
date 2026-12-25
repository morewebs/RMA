//! Where a turn ends.
//!
//! Claude Code ends every run with a `result`, and one piece of work can take
//! several runs. Two things start another one after a result:
//!
//! A message written during a run. The CLI may fold it into that run, which
//! then ends with one result, or finish the run first and take the message up
//! as a second run. It echoes each message when it takes it up
//! (`--replay-user-messages`), so a result that arrives while a written message
//! has no echo yet is not the last one.
//!
//! A subagent in the background. The CLI answers the call at once and ends its
//! run while the subagent works on; the subagent's report starts the next run.
//! `background_tasks_changed` names everything still at work. A command in the
//! background is left out: a development server never ends, and a chat that
//! waited for one would never rest.
//!
//! The turn the user sees covers all of these runs. Ended at the first result,
//! the rest would land outside any turn, on a chat that reads idle.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_harness::DriverEvent;
use serde_json::Value;

/// How long a result is held for the run that should follow it. The CLI
/// starts the next run within a second of what causes it; silence this long
/// means it will not, and the turn ends as that result said.
const HELD_RESULT_GRACE: Duration = Duration::from_secs(10);

pub(crate) struct TurnGate {
    /// Messages written to the CLI so far.
    written: Arc<AtomicU64>,
    taken: u64,
    /// The CLI has echoed at least once. One that never does is counted on
    /// for nothing, and every result ends its turn as before.
    echoes: bool,
    /// Subagents at work in the background.
    agents: usize,
    /// The end of a run that another run should follow, kept back until that
    /// run's own result replaces it.
    held: Option<DriverEvent>,
    /// The run that follows the held result is under way.
    begun: bool,
    /// The user pressed Stop, and the CLI has not answered that yet.
    stopping: Arc<AtomicBool>,
    /// The last turn is over and nothing has begun since.
    over: bool,
}

impl TurnGate {
    pub(crate) fn new(written: Arc<AtomicU64>, stopping: Arc<AtomicBool>) -> Self {
        Self {
            written,
            taken: 0,
            echoes: false,
            agents: 0,
            held: None,
            begun: false,
            stopping,
            over: false,
        }
    }

    /// The CLI took a message up. An echo with nothing waiting is not one
    /// of this process's messages (a resumed conversation's history).
    pub(crate) fn took_one(&mut self) {
        if self.taken < self.written.load(Ordering::SeqCst) {
            self.taken += 1;
            self.echoes = true;
            self.begun = true;
            self.over = false;
        }
    }

    /// The CLI set a run up. It does so for a settings command too, which
    /// [`Self::answered_a_command`] takes back.
    pub(crate) fn run_set_up(&mut self) {
        self.begun = true;
    }

    pub(crate) fn answered_a_command(&mut self) {
        self.begun = false;
    }

    /// The chat's own agent said or did something. True when it did so by
    /// itself, after its turn was over: a command in the background ended.
    pub(crate) fn went_on(&mut self) -> bool {
        self.begun = true;
        std::mem::take(&mut self.over)
    }

    /// The CLI's list of what works in the background.
    pub(crate) fn background(&mut self, tasks: Option<&Value>) {
        self.agents = tasks
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|task| {
                matches!(
                    task.get("task_type").and_then(Value::as_str),
                    Some("local_agent" | "local_workflow")
                )
            })
            .count();
    }

    /// A written message is still waiting for its run.
    fn owes_a_run(&self) -> bool {
        self.echoes && self.taken < self.written.load(Ordering::SeqCst)
    }

    /// How long to wait for the CLI's next line, where silence would mean
    /// that no other run follows. A run under way may be silent for as long
    /// as its tools take.
    pub(crate) fn patience(&self) -> Option<Duration> {
        (self.held.is_some() && !self.begun && self.agents == 0).then_some(HELD_RESULT_GRACE)
    }

    /// A run ended. Answers the end of the turn, if this is it.
    pub(crate) fn run_ended(&mut self, end: DriverEvent) -> Option<DriverEvent> {
        self.begun = false;
        let coarse = match &end {
            DriverEvent::TurnCompleted { coarse, .. } => *coarse,
            _ => return Some(end),
        };
        let waits = match coarse {
            TurnOutcome::Interrupted => false,
            TurnOutcome::Completed => self.agents > 0 || self.owes_a_run(),
            _ => self.owes_a_run(),
        };
        self.held = Some(end);
        if waits { None } else { self.release(coarse) }
    }

    /// The run that should have followed never began.
    pub(crate) fn gave_up(&mut self) -> Option<DriverEvent> {
        self.release(TurnOutcome::Interrupted)
    }

    /// The CLI answered a Stop. It ends its subagents then, and has no run to
    /// report on when the turn was only waiting for them.
    pub(crate) fn stopped(&mut self) -> Option<DriverEvent> {
        if !self.stopping.swap(false, Ordering::SeqCst)
            || self.held.is_none()
            || self.begun
            || self.owes_a_run()
        {
            return None;
        }
        self.held = Some(DriverEvent::TurnCompleted {
            subtype: "aborted".into(),
            coarse: TurnOutcome::Interrupted,
            is_error: false,
            error_message: None,
        });
        self.agents = 0;
        self.release(TurnOutcome::Interrupted)
    }

    /// The turn is over. A Stop ends it whatever was queued, and so does a
    /// message the CLI never started on.
    fn release(&mut self, coarse: TurnOutcome) -> Option<DriverEvent> {
        if coarse == TurnOutcome::Interrupted {
            self.taken = self.written.load(Ordering::SeqCst);
        }
        self.over = true;
        self.held.take()
    }

    /// The process ended: what was held is the end of the turn after all.
    pub(crate) fn closed(&mut self) -> Option<DriverEvent> {
        self.held.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gate() -> (TurnGate, Arc<AtomicU64>, Arc<AtomicBool>) {
        let written = Arc::new(AtomicU64::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let gate = TurnGate::new(Arc::clone(&written), Arc::clone(&stopping));
        (gate, written, stopping)
    }

    fn end(coarse: TurnOutcome) -> DriverEvent {
        DriverEvent::TurnCompleted {
            subtype: "result".into(),
            coarse,
            is_error: false,
            error_message: None,
        }
    }

    fn outcome(end: Option<DriverEvent>) -> Option<TurnOutcome> {
        end.map(|end| match end {
            DriverEvent::TurnCompleted { coarse, .. } => coarse,
            other => panic!("not an end: {other:?}"),
        })
    }

    /// The CLI's list, as Claude Code 2.1.346 sends it.
    fn at_work(types: &[&str]) -> Value {
        json!(
            types
                .iter()
                .map(|kind| json!({"task_id": "a1", "task_type": kind}))
                .collect::<Vec<_>>()
        )
    }

    #[test]
    fn a_result_ends_the_turn_only_when_no_written_message_waits() {
        let (mut gate, written, _) = gate();
        // An echo before anything was written is history, not a message.
        gate.took_one();
        assert!(!gate.owes_a_run());
        // One message, taken up, answered: its result ends the turn.
        written.fetch_add(1, Ordering::SeqCst);
        assert!(
            !gate.owes_a_run(),
            "a CLI that has not echoed yet is not counted on"
        );
        gate.took_one();
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());
        // A second message written mid-run and not yet taken up: the
        // result that arrives now is not the last one.
        written.fetch_add(2, Ordering::SeqCst);
        gate.took_one();
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_none());
        assert!(gate.patience().is_some(), "silence means it never starts");
        gate.took_one();
        assert_eq!(gate.patience(), None, "a run under way may be silent");
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());
        // An interrupt, or a message the CLI never started on, settles it.
        written.fetch_add(1, Ordering::SeqCst);
        assert!(gate.run_ended(end(TurnOutcome::Interrupted)).is_some());
        assert!(!gate.owes_a_run());
        written.fetch_add(1, Ordering::SeqCst);
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_none());
        assert_eq!(outcome(gate.gave_up()), Some(TurnOutcome::Completed));
        assert!(!gate.owes_a_run());
    }

    #[test]
    fn the_turn_waits_for_subagents_and_not_for_commands() {
        let (mut gate, ..) = gate();
        gate.background(Some(&at_work(&["local_bash"])));
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());

        assert!(gate.went_on(), "another turn, which starts a subagent");
        gate.background(Some(&at_work(&["local_agent", "local_bash"])));
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_none());
        assert_eq!(gate.patience(), None, "a subagent takes the time it takes");
        // It reports, and the run that reads the report ends the turn.
        gate.background(Some(&at_work(&["local_bash"])));
        assert!(gate.patience().is_some());
        gate.run_set_up();
        assert_eq!(gate.patience(), None);
        assert!(!gate.went_on(), "the turn was still open");
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());

        // A turn that failed waits for nobody.
        gate.background(Some(&at_work(&["local_agent"])));
        assert!(gate.run_ended(end(TurnOutcome::Failed)).is_some());
    }

    #[test]
    fn a_settings_command_is_not_the_run_the_turn_waits_for() {
        let (mut gate, ..) = gate();
        gate.background(Some(&at_work(&["local_agent"])));
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_none());
        gate.run_set_up();
        gate.answered_a_command();
        gate.background(Some(&json!([])));
        assert!(gate.patience().is_some());
    }

    #[test]
    fn a_stop_ends_a_turn_that_only_waited_for_subagents() {
        let (mut gate, _, stopping) = gate();
        assert!(gate.stopped().is_none(), "nobody pressed Stop");
        gate.background(Some(&at_work(&["local_agent"])));
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_none());
        stopping.store(true, Ordering::SeqCst);
        assert_eq!(outcome(gate.stopped()), Some(TurnOutcome::Interrupted));
        assert!(gate.stopped().is_none(), "said once");

        // During a run, that run's own result says so.
        stopping.store(true, Ordering::SeqCst);
        gate.run_set_up();
        assert!(gate.stopped().is_none());
        assert_eq!(
            outcome(gate.run_ended(end(TurnOutcome::Interrupted))),
            Some(TurnOutcome::Interrupted)
        );
    }

    #[test]
    fn an_agent_that_goes_on_by_itself_is_noticed_once() {
        let (mut gate, written, _) = gate();
        written.fetch_add(1, Ordering::SeqCst);
        gate.took_one();
        assert!(!gate.went_on());
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());
        // Its background command ended, and it says what came of it.
        assert!(gate.went_on());
        assert!(!gate.went_on());
        assert!(gate.run_ended(end(TurnOutcome::Completed)).is_some());
        // The user's next message is no such thing.
        written.fetch_add(1, Ordering::SeqCst);
        gate.took_one();
        assert!(!gate.went_on());
    }
}
