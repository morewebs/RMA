//! Ending the Apps of chats nobody has used for a while. An App that stays up
//! holds memory for as long as RMA runs; the chat goes on from its own
//! conversation with the next message, which starts the App again.
//!
//! How long is [`crate::lifecycle::IdlePolicy`]'s to say.

use std::sync::Arc;
use std::time::Duration;

use openremote_core::{EventPayload, SessionId, SessionStatus, now_ms};

use crate::app::App;
use crate::lifecycle::IdlePolicy;
use crate::supervisor::{TaskState, lock_recovering};

const EVERY: Duration = Duration::from_secs(60);

/// The Apps' own alarms: they ring in the App's process, and never in one
/// that has ended.
const ALARMS: [&str; 2] = ["CronCreate", "ScheduleWakeup"];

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
        self.supervisor.is_at_rest(chat)
            && in_background.is_ok_and(|tasks| tasks.iter().all(|t| t.state != TaskState::Running))
            && !self.supervisor.turn_events(chat).iter().any(|event| {
                matches!(&event.payload, EventPayload::ToolStarted { name, .. }
                    if ALARMS.contains(&name.as_str()))
            })
    }
}

/// A chat that has nothing to do and can go on later.
pub(crate) fn at_rest(session: &openremote_core::Session) -> bool {
    session.status == SessionStatus::Idle
        && session.queue.is_empty()
        && session.next_app.is_none()
        && session.harness_session_ref.is_some()
}
