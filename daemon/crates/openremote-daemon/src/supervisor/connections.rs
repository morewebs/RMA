//! Chats on a model connection: what their App is pointed at, moving a chat
//! to another source, and the credentials the gateway asks for.

use std::sync::{Arc, Weak};

use openremote_core::{
    APP_SOURCE, Connection, ConnectionKind, EventPayload, Session, SessionId, SessionStatus,
};
use openremote_gateway::server::{Access, Finding, Gateway, Grant, Upstreams};
use openremote_gateway::wire::UpstreamError;

use super::guards::{Moving, StopFor};
use super::{DecisionState, Supervisor, SupervisorError, lock_recovering, store_error};
use crate::models::binding::{self, Bound};
use crate::models::sharing::Sharing;

/// Whether an App goes on in a new conversation when its chat changes source.
/// Freehand's saved sessions keep the address they began with. Codex keeps the
/// provider's encrypted reasoning, which another provider refuses.
fn starts_over(harness: &str) -> bool {
    matches!(harness, "codex" | crate::freehand::ID)
}

/// Why an open ChatGPT chat stopped while sharing is off.
fn sharing_off(app: &str) -> &'static str {
    if app == "codex" {
        "ChatGPT chats in Codex have no tools right now. Start a new chat to go on without them."
    } else {
        "ChatGPT can't be used in this App right now. Choose another model."
    }
}

impl Supervisor {
    pub(crate) fn set_sharing(&self, sharing: Arc<Sharing>) {
        let _ = self.sharing.set(sharing);
    }

    fn sharing_on(&self) -> bool {
        self.sharing.get().is_some_and(|sharing| sharing.on())
    }

    fn grant(&self, access: Access) -> Result<Grant, String> {
        let mut gateway = lock_recovering(&self.gateway);
        if gateway.is_none() {
            let sources = Arc::new(Sources(self.this.clone()));
            let started = Gateway::start(sources)
                .map_err(|e| format!("RMA's local model gateway could not start: {e}"))?;
            *gateway = Some(started);
        }
        gateway
            .as_ref()
            .map(|gateway| gateway.grant(access))
            .ok_or_else(|| "RMA's local model gateway is not running".to_string())
    }

    /// The connection a new chat starts on. None is the App's own provider.
    pub(super) fn new_chat_connection(
        &self,
        harness: &str,
        source: Option<&str>,
    ) -> Result<Option<Connection>, SupervisorError> {
        let source = source.map(str::trim).filter(|source| !source.is_empty());
        self.with_store(|s| s.resolve_connection(harness, source))
            .map_err(store_error)
    }

    /// The connection a stored chat runs on. One that is gone or turned off is
    /// an error that names it: the chat never falls back to the App's own.
    pub(super) fn chat_connection(
        &self,
        session: &Session,
    ) -> Result<Option<Connection>, SupervisorError> {
        let connection = self
            .with_store(|s| s.chat_connection(session))
            .map_err(|error| match store_error(error) {
                SupervisorError::NotFound(_) => SupervisorError::Conflict(
                    "The model source of this chat was removed. Choose another model.".into(),
                ),
                other => other,
            })?;
        if connection
            .as_ref()
            .is_some_and(|found| found.kind == ConnectionKind::Chatgpt)
        {
            self.ensure_here(&session.id)?;
        }
        Ok(connection)
    }

    /// Points one App process of the chat at the connection.
    pub(super) fn bind(
        &self,
        id: &SessionId,
        harness: &str,
        connection: &Connection,
        model: Option<&str>,
    ) -> Result<Bound, SupervisorError> {
        if connection.kind == ConnectionKind::Chatgpt && !self.sharing_on() {
            return Err(SupervisorError::Conflict(sharing_off(harness).into()));
        }
        let key = self
            .with_store(|s| s.connection_key(&connection.id))
            .map_err(store_error)?;
        binding::resolve(&id.to_string(), harness, connection, key, model, |access| {
            self.grant(access)
        })
        .map_err(SupervisorError::Conflict)
    }

