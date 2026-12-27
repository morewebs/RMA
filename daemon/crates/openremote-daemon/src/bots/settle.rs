//! Bringing the bots what they wait for (`loops.rs`): when it comes, and
//! again from time to time for what could not be brought at once.

use std::sync::{Arc, Weak};
use std::time::Duration;

use openremote_bots::{ChiefItemDisposition, RunOutcome, UpkeepOutcome, now_ms};
use openremote_core::{Event, Origin, Session, SessionId, TurnOutcome};

use super::loops::{self, CUT_SHORT_MS, End, LateAnswer, Now, On, Wait};
use super::{BotActivityEntry, RoutineEnd, RunOf, failure_of};
use crate::app::App;
use crate::supervisor::{Message, Told, Wake};

/// The first look after a start, once the app is up, and the ones after it.
const FIRST: Duration = Duration::from_secs(2);
const EVERY: Duration = Duration::from_secs(30);
/// A run whose message has not come up in its chat by then never began.
const TO_START_MS: i64 = 60 * 1_000;
/// A run still open after a day no longer holds up the next one.
const RUN_STUCK_MS: i64 = 24 * 60 * 60 * 1_000;
/// So many times the same call, one after the other, is no work. Waiting for
/// a long build or for other agents is, and that asks the same many times.
const ALIKE_LIMIT: u32 = 100;

/// Hear of the turns that end, and look at what waits from time to time.
pub(crate) fn start(app: &Arc<App>) {
    let weak = Arc::downgrade(app);
    app.supervisor.set_turn_listener({
        let weak = Weak::clone(&weak);
        move |chat, outcome| turn_ended(&weak, chat, outcome)
    });
    tokio::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            let Some(app) = weak.upgrade() else {
                return;
            };
            app.settle_waits().await;
            app.bots
                .loops
                .prune(|chat| app.supervisor.session(chat).is_ok());
            drop(app);
            tokio::time::sleep(EVERY).await;
        }
    });
}

fn turn_ended(app: &Weak<App>, chat: SessionId, outcome: TurnOutcome) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let app = Weak::clone(app);
    runtime.spawn(async move {
        if outcome == TurnOutcome::Interrupted {
            let grace = u64::try_from(CUT_SHORT_MS).unwrap_or(0) + 200;
            tokio::time::sleep(Duration::from_millis(grace)).await;
        }
        if let Some(app) = app.upgrade() {
            if outcome == TurnOutcome::Completed {
                super::events::chat_finished(&app.bots, &chat);
            }
            app.settle_chat(&chat, outcome).await;
        }
    });
}

impl App {
    /// Deal with everything that has come.
    pub(crate) async fn settle_waits(self: &Arc<Self>) {
        for wait in self.bots.loops.waits() {
            self.settle(&wait).await;
        }
    }

    /// Deal with what waits for this chat, now that its turn has ended. What
    /// the chat itself is owed comes first: until that is done, the work it
    /// was handed goes on. After a turn that broke or was cut short, what it
    /// is owed waits for the next round: tries at once would all fail alike.
    async fn settle_chat(self: &Arc<Self>, chat: &SessionId, outcome: TurnOutcome) {
        let goes_on = outcome == TurnOutcome::Completed;
        let (owed, rest): (Vec<_>, Vec<_>) = self
            .bots
            .loops
            .waits()
            .into_iter()
            .partition(|wait| wait.chat.as_ref() == Some(chat));
        for wait in owed.iter().chain(&rest) {
            let owed = goes_on && wait.chat.as_ref() == Some(chat);
            if owed || wait.worker().as_ref() == Some(chat) {
                self.settle(wait).await;
            }
        }
    }

    /// Deal with a wait, and with one that replaced it meanwhile: whoever
    /// brought that one found this one taken.
    async fn settle(self: &Arc<Self>, wait: &Wait) {
        let mut wait = wait.clone();
        while self.settle_one(&wait).await {
            match self.bots.loops.later(&wait) {
                Some(later) => wait = later,
                None => return,
            }
        }
    }

