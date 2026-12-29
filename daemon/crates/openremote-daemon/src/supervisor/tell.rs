//! A message RMA itself owes a chat: the owner's answer to its bot, a
//! decision on a call, the result of handed-on work. It may come long after
//! the chat asked, when its App is busy, asleep or gone.
//!
//! What became of each is in the chat's ledger (`ledger/owed.rs`): it counts
//! as told only once the App took it. Until then the caller keeps what it
//! waits for and asks again.

use openremote_core::{
    EventPayload, MessageRole, Origin, QueuedMessage, Session, SessionId, SessionStatus,
    TurnOutcome, now_ms,
};
use uuid::Uuid;

use super::{AtomicOrdering, Supervisor, SupervisorError, Writer, lock_recovering, refuse_moving};
use crate::ledger::Owed;
use std::sync::Arc;

/// What became of such a message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// The chat's App took it.
    There,
    /// It waits in the chat's queue. The same call again later says what
    /// became of it, and sends it on when the chat no longer would.
    Queued,
    /// The user took it out of the queue.
    Removed,
    /// There is no such chat here any more.
    Gone,
    /// Not now. The same call again later delivers it.
    Later(String),
}

/// Whether a chat that is not at work may be set to work for a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    /// The owner just asked for it: even a chat they had stopped starts. Once
    /// the message waits in the queue, a later stop holds it there.
    Owner,
    /// It is only news. A chat goes on for it when nobody stopped it, and one
    /// that is down starts only when its last turn had run to its end.
    News,
    /// Never start a chat for it. One that is up and was not stopped hears it.
    Never,
}

pub(crate) struct Message<'a> {
    /// The same for the same message, however often it is told.
    pub key: &'a str,
    pub text: &'a str,
    pub origin: Option<&'a Origin>,
    /// It cannot have been told before this.
    pub since: i64,
    pub wake: Wake,
}

/// Where a message is that its App has not taken yet.
enum Place {
    Nowhere,
    Queued(QueuedMessage),
    /// In the transcript, with these words: a turn was opened for it that the
    /// App never heard of.
    Shown(String),
    /// Between two of these, or behind a turn that is being cut short.
    OnItsWay,
}

/// A chat's queued message is being sent on by hand.
pub(super) struct SendingOn<'a>(&'a Supervisor, SessionId);

impl<'a> SendingOn<'a> {
    pub(super) fn new(supervisor: &'a Supervisor, id: &SessionId) -> Self {
        lock_recovering(&supervisor.sending_on).push(*id);
        Self(supervisor, *id)
    }
}

impl Drop for SendingOn<'_> {
    fn drop(&mut self) {
        let mut chats = lock_recovering(&self.0.sending_on);
        if let Some(at) = chats.iter().position(|id| *id == self.1) {
            chats.swap_remove(at);
        }
    }
}

impl Supervisor {
    /// Give a chat a message: at once when it is at rest, else behind the
    /// turn it is in. A chat that is down is started again for it as `wake`
    /// allows, under the permission mode it had; otherwise the message waits
    /// in its queue for the user to send on.
    ///
    /// To be repeated until it is `There`, `Removed` or `Gone`. It is never
    /// told twice, whatever the daemon went through meanwhile.
    pub(crate) async fn tell_chat(self: &Arc<Self>, id: &SessionId, message: &Message<'_>) -> Told {
        if self.ensure_here(id).is_err() {
            return Told::Gone;
        }
        let owed = self.ledger.owe(id, message.key, message.text);
        if owed.arrived {
            return Told::There;
        }
        if owed.removed {
            return Told::Removed;
        }
        if let Err(moving) = refuse_moving(id) {
            return Told::Later(moving.to_string());
        }
        if self.is_starting(id) {
            return Told::Later("the chat is starting".into());
        }
        let place = self.place_of(id, &owed, message.since).await;
        if matches!(place, Place::OnItsWay) {
            return Told::Later("the message is on its way".into());
        }
        if matches!(place, Place::Nowhere) {
            // What it says may have changed since it was first tried.
            self.ledger
                .note_owed(id, message.key, |owed| owed.says(message.text));
        }
        let Ok(session) = self.session(id) else {
            return Told::Gone;
        };
        let alive = session.status.is_alive();
        if matches!(
            session.status,
            SessionStatus::Working | SessionStatus::Waiting
        ) {
            return match place {
                Place::Queued(_) => Told::Queued,
                // The owner cut this turn short. Nothing of RMA's is queued
                // while it ends: it would run by itself, or hold up what the
                // owner says next.
                Place::Nowhere if message.wake != Wake::Owner && self.ledger.is_stopped(id) => {
                    Told::Later("the turn the user cut short is still ending".into())
                }
                Place::Nowhere => self.put_in_queue(id, message, false).await,
                _ => Told::Later("a turn is running".into()),
            };
        }
        let stopped = self.ledger.is_stopped(id);
        let fresh = matches!(place, Place::Nowhere) && !owed.waited && owed.tried == 0;
        let wanted = !stopped || (message.wake == Wake::Owner && fresh);
        let may_start = match message.wake {
            Wake::Owner => true,
            Wake::News => self.rested(id),
            Wake::Never => false,
        };
        if owed.given_up() || !wanted || !(alive || may_start) {
            return self.leave(id, message, &owed, place).await;
        }
        if !alive {
            if let Err(e) = self.resume(id).await {
                eprintln!("session {id}: could not start again for a message: {e}");
                self.tried(id, message.key);
                return self.leave(id, message, &owed, place).await;
            }
        }
        self.send_now(id, message, place).await
    }

