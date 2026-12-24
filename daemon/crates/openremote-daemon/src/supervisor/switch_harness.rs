use super::*;

impl Supervisor {
    /// Change the binding, not the chat. Only the next explicit send opens
    /// the new App's native conversation and carries earlier messages.
    pub(crate) async fn switch_harness(
        &self,
        id: &SessionId,
        expected: &str,
        target: &str,
    ) -> Result<Session, SupervisorError> {
        if !self.integration_level().allows_app_switch() {
            return Err(SupervisorError::Conflict(
                "Switching Apps is disabled in Direct mode. Change Integration mode in Settings to switch Apps."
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
            return Ok(before);
        }
        self.app_needed(target).await?;
        let apps = self.harnesses();
        let from = apps
            .iter()
            .find(|app| app.id == before.harness)
            .map_or(before.harness.as_str(), |app| app.name.as_str());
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
            session.app_account_id = None;
            session.endpoint_id = None;
            session.model = None;
            session.effort = None;
            session.fast = false;
            session.permission_mode = None;
            session.approved_tools.clear();
            // Even a chat with no messages needs a fresh launch rather than
            // an attempt to resume a native ID the new App cannot own.
            session.carry_transcript = Some(store.next_seq(id));
            session.status = SessionStatus::Stopped;
            session.last_error = None;
            session.updated_at = now_ms();
            events.push(EventPayload::SessionUpdated { session: session.clone() });
            events.push(EventPayload::NoteAdded {
                text: format!("Switched from {from} to {}. Your next message starts a fresh App session with earlier messages as context.", to.name),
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
