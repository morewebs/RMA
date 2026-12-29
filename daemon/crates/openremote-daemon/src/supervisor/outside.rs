//! Chats that began in another App: going on with one here, and never at the
//! same time as the program that has it open.
use super::{Supervisor, SupervisorError};
use crate::native_chats::{Dated, NativeChats, Open, Settings};
use openremote_core::store::StoreError;
use openremote_core::{
    Event, EventPayload, MessageRole, Session, SessionId, SessionStatus, Store, TitleSource,
};
use openremote_harness::SessionSettings;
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
    /// The names of the fields above that the person chose. For the others the
    /// App's log is asked now, and what is given counts where it says nothing.
    #[serde(default)]
    picked: Vec<String>,
}

impl ContinueWith {
    fn chose(&self, field: &str) -> bool {
        self.picked.iter().any(|picked| picked == field)
    }

    /// What the chat goes on with, once its log was read. `None` for a log
    /// that could not tell: then only the person can.
    fn settle(&self, logged: Option<Settings>) -> Result<Settings, SupervisorError> {
        if logged.is_none() && !self.chose("permission_mode") {
            return Err(SupervisorError::Conflict(
                "RMA could not read which permission this chat last ran with. Choose one in the message box, then send again.".into(),
            ));
        }
        let logged = logged.unwrap_or_default();
        let settle = |field, own: &Option<String>, logged: Option<String>| {
            let logged = logged.filter(|_| !self.chose(field));
            logged.or_else(|| given(own.clone()))
        };
        Ok(Settings {
            model: settle("model", &self.model, logged.model),
            effort: settle("effort", &self.effort, logged.effort),
            permission_mode: settle(
                "permission_mode",
                &self.permission_mode,
                logged.permission_mode,
            ),
        })
    }

    /// What the person chose that a chat which is here already does not have.
    fn changes(&self, session: &Session) -> SessionSettings {
        let word = |field, own: &Option<String>, now: &Option<String>| {
            let own = own.clone().unwrap_or_default();
            (self.chose(field) && now.as_deref().unwrap_or_default() != own).then_some(own)
        };
        SessionSettings {
            model: word("model", &self.model, &session.model),
            effort: word("effort", &self.effort, &session.effort),
            fast: (self.chose("fast") && self.fast != session.fast).then_some(self.fast),
            permission_mode: word(
                "permission_mode",
                &self.permission_mode,
                &session.permission_mode,
            )
            .filter(|word| !word.is_empty()),
        }
    }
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

/// Adds what was said elsewhere. The chat may have changed while the log was
/// read, so only the turn it is at is written over what it is now.
fn take_in(
    store: &mut Store,
    id: SessionId,
    mut added: Vec<Dated>,
    next_turn: u64,
) -> Result<Vec<Event>, StoreError> {
    let mut session = store.session(&id)?.clone();
    session.next_turn = session.next_turn.max(next_turn);
    added.push((None, EventPayload::SessionUpdated { session }));
    store.append_dated(id, added)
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
    /// it is the same chat, with what the person chose since.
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
        let with = Arc::new(with);
        let asked = Arc::clone(&with);
        let session = off_thread(move || this.adopt(&chats, &id, &asked)).await??;
        // A chat made just now has them already.
        self.update_settings(&session.id, with.changes(&session))
            .await
    }

    fn adopt(
        &self,
        chats: &NativeChats,
        id: &str,
        with: &ContinueWith,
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
        let settings = with.settle(chats.settings(id).ok())?;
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
            model: settings.model,
            endpoint_id: None,
            effort: settings.effort,
            permission_mode: settings.permission_mode,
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
            title_source: Some(if read.titled {
                TitleSource::App
            } else {
                TitleSource::FirstMessage
            }),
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
            limit: None,
            moved_to: None,
            moving_to: None,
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
        let id = session.id;
        let session = session.clone();
        let linked = chats.seen(&id).is_some();
        let asked = Arc::clone(&chats);
        let (open, place) = off_thread(move || asked.held_elsewhere(&session, home)).await?;
        match open {
            Open::Elsewhere => Err(open_in(place.as_deref())),
            Open::Unknown if linked && chats.first_doubt(id) => {
                let text = "RMA couldn't tell whether this chat is still open in another App.";
                self.emit_all(&id, vec![EventPayload::NoteAdded { text: text.into() }])?;
                Ok(())
            }
            Open::Unknown | Open::No => Ok(()),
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
            let home = this.chat_home(&session)?;
            let said: Vec<String> = this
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
            let read = chats
                .catch_up(&session, home.as_deref(), &said, |sha, mime, bytes| {
                    blobs.put(sha, mime, bytes, id)
                })
                .map_err(SupervisorError::Conflict)?;
            let Some(mut read) = read else {
                return Ok(false);
            };
            let added = std::mem::take(&mut read.events);
            let any = !added.is_empty();
            if any {
                let events = this.with_store(|store| take_in(store, id, added, read.next_turn))?;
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
    pub(super) fn publish_history(&self, events: &[Event]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changed_while_a_log_was_read_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().to_path_buf()).unwrap();
        let id = SessionId::new();
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id": id, "harness": "codex", "status": "stopped", "created_at": 1, "updated_at": 1,
            "next_turn": 1,
        }))
        .unwrap();
        let created = EventPayload::SessionCreated {
            session: session.clone(),
        };
        store.append(id, created).unwrap();
        // The person changes the chat while its log is read.
        session.permission_mode = Some("plan".into());
        session.pinned = true;
        store
            .append(id, EventPayload::SessionUpdated { session })
            .unwrap();
        let note = EventPayload::NoteAdded {
            text: "Said elsewhere".into(),
        };
        take_in(&mut store, id, vec![(Some(5), note)], 3).unwrap();
        let now = store.session(&id).unwrap();
        assert_eq!(now.permission_mode.as_deref(), Some("plan"));
        assert!(now.pinned);
        assert_eq!(now.next_turn, 3);
    }

    fn with(body: serde_json::Value) -> ContinueWith {
        serde_json::from_value(body).unwrap()
    }

    #[test]
    fn the_persons_choice_wins_then_the_log_then_what_was_used_last() {
        let logged = |mode: Option<&str>| {
            Some(Settings {
                model: Some("theirs".into()),
                permission_mode: mode.map(str::to_owned),
                ..Settings::default()
            })
        };
        let last = with(serde_json::json!({"model":"last","permission_mode":"bypass_permissions"}));
        let settled = last.settle(logged(Some("plan"))).unwrap();
        assert_eq!(settled.permission_mode.as_deref(), Some("plan"));
        assert_eq!(settled.model.as_deref(), Some("theirs"));
        let settled = last.settle(logged(None)).unwrap();
        assert_eq!(
            settled.permission_mode.as_deref(),
            Some("bypass_permissions")
        );
        assert!(last.settle(None).is_err(), "a failed read is not none");
        let chosen =
            with(serde_json::json!({"permission_mode":"manual","picked":["permission_mode"]}));
        for log in [logged(Some("bypass_permissions")), None] {
            let settled = chosen.settle(log).unwrap();
            assert_eq!(settled.permission_mode.as_deref(), Some("manual"));
        }
    }
}
