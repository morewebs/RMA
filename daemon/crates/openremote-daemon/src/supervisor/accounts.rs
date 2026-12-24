use super::{Supervisor, SupervisorError, backend_resolution, lock_recovering};
use crate::app_accounts::apps::{self, Custody, Login};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{AppAccountView, AppAccounts};
use crate::signin::{CodexSignInMethod, SignInRun, SignInView};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

/// The longest line a sign-in prompt is given. A pasted address fits.
const MAX_INPUT: usize = 8 * 1024;

pub(super) struct AccountLogin {
    app: String,
    id: String,
    request_id: String,
    /// Its prompt reads a line the person pastes.
    pastes: bool,
    run: Arc<SignInRun>,
}

impl AccountLogin {
    /// What this console may see of the run. A caught page returns to a
    /// server on this machine, so it is no use anywhere else.
    fn view(&self, local: bool) -> AccountSignInView {
        let mut view = self.run.view();
        if !local {
            view.page = None;
        }
        AccountSignInView {
            run_id: self.id.clone(),
            view,
        }
    }

    fn conflicts_with(&self, method: CodexSignInMethod) -> bool {
        self.app == "codex" && self.run.view().conflicts_with(method)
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
            .any(|login| login.conflicts_with(method))
    }

    /// The App's accounts, when the App can have them here.
    fn accounts_of(&self, harness: &str) -> Result<Arc<AppAccounts>, SupervisorError> {
        let app = apps::adapter(harness).ok_or_else(|| {
            SupervisorError::Conflict(
                "managed accounts are unavailable for this App on this machine".into(),
            )
        })?;
        self.registry
            .read()
            .expect("registry lock")
            .may_have_accounts(app.as_ref())
            .map_err(SupervisorError::Conflict)?;
        Ok(self.app_accounts.of(app))
    }

    /// ChatGPT plans are Codex accounts, whatever Codex on this machine can do.
    fn codex_accounts(&self) -> Arc<AppAccounts> {
        self.app_accounts
            .of(apps::adapter("codex").expect("Codex has accounts"))
    }

    /// Whether this machine ever had the account a chat names.
    pub(super) fn knows_account(&self, harness: &str, id: &str) -> bool {
        self.app_accounts.has(harness, id)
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
        let accounts = self.accounts_of(harness)?;
        if endpoint.is_some_and(|endpoint| !endpoint.trim().is_empty()) {
            return Err(SupervisorError::Conflict(
                "choose an App account or a custom endpoint for this chat".into(),
            ));
        }
        accounts
            .launch(id)
            .map(Some)
            .map_err(SupervisorError::Conflict)
    }

    pub(crate) fn app_accounts(
        &self,
        harness: &str,
    ) -> Result<Vec<AppAccountView>, SupervisorError> {
        self.accounts_of(harness)?
            .list()
            .map_err(SupervisorError::Conflict)
    }

    /// The signed-in accounts whose limits the App reports, with their homes.
    pub(super) fn accounts_with_usage(&self, harness: &str) -> Vec<(PathBuf, AppAccountView)> {
        let Ok(accounts) = self.accounts_of(harness) else {
            return Vec::new();
        };
        if !accounts.app().reports_usage() {
            return Vec::new();
        }
        let rows = accounts.list().unwrap_or_default().into_iter();
        rows.filter_map(|row| Some((accounts.resolve(&row.id).ok()?, row)))
            .collect()
    }

    pub(crate) fn is_plan_account(&self, id: &str) -> bool {
        self.codex_accounts().is_plan(id)
    }

    /// Whether the chat runs on a ChatGPT plan, which has no tools. An
    /// ordinary added account has them all.
    pub(crate) fn on_plan(&self, session: &openremote_core::Session) -> bool {
        session
            .app_account_id
            .as_deref()
            .is_some_and(|account| self.is_plan_account(account))
    }

    pub(super) async fn plan_lease(
        &self,
        account: Option<&str>,
    ) -> Result<Option<crate::app_accounts::PlanLease>, SupervisorError> {
        let Some(account) = account else {
            return Ok(None);
        };
        self.codex_accounts()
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
        self.accounts_of("codex")?
            .token(account)
            .await
            .map_err(SupervisorError::Conflict)?
            .ok_or_else(|| SupervisorError::NotFound("No ChatGPT plan account.".into()))
    }

