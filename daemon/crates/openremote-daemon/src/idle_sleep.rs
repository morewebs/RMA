//! Ending the Apps of chats nobody has used for a while. An App that stays up
//! holds memory for as long as RMA runs; the chat goes on from its own
//! conversation with the next message, which starts the App again.
//!
//! How long is [`crate::lifecycle::IdlePolicy`]'s to say.

use std::sync::Arc;
use std::time::Duration;

use openremote_core::{Event, EventPayload, SessionId, SessionStatus, TurnOutcome, now_ms};

use crate::app::App;
use crate::lifecycle::IdlePolicy;
use crate::supervisor::{TaskState, lock_recovering};

const EVERY: Duration = Duration::from_secs(60);

/// The Apps' own alarms: they ring in the App's process, and never in one
/// that has ended.
const ALARMS: [&str; 2] = ["CronCreate", "ScheduleWakeup"];

/// The Apps' own names for starting an agent of theirs. It works in the App's
/// process, and not every App says when it is done.
const AGENTS: [&str; 3] = ["Agent", "Task", "spawn_agent"];

pub(crate) fn start(app: &Arc<App>) {
    let mut every = EVERY;
    // For tests, which cannot wait for half an hour.
    let short = std::env::var("OPENREMOTE_IDLE_SLEEP_MS")
        .ok()
        .and_then(|ms| ms.parse().ok().map(Duration::from_millis));
    if let Some(short) = short {
        every = short;
        lock_recovering(&app.lifecycle).set_policy(IdlePolicy::with_timeouts(short, short, 0));
    }
    let app = Arc::downgrade(app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            let Some(app) = app.upgrade() else { return };
            app.sleep_idle_chats().await;
        }
    });
}

impl App {
    async fn sleep_idle_chats(self: &Arc<Self>) {
        let due = lock_recovering(&self.lifecycle).due_to_sleep(now_ms());
        for chat in due {
            if self.supervisor.is_leaving() {
                return;
            }
            if self.may_sleep(&chat).await {
                if let Err(e) = self.supervisor.sleep(&chat).await {
                    eprintln!("chat {chat} stays awake: {e}");
                }
            }
        }
    }

    /// Whether ending the chat's App loses nothing and is noticed by nobody.
    async fn may_sleep(&self, chat: &SessionId) -> bool {
        // A bot is told what it waits for only while its chat is up.
        let waits = self.bots.loops.waits();
        if waits
            .iter()
            .any(|wait| wait.chat.as_ref() == Some(chat) || wait.worker().as_ref() == Some(chat))
        {
            return false;
        }
        let in_background = self.supervisor.running_tasks(chat, false).await;
        let events = self.supervisor.turn_events(chat);
        self.supervisor.is_at_rest(chat)
            && in_background.is_ok_and(|tasks| tasks.iter().all(|t| t.state != TaskState::Running))
            && !(self.supervisor.session(chat)).is_ok_and(|s| agents_may_work(&s.harness, &events))
            && !events.iter().any(|event| {
                matches!(&event.payload, EventPayload::ToolStarted { name, .. }
                    if ALARMS.contains(&name.as_str()))
            })
    }
}

/// Whether agents the App started in its present process may still be at work.
/// Claude Code's turn is over only when they are, unless it was cut short.
fn agents_may_work(app: &str, events: &[Event]) -> bool {
    let mut last_turn = None;
    for event in events.iter().rev() {
        match &event.payload {
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Starting | SessionStatus::Stopped,
                ..
            } => return false,
            EventPayload::TurnCompleted { coarse, .. } => {
                last_turn.get_or_insert(*coarse);
                if app == "claude" && last_turn == Some(TurnOutcome::Completed) {
                    return false;
                }
            }
            EventPayload::ToolStarted {
                name,
                parent_call_id,
                ..
            } if parent_call_id.is_some() || AGENTS.contains(&name.as_str()) => return true,
            _ => {}
        }
    }
    false
}

/// A chat that has nothing to do and can go on later.
pub(crate) fn at_rest(session: &openremote_core::Session) -> bool {
    session.status == SessionStatus::Idle
        && session.queue.is_empty()
        && session.next_app.is_none()
        && session.harness_session_ref.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(payloads: Vec<EventPayload>) -> Vec<Event> {
        let chat = SessionId::new();
        let events = payloads.into_iter().enumerate();
        events
            .map(|(at, payload)| Event {
                seq: at as u64,
                session_id: chat,
                at: None,
                actor_device_id: None,
                payload,
            })
            .collect()
    }

    fn status(status: SessionStatus) -> EventPayload {
        EventPayload::SessionStatusChanged {
            status,
            reason: None,
        }
    }

    fn tool(name: &str, parent: Option<&str>) -> EventPayload {
        EventPayload::ToolStarted {
            turn: 1,
            name: name.into(),
            input: serde_json::Value::Null,
            call_id: None,
            parent_call_id: parent.map(String::from),
        }
    }

    fn turn(coarse: TurnOutcome) -> EventPayload {
        EventPayload::TurnCompleted {
            turn: 1,
            outcome: String::new(),
            coarse,
        }
    }

    #[test]
    fn an_app_whose_agents_may_still_work_stays_up() {
        let began = |name: &str, parent| {
            log(vec![
                status(SessionStatus::Starting),
                tool(name, parent),
                turn(TurnOutcome::Completed),
            ])
        };
        assert!(agents_may_work("codex", &began("spawn_agent", None)));
        assert!(agents_may_work("codex", &began("shell", Some("call-1"))));
        assert!(!agents_may_work("codex", &began("shell", None)));
        // Claude Code ends its turn after them, unless someone cut it short.
        assert!(!agents_may_work("claude", &began("Agent", None)));
        let cut = log(vec![tool("Agent", None), turn(TurnOutcome::Interrupted)]);
        assert!(agents_may_work("claude", &cut));
        // They went with the process they worked in.
        let gone = log(vec![
            tool("spawn_agent", None),
            status(SessionStatus::Stopped),
            status(SessionStatus::Starting),
        ]);
        assert!(!agents_may_work("codex", &gone));
    }
}
