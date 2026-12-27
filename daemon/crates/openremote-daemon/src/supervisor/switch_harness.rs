use openremote_core::APP_SOURCE;

use super::*;

/// How a chat starts in the App it switches to, when an account was chosen.
#[derive(Default)]
struct OnAccount {
    label: Option<String>,
    app_account_id: Option<String>,
    endpoint_id: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
}

/// Whether the chat runs on the account. A ChatGPT plan can also be reached
/// as a model source, which has the account's ID.
fn runs_on(session: &Session, account: &str) -> bool {
    [&session.app_account_id, &session.endpoint_id]
        .into_iter()
        .any(|source| source.as_deref() == Some(account))
}

impl Supervisor {
    /// Whether the chat may go on in this App with this account: one that is
    /// signed in here, and only when the App changes too. Answers its label.
    pub(super) fn check_switch_account(
        &self,
        session: &Session,
        harness: &str,
        account: &str,
        endpoint: Option<&str>,
    ) -> Result<Option<String>, SupervisorError> {
        if endpoint.is_some_and(|source| source != APP_SOURCE) {
            return Err(SupervisorError::Conflict(
                "choose an App account or a custom endpoint for this chat".into(),
            ));
        }
        if session.harness == harness {
            if runs_on(session, account) {
                return Ok(None);
            }
            return Err(SupervisorError::Conflict(
                "A chat keeps its account. Start a new chat to use another one.".into(),
            ));
        }
        if session.executor.is_some() && self.is_plan_account(account) {
            return Err(SupervisorError::Conflict(
                "ChatGPT plan chats run locally. Turn off Cloud for this chat.".into(),
            ));
        }
        // Signed in, as far as RMA knows. The App is asked when it starts.
        self.ready_account(harness, account).map(Some)
    }

    async fn on_account(
        &self,
        session: &Session,
        harness: &str,
        account: Option<&str>,
    ) -> Result<OnAccount, SupervisorError> {
        let Some(account) = account else {
            return Ok(OnAccount::default());
        };
        let label = self.check_switch_account(session, harness, account, None)?;
        // From here on as for a new chat.
        let (endpoint_id, app_account_id) = self.chatgpt_mode(
            harness,
            None,
            Some(account.to_owned()),
            session.executor.is_some(),
        )?;
        let mut model = None;
        let mut permission_mode = None;
        if endpoint_id.is_some() {
            model = self
                .new_chat_connection(harness, endpoint_id.as_deref())?
                .and_then(|connection| connection.first_chat_model().map(str::to_owned));
        } else if let Some(plan) = self.plan_lease(app_account_id.as_deref()).await? {
            let first = Self::plan_catalog(&plan).await?.into_iter().next();
            model = Some(first.map(|entry| entry.model).ok_or_else(|| {
                SupervisorError::Conflict("This ChatGPT plan has no models right now.".into())
            })?);
            permission_mode = Some("plan".into());
        }
        Ok(OnAccount {
            label,
            app_account_id,
            endpoint_id,
            model,
            permission_mode,
        })
    }