    pub(crate) async fn plan_models(
        &self,
        account: &str,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        self.accounts_of("codex")?;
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
        let accounts = self.accounts_of("codex")?;
        if lock_recovering(&self.app_signins)
            .get(id)
            .is_some_and(|login| login.run.view().running)
        {
            return Err(SupervisorError::Conflict(
                "Stop the active sign-in before disconnecting this account.".into(),
            ));
        }
        let (mut view, revoke) = accounts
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
        self.accounts_of(harness)?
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
        let accounts = self.accounts_of(harness)?;
        if disconnect
            && lock_recovering(&self.app_signins)
                .get(id)
                .is_some_and(|login| login.run.view().running)
        {
            return Err(SupervisorError::Conflict(
                "stop the active sign-in before disconnecting this account".into(),
            ));
        }
        accounts
            .update(id, label, disconnect)
            .map_err(SupervisorError::Conflict)
    }

    pub(crate) fn reorder_app_accounts(
        &self,
        harness: &str,
        ids: &[String],
    ) -> Result<Vec<AppAccountView>, SupervisorError> {
        self.accounts_of(harness)?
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
        let accounts = self.accounts_of(harness)?;
        let mut view = {
            // Off the list first, so no chat or login can start on it.
            let _mutation = lock_recovering(&self.account_mutations);
            let view = accounts.delete(id).map_err(SupervisorError::Conflict)?;
            if let Some(login) = lock_recovering(&self.app_signins).get(id) {
                login.run.stop();
            }
            view
        };
        self.stop_account_chats(id).await;
        match accounts.erase_sign_in(id).await {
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
        method: Option<CodexSignInMethod>,
        allow_browser: bool,
    ) -> Result<AccountSignInView, SupervisorError> {
        let accounts = self.accounts_of(harness)?;
        let _mutation = lock_recovering(&self.account_mutations);
        let mut signins = lock_recovering(&self.app_signins);
        if let Some(login) = signins.get(id) {
            if login.request_id == request_id {
                let view = login.view(allow_browser);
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
        let method = match accounts.app().login() {
            Login::Codex => method.unwrap_or(CodexSignInMethod::DeviceCode),
            Login::Key(_) => {
                return Err(SupervisorError::Conflict(
                    "Add a key to this account instead.".into(),
                ));
            }
            login => {
                let started = self.start_relayed_sign_in(&accounts, id, request_id, login)?;
                let initial = started.view(allow_browser);
                signins.insert(id.into(), started);
                return Ok(initial);
            }
        };
        if self
            .sign_in_view(harness)
            .is_some_and(|view| view.conflicts_with(method))
            || signins.values().any(|login| login.conflicts_with(method))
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
            let (pending, epoch) = accounts.begin_plan(id).map_err(SupervisorError::Conflict)?;
            let run = SignInRun::chatgpt_plan(pending.authorize_url().to_owned());
            let login = AccountLogin {
                app: harness.into(),
                id: Uuid::new_v4().to_string(),
                request_id,
                pastes: false,
                run: run.clone(),
            };
            let initial = login.view(allow_browser);
            signins.insert(id.to_owned(), login);
            let id = id.to_owned();
            tokio::spawn(async move {
                let result = tokio::select! {
                    biased;
                    _ = run.stopped() => Err("Sign-in cancelled.".into()),
                    result = pending.complete() => result.map_err(|error| error.to_string()),
                };
                let result = match result {
                    Ok((registration, tokens)) => {
                        accounts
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
        let stage = accounts
            .begin_sign_in(id, &run_id)
            .map_err(SupervisorError::Conflict)?;
        let (run, mut child) =
            match crate::signin::spawn_codex_login(&resolution, Some(&stage), method, None) {
                Ok(login) => login,
                Err(message) => {
                    accounts.discard_sign_in(&stage);
                    return Err(SupervisorError::Conflict(message));
                }
            };
        let login = AccountLogin {
            app: harness.into(),
            id: run_id,
            request_id,
            pastes: false,
            run: run.clone(),
        };
        let initial = login.view(allow_browser);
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
            run.finish_managed(accounts.finish_sign_in(&id, &stage, result));
        });
        Ok(initial)
    }

    /// Every sign-in but Codex's own: the App's login command, or RMA's
    /// exchange for Pi. Called with the account mutations lock held.
    fn start_relayed_sign_in(
        self: &Arc<Self>,
        accounts: &Arc<AppAccounts>,
        id: &str,
        request_id: String,
        login: Login,
    ) -> Result<AccountLogin, SupervisorError> {
        let app = accounts.app().id().to_owned();
        let name = accounts.app().name().to_owned();
        let run_id = Uuid::new_v4().to_string();
        let place = accounts
            .begin_sign_in(id, &run_id)
            .map_err(SupervisorError::Conflict)?;
        let finish = {
            let (supervisor, accounts) = (self.clone(), accounts.clone());
            let (id, place) = (id.to_owned(), place.clone());
            move |outcome| {
                let _mutation = lock_recovering(&supervisor.account_mutations);
                accounts.finish_sign_in(&id, &place, outcome)
            }
        };
        let pastes = match &login {
            Login::Command { pastes_code, .. } => *pastes_code,
            Login::PiChatGpt => true,
            Login::Codex | Login::Key(_) => false,
        };
        let run = match login {
            Login::PiChatGpt => crate::signin::spawn_pi_account_login(place.clone(), finish),
            Login::Command {
                args,
                opens_own_page,
                pastes_code,
            } => self
                .backend(&app)
                .and_then(|backend| backend_resolution(&backend).cloned())
                .ok_or_else(|| format!("{name} is unavailable on this machine."))
                .and_then(|resolution| {
                    let launch = accounts.app().launch(&place, None)?;
                    crate::signin::spawn_account_login(
                        &name,
                        &resolution,
                        &launch,
                        &args,
                        opens_own_page,
                        pastes_code,
                    )
                })
                .map(|(run, child)| {
                    let watched = run.clone();
                    let (supervisor, accounts) = (self.clone(), accounts.clone());
                    let id = id.to_owned();
                    tokio::spawn(async move {
                        let outcome = login_outcome(&name, &watched, child).await;
                        let result = finish(outcome);
                        // A login in place can leave the account without one
                        // it may use. A chat must not go on with that.
                        if accounts.app().custody() == Custody::InPlace
                            && accounts.resolve(&id).is_err()
                        {
                            supervisor.stop_account_chats(&id).await;
                        }
                        watched.finish_account(&name, result);
                    });
                    run
                }),
            Login::Codex | Login::Key(_) => Err("This App signs in another way.".into()),
        };
        let run = run.map_err(|message| {
            let _ = accounts.finish_sign_in(id, &place, Err(message.clone()));
            SupervisorError::Conflict(message)
        })?;
        Ok(AccountLogin {
            app,
            id: run_id,
            request_id,
            pastes,
            run,
        })
    }

    pub(crate) fn app_account_sign_in(
        &self,
        harness: &str,
        id: &str,
        run_id: &str,
        stop: bool,
        allow_browser: bool,
    ) -> Result<AccountSignInView, SupervisorError> {
        let signins = lock_recovering(&self.app_signins);
        let login = visible_login(&signins, harness, id, run_id, allow_browser)?;
        let view = login.view(allow_browser);
        if stop {
            login.run.stop();
        }
        Ok(view)
    }

    /// Hands one line, such as a pasted code, to the App's login prompt.
    pub(crate) fn feed_app_account_sign_in(
        &self,
        harness: &str,
        id: &str,
        run_id: &str,
        line: &str,
        allow_browser: bool,
    ) -> Result<(), SupervisorError> {
        let line = line.trim();
        if line.is_empty() || line.len() > MAX_INPUT || line.chars().any(char::is_control) {
            return Err(SupervisorError::Conflict(
                "Paste the code from the sign-in page.".into(),
            ));
        }
        let signins = lock_recovering(&self.app_signins);
        let login = visible_login(&signins, harness, id, run_id, allow_browser)?;
        if !login.pastes || login.run.feed(line).is_err() {
            return Err(SupervisorError::Conflict(
                "This sign-in is not waiting for a code.".into(),
            ));
        }
        Ok(())
    }

    /// Saves the key an account runs on. Called with the account mutations
    /// lock held.
    pub(crate) fn save_app_account_key(
        &self,
        harness: &str,
        id: &str,
        key: &str,
        extra: Option<&str>,
    ) -> Result<AppAccountView, SupervisorError> {
        let accounts = self.accounts_of(harness)?;
        let Login::Key(form) = accounts.app().login() else {
            return Err(SupervisorError::Conflict(format!(
                "{} signs in without a key.",
                accounts.app().name()
            )));
        };
        let key = AccountKey::typed(key, extra).map_err(SupervisorError::Conflict)?;
        match &form.extra {
            Some(asked) if asked.required && key.extra.is_none() => {
                return Err(SupervisorError::Conflict(format!("Enter {}.", asked.label)));
            }
            None if key.extra.is_some() => {
                return Err(SupervisorError::Conflict(format!(
                    "{} takes only a key.",
                    accounts.app().name()
                )));
            }
            _ => {}
        }
        accounts
            .save_key(id, &key)
            .map_err(SupervisorError::Conflict)
    }
}

/// The run, when it is this account's and this console may see it.
fn visible_login<'a>(
    signins: &'a HashMap<String, AccountLogin>,
    harness: &str,
    id: &str,
    run_id: &str,
    allow_browser: bool,
) -> Result<&'a AccountLogin, SupervisorError> {
    signins
        .get(id)
        .filter(|login| login.app == harness && login.id == run_id)
        .filter(|login| login.run.view().visible_to(allow_browser))
        .ok_or_else(|| SupervisorError::NotFound("No such sign-in.".into()))
}

/// Waits for an App's login command, a stop, or the time to run out.
async fn login_outcome(
    name: &str,
    run: &SignInRun,
    mut child: tokio::process::Child,
) -> Result<(), String> {
    tokio::select! {
        biased;
        _ = run.stopped() => {
            openremote_harness::kill_tree(&mut child).await;
            Err("Sign-in cancelled.".into())
        }
        _ = tokio::time::sleep(crate::signin::timeout()) => {
            openremote_harness::kill_tree(&mut child).await;
            Err(format!("{name} sign-in timed out. Try again."))
        }
        status = child.wait() => match status {
            Ok(status) if status.success() => Ok(()),
            _ => Err(format!("{name} could not finish the sign-in. Try again.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::apps::fixture;
    use crate::registry::HarnessRegistry;
    use openremote_core::store::Store;
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    /// A machine with one made-up App, run by a program that answers
    /// `--version` and leaves.
    fn machine(app: &str) -> (tempfile::TempDir, Arc<Supervisor>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let registry = HarnessRegistry::found(app, Some("2.0.0"))
            .run_by_for_test(env!("CARGO").into())
            .offered_for_test();
        let supervisor = Supervisor::new(Arc::new(Mutex::new(store)), registry);
        (dir, supervisor)
    }

    fn home(dir: &Path, app: &str, id: &str) -> PathBuf {
        dir.join("app-accounts").join(app).join("homes").join(id)
    }

    fn start(supervisor: &Arc<Supervisor>, app: &str, id: &str, request: &str) -> String {
        supervisor
            .start_app_account_sign_in(app, id, request.into(), None, false)
            .unwrap()
            .run_id
    }

    async fn settled(supervisor: &Supervisor, app: &str, id: &str, run: &str) -> serde_json::Value {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let view = supervisor
                    .app_account_sign_in(app, id, run, false, false)
                    .unwrap();
                let view = serde_json::to_value(view).unwrap();
                if view["running"] == false {
                    return view["done"].clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the sign-in settles")
    }

    fn refusal<T>(result: Result<T, SupervisorError>) -> String {
        match result {
            Ok(_) => panic!("this must be refused"),
            Err(error) => error.to_string(),
        }
    }

    #[tokio::test]
    async fn an_app_not_proven_yet_is_refused_everywhere() {
        let (_dir, supervisor) = machine(fixture::UNPROVEN);
        for app in [fixture::UNPROVEN, "grok", "../codex"] {
            let answers = [
                refusal(supervisor.app_accounts(app)),
                refusal(supervisor.create_app_account(app, "Work")),
                refusal(supervisor.save_app_account_key(app, "x", "key", None)),
                refusal(supervisor.account_launch(app, Some("x"), None)),
            ];
            for answer in answers {
                assert!(
                    answer.contains("managed accounts are unavailable"),
                    "{answer}"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_app_signs_in_with_its_own_command_and_only_that_person_reconnects() {
        let app = fixture::IN_PLACE;
        let (dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let launch = || supervisor.account_launch(app, Some(&id), None);
        assert!(refusal(launch()).contains("Reconnect the Fixture account"));

        let place = home(dir.path(), app, &id);
        std::fs::create_dir_all(&place).unwrap();
        fixture::sign_in(&place, Some("a"));
        let run = start(&supervisor, app, &id, "first");
        assert_eq!(start(&supervisor, app, &id, "first"), run, "asked again");
        let done = settled(&supervisor, app, &id, &run).await;
        assert_eq!(done["ok"], true, "{done}");
        assert_eq!(done["text"], "Signed in to Fixture.");
        assert_eq!(launch().unwrap().unwrap().home, place);

        // A run is found under its own App only, and takes no more words.
        let late = supervisor.feed_app_account_sign_in(app, &id, &run, "code", false);
        assert!(refusal(late).contains("not waiting for a code"));
        for (app, line) in [(app, " "), (app, "a\nb"), ("codex", "code")] {
            refusal(supervisor.feed_app_account_sign_in(app, &id, &run, line, true));
        }

        fixture::sign_in(&place, Some("b"));
        let run = start(&supervisor, app, &id, "second");
        let done = settled(&supervisor, app, &id, &run).await;
        assert_eq!(done["ok"], false);
        let why = done["text"].as_str().unwrap();
        assert!(why.contains("signed in to a different account"), "{why}");
        assert!(refusal(launch()).contains("Reconnect the Fixture account"));
        assert!(!place.join(fixture::LOGIN_FILE).exists());
    }

    #[tokio::test]
    async fn a_staged_sign_in_that_saves_nothing_leaves_nothing() {
        let app = fixture::STAGED;
        let (dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let run = start(&supervisor, app, &id, "first");
        let done = settled(&supervisor, app, &id, &run).await;
        assert_eq!(done["ok"], false);
        assert_eq!(done["text"], "Fixture didn't save sign-in credentials.");
        let root = dir.path().join("app-accounts").join(app);
        assert!(!root.join("sign-ins").join(&id).join(&run).exists());
        assert_eq!(
            supervisor.app_accounts(app).unwrap()[0].status,
            "disconnected"
        );
    }

    #[tokio::test]
    async fn a_key_is_asked_for_by_its_form_and_never_shown_again() {
        let app = fixture::KEY;
        let (_dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let sign_in = supervisor.start_app_account_sign_in(app, &id, "r".into(), None, true);
        assert!(refusal(sign_in).contains("Add a key"));
        refusal(supervisor.save_app_account_key(app, &id, "  ", None));

        let saved = supervisor
            .save_app_account_key(app, &id, "made-up-key", Some("made-up-team"))
            .unwrap();
        assert_eq!(saved.status, "ready");
        let shown = serde_json::to_string(&saved).unwrap();
        assert!(!shown.contains("made-up"), "{shown}");
        let launch = supervisor.account_launch(app, Some(&id), None);
        let launch = launch.unwrap().unwrap();
        assert!(!format!("{launch:?}").contains("made-up-key"));
        assert_eq!(launch.secret.unwrap().1.expose_secret(), "made-up-key");

        let (_dir, other) = machine(fixture::STAGED);
        let id = other
            .create_app_account(fixture::STAGED, "Work")
            .unwrap()
            .id;
        let key = other.save_app_account_key(fixture::STAGED, &id, "made-up-key", None);
        assert!(refusal(key).contains("signs in without a key"));
    }

    #[test]
    fn only_a_codex_sign_in_stands_in_the_way_of_another_codex_sign_in() {
        let login = |app: &str| AccountLogin {
            app: app.into(),
            id: "run".into(),
            request_id: "request".into(),
            pastes: false,
            run: SignInRun::chatgpt_plan("https://example.com".into()),
        };
        let browser = CodexSignInMethod::BrowserOauth;
        assert!(login("codex").conflicts_with(browser));
        assert!(!login(fixture::STAGED).conflicts_with(browser));
    }
}
