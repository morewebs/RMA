//! Chats that began in another App: going on with one here, and never at the
//! same time as the program that has it open.
use super::{Supervisor, SupervisorError};
use crate::native_chats::{Dated, NativeChats, Open};
use openremote_core::{Event, EventPayload, MessageRole, Session, SessionId, SessionStatus};
use serde::Deserialize;
use std::sync::Arc;

/// What the chat goes on with, as the message box shows it.
#[derive(Default, Deserialize)]
pub(crate) struct ContinueWith {
    /// Leave the App's chat as it is and go on in a new one with its history.
    #[serde(default)]
    copy: bool,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default)]
    fast: bool,
}

fn given(word: Option<String>) -> Option<String> {
    word.filter(|word| !word.trim().is_empty())
}

fn open_in(place: Option<&str>) -> SupervisorError {
    SupervisorError::Conflict(match place {
        Some(place) => format!("This chat is open in {place}. Close it there, then send again."),
        None => "Another App is writing in this chat now. Wait for it to finish, then send again."
            .into(),
    })
}

/// Reading an App's files never holds up the async threads.
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, SupervisorError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| SupervisorError::Harness(err.to_string()))
}

impl Supervisor {
    pub(crate) fn set_outside(&self, chats: Arc<NativeChats>) {
        let _ = self.outside.set(chats);
    }

    /// Makes another App's chat one of RMA's, stopped, with all its history.
    /// The next message goes on in the App's own conversation. Asked again,
    /// it is the same chat.
    pub(crate) async fn continue_outside(
        self: &Arc<Self>,
        id: String,
        with: ContinueWith,
    ) -> Result<Session, SupervisorError> {
        let chats = self.outside.get().cloned().ok_or_else(|| {
            SupervisorError::NotFound("This App chat is no longer available here.".into())
        })?;
        // Two sends at once must not make two chats.
        let _one = self.continuing.lock().await;
        let this = Arc::clone(self);
        off_thread(move || this.adopt(&chats, &id, with)).await?
    }

    fn adopt(
        &self,
        chats: &NativeChats,
        id: &str,
        with: ContinueWith,
    ) -> Result<Session, SupervisorError> {
        let gone =
            |_| SupervisorError::NotFound("This App chat is no longer available here.".into());
        if !with.copy {
            let (app, native_id) = chats.names(id).map_err(gone)?;
            let own = self.sessions().into_iter().find(|session| {
                session.harness == app
                    && session.harness_session_ref.as_deref() == Some(&native_id)
                    && !chats.copy_pending(session)
                    && self.with_store(|store| store.executes_here(session))
            });
            if let Some(session) = own {
                return Ok(session);
            }
            let standing = chats.standing(id).map_err(gone)?;
            if standing.open == Open::Elsewhere {
                return Err(open_in(standing.place.as_deref()));
            }
        }
        let session_id = SessionId::new();
        let blobs = self.blobs();
        let read = chats
            .read_whole(id, with.copy, |sha, mime, bytes| {
                blobs.put(sha, mime, bytes, session_id)
            })
            .map_err(SupervisorError::Conflict)?;
        let updated_at = i64::try_from(read.updated_at).unwrap_or_default();
        let session = Session {
            id: session_id,
            harness: read.app.into(),
            app_account_id: read.account.clone(),
            workspace: Some(read.workspace.clone()),
            status: SessionStatus::Stopped,
            model: given(with.model),
            endpoint_id: None,
            effort: given(with.effort),
            permission_mode: given(with.permission_mode),
            harness_session_ref: Some(read.native_id.clone()),
            created_at: read
                .created_at
                .and_then(|at| i64::try_from(at).ok())
                .unwrap_or(updated_at),
            updated_at,
            last_prompt_at: None,
            last_error: None,
            next_turn: read.next_turn,
            fast: with.fast,
            approved_tools: Vec::new(),
            executor: None,
            title: Some(read.title.clone()),
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: None,
            next_app: None,
            bot_id: None,
            participant_bot_ids: Vec::new(),
            brief_mode: None,
            started_by: None,
            rule_id: None,
            imported_from: None,
            pinned: false,
        };
        // Before the chat is there: one without its link could not tell what
        // the App adds to the log, or that it is a copy.
        chats
            .link(session_id, &read)
            .map_err(|err| SupervisorError::Store(err.into()))?;
        let mut events: Vec<Dated> = vec![(
            Some(session.created_at),
            EventPayload::SessionCreated { session },
        )];
        events.extend(read.events);
        self.with_store(|store| store.append_dated(session_id, events))?;
        self.bump_workspace_rev();
        chats.listed_anew();
        self.session(&session_id)
    }