    /// Change the binding, not the chat. Only the next explicit send opens
    /// the new App's native conversation and carries earlier messages.
    /// Without an account the chat goes on with the App's existing sign-in.
    pub(crate) async fn switch_harness(
        &self,
        id: &SessionId,
        expected: &str,
        target: &str,
        account: Option<&str>,
    ) -> Result<Session, SupervisorError> {
        if !self.integration_level().allows_app_switch() {
            return Err(SupervisorError::Conflict(
                "Switching Apps is off while Apps run without RMA's tools. Turn RMA's tools back on in Settings > Apps to switch."
                    .into(),
            ));
        }
        self.ensure_here(id)?;
        let _change = Moving::reserve(id)?;
        let before = self.session(id)?;
        if before.harness != expected {
            return Err(SupervisorError::Conflict(
                "Another device changed this chat's App. Refresh the chat and try again.".into(),
            ));
        }
        if before.harness == target {
            if let Some(account) = account {
                self.check_switch_account(&before, target, account, None)?;
            }
            return Ok(before);
        }
        self.app_needed(target).await?;
        let apps = self.harnesses();
        let from_app = apps.iter().find(|app| app.id == before.harness);
        let from = from_app.map_or(before.harness.as_str(), |app| app.name.as_str());
        // A ChatGPT plan chat is on Plan because RMA put it there.
        let on_plan = self.on_plan(&before);
        let to = apps
            .iter()
            .find(|app| app.id == target && app.available && app.enabled)
            .ok_or_else(|| {
                SupervisorError::Conflict(
                    "That App is not available on the computer running this chat.".into(),
                )
            })?;
        if lock_recovering(reverting_chats()).contains(id) {
            return Err(SupervisorError::Conflict(
                "Wait for the revert to finish before switching Apps.".into(),
            ));
        }
        // Everything that can refuse the account does so before the App stops.
        let chosen = self.on_account(&before, target, account).await?;
        let sign_in = match &chosen.label {
            // The chat may go to other devices, which never hear of plans.
            Some(_) if account.is_some_and(|id| self.is_plan_account(id)) => {
                " on your ChatGPT plan".into()
            }
            Some(label) => format!(" on the account ‘{label}’"),
            None if before.app_account_id.is_some() => {
                " on its own sign-in, not the account this chat used before".into()
            }
            None => String::new(),
        };
        let live = self.entry(id).await.is_ok();
        self.ensure_app_switch_is_quiet(id, live)?;
        if live {
            // Recheck under the same order lock that opens a prompt or
            // drains the queue. A turn that won the race finishes normally.
            self.stop_driver(id, StopFor::AppSwitch).await?;
        }

        let (session, events) = self.with_store(|store| -> Result<_, SupervisorError> {
            let mut session = store.session(id)?.clone();
            if session.status.is_alive() {
                return Err(SupervisorError::Conflict("The old App has not stopped yet. Try switching again.".into()));
            }
            let mut events = Vec::new();
            if !session.queue.is_empty() && !session.queue_paused {
                events.push(EventPayload::QueueChanged { queue: session.queue.clone(), paused: true });
                session.queue_paused = true;
            }
            session.harness = target.into();
            session.harness_session_ref = None;
            session.app_account_id = chosen.app_account_id;
            session.endpoint_id = chosen.endpoint_id;
            session.model = chosen.model;
            session.effort = None;
            session.fast = false;
            // Read now, not before the App stopped: the user may have changed it.
            let had = session.permission_mode.clone();
            let kept = if on_plan {
                None
            } else {
                permissions::carried(had.as_deref(), from_app, to)
            };
            let permission_note = if on_plan || chosen.permission_mode.is_some() {
                String::new()
            } else {
                permissions::note(had.as_deref(), kept.as_deref(), from_app, to)
            };
            session.permission_mode = chosen.permission_mode.or(kept);
            session.approved_tools.clear();
            // Even a chat with no messages needs a fresh launch rather than
            // an attempt to resume a native ID the new App cannot own.
            session.carry_transcript = Some(store.next_seq(id));
            session.status = SessionStatus::Stopped;
            session.last_error = None;
            session.limit = None;
            session.updated_at = now_ms();
            events.push(EventPayload::SessionUpdated { session: session.clone() });
            events.push(EventPayload::NoteAdded {
                text: format!("Switched from {from} to {}{sign_in}. Your next message starts a fresh App session with earlier messages as context.{permission_note}", to.name),
            });
            Ok((session, store.append_batch(*id, events)?))
        })?;
        self.ledger.started_over(id);
        self.publish_batch(id, &events);
        Ok(session)
    }

    pub(super) fn ensure_app_switch_is_quiet(
        &self,
        id: &SessionId,
        live: bool,
    ) -> Result<(), SupervisorError> {
        let session = self.session(id)?;
        if matches!(
            session.status,
            SessionStatus::Working | SessionStatus::Waiting
        ) || lock_recovering(&self.steer_next).contains_key(id)
            || self
                .decisions(id)
                .iter()
                .any(|d| d.state == DecisionState::Pending)
        {
            return Err(SupervisorError::Conflict(
                "Finish the current turn or stop it before switching Apps.".into(),
            ));
        }
        if session.status.is_alive() && !live {
            return Err(SupervisorError::Conflict(
                "The chat is still starting. Try again in a moment.".into(),
            ));
        }
        Ok(())
    }
}