    /// Whether the id is a ChatGPT plan's, as an App account or as a model
    /// source. Only the person at this computer may put a chat on one, so the
    /// routes ask this about what another device names.
    pub(crate) fn names_plan(&self, id: &str) -> bool {
        let id = id.trim();
        self.is_plan_account(id)
            || self.with_store(|s| {
                s.connection(id)
                    .is_ok_and(|connection| connection.kind == ConnectionKind::Chatgpt)
            })
    }

    /// The source and the App account of a new chat that may be on a ChatGPT
    /// plan. With sharing on it goes through the gateway, with tools. With
    /// sharing off Codex keeps its direct chat-only mode, which signs in with
    /// the App account.
    pub(super) fn chatgpt_mode(
        &self,
        harness: &str,
        source: Option<String>,
        account: Option<String>,
    ) -> Result<(Option<String>, Option<String>), SupervisorError> {
        let named = |id: &Option<String>| {
            let id = id.as_deref().map(str::trim).unwrap_or_default();
            self.with_store(|s| s.connection(id).cloned())
                .ok()
                .filter(|connection| connection.kind == ConnectionKind::Chatgpt)
        };
        if let Some(plan) = named(&source) {
            if self.sharing_on() || account.is_some() {
                return Ok((source, account));
            }
            // Turned off is turned off in both modes.
            self.new_chat_connection(harness, source.as_deref())?;
            if harness != "codex" {
                return Err(SupervisorError::Conflict(sharing_off(harness).into()));
            }
            return Ok((None, plan.account_id));
        }
        let of_the_app = source.as_deref().is_none_or(|source| {
            let source = source.trim();
            source.is_empty() || source == APP_SOURCE
        });
        if harness == "codex" && of_the_app && self.sharing_on() {
            if let Some(plan) = named(&account) {
                return Ok((Some(plan.id), None));
            }
        }
        Ok((source, account))
    }

