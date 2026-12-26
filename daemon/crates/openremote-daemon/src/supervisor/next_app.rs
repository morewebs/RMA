//! The App and model a chat goes on with after the reply it is writing.
//!
//! A pick in the middle of a reply cuts nothing off. It is kept on the chat,
//! and the chat moves when that reply ends, before anything else is sent: a
//! queued message, or the next one the user writes, goes to the new App.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use openremote_core::NextApp;

use super::*;

/// Boxed, because sending a message waits for a move and a move starts an App.
type Settling<'a> = Pin<Box<dyn Future<Output = Result<(), SupervisorError>> + Send + 'a>>;

/// One move at a time in a chat. Whoever sends to it meanwhile waits here.
fn moves_of(id: &SessionId) -> Arc<AsyncMutex<()>> {
    static MOVES: OnceLock<StdMutex<HashMap<SessionId, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let mut moves = lock_recovering(MOVES.get_or_init(Default::default));
    Arc::clone(moves.entry(*id).or_default())
}

impl Supervisor {
    /// Keep what the chat goes on with, or forget it (`None`). A chat with no
    /// reply running moves at once.
    pub(crate) async fn set_next_app(
        self: &Arc<Self>,
        id: &SessionId,
        next: Option<NextApp>,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let session = self.session(id)?;
        if let Some(next) = &next {
            if let Some(account) = &next.app_account_id {
                let endpoint = next.endpoint_id.as_deref();
                self.check_switch_account(&session, &next.harness, account, endpoint)?;
            }
            if next.harness != session.harness {
                if !self.integration_level().allows_app_switch() {
                    return Err(SupervisorError::Conflict(
                        "Switching Apps is off while Apps run without RMA's tools. Turn RMA's tools back on in Settings > Apps to switch."
                            .into(),
                    ));
                }
                let ready = self
                    .harnesses()
                    .iter()
                    .any(|app| app.id == next.harness && app.available && app.enabled);
                if !ready {
                    return Err(SupervisorError::Conflict(
                        "That App is not available on the computer running this chat.".into(),
                    ));
                }
            }
        }
        let next = next.filter(|next| next.harness != session.harness || next.model.is_some());
        let session = self.keep_next_app(id, |kept| *kept = next)?;
        if session.next_app.is_some() {
            let this = Arc::clone(self);
            let id = *id;
            tokio::spawn(async move {
                if let Err(error) = this.settle_next_app(&id).await {
                    eprintln!("session {id}: next App: {error}");
                }
                if let Err(error) = this.drain_queue(&id).await {
                    eprintln!("session {id}: queue: {error}");
                }
            });
        }
        Ok(session)
    }

    /// Move the chat to what was picked for it, if anything was and no reply is
    /// running. Its App is up again afterwards when it was up before. A move
    /// that fails holds the queue and says why: no message goes to an App the
    /// user has just left.
    pub(super) fn settle_next_app<'a>(&'a self, id: &'a SessionId) -> Settling<'a> {
        Box::pin(async move {
            if self.session(id)?.next_app.is_none() {
                return Ok(());
            }
            let Some(this) = self.this.upgrade() else {
                return Ok(());
            };
            let moves = moves_of(id);
            let _one = moves.lock().await;
            let before = self.session(id)?;
            let Some(next) = before.next_app.clone() else {
                return Ok(());
            };
            let live = self.entry(id).await.is_ok();
            if self.ensure_app_switch_is_quiet(id, live).is_err() {
                return Ok(());
            }
            let moved = this.move_to_next_app(id, &before, &next, live).await;
            if moved.is_err() {
                self.hold_queue(id)?;
            } else if !before.queue_paused {
                // Stopping the old App held the queue. Nobody asked for that.
                let order = self.order_of(id).await;
                let _guard = match &order {
                    Some(order) => Some(order.lock().await),
                    None => None,
                };
                let queue = self.session(id)?.queue;
                if !queue.is_empty() {
                    self.emit_queue(id, queue, false)?;
                }
            }
            // Last, since the queue waits for it. A newer pick made meanwhile
            // stays, and its own move follows this one.
            self.keep_next_app(id, |kept| {
                if kept.as_ref() == Some(&next) {
                    *kept = None;
                }
            })?;
            if let Err(error) = &moved {
                self.append_note(id, format!("Could not make the change you picked: {error}"))?;
            }
            moved
        })
    }

    async fn move_to_next_app(
        self: &Arc<Self>,
        id: &SessionId,
        before: &Session,
        next: &NextApp,
        live: bool,
    ) -> Result<(), SupervisorError> {
        if before.harness != next.harness {
            let account = next.app_account_id.as_deref();
            self.switch_harness(id, &before.harness, &next.harness, account)
                .await?;
        }
        if next.model.is_some() || next.endpoint_id.is_some() {
            // An account can bring its own model source, which it keeps.
            let source = match &next.app_account_id {
                Some(_) => self.session(id)?.endpoint_id,
                None => next.endpoint_id.clone(),
            };
            self.set_session_endpoint(id, source.as_deref(), next.model.as_deref())
                .await?;
        }
        if live && !self.session(id)?.status.is_alive() {
            let _change = Moving::reserve(id)?;
            self.resume_here(id, false).await?;
        }
        Ok(())
    }

    fn keep_next_app(
        &self,
        id: &SessionId,
        change: impl FnOnce(&mut Option<NextApp>),
    ) -> Result<Session, SupervisorError> {
        let (session, events) = self.with_store(|store| -> Result<_, SupervisorError> {
            let mut session = store.session(id)?.clone();
            let kept = session.next_app.clone();
            change(&mut session.next_app);
            if session.next_app == kept {
                return Ok((session, Vec::new()));
            }
            session.updated_at = now_ms();
            let events = vec![EventPayload::SessionUpdated {
                session: session.clone(),
            }];
            Ok((session, store.append_batch(*id, events)?))
        })?;
        if !events.is_empty() {
            self.publish_batch(id, &events);
        }
        Ok(session)
    }
}