    /// Refuses to go on with a conversation another program has open.
    pub(super) async fn refuse_open_elsewhere(
        &self,
        session: &Session,
    ) -> Result<(), SupervisorError> {
        let Some(chats) = self.outside.get().cloned() else {
            return Ok(());
        };
        let home = self.chat_home(session)?;
        let session = session.clone();
        match off_thread(move || chats.held_elsewhere(&session, home)).await? {
            Some(place) => Err(open_in(Some(&place))),
            None => Ok(()),
        }
    }

    /// Whether the App must make a copy of the conversation the chat names.
    pub(super) fn starts_as_copy(&self, session: &Session) -> bool {
        self.outside
            .get()
            .is_some_and(|chats| chats.copy_pending(session))
    }

    /// Takes in what was said in the original App since RMA last read its
    /// log. True when there was something: a process started before it does
    /// not know of it.
    pub(super) async fn catch_up_outside(
        self: &Arc<Self>,
        id: &SessionId,
    ) -> Result<bool, SupervisorError> {
        let Some(chats) = self.outside.get().cloned() else {
            return Ok(false);
        };
        let Some(seen) = chats.seen(id) else {
            return Ok(false);
        };
        let this = Arc::clone(self);
        let id = *id;
        off_thread(move || {
            let session = this.session(&id)?;
            let said = this
                .turn_events(&id)
                .into_iter()
                .filter(|event| event.seq >= seen)
                .filter_map(|event| match event.payload {
                    EventPayload::MessageAdded { message }
                        if message.role == MessageRole::User
                            && !message.id.starts_with("native-") =>
                    {
                        Some(message.text)
                    }
                    _ => None,
                })
                .collect();
            let blobs = this.blobs();
            let read = chats.catch_up(&session, said, |sha, mime, bytes| {
                blobs.put(sha, mime, bytes, id)
            });
            let Some(mut read) = read else {
                return Ok(false);
            };
            let mut added = std::mem::take(&mut read.events);
            let any = !added.is_empty();
            if any {
                let mut session = session;
                session.next_turn = session.next_turn.max(read.next_turn);
                added.push((None, EventPayload::SessionUpdated { session }));
                let events = this.with_store(|store| store.append_dated(id, added))?;
                this.publish_history(&events);
            }
            let next = this.with_store(|store| store.next_seq(&id));
            chats.caught_up(&id, &read, next);
            Ok(any)
        })
        .await?
    }

    /// Tells open consoles of events that happened elsewhere, earlier. No
    /// plugin, sound or notice hears of them: nothing ended just now.
    fn publish_history(&self, events: &[Event]) {
        for event in events {
            let _ = self
                .events
                .send(serde_json::to_string(event).unwrap_or_default());
        }
        self.bump_workspace_rev();
    }

    /// Before a turn on a process that is up already: nobody else has the
    /// chat, and whether the process missed what somebody else said in it.
    pub(super) async fn missed_outside(
        self: &Arc<Self>,
        session: &Session,
    ) -> Result<bool, SupervisorError> {
        self.refuse_open_elsewhere(session).await?;
        self.catch_up_outside(&session.id).await
    }
}