    /// Whether the wait was there and free to deal with.
    async fn settle_one(self: &Arc<Self>, wait: &Wait) -> bool {
        if self.supervisor.is_leaving() {
            return false;
        }
        let Some(_claim) = self.bots.loops.claim(wait) else {
            return false;
        };
        let over = match &wait.on {
            On::Answer => self.settle_answer(wait).await,
            On::Approval => self.settle_approval(wait).await,
            On::Handoff {
                worker,
                target_bot_id,
                item_id,
                after,
            } => {
                self.settle_handoff(wait, worker, target_bot_id, item_id, *after)
                    .await
            }
            On::Upkeep { worker } => self.settle_upkeep(wait, worker),
            On::Run {
                worker,
                of,
                prompt,
                max_steps,
            } => self.settle_run(wait, worker, of, prompt, *max_steps).await,
        };
        if over {
            self.bots.loops.done(wait);
            // While the wait is still on disk, so is what became of it.
            if let Some(chat) = &wait.chat {
                if !self.bots.loops.waits().contains(wait) {
                    self.supervisor.ledger().settled(chat, &wait.key());
                }
            }
        }
        true
    }

    async fn tell(
        self: &Arc<Self>,
        wait: &Wait,
        text: &str,
        origin: Option<&Origin>,
        wake: Wake,
    ) -> Told {
        let Some(chat) = &wait.chat else {
            return Told::Gone;
        };
        let message = Message {
            key: &wait.key(),
            text,
            origin,
            since: wait.since,
            wake,
        };
        self.supervisor.tell_chat(chat, &message).await
    }

    async fn settle_answer(self: &Arc<Self>, wait: &Wait) -> bool {
        let questions = match self.bots.list_questions(&wait.bot_id) {
            Ok(questions) => questions,
            // A deleted bot has nobody to tell.
            Err(openremote_bots::BotError::NotFound(_)) => return true,
            Err(e) => {
                eprintln!("warning: bot {}: questions: {e}", wait.bot_id);
                return false;
            }
        };
        let Some(question) = questions.iter().find(|q| q.id == wait.id) else {
            return true;
        };
        match question.status.as_str() {
            "open" => return false,
            "answered" => {}
            _ => return true,
        }
        let text = loops::answer_text(question);
        match self.tell(wait, &text, None, Wake::Owner).await {
            Told::There => {
                self.note(&wait.bot_id, "question.answer_delivered", || {
                    format!("Told the chat that asked the answer to {}", wait.id)
                });
                true
            }
            Told::Removed => {
                self.note(&wait.bot_id, "question.answer_removed", || {
                    format!("The answer to {} was taken out of the queue", wait.id)
                });
                true
            }
            Told::Gone => {
                let late = LateAnswer {
                    id: wait.id.clone(),
                    bot_id: wait.bot_id.clone(),
                    text,
                    at: now_ms(),
                    told: None,
                };
                let kept = self.bots.loops.add_late(late);
                if let Err(e) = &kept {
                    eprintln!("warning: bot {}: a late answer: {e}", wait.bot_id);
                }
                kept.is_ok()
            }
            Told::Queued | Told::Later(_) => false,
        }
    }

    async fn settle_approval(self: &Arc<Self>, wait: &Wait) -> bool {
        let approval = match self.bots.policy.approval(&wait.id) {
            Ok(Some(approval)) => approval,
            Ok(None) => return true,
            Err(e) => {
                eprintln!("warning: approval {}: {e}", wait.id);
                return false;
            }
        };
        if approval.status == "pending" {
            return false;
        }
        let Some(text) = loops::decision_text(&approval) else {
            // The call has run meanwhile: what waits in the queue would have
            // it made again.
            if let Some(chat) = &wait.chat {
                self.supervisor.withdraw(chat, &wait.key()).await;
            }
            return true;
        };
        let wake = match approval.status.as_str() {
            "allowed" => Wake::Owner,
            // Saying no is no reason to set a chat to work.
            "denied" => Wake::Never,
            _ => Wake::News,
        };
        let told = self.tell(wait, &text, None, wake).await;
        !matches!(told, Told::Queued | Told::Later(_))
    }