    /// Moves a chat to another model source, with its model. A chat whose App
    /// is up but idle is started again there; a busy one is refused.
    pub async fn set_session_endpoint(
        self: &Arc<Self>,
        id: &SessionId,
        endpoint_id: Option<&str>,
        model: Option<&str>,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let _change = Moving::reserve(id)?;
        let source = endpoint_id
            .map(str::trim)
            .filter(|source| !source.is_empty() && *source != APP_SOURCE);
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        let before = self.session(id)?;
        let live = self.entry(id).await.is_ok();
        self.ensure_quiet_for_source(id, live)?;
        let moved = before.endpoint_id.as_deref() != source;
        if !moved && (model.is_none() || model == before.model.as_deref()) {
            return Ok(before);
        }
        if source.is_some() && before.app_account_id.is_some() {
            return Err(SupervisorError::Conflict(
                "This chat uses an App account. Start a new chat to use another model source."
                    .into(),
            ));
        }
        // Everything that can refuse the source does so before the App stops.
        let target = self
            .with_store(|s| s.resolve_connection(&before.harness, source.or(Some(APP_SOURCE))))
            .map_err(store_error)?;
        if let Some(target) = &target {
            binding::route(&before.harness, target).map_err(SupervisorError::Conflict)?;
            if target.kind == ConnectionKind::Chatgpt && !self.sharing_on() {
                return Err(SupervisorError::Conflict(
                    sharing_off(&before.harness).into(),
                ));
            }
        }
        if live {
            match self.stop_for(id, StopFor::Restart).await {
                // Stopped by someone else meanwhile: just as quiet.
                Ok(_) | Err(SupervisorError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        let fresh = moved
            && before.next_turn > 0
            && before.harness_session_ref.is_some()
            && starts_over(&before.harness);
        let changed = self.with_store(|s| {
            let so_far = s.next_seq(id);
            let session = s.set_session_source(id, source, model)?;
            if fresh {
                s.set_carry_transcript(id, Some(so_far), true)
            } else {
                Ok(session)
            }
        });
        let session = match changed {
            Ok(session) => session,
            Err(error) => {
                if live {
                    let _ = self.resume_here(id, false).await;
                }
                return Err(store_error(error));
            }
        };
        let mut events = Vec::new();
        if fresh {
            events.push(EventPayload::NoteAdded {
                text: "This App can't take its conversation to another model source. It starts a fresh one with this chat so far as context.".into(),
            });
        }
        events.push(EventPayload::SessionUpdated { session });
        self.emit_all(id, events)?;
        if live {
            if let Err(error) = self.resume_here(id, false).await {
                // The choice stands: the chat says why its App could not
                // start, and Resume or another model tries again.
                self.emit_all(
                    id,
                    vec![EventPayload::SessionStatusChanged {
                        status: SessionStatus::Failed,
                        reason: Some(error.to_string()),
                    }],
                )?;
            }
        }
        self.session(id)
    }

    fn ensure_quiet_for_source(&self, id: &SessionId, live: bool) -> Result<(), SupervisorError> {
        let session = self.session(id)?;
        let waiting =
            |decision: &openremote_core::Decision| decision.state == DecisionState::Pending;
        if matches!(
            session.status,
            SessionStatus::Working | SessionStatus::Waiting
        ) || lock_recovering(&self.steer_next).contains_key(id)
            || (live && self.decisions(id).iter().any(waiting))
        {
            return Err(SupervisorError::Conflict(
                "Wait for this reply to finish, or stop it, then change the model.".into(),
            ));
        }
        if session.status.is_alive() && !live {
            return Err(SupervisorError::Conflict(
                "The chat is still starting. Try again in a moment.".into(),
            ));
        }
        Ok(())
    }

    /// The chat's model answered: it no longer counts as untested.
    pub(super) fn note_model_replied(&self, id: &SessionId) {
        let Ok(session) = self.session(id) else {
            return;
        };
        let (Some(source), Some(model)) = (&session.endpoint_id, &session.model) else {
            return;
        };
        let untested = |connection: &Connection| {
            let mut models = connection.models.iter();
            models.position(|known| known.id == *model && !known.tested)
        };
        let waits = self.with_store(|s| s.connection(source).ok().and_then(untested).is_some());
        if !waits || !self.has_reply(id) {
            return;
        }
        let saved = self.with_store(|s| {
            let mut connection = s.connection(source)?.clone();
            if let Some(at) = untested(&connection) {
                connection.models[at].tested = true;
                s.put_connection(connection, None)?;
            }
            Ok::<(), openremote_core::store::StoreError>(())
        });
        if let Err(error) = saved {
            eprintln!("warning: a model connection could not be saved: {error}");
        }
    }
}

/// Answers the gateway from what the store and the accounts hold right now.
struct Sources(Weak<Supervisor>);

impl Upstreams for Sources {
    fn target(&self, access: &Access) -> Finding {
        let supervisor = self.0.upgrade();
        let access = access.clone();
        Box::pin(async move {
            let refused = |message: String| UpstreamError {
                status: 403,
                code: "permission_error".into(),
                message,
            };
            let supervisor =
                supervisor.ok_or_else(|| refused("RMA is shutting down.".to_string()))?;
            let found = supervisor.with_store(|s| {
                let connection = s
                    .resolve_connection(&access.app, Some(&access.connection))?
                    .ok_or_else(|| {
                        openremote_core::store::StoreError::NotFound(access.connection.clone())
                    })?;
                let key = s.connection_key(&connection.id)?;
                Ok((connection, key))
            });
            let (connection, key) = found.map_err(|error| {
                refused(match store_error(error) {
                    SupervisorError::NotFound(_) => {
                        "The model source of this chat was removed. Choose another model.".into()
                    }
                    other => other.to_string(),
                })
            })?;
            if connection.kind == ConnectionKind::Server {
                return binding::server_target(&connection, key.as_ref(), access.speaks.path())
                    .map_err(refused);
            }
            // A chat can join Cloud while its App is running. Only the
            // executor may continue using the local plan, never a replica.
            let id =
                SessionId::parse(&access.chat).ok_or_else(|| refused("Unknown chat.".into()))?;
            supervisor
                .ensure_here(&id)
                .map_err(|error| refused(error.to_string()))?;
            if !supervisor.sharing_on() {
                return Err(refused(sharing_off(&access.app).into()));
            }
            let account = connection.account_id.as_deref().unwrap_or(&connection.id);
            let token = supervisor
                .plan_token(account)
                .await
                .map_err(|error| refused(error.to_string()))?;
            crate::models::plan_target(&token, access.speaks.path()).map_err(refused)
        })
    }
}

#[cfg(test)]
mod tests {
    use openremote_core::{AppUse, EndpointAuthKind, Store};

    use super::*;

    const PLAN: &str = "plan-1";

    fn plan() -> Connection {
        let on = AppUse {
            enabled: true,
            ..AppUse::default()
        };
        Connection {
            id: PLAN.into(),
            name: "ChatGPT Work".into(),
            kind: ConnectionKind::Chatgpt,
            base_url: None,
            models_path: None,
            default_model: None,
            auth_kind: EndpointAuthKind::None,
            has_key: false,
            account_id: Some(PLAN.into()),
            account_label: Some("Work".into()),
            enabled: true,
            formats: Vec::new(),
            models: Vec::new(),
            apps: [("codex".to_string(), on.clone()), ("pi".to_string(), on)].into(),
            last_check: None,
            tool_formats: Vec::new(),
            address_from_peer: false,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn supervisor(dir: &std::path::Path, sharing: bool) -> Arc<Supervisor> {
        let state = serde_json::json!({"local_off": !sharing});
        std::fs::write(dir.join("model-sharing.json"), state.to_string()).unwrap();
        let store = Arc::new(std::sync::Mutex::new(Store::open(dir.into()).unwrap()));
        let supervisor = Supervisor::new(store, crate::registry::HarnessRegistry::none());
        supervisor.set_sharing(Arc::new(Sharing::open(dir)));
        supervisor
            .with_store(|s| s.put_connection(plan(), None))
            .unwrap();
        supervisor
    }

    #[tokio::test]
    async fn new_plan_chats_go_through_rma_while_sharing_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let supervisor = supervisor(dir.path(), true);
        let id = || Some(PLAN.to_string());
        let mode = |app, source, account| {
            supervisor
                .chatgpt_mode(app, source, account)
                .map_err(|error| error.to_string())
        };
        assert_eq!(mode("codex", id(), None), Ok((id(), None)));
        assert_eq!(mode("codex", None, id()), Ok((id(), None)));
        assert_eq!(mode("codex", None, None), Ok((None, None)));
        assert!(supervisor.names_plan(PLAN));
        assert!(!supervisor.names_plan(APP_SOURCE));
        let bound = supervisor
            .bind(&SessionId::new(), "codex", &plan(), Some("gpt-5.5"))
            .unwrap();
        assert!(bound.grant.is_some());
    }

    #[tokio::test]
    async fn a_plan_chat_can_sync_but_only_its_executor_can_run_it() {
        let dir = tempfile::tempdir().unwrap();
        let account = "3f2b0c0e-1111-4222-8333-444455556666";
        let plans = dir.path().join("app-accounts/codex/chatgpt-plan");
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::write(plans.join(format!("{account}.session")), "{}").unwrap();
        let supervisor = supervisor(dir.path(), true);
        let connection = Connection {
            id: account.into(),
            account_id: Some(account.into()),
            ..plan()
        };
        let connect = || supervisor.with_store(|s| s.put_connection(connection.clone(), None));
        connect().unwrap();
        let id = SessionId::new();
        let chat: Session = serde_json::from_value(serde_json::json!({
            "id": id, "harness": "codex", "status": "idle",
            "endpoint_id": account, "created_at": 0, "updated_at": 0,
        }))
        .unwrap();
        let created = EventPayload::SessionCreated { session: chat };
        supervisor.emit_all(&id, vec![created]).unwrap();

        // This fixture has no live provider login. The same grant should
        // reach the same local account lookup before and after syncing.
        let sources = Sources(Arc::downgrade(&supervisor));
        let access = Access {
            chat: id.to_string(),
            connection: account.into(),
            app: "codex".into(),
            speaks: openremote_gateway::server::Speaks::Plan,
            model: Default::default(),
            others: vec![],
        };
        let local = sources.target(&access).await.err().unwrap();
        let me = openremote_core::DeviceId::new();
        supervisor
            .with_store(|s| s.set_this_device(Some(me)))
            .unwrap();
        assert!(supervisor.session(&id).unwrap().executor.is_none());
        let synced = supervisor.sync_session(&id, me).unwrap();
        assert_eq!(synced.executor, Some(me));
        assert_eq!(synced.endpoint_id.as_deref(), Some(account));
        assert!(supervisor.chat_connection(&synced).unwrap().is_some());
        let on_cloud = sources.target(&access).await.err().unwrap();
        assert_eq!(on_cloud.message, local.message);
        supervisor
            .with_store(|s| s.remove_connection(account))
            .unwrap();
        assert!(supervisor.chat_connection(&synced).is_err());
        assert!(supervisor.sync_session(&id, me).is_ok());
        connect().unwrap();
        assert!(supervisor.chat_connection(&synced).unwrap().is_some());

        // Direct Codex chats keep the same local account and tool policy.
        let direct = SessionId::new();
        let session = serde_json::from_value(serde_json::json!({
            "id": direct, "harness": "codex", "status": "idle",
            "app_account_id": account, "created_at": 0, "updated_at": 0,
        }))
        .unwrap();
        supervisor
            .emit_all(&direct, vec![EventPayload::SessionCreated { session }])
            .unwrap();
        let synced_direct = supervisor.sync_session(&direct, me).unwrap();
        assert_eq!(synced_direct.executor, Some(me));
        assert!(supervisor.on_plan(&synced_direct));

        let phone = openremote_core::DeviceId::new();
        supervisor
            .with_store(|s| s.set_this_device(Some(phone)))
            .unwrap();
        assert!(supervisor.chat_connection(&synced).is_err());
        assert!(supervisor.sync_session(&id, phone).is_err());
        let replica = sources.target(&access).await.err().unwrap();
        assert!(replica.message.contains("another device"));
    }

    #[tokio::test]
    async fn a_cloud_chat_changes_to_the_plan_on_its_own_computer() {
        let dir = tempfile::tempdir().unwrap();
        let supervisor = supervisor(dir.path(), true);
        let me = openremote_core::DeviceId::new();
        supervisor
            .with_store(|s| s.set_this_device(Some(me)))
            .unwrap();
        let id = SessionId::new();
        let session = serde_json::from_value(serde_json::json!({
            "id": id, "harness": "codex", "status": "stopped", "executor": me,
            "created_at": 0, "updated_at": 0,
        }))
        .unwrap();
        supervisor
            .emit_all(&id, vec![EventPayload::SessionCreated { session }])
            .unwrap();
        let moved = supervisor
            .set_session_endpoint(&id, Some(PLAN), Some("gpt-5.5"))
            .await
            .unwrap();
        assert_eq!(moved.endpoint_id.as_deref(), Some(PLAN));
        assert_eq!(moved.executor, Some(me));
    }

    #[tokio::test]
    async fn with_sharing_off_codex_goes_direct_and_other_apps_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let supervisor = supervisor(dir.path(), false);
        let id = || Some(PLAN.to_string());
        let direct = supervisor.chatgpt_mode("codex", id(), None);
        assert_eq!(direct.unwrap(), (None, id()));
        assert!(supervisor.chatgpt_mode("pi", id(), None).is_err());
        // A chat that was opened with tools says why it stopped.
        let open = supervisor.bind(&SessionId::new(), "codex", &plan(), Some("gpt-5.5"));
        assert!(open.unwrap_err().to_string().contains("no tools"));
        // Turned off in Models is off in both modes.
        let mut off = plan();
        off.enabled = false;
        supervisor
            .with_store(|s| s.put_connection(off, None))
            .unwrap();
        let refused = supervisor.chatgpt_mode("codex", id(), None);
        assert!(refused.unwrap_err().to_string().contains("ChatGPT Work"));
    }
}
