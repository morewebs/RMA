//! Messages that could not go in.
//!
//! What the user wrote is never dropped in silence. A message that was still
//! waiting goes back to the front of the queue, the queue is held, and the
//! chat says why. The user then sends it on, changes it, or removes it.

use super::*;

/// How long an App gets to end its turn for a message that waits for it.
const TURN_END_WAIT: Duration = Duration::from_secs(30);
/// How long an App gets to take an interrupt.
pub(super) const INTERRUPT_WAIT: Duration = Duration::from_secs(10);
/// How long a stop waits for an App to be gone, its call in progress included.
pub(super) const STOP_WAIT: Duration = Duration::from_secs(15);
/// The same for a forced stop, which goes on without it.
pub(super) const FORCE_STOP_WAIT: Duration = Duration::from_secs(2);

impl Supervisor {
    /// Take the message that waits for the running turn to stop, and answer
    /// the queue with it back at the front, held. `None` when nothing waits,
    /// when the chat shows the message already, or when whoever sent it is
    /// still there to be told.
    fn steer_back(&self, id: &SessionId) -> Option<EventPayload> {
        let steered = lock_recovering(&self.steer_next).remove(id)?;
        if steered.already_shown || steered.delivered.is_some() {
            return None;
        }
        let mut queue = self.session(id).ok()?.queue;
        queue.insert(0, steered.into_queued());
        Some(EventPayload::QueueChanged {
            queue,
            paused: true,
        })
    }

    /// Everything still unsent, held: for a chat whose App goes away.
    pub(super) fn hold_waiting(&self, id: &SessionId) -> Option<EventPayload> {
        self.steer_back(id).or_else(|| self.hold_payload(id))
    }

    /// A message could not be sent. `back` returns to the front of the queue,
    /// the queue is held, and a chat that is still up says why. One that went
    /// down has its reason in its status.
    pub(super) async fn undelivered(
        &self,
        id: &SessionId,
        back: Option<QueuedMessage>,
        why: &SupervisorError,
    ) {
        let order = self.order_of(id).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        let Ok(session) = self.session(id) else {
            return;
        };
        let mut payloads = Vec::new();
        let paused = session.queue_paused;
        let moved = back.is_some();
        let mut queue = session.queue;
        if let Some(message) = back {
            queue.insert(0, message);
        }
        if !queue.is_empty() && (moved || !paused) {
            payloads.push(EventPayload::QueueChanged {
                queue,
                paused: true,
            });
        }
        if session.status.is_alive() {
            payloads.push(EventPayload::DaemonError {
                message: format!("The next message was not sent: {why}"),
            });
        }
        if let Err(err) = self.emit_all(id, payloads) {
            eprintln!("session {id}: could not hold its queue: {err}");
        }
    }

    /// Send what waits in the queue, on a task of its own.
    pub(super) fn drain_soon(&self, id: &SessionId) {
        if self.session(id).map_or(true, |s| s.queue.is_empty()) {
            return;
        }
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let id = *id;
        let ended = self.current_turn(&id);
        tokio::spawn(async move {
            if let Err(why) = this.drain_queue(&id).await {
                this.team_unsent(&id, ended, &why.to_string()).await;
            }
        });
    }

    /// A message waits for the running turn to stop. An App can take the
    /// interrupt and never say its turn is over, and every later message
    /// would then be refused.
    pub(super) fn expect_turn_end(&self, id: &SessionId, ticket: Uuid) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let id = *id;
        tokio::spawn(async move {
            tokio::time::sleep(TURN_END_WAIT).await;
            this.turn_never_ended(&id, ticket).await;
        });
    }

    pub(super) async fn turn_never_ended(&self, id: &SessionId, ticket: Uuid) {
        let order = self.order_of(id).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        if !lock_recovering(&self.steer_next)
            .get(id)
            .is_some_and(|steered| steered.ticket == ticket)
        {
            return;
        }
        let mut payloads: Vec<EventPayload> = self.steer_back(id).into_iter().collect();
        payloads.push(EventPayload::DaemonError {
            message: format!(
                "{} was asked to stop and is still working, so the message waiting for it was not sent. Stop the chat to start again.",
                self.app_of(id)
            ),
        });
        if let Err(err) = self.emit_all(id, payloads) {
            eprintln!("session {id}: could not give a message back: {err}");
        }
    }

    /// The App turned down a message sent into the turn it is working on.
    /// That turn goes on: only the message failed.
    pub(super) fn refused_mid_turn(
        &self,
        id: &SessionId,
        entry: &SessionEntry,
        text: &str,
        why: &openremote_harness::DriverError,
    ) -> Result<(), SupervisorError> {
        // Not to be sent again when the user stops this turn.
        let mut process = lock_recovering(&entry.process);
        if let Some(pending) = &mut process.pending_steers {
            if let Some(kept) = pending.text.strip_suffix(text) {
                pending.text = kept.trim_end().to_string();
            }
            if pending.text.is_empty() {
                process.pending_steers = None;
            }
        }
        drop(process);
        let message = format!("{} did not take that message: {why}", self.app_of(id));
        self.emit_all(id, vec![EventPayload::DaemonError { message }])
            .map(|_| ())
    }

    /// End a chat's App, giving up on whatever it was asked meanwhile. An App
    /// that is still not gone after `limit` goes on being ended behind it.
    pub(super) async fn end_app(
        &self,
        entry: &SessionEntry,
        limit: Duration,
    ) -> Result<(), SupervisorError> {
        entry.leave.notify_waiters();
        let driver = Arc::clone(&entry.driver);
        let ending = tokio::spawn(async move { driver.lock().await.shutdown().await });
        match tokio::time::timeout(limit, ending).await {
            Ok(Ok(ended)) => ended.map(|_| ()).map_err(SupervisorError::from),
            Ok(Err(_)) | Err(_) => Ok(()),
        }
    }

    /// Ask the App to end its turn. False when it did not even take the ask.
    pub(super) async fn ask_to_stop(&self, entry: &SessionEntry) -> Result<bool, SupervisorError> {
        let asked = async { entry.driver.lock().await.interrupt().await };
        match tokio::time::timeout(INTERRUPT_WAIT, asked).await {
            Ok(asked) => asked.map(|_| true).map_err(SupervisorError::from),
            Err(_) => Ok(false),
        }
    }

    pub(super) fn app_of(&self, id: &SessionId) -> String {
        match self.session(id) {
            Ok(session) => self.harness_name(&session.harness),
            Err(_) => "The App".into(),
        }
    }
}

impl Steered {
    pub(super) fn into_queued(self) -> QueuedMessage {
        QueuedMessage {
            id: Uuid::new_v4().to_string(),
            text: self.text,
            at: now_ms(),
            origin: self.origin,
            by: self.by,
            images: self.images,
        }
    }
}
