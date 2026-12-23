//! Bringing the bots what they wait for (`loops.rs`): when it comes, and
//! again from time to time for what could not be brought at once.

use std::sync::{Arc, Weak};
use std::time::Duration;

use openremote_bots::{UpkeepOutcome, now_ms};
use openremote_core::{Event, Origin, SessionId, TurnOutcome};

use super::BotActivityEntry;
use super::loops::{self, CUT_SHORT_MS, End, LateAnswer, Now, On, Wait};
use crate::app::App;
use crate::supervisor::Told;

/// The first look after a start, once the app is up, and the ones after it.
const FIRST: Duration = Duration::from_secs(2);
const EVERY: Duration = Duration::from_secs(30);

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
            app.settle_worker(&chat).await;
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

    /// Deal with what waits for this chat's turn.
    pub(crate) async fn settle_worker(self: &Arc<Self>, chat: &SessionId) {
        for wait in self.bots.loops.waits() {
            if wait.worker().as_ref() == Some(chat) {
                self.settle(&wait).await;
            }
        }
    }

    async fn settle(self: &Arc<Self>, wait: &Wait) {
        if self.supervisor.is_leaving() {
            return;
        }
        let Some(_claim) = self.bots.loops.claim(wait) else {
            return;
        };
        let over = match &wait.on {
            On::Answer => self.settle_answer(wait).await,
            On::Approval => self.settle_approval(wait).await,
            On::Handoff {
                worker,
                target_bot_id,
                item_id,
            } => {
                self.settle_handoff(wait, worker, target_bot_id, item_id)
                    .await
            }
            On::Upkeep { worker } => self.settle_upkeep(wait, worker),
        };
        if over {
            self.bots.loops.done(wait);
        }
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
        let told = match &wait.chat {
            Some(chat) => {
                self.supervisor
                    .tell_chat(chat, &text, None, wait.since, true)
                    .await
            }
            None => Told::Gone,
        };
        match told {
            Told::There => {
                self.note(&wait.bot_id, "question.answer_delivered", || {
                    format!("Told the chat that asked the answer to {}", wait.id)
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
            Told::Later(_) => false,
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
        let (Some(text), Some(chat)) = (loops::decision_text(&approval), &wait.chat) else {
            return true;
        };
        let told = self
            .supervisor
            .tell_chat(chat, &text, None, wait.since, true)
            .await;
        !matches!(told, Told::Later(_))
    }

    async fn settle_handoff(
        self: &Arc<Self>,
        wait: &Wait,
        worker: &SessionId,
        target_bot_id: &str,
        item_id: &str,
    ) -> bool {
        let (end, said) = match self.work_of(worker) {
            Work::GoesOn => return false,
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
        let told = match &wait.chat {
            Some(chat) => {
                let origin = Origin {
                    kind: "agent".into(),
                    chat: *worker,
                    title: format!("@{handle}"),
                    report: false,
                    note: false,
                };
                // A chat somebody stopped is not started again for this.
                let wake = self.supervisor.rested(chat);
                self.supervisor
                    .tell_chat(chat, &text, Some(&origin), wait.since, wake)
                    .await
            }
            None => Told::Gone,
        };
        let summary = match told {
            Told::Later(_) => return false,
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
        let (action, summary) = match self.work_of(worker) {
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

    fn note(&self, bot_id: &str, action: &str, summary: impl FnOnce() -> String) {
        let _ = self
            .bots
            .record_activity(&BotActivityEntry::new(bot_id, action, summary()));
    }

    fn work_of(&self, worker: &SessionId) -> Work {
        // Asked first: a message on its way while the rest is read makes the
        // chat look busy, never at rest.
        let steered = self.supervisor.steer_waits(worker);
        let Ok(session) = self.supervisor.session(worker) else {
            return Work::Gone;
        };
        use openremote_core::SessionStatus::{Starting, Waiting, Working};
        let alive = session.status.is_alive();
        let queued = alive && !session.queue.is_empty() && !session.queue_paused;
        let now = Now {
            alive,
            busy: steered || queued || matches!(session.status, Starting | Working | Waiting),
            at: now_ms(),
        };
        let events = self.supervisor.turn_events(worker);
        match loops::end_of_work(&events, now) {
            Some(end) => Work::Ended(end, events),
            None => Work::GoesOn,
        }
    }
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
