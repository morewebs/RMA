//! A chat that moves to another machine: held still while it is read, marked
//! when it goes on there, and made from what arrived at the other end.

use std::path::PathBuf;

use openremote_core::{
    APP_SOURCE, DeviceId, Event, EventPayload, MovedTo, MovingTo, Session, SessionId,
    SessionStatus, TitleSource, now_ms,
};

use super::guards::{Moving, StopFor, refuse_busy};
use super::{Supervisor, SupervisorError, store_error};

/// A chat another machine sent.
pub(crate) struct Arrived {
    pub id: SessionId,
    pub harness: String,
    pub workspace: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub fast: bool,
    pub title: Option<String>,
    pub title_source: Option<TitleSource>,
    pub created_at: i64,
    pub last_prompt_at: Option<i64>,
    pub next_turn: u64,
    pub events: Vec<(Option<i64>, EventPayload)>,
    /// Said under them: where the chat was before.
    pub note: String,
}

impl Supervisor {
    /// The chat, if it can move now, or why not in the user's words.
    pub(crate) fn can_leave(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let session = self.session(id)?;
        let refuse = |why: &str| Err(SupervisorError::Conflict(why.into()));
        if session.parent.is_some() {
            return refuse("Another agent started this chat, so it stays with that agent.");
        }
        if session.bot_id.is_some() || !session.participant_bot_ids.is_empty() {
            return refuse("A bot's chat stays on the machine the bot is on.");
        }
        if session.endpoint_id.is_some() {
            return refuse(
                "This chat uses a model connection that is only on this machine. Choose one of the App's own models first.",
            );
        }
        if !session.queue.is_empty() {
            return refuse("Messages are waiting in this chat. Send or remove them first.");
        }
        if self.chats_under(id).iter().any(|w| w.status.is_alive()) {
            return refuse("Agents this chat started are still working. Wait, or stop them first.");
        }
        match session.status {
            SessionStatus::Working | SessionStatus::Waiting => {
                refuse("Wait for this chat to finish, or stop it, then move it.")
            }
            _ => Ok(session),
        }
    }

    /// Keeps the chat as it is until the answer is dropped. Its App rests: the
    /// next message starts it again, if the chat stays.
    pub(crate) async fn hold_still(&self, id: &SessionId) -> Result<Moving, SupervisorError> {
        self.can_leave(id)?;
        let held = Moving::reserve(id)?;
        let live = self.entry(id).await.is_ok();
        let session = self.can_leave(id)?;
        refuse_busy(&session, live)?;
        if live {
            let why = if crate::idle_sleep::at_rest(&session) {
                StopFor::Idle
            } else {
                StopFor::AppSwitch
            };
            match self.stop_driver(id, why).await {
                Ok(_) | Err(SupervisorError::NotFound(_)) => {}
                Err(err) => return Err(err),
            }
        }
        // A message that came in before the App stopped.
        self.can_leave(id)?;
        Ok(held)
    }

    /// Whether this computer is the one the chat runs on, or ran on before it
    /// moved.
    pub(crate) fn is_ours(&self, id: &SessionId) -> Result<(), SupervisorError> {
        if self.with_store(|s| s.session(id).map(|session| s.executes_here(session)))? {
            return Ok(());
        }
        Err(SupervisorError::Conflict(
            "this chat runs on another of your machines".into(),
        ))
    }

    /// Says on every device that the chat is on its way, or no longer.
    pub(crate) fn on_its_way(
        &self,
        id: &SessionId,
        to: Option<MovingTo>,
    ) -> Result<(), SupervisorError> {
        let events = self
            .with_store(|store| {
                let mut session = store.session(id)?.clone();
                if session.moving_to == to {
                    return Ok(Vec::new());
                }
                session.moving_to = to;
                store.append_batch(*id, vec![EventPayload::SessionUpdated { session }])
            })
            .map_err(store_error)?;
        self.publish_batch(id, &events);
        Ok(())
    }

    /// The chat goes on in `to`. Here it can only be read from now on.
    pub(crate) fn gone_to(
        &self,
        id: &SessionId,
        to: MovedTo,
        note: String,
    ) -> Result<Session, SupervisorError> {
        self.mark_moved(id, Some(to), note)
    }

    /// The chat goes on here after all, beside the one it became.
    pub(crate) fn goes_on_here(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        let session = self.session(id)?;
        let note = if session.moved_to.is_some() {
            "Continued on this machine. The chat on the other machine stays as it is."
        } else if session.moving_to.is_some_and(|to| to.chat.is_some()) {
            "Continued on this machine. The other machine may have a copy of this chat too."
        } else {
            self.on_its_way(id, None)?;
            return self.session(id);
        };
        self.mark_moved(id, None, note.into())
    }

    fn mark_moved(
        &self,
        id: &SessionId,
        to: Option<MovedTo>,
        note: String,
    ) -> Result<Session, SupervisorError> {
        let events = self
            .with_store(|store| {
                let mut session = store.session(id)?.clone();
                session.moved_to = to;
                session.moving_to = None;
                session.updated_at = now_ms();
                store.append_batch(
                    *id,
                    vec![
                        EventPayload::NoteAdded { text: note },
                        EventPayload::SessionUpdated { session },
                    ],
                )
            })
            .map_err(store_error)?;
        self.publish_batch(id, &events);
        self.session(id)
    }

    /// Makes the chat another machine sent one of this one's, stopped, with
    /// its history. The next message starts its App and carries what was said.
    pub(crate) fn arrive(
        &self,
        arrived: Arrived,
        me: DeviceId,
    ) -> Result<Session, SupervisorError> {
        let id = arrived.id;
        let draft = self.draft_new_chat(
            id,
            &arrived.harness,
            arrived.workspace,
            arrived.model,
            arrived.effort,
            arrived.permission_mode,
            arrived.fast,
            Some(me),
            Some(APP_SOURCE.into()),
            None,
            None,
            arrived.title,
            None,
            Vec::new(),
            None,
            None,
            false,
        )?;
        let mut session = draft.session;
        session.status = SessionStatus::Stopped;
        session.title_source = arrived.title_source.filter(|_| session.title.is_some());
        session.next_turn = arrived.next_turn;
        session.created_at = arrived.created_at.min(session.created_at);
        session.last_prompt_at = arrived.last_prompt_at;
        // The chat's own first event, and then the history.
        session.carry_transcript = Some(1 + arrived.events.len() as u64);
        let mut events = vec![(
            Some(session.created_at),
            EventPayload::SessionCreated { session },
        )];
        events.extend(arrived.events);
        events.push((None, EventPayload::NoteAdded { text: arrived.note }));
        let events: Vec<Event> = self.with_store(|store| store.append_dated(id, events))?;
        self.publish_history(&events);
        self.session(&id)
    }
}