    async fn settle_handoff(
        self: &Arc<Self>,
        wait: &Wait,
        worker: &SessionId,
        target_bot_id: &str,
        item_id: &str,
        after: Option<u64>,
    ) -> bool {
        // Asked before the chat is looked at: what is brought to it opens its
        // turn before it is no longer waited for.
        let waits = self.waits_for_something(target_bot_id, worker);
        let (end, said) = match self.work_of(worker, after) {
            Work::GoesOn => return false,
            Work::Ended(End::Finished { turn }, _) if waits => {
                if after != Some(turn) {
                    let mut further = wait.clone();
                    if let On::Handoff { after, .. } = &mut further.on {
                        *after = Some(turn);
                    }
                    self.bots.loops.replace(wait, further);
                }
                return false;
            }
            Work::Gone => (None, String::new()),
            Work::Ended(end, events) => {
                // The last message is the answer; the ones before it say
                // what the bot was about to do.
                let said = turn_of(&end).and_then(|turn| loops::said_in(&events, turn).pop());
                (Some(end), said.unwrap_or_default())
            }
        };
        let handle = match self.bots.store.get_bot(target_bot_id) {
            Ok(bot) => bot.handle,
            Err(_) => target_bot_id.to_string(),
        };
        let text = loops::result_text(&handle, item_id, worker, end.as_ref(), &said);
        let origin = Origin {
            kind: "agent".into(),
            chat: *worker,
            title: format!("@{handle}"),
            report: false,
            note: false,
            message: None,
        };
        let told = self.tell(wait, &text, Some(&origin), Wake::News).await;
        let summary = match told {
            Told::Queued | Told::Later(_) => return false,
            Told::Removed => {
                format!("The result of '{item_id}' (session {worker}) was taken out of the queue")
            }
            Told::There => format!("@{handle} is done with '{item_id}' (session {worker})"),
            Told::Gone => format!(
                "@{handle} is done with '{item_id}' (session {worker}); the chat that asked is gone"
            ),
        };
        self.note(&wait.bot_id, "handoff.result", || summary);
        self.notify_data_changed("handoffs", Some(target_bot_id.to_string()));
        true
    }

    /// Save the memory an upkeep turn wrote.
    fn settle_upkeep(&self, wait: &Wait, worker: &SessionId) -> bool {
        let (action, summary) = match self.work_of(worker, None) {
            Work::GoesOn => return false,
            Work::Ended(End::Finished { turn }, events) => {
                let reply = loops::said_in(&events, turn).join("\n\n");
                match self.bots.store.apply_memory_upkeep(&wait.bot_id, &reply) {
                    Ok(UpkeepOutcome::Saved(snapshot)) => {
                        self.notify_data_changed("memories", Some(wait.bot_id.clone()));
                        (
                            "memory.upkeep_saved",
                            format!(
                                "Saved the memory from session {worker} (before it: snapshot {})",
                                snapshot.id
                            ),
                        )
                    }
                    Ok(UpkeepOutcome::Unchanged) => (
                        "memory.upkeep_unchanged",
                        format!("Session {worker} left the memory as it was"),
                    ),
                    Err(e) => (
                        "memory.upkeep_refused",
                        format!("The memory from session {worker} was not saved: {e}"),
                    ),
                }
            }
            Work::Ended(..) | Work::Gone => (
                "memory.upkeep_unfinished",
                format!("Session {worker} ended before it wrote the memory"),
            ),
        };
        self.note(&wait.bot_id, action, || summary);
        true
    }

