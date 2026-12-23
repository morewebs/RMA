//! A message RMA itself owes a chat: the owner's answer to its bot, a
//! decision on a call, the result of handed-on work. It may come long after
//! the chat asked, when its App is busy, asleep or gone.

use openremote_core::{EventPayload, MessageRole, Origin, SessionId, SessionStatus, TurnOutcome};

use super::{AtomicOrdering, Supervisor, lock_recovering, refuse_moving};
use std::sync::Arc;

/// What became of such a message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// The chat has it: in its transcript, or waiting in its queue.
    There,
    /// There is no such chat here any more.
    Gone,
    /// Not now. The same call again later delivers it.
    Later(String),
}

impl Supervisor {
    /// Give a chat `text`: at once when it is at rest, else behind the turn
    /// it is in. With `wake`, a stopped chat is started again for it, under
    /// the permission mode it had; without, or when it cannot start, the
    /// message waits in its queue for the user to send on.
    ///
    /// Safe to repeat: a chat that got this text at `since` or later is left
    /// alone, so a daemon that died before it noted the delivery does not
    /// deliver twice.
    pub(crate) async fn tell_chat(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        origin: Option<&Origin>,
        since: i64,
        wake: bool,
    ) -> Told {
        if self.ensure_here(id).is_err() {
            return Told::Gone;
        }
        if self.has_been_told(id, text, since) {
            return Told::There;
        }
        if let Err(moving) = refuse_moving(id) {
            return Told::Later(moving.to_string());
        }
        if self.is_starting(id) {
            return Told::Later("the chat is starting".into());
        }
        let alive = |this: &Self| this.session(id).is_ok_and(|s| s.status.is_alive());
        if wake && !alive(self) {
            if let Err(e) = self.resume(id).await {
                eprintln!("session {id}: could not start again for a message: {e}");
            }
        }
        let busy = self
            .session(id)
            .is_ok_and(|s| matches!(s.status, SessionStatus::Working | SessionStatus::Waiting));
        if alive(self) && !busy {
            let sent = match origin {
                Some(origin) => self.prompt_from(id, text, origin).await,
                None => self.prompt(id, text).await,
            };
            // One that failed on its way to the App is in the transcript all
            // the same, with the reason: the user sees it there.
            if sent.is_ok() || self.has_been_told(id, text, since) {
                return Told::There;
            }
        }
        let queued = self
            .queue_add_as(id, text, origin.cloned(), Vec::new())
            .await;
        if let Err(e) = queued {
            if !self.has_been_told(id, text, since) {
                return Told::Later(e.to_string());
            }
        }
        if !alive(self) {
            let _ = self.hold_queue(id);
        }
        Told::There
    }

    fn has_been_told(&self, id: &SessionId, text: &str, since: i64) -> bool {
        let queued = self
            .session(id)
            .is_ok_and(|s| s.queue.iter().any(|m| m.text == text));
        queued
            || self.turn_events(id).iter().rev().any(|event| {
                event.at.is_none_or(|at| at >= since)
                    && matches!(
                        &event.payload,
                        EventPayload::MessageAdded { message }
                            if message.role == MessageRole::User && message.text == text
                    )
            })
    }

    /// Whether the chat's last turn ran to its own end. One that was cut
    /// short was stopped by someone, or broke, and is not started again
    /// unasked.
    pub(crate) fn rested(&self, id: &SessionId) -> bool {
        self.turn_events(id)
            .iter()
            .rev()
            .find_map(|event| match &event.payload {
                EventPayload::TurnStarted { .. } => Some(false),
                EventPayload::TurnCompleted { coarse, .. } => {
                    Some(*coarse == TurnOutcome::Completed)
                }
                _ => None,
            })
            .unwrap_or(false)
    }

    /// Whether a message steered into the chat waits for the turn it cut
    /// short to end: the chat goes on with it.
    pub(crate) fn steer_waits(&self, id: &SessionId) -> bool {
        lock_recovering(&self.steer_next).contains_key(id)
    }

    /// Who else hears of a turn's end, in any chat. Called with the chat's
    /// locks held, so it must only take note.
    pub(crate) fn set_turn_listener(
        &self,
        listener: impl Fn(SessionId, TurnOutcome) + Send + Sync + 'static,
    ) {
        let _ = self.turn_listener.set(Box::new(listener));
    }

    /// The daemon is stopping its chats to exit. Nothing starts one again.
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving.load(AtomicOrdering::SeqCst)
    }
}