    /// Send a message to a chat that is up and at rest.
    async fn send_now(&self, id: &SessionId, message: &Message<'_>, place: Place) -> Told {
        let mut taken = None;
        let sent = match place {
            Place::Queued(item) => {
                if self.session(id).is_ok_and(|s| !s.queue_paused) {
                    // Its turn comes by itself.
                    self.drain_queue(id).await
                } else if self.take_from_queue(id, &item.id).await {
                    let sent = self.prompt_as(id, &item.text, Writer::of(&item), &[]);
                    let sent = sent.await;
                    taken = Some(item);
                    sent
                } else {
                    return Told::Later("the queue has changed".into());
                }
            }
            Place::Shown(text) => self.send_again(id, &text, message.origin).await,
            _ => {
                self.prompt_as(id, message.text, Writer::agent(message.origin), &[])
                    .await
            }
        };
        let Some(owed) = self.ledger.owed(id, message.key) else {
            return Told::Later("the chat's record is gone".into());
        };
        if owed.arrived {
            return Told::There;
        }
        let Err(e) = sent else {
            return match self.place_of(id, &owed, message.since).await {
                Place::Queued(_) => Told::Queued,
                _ => Told::Later("it was stopped on its way".into()),
            };
        };
        let words = taken.as_ref().map_or(message.text, |item| &item.text);
        if self.ledger.is_pointless(id, words) {
            return Told::Later("it is no longer true".into());
        }
        match self.place_of(id, &owed, message.since).await {
            Place::Queued(_) => Told::Queued,
            // The user sees the turn that failed, and why.
            Place::Shown(_) => {
                self.tried(id, message.key);
                Told::Later(e.to_string())
            }
            Place::OnItsWay => Told::Later(e.to_string()),
            // Refused before a turn was opened for it.
            Place::Nowhere => match taken {
                Some(item) => self.put_back(id, item).await,
                None => self.put_in_queue(id, message, false).await,
            },
        }
    }

    /// The chat is not to be set to work for it now.
    async fn leave(
        &self,
        id: &SessionId,
        message: &Message<'_>,
        owed: &Owed,
        place: Place,
    ) -> Told {
        match place {
            Place::Queued(_) => Told::Queued,
            // The transcript has it already. In the queue as well, the user
            // can send it once RMA has given up.
            Place::Shown(_) if !owed.given_up() => {
                Told::Later("the chat is not to go on by itself".into())
            }
            _ => self.put_in_queue(id, message, true).await,
        }
    }

    fn tried(&self, id: &SessionId, key: &str) {
        self.ledger.note_owed(id, key, |owed| owed.tried += 1);
    }

    async fn put_in_queue(&self, id: &SessionId, message: &Message<'_>, held: bool) -> Told {
        let item = QueuedMessage {
            id: Uuid::new_v4().to_string(),
            text: message.text.to_string(),
            at: now_ms(),
            origin: message.origin.cloned(),
            by: None,
            images: Vec::new(),
        };
        // What the owner has queued is about to run, and is not held up.
        let held_now = |session: &Session| held && session.queue.is_empty();
        // It is known by these words from here on. Older ones may be in the
        // transcript.
        self.ledger
            .note_owed(id, message.key, |owed| owed.says(message.text));
        let queued = self.change_queue(id, held_now, |queue| queue.push(item));
        if let Err(e) = queued.await {
            return Told::Later(e.to_string());
        }
        self.ledger
            .note_owed(id, message.key, |owed| owed.waited = true);
        if !held {
            if let Err(e) = self.drain_queue(id).await {
                eprintln!("session {id}: queue: {e}");
            }
        }
        match self.ledger.owed(id, message.key) {
            Some(owed) if owed.arrived => Told::There,
            _ => Told::Queued,
        }
    }