    /// See a run through to its end: record how it ended, and stop one that
    /// never would.
    async fn settle_run(
        &self,
        wait: &Wait,
        worker: &SessionId,
        of: &RunOf,
        prompt: &str,
        max_steps: u32,
    ) -> bool {
        let age = now_ms() - wait.since;
        let steered = self.supervisor.steer_waits(worker);
        let Ok(session) = self.supervisor.session(worker) else {
            let gone = "its chat was deleted".to_string();
            self.run_ended(wait, worker, of, (RunOutcome::Stopped, 0, Some(gone)), "");
            return true;
        };
        let busy = steered || is_busy(&session);
        let events = self.supervisor.turn_events(worker);
        let Some(part) = loops::run_part(&events, prompt, wait.since) else {
            let queued = session.queue.iter().any(|q| q.text.contains(prompt.trim()));
            if (busy || queued || age < TO_START_MS) && age < RUN_STUCK_MS {
                return false;
            }
            let why = "its message never reached the chat".to_string();
            self.run_ended(wait, worker, of, (RunOutcome::Stopped, 0, Some(why)), "");
            return true;
        };
        let steps = loops::steps_in(part);
        let now = Now {
            alive: session.status.is_alive(),
            busy,
            at: now_ms(),
        };
        let end = loops::end_of_work(part, now);
        // Agents it started, or messages for it, are part of the work.
        let goes_on = self.supervisor.with_store(|s| s.goes_on(worker));
        let (outcome, why, turn) = match end {
            Some(End::Finished { turn }) if !goes_on => (RunOutcome::Succeeded, None, Some(turn)),
            Some(End::Failed { turn, reason }) if !goes_on => {
                let why = reason.unwrap_or_else(|| "the turn failed".to_string());
                (failure_of(&why), Some(why), Some(turn))
            }
            Some(End::Stopped { turn }) => {
                let why = "it was stopped before it finished".to_string();
                (RunOutcome::Stopped, Some(why), Some(turn))
            }
            Some(End::NeverStarted) => {
                let why = "it never started".to_string();
                (RunOutcome::Failed, Some(why), None)
            }
            _ => {
                let limit = if steps.made > max_steps {
                    let why = format!("it made more than {max_steps} tool calls");
                    Some((RunOutcome::StoppedMaxSteps, why))
                } else if steps.alike >= ALIKE_LIMIT {
                    let why = format!("it made the same call {} times in a row", steps.alike);
                    Some((RunOutcome::StoppedLoop, why))
                } else {
                    None
                };
                let Some((outcome, why)) = limit else {
                    if age < RUN_STUCK_MS {
                        return false;
                    }
                    // Left as it is, but it no longer holds up the next run.
                    let why = "it was still at work after a day".to_string();
                    self.run_ended(
                        wait,
                        worker,
                        of,
                        (RunOutcome::Stopped, steps.made, Some(why)),
                        "",
                    );
                    return true;
                };
                if let Err(e) = self.supervisor.interrupt(worker).await {
                    eprintln!("warning: chat {worker}: a run past its limit: {e}");
                    return false;
                }
                let _ = self
                    .supervisor
                    .append_note(worker, format!("RMA stopped this scheduled run: {why}."));
                (outcome, Some(why), None)
            }
        };
        let said = turn.and_then(|turn| loops::said_in(part, turn).pop());
        let said = said.unwrap_or_default();
        self.run_ended(wait, worker, of, (outcome, steps.made, why), &said);
        true
    }

    fn run_ended(
        &self,
        wait: &Wait,
        worker: &SessionId,
        of: &RunOf,
        (outcome, steps, why): (RunOutcome, u32, Option<String>),
        said: &str,
    ) {
        let bot = &wait.bot_id;
        let went_well = outcome == RunOutcome::Succeeded;
        if let RunOf::Routine(id) = of {
            let end = RoutineEnd {
                outcome,
                steps,
                session_id: Some(worker.to_string()),
                error: why,
                started_at: wait.since,
            };
            match self.bots.finish_routine_run(id, end) {
                Ok((routine, _)) => {
                    let tells = routine.event.is_some_and(|event| event.only_tells);
                    if tells && went_well {
                        self.keep_finding(bot, Some(id.clone()), said);
                    }
                }
                Err(e) => eprintln!("warning: bot {bot}: routine {id}: {e}"),
            }
            // What came during the run starts the next one.
            self.bots.events.wake();
            self.notify_data_changed("routines", Some(bot.clone()));
            return;
        }
        let what = match of {
            RunOf::Automation(id) => format!("Automation '{id}'"),
            RunOf::CheckIn(_) => "A check".to_string(),
            RunOf::LookAround => "Look Around".to_string(),
            RunOf::ChiefSweep => "The Chief of Staff's sweep".to_string(),
            RunOf::Routine(_) | RunOf::MemoryUpkeep => return,
        };
        if !went_well {
            let why = why.unwrap_or_default();
            self.note(bot, "schedule.run_unfinished", || {
                format!("{what} did not finish (session {worker}): {why}")
            });
            return;
        }
        let check = match of {
            RunOf::Automation(_) => return,
            RunOf::CheckIn(id) => Some(id.clone()),
            _ => None,
        };
        let found = self.keep_finding(bot, check, said);
        if *of == RunOf::ChiefSweep {
            let (title, reason, disposition) = match &found {
                Some((title, _)) => (
                    title.as_str(),
                    "Raised to Needs You",
                    ChiefItemDisposition::Raised,
                ),
                None => (
                    "Quiet sweep",
                    "Nothing to report",
                    ChiefItemDisposition::HeldBack,
                ),
            };
            let closed =
                self.bots
                    .routines
                    .record_chief_closed_item(bot, title, reason, disposition);
            if let Err(e) = closed {
                eprintln!("warning: bot {bot}: the Chief of Staff's record: {e}");
            }
        }
        self.notify_data_changed("routines", Some(bot.clone()));
    }

