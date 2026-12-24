use super::{Supervisor, SupervisorError, backend_resolution, lock_recovering};
use crate::app_accounts::AppAccountView;
use crate::signin::{CodexSignInMethod, SignInRun, SignInView};
use serde::Serialize;
use std::sync::Arc;
use uuid::Uuid;

pub(super) struct AccountLogin {
    id: String,
    request_id: String,
    run: Arc<SignInRun>,
}

impl AccountLogin {
    fn view(&self) -> AccountSignInView {
        AccountSignInView {
            run_id: self.id.clone(),
            view: self.run.view(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct AccountSignInView {
    run_id: String,
    #[serde(flatten)]
    view: SignInView,
}

impl Supervisor {
    pub(super) fn managed_sign_in_conflicts_with(&self, method: CodexSignInMethod) -> bool {
        lock_recovering(&self.app_signins)
            .values()
            .any(|login| login.run.view().conflicts_with(method))
    }

    fn require_accounts(&self, harness: &str) -> Result<(), SupervisorError> {
        if harness == "codex"
            && self
                .registry
                .read()
                .expect("registry lock")
                .may_have_accounts()
        {
            return Ok(());
        }
        Err(SupervisorError::Conflict(
            "managed accounts are unavailable for this App on this machine".into(),
        ))
    }

    pub(super) fn account_launch(
        &self,
        harness: &str,
        id: Option<&str>,
        endpoint: Option<&str>,
    ) -> Result<Option<openremote_harness::AccountLaunch>, SupervisorError> {
        let Some(id) = id else {
            return Ok(None);
        };
        self.require_accounts(harness)?;
        if endpoint.is_some_and(|endpoint| !endpoint.trim().is_empty()) {
            return Err(SupervisorError::Conflict(
                "choose an App account or a custom endpoint for this chat".into(),
            ));
        }
        self.app_accounts
            .resolve(id)
            .map(|home| {
                Some(openremote_harness::AccountLaunch {
                    home,
                    ..Default::default()
                })
            })
            .map_err(SupervisorError::Conflict)
    }

    pub(crate) fn app_accounts(
        &self,
        harness: &str,
    ) -> Result<Vec<AppAccountView>, SupervisorError> {
        self.require_accounts(harness)?;
        self.app_accounts.list().map_err(SupervisorError::Conflict)
    }

    pub(crate) fn is_plan_account(&self, id: &str) -> bool {
        self.app_accounts.is_plan(id)
    }

    pub(super) async fn plan_lease(
        &self,
        account: Option<&str>,
    ) -> Result<Option<crate::app_accounts::PlanLease>, SupervisorError> {
        let Some(account) = account else {
            return Ok(None);
        };
        self.app_accounts
            .lease(account)
            .await
            .map_err(SupervisorError::Conflict)
    }

    /// A plan's current access token, for one request. The account is free for
    /// others again when this returns.
    pub(crate) async fn plan_token(
        &self,
        account: &str,
    ) -> Result<openremote_core::EndpointSecret, SupervisorError> {
        self.require_accounts("codex")?;
        self.app_accounts
            .token(account)
            .await
            .map_err(SupervisorError::Conflict)?
            .ok_or_else(|| SupervisorError::NotFound("No ChatGPT plan account.".into()))
    }

    pub(crate) async fn plan_models(
        &self,
        account: &str,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        self.require_accounts("codex")?;
        let lease = self
            .plan_lease(Some(account))
            .await?
            .ok_or_else(|| SupervisorError::NotFound("No ChatGPT plan account.".into()))?;
        Self::plan_catalog(&lease).await
    }

    pub(super) async fn plan_catalog(
        lease: &crate::app_accounts::PlanLease,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        let models = crate::siwc::models(lease.token.expose_secret())
            .await
            .map_err(|error| SupervisorError::Conflict(error.to_string()))?;
        Ok(models
            .into_iter()
            .enumerate()
            .map(|(index, model)| openremote_harness::ModelDescriptor {
                model: model.slug,
                display_name: Some(model.display_name),
                resolved_model: None,
                reasoning_efforts: vec![],
                is_default: index == 0,
                detail: None,
                note: None,
            })
            .collect())
    }

    pub(crate) async fn disconnect_plan_account(
        &self,
        id: &str,
        label: Option<&str>,
    ) -> Result<AppAccountView, SupervisorError> {
        self.require_accounts("codex")?;
        if lock_recovering(&self.app_signins)
            .get(id)
            .is_some_and(|login| login.run.view().running)
        {
            return Err(SupervisorError::Conflict(
                "Stop the active sign-in before disconnecting this account.".into(),
            ));
        }
        let (mut view, revoke) = self
            .app_accounts
            .disconnect_plan(id, label)
            .await
            .map_err(SupervisorError::Conflict)?;
        self.stop_account_chats(id).await;
        if let Some((registration, refresh_token)) = revoke {
            let revoked = crate::siwc::revoke(&registration, &refresh_token)
                .await
                .is_ok();
            if !revoked {
                view.warning = Some(
                    "Disconnected here. Revoke the app connection in ChatGPT Settings to finish signing out.",
                );
            }
        }
        Ok(view)
    }

    pub(crate) fn create_app_account(
        &self,
        harness: &str,
        label: &str,
    ) -> Result<AppAccountView, SupervisorError> {
        self.require_accounts(harness)?;
        self.app_accounts
            .create(label)
            .map_err(SupervisorError::Conflict)
    }

    // Called with the account mutations lock held, so disconnect cannot race a login commit.
    pub(crate) fn update_app_account(
        &self,
        harness: &str,
        id: &str,
        label: Option<&str>,
        disconnect: bool,
    ) -> Result<AppAccountView, SupervisorError> {
        self.require_accounts(harness)?;
        if disconnect
            && lock_recovering(&self.app_signins)
                .get(id)
                .is_some_and(|login| login.run.view().running)
        {
            return Err(SupervisorError::Conflict(
                "stop the active sign-in before disconnecting this account".into(),
            ));
        }
        self.app_accounts
            .update(id, label, disconnect)
            .map_err(SupervisorError::Conflict)
    }

    pub(crate) fn reorder_app_accounts(
        &self,
        harness: &str,
        ids: &[String],
    ) -> Result<Vec<AppAccountView>, SupervisorError> {
        self.require_accounts(harness)?;
        self.app_accounts
            .reorder(ids)
            .map_err(SupervisorError::Conflict)
    }

    /// Deletes an account and its sign-in. Its chats stay: the ones running
    /// on it stop, and every transcript remains readable.
    pub(crate) async fn delete_app_account(
        &self,
        harness: &str,
        id: &str,
    ) -> Result<AppAccountView, SupervisorError> {
        self.require_accounts(harness)?;
        let mut view = {
            // Off the list first, so no chat or login can start on it.
            let _mutation = lock_recovering(&self.account_mutations);
            let view = self
                .app_accounts
                .delete(id)
                .map_err(SupervisorError::Conflict)?;
            if let Some(login) = lock_recovering(&self.app_signins).get(id) {
                login.run.stop();
            }
            view
        };
        self.stop_account_chats(id).await;
        match self.app_accounts.erase_sign_in(id).await {
            Ok(Some((registration, refresh_token))) => {
                if crate::siwc::revoke(&registration, &refresh_token)
                    .await
                    .is_err()
                {
                    view.warning = Some(
                        "Deleted here. Revoke the app connection in ChatGPT Settings to finish signing out.",
                    );
                }
            }
            Ok(None) => {}
            Err(_) => {
                view.warning = Some(
                    "Deleted, but its saved sign-in could not be erased yet. RMA tries again the next time it starts.",
                );
            }
        }
        Ok(view)
    }

    async fn stop_account_chats(&self, id: &str) {
        for session in self.sessions().into_iter().filter(|session| {
            session.status.is_alive()
                && [&session.app_account_id, &session.endpoint_id]
                    .into_iter()
                    .any(|source| source.as_deref() == Some(id))
        }) {
            let _ = self.stop_only(&session.id).await;
        }
    }

    pub(crate) fn start_app_account_sign_in(
        self: &Arc<Self>,
        harness: &str,
        id: &str,
        request_id: String,
        method: CodexSignInMethod,
        allow_browser: bool,
    ) -> Result<AccountSignInView, SupervisorError> {
        self.require_accounts(harness)?;
        let _mutation = lock_recovering(&self.account_mutations);
        let mut signins = lock_recovering(&self.app_signins);
        if let Some(login) = signins.get(id) {
            if login.request_id == request_id {
                let view = login.view();
                return if view.view.visible_to(allow_browser) {
                    Ok(view)
                } else {
                    Err(SupervisorError::NotFound("No such sign-in.".into()))
                };
            }
            if login.run.view().running {
                return Err(SupervisorError::Conflict(
                    "a sign-in for this account is already running".into(),
                ));
            }
        }
        if self
            .sign_in_view(harness)
            .is_some_and(|view| view.conflicts_with(method))
            || signins
                .values()
                .any(|login| login.run.view().conflicts_with(method))
        {
            return Err(SupervisorError::Conflict(
                "finish the other Codex sign-in on this machine before using browser sign-in"
                    .into(),
            ));
        }
        if method == CodexSignInMethod::ChatgptPlan {
            if !allow_browser {
                return Err(SupervisorError::Conflict(
                    "Connect this ChatGPT plan on the machine running Codex.".into(),
                ));
            }
            let (pending, epoch) = self
                .app_accounts
                .begin_plan(id)
                .map_err(SupervisorError::Conflict)?;
            let run = SignInRun::chatgpt_plan(pending.authorize_url().to_owned());
            let login = AccountLogin {
                id: Uuid::new_v4().to_string(),
                request_id,
                run: run.clone(),
            };
            let initial = login.view();
            signins.insert(id.to_owned(), login);
            let supervisor = self.clone();
            let id = id.to_owned();
            tokio::spawn(async move {
                let result = tokio::select! {
                    biased;
                    _ = run.stopped() => Err("Sign-in cancelled.".into()),
                    result = pending.complete() => result.map_err(|error| error.to_string()),
                };
                let result = match result {
                    Ok((registration, tokens)) => {
                        supervisor
                            .app_accounts
                            .complete_plan(&id, epoch, registration, tokens)
                            .await
                    }
                    Err(error) => Err(error),
                };
                run.finish_managed(result);
            });
            return Ok(initial);
        }
        let resolution = self
            .backend(harness)
            .and_then(|backend| backend_resolution(&backend).cloned())
            .ok_or_else(|| {
                SupervisorError::Conflict("Codex is unavailable on this machine".into())
            })?;
        let run_id = Uuid::new_v4().to_string();
        let stage = self
            .app_accounts
            .begin_sign_in(id, &run_id)
            .map_err(SupervisorError::Conflict)?;
        let (run, mut child) =
            match crate::signin::spawn_codex_login(&resolution, Some(&stage), method, None) {
                Ok(login) => login,
                Err(message) => {
                    self.app_accounts.discard_sign_in(&stage);
                    return Err(SupervisorError::Conflict(message));
                }
            };
        let login = AccountLogin {
            id: run_id,
            request_id,
            run: run.clone(),
        };
        let initial = login.view();
        signins.insert(id.into(), login);

        let supervisor = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _ = run.stopped() => {
                    openremote_harness::kill_tree(&mut child).await;
                    Err("Sign-in cancelled.".into())
                }
                _ = run.device_fallback(), if method == CodexSignInMethod::DeviceCode => {
                    openremote_harness::kill_tree(&mut child).await;
                    Err(method.failure())
                }
                _ = tokio::time::sleep(crate::signin::codex_timeout()) => {
                    openremote_harness::kill_tree(&mut child).await;
                    Err("Codex sign-in timed out. Try again.".into())
                }
                signed_in = run.codex_finished(), if method == CodexSignInMethod::BrowserOauth => {
                    openremote_harness::kill_tree(&mut child).await;
                    if signed_in { Ok(()) } else { Err(method.failure()) }
                }
                status = child.wait(), if method != CodexSignInMethod::BrowserOauth => match status {
                    Ok(status) if status.success() => Ok(()),
                    _ => Err(method.failure()),
                }
            };
            let _mutation = lock_recovering(&supervisor.account_mutations);
            let result =
                result.and_then(|()| supervisor.app_accounts.complete_sign_in(&id, &stage));
            supervisor.app_accounts.discard_sign_in(&stage);
            run.finish_managed(result);
        });
        Ok(initial)
    }

    pub(crate) fn app_account_sign_in(
        &self,
        harness: &str,
        id: &str,
        run_id: &str,
        stop: bool,
        allow_browser: bool,
    ) -> Result<AccountSignInView, SupervisorError> {
        if harness != "codex" {
            return Err(SupervisorError::NotFound("No such sign-in.".into()));
        }
        let signins = lock_recovering(&self.app_signins);
        let login = signins
            .get(id)
            .filter(|login| login.id == run_id)
            .ok_or_else(|| SupervisorError::NotFound("No such sign-in.".into()))?;
        let view = login.view();
        if !view.view.visible_to(allow_browser) {
            return Err(SupervisorError::NotFound("No such sign-in.".into()));
        }
        if stop {
            login.run.stop();
        }
        Ok(view)
    }
}