    async fn put_back(&self, id: &SessionId, item: QueuedMessage) -> Told {
        let back = self.change_queue(id, |_| true, |queue| queue.insert(0, item));
        match back.await {
            Ok(()) => Told::Queued,
            Err(e) => Told::Later(e.to_string()),
        }
    }

    async fn change_queue(
        &self,
        id: &SessionId,
        held: impl FnOnce(&Session) -> bool,
        change: impl FnOnce(&mut Vec<QueuedMessage>),
    ) -> Result<(), SupervisorError> {
        let order = self.order_of(id).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        let session = self.session(id)?;
        let held = held(&session);
        let mut queue = session.queue;
        change(&mut queue);
        // A chat that is down sends nothing on until someone says so.
        let held = held || session.queue_paused || !session.status.is_alive();
        self.emit_queue(id, queue, held)
    }

    async fn take_from_queue(&self, id: &SessionId, item: &str) -> bool {
        let mut found = false;
        let taken = self.change_queue(
            id,
            |_| false,
            |queue| {
                let before = queue.len();
                queue.retain(|m| m.id != item);
                found = queue.len() != before;
            },
        );
        taken.await.is_ok() && found
    }

    /// Every message passes here just before its turn opens: one RMA owed the
    /// chat goes only while what it says is still true.
    pub(super) fn refuse_pointless(
        &self,
        id: &SessionId,
        text: &str,
    ) -> Result<(), SupervisorError> {
        if self.ledger.is_pointless(id, text) {
            return Err(SupervisorError::Conflict(
                "What this message says is no longer true.".into(),
            ));
        }
        Ok(())
    }

    /// Take back a message that waits in the chat's queue.
    pub(crate) async fn withdraw(&self, id: &SessionId, key: &str) {
        let Some(owed) = self.ledger.owed(id, key) else {
            return;
        };
        if let Place::Queued(item) = self.place_of(id, &owed, i64::MAX).await {
            self.take_from_queue(id, &item.id).await;
        }
    }

    /// Send the App words the transcript already has, in a turn of their own.
    async fn send_again(
        &self,
        id: &SessionId,
        text: &str,
        origin: Option<&Origin>,
    ) -> Result<(), SupervisorError> {
        let entry = self.entry(id).await?;
        let order = entry.order.lock().await;
        if entry.stopping.load(AtomicOrdering::SeqCst) || self.turn_running(id)? {
            return Err(SupervisorError::Conflict("The chat is busy.".into()));
        }
        self.require_no_question(id)?;
        self.go_on_with(id, &entry, order, text, origin, Vec::new())
            .await
    }

    async fn place_of(&self, id: &SessionId, owed: &Owed, since: i64) -> Place {
        // Whoever moves a message between these holds the lock meanwhile, or
        // says that it is under way.
        let order = self.order_of(id).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        if lock_recovering(&self.sending_on).contains(id) || self.steer_waits(id) {
            return Place::OnItsWay;
        }
        let queue = self.session(id).map(|s| s.queue).unwrap_or_default();
        if let Some(item) = queue.into_iter().find(|m| owed.is(&m.text)) {
            return Place::Queued(item);
        }
        let shown = self.turn_events(id).into_iter().rev().find_map(|event| {
            if event.at.is_some_and(|at| at < since) {
                return None;
            }
            match event.payload {
                EventPayload::MessageAdded { message }
                    if message.role == MessageRole::User && owed.is(&message.text) =>
                {
                    Some(message.text)
                }
                _ => None,
            }
        });
        shown.map_or(Place::Nowhere, Place::Shown)
    }

    /// Whether the chat's last turn ran to its own end. One that was cut
    /// short was stopped by someone, or broke, and is not started again
    /// unasked.
    fn rested(&self, id: &SessionId) -> bool {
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

    /// The chats whose agents have sent this one something since a person
    /// last did.
    pub(crate) fn heard_since_a_person(&self, id: &SessionId) -> Vec<SessionId> {
        let events = self.turn_events(id);
        let said = events
            .iter()
            .rev()
            .filter_map(|event| match &event.payload {
                EventPayload::MessageAdded { message } if message.role == MessageRole::User => {
                    Some(message.origin.as_ref().map(|origin| origin.chat))
                }
                _ => None,
            });
        said.map_while(|from| from).collect()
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