    /// Keeps what a run that only looks found, if it found something.
    fn keep_finding(
        &self,
        bot: &str,
        check: Option<String>,
        said: &str,
    ) -> Option<(String, String)> {
        let found = loops::finding(said)?;
        let owner = self.bots.store.get_bot(bot).ok().and_then(|b| b.owner_id);
        let owner = owner.unwrap_or_else(|| "local".to_string());
        let (title, summary) = &found;
        let kept = self
            .bots
            .routines
            .record_check_in_item(bot, check, owner, title, summary);
        if let Err(e) = kept {
            eprintln!("warning: bot {bot}: what a check found: {e}");
        }
        Some(found)
    }

    fn note(&self, bot_id: &str, action: &str, summary: impl FnOnce() -> String) {
        let _ = self
            .bots
            .record_activity(&BotActivityEntry::new(bot_id, action, summary()));
    }

    /// Whether a bot's chat waits for something RMA will bring it: an answer,
    /// a decision on a call, the result of work it handed on.
    fn waits_for_something(&self, bot_id: &str, chat: &SessionId) -> bool {
        let id = chat.to_string();
        // In this order: what is answered is among the waits before it is no
        // longer open.
        let questions = self.bots.list_open_questions(bot_id).unwrap_or_default();
        if questions
            .iter()
            .any(|q| q.session_id.as_deref() == Some(&*id))
        {
            return true;
        }
        let approvals = self.bots.policy.list_pending_approvals(Some(bot_id));
        let approvals = approvals.unwrap_or_default();
        if approvals
            .iter()
            .any(|a| a.session_id == id && a.arguments_sha256.is_some())
        {
            return true;
        }
        let waits = self.bots.loops.waits();
        waits
            .iter()
            .any(|wait| wait.chat.as_ref() == Some(chat) && !self.is_held(wait, chat))
    }

    /// Whether what a chat is owed lies in its queue and RMA will not send it
    /// on by itself: the user stopped the chat, RMA has tried often enough, or
    /// the chat is down and is not started for it. Only the user moves it then.
    fn is_held(&self, wait: &Wait, chat: &SessionId) -> bool {
        let ledger = self.supervisor.ledger();
        let Some(owed) = ledger.owed(chat, &wait.key()).filter(|o| o.waited) else {
            return false;
        };
        if owed.given_up() || ledger.is_stopped(chat) {
            return true;
        }
        let down = self
            .supervisor
            .session(chat)
            .is_ok_and(|s| !s.status.is_alive());
        let wakes = match wait.on {
            On::Answer => true,
            On::Approval => {
                let approval = self.bots.policy.approval(&wait.id);
                approval.is_ok_and(|a| a.is_some_and(|a| a.status == "allowed"))
            }
            On::Handoff { .. } | On::Upkeep { .. } | On::Run { .. } => false,
        };
        down && !wakes
    }

    fn work_of(&self, worker: &SessionId, after: Option<u64>) -> Work {
        // Asked first: a message on its way while the rest is read makes the
        // chat look busy, never at rest.
        let steered = self.supervisor.steer_waits(worker);
        let Ok(session) = self.supervisor.session(worker) else {
            return Work::Gone;
        };
        let now = Now {
            alive: session.status.is_alive(),
            busy: steered || is_busy(&session),
            at: now_ms(),
        };
        let events = self.supervisor.turn_events(worker);
        match loops::end_after(&events, after, now) {
            Some(end) => Work::Ended(end, events),
            None => Work::GoesOn,
        }
    }
}

/// A turn runs, or messages wait that are sent on by themselves.
fn is_busy(session: &Session) -> bool {
    use openremote_core::SessionStatus::{Starting, Waiting, Working};
    let queued = session.status.is_alive() && !session.queue.is_empty() && !session.queue_paused;
    queued || matches!(session.status, Starting | Working | Waiting)
}

enum Work {
    GoesOn,
    Gone,
    Ended(End, Vec<Event>),
}

fn turn_of(end: &End) -> Option<u64> {
    match end {
        End::Finished { turn } | End::Failed { turn, .. } | End::Stopped { turn } => Some(*turn),
        End::NeverStarted => None,
    }
}
