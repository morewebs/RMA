use super::{Supervisor, SupervisorError, backend_resolution, lock_recovering, outlive_the_caller};
use crate::app_accounts::apps::{self, AccountApp, Custody, Identity, Login};
use crate::app_accounts::keys::{self, AccountKey};
use crate::app_accounts::program::Program;
use crate::app_accounts::{AppAccountView, AppAccounts};
use crate::registry::{NO_ACCOUNTS_HERE, is_own_acp};
use crate::signin::{CodexSignInMethod, SignInRun, SignInView};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

/// The longest line a sign-in prompt is given. A pasted address fits.
const MAX_INPUT: usize = 8 * 1024;
/// How long a sign-in that was told to stop may take before its account is
/// signed out anyway.
const SETTLE_LIMIT: Duration = Duration::from_secs(30);

const NO_SUCH_ACCOUNT: &str = "That App account is not on this machine. Choose another one.";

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
            view.takes_key = false;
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

    /// Codex's browser sign-in and Pi's both return to port 1455 on this
    /// machine. One is refused while the other runs. Called with the account
    /// mutations lock held.
    pub(super) fn callback_port_free(&self, app: &str) -> Result<(), SupervisorError> {
        self.no_sign_in_on_port(app, &lock_recovering(&self.app_signins))
    }

    fn no_sign_in_on_port(
        &self,
        app: &str,
        signins: &HashMap<String, AccountLogin>,
    ) -> Result<(), SupervisorError> {
        let (other, name) = if app == "pi" {
            ("codex", "Codex")
        } else {
            ("pi", "Pi Agent")
        };
        let holds = |view: &SignInView| {
            view.running && (other == "pi" || view.method == Some(CodexSignInMethod::BrowserOauth))
        };
        let taken = self.sign_in_view(other).as_ref().is_some_and(holds)
            || signins
                .values()
                .any(|login| login.app == other && holds(&login.run.view()));
        if taken {
            return Err(SupervisorError::Conflict(format!(
                "Finish or stop the {name} sign-in on this machine first."
            )));
        }
        Ok(())
    }

    /// How the App runs on added accounts, if RMA or its plugin knows.
    fn account_app(&self, harness: &str) -> Option<Arc<dyn AccountApp>> {
        self.registry
            .read()
            .expect("registry lock")
            .account_app(harness)
    }

    /// The App's accounts, when the App can have them here.
    fn accounts_of(&self, harness: &str) -> Result<Arc<AppAccounts>, SupervisorError> {
        let app = self
            .account_app(harness)
            .ok_or_else(|| SupervisorError::Conflict(NO_ACCOUNTS_HERE.into()))?;
        self.registry
            .read()
            .expect("registry lock")
            .may_have_accounts(app.as_ref())
            .map_err(SupervisorError::Conflict)?;
        Ok(self.app_accounts.of(app))
    }

    /// The App's accounts, to look at or to take away. Saved ones stay within
    /// reach when their App is gone, or too old to have any.
    fn kept_accounts(&self, harness: &str) -> Result<Arc<AppAccounts>, SupervisorError> {
        self.accounts_of(harness).or_else(|refused| {
            self.account_app(harness)
                .and_then(|app| self.app_accounts.kept(app))
                .ok_or(refused)
        })
    }

    /// ChatGPT plans are Codex accounts, whatever Codex on this machine can do.
    fn codex_accounts(&self) -> Arc<AppAccounts> {
        self.app_accounts
            .of(apps::adapter("codex").expect("Codex has accounts"))
    }

    /// Whether this machine ever had the account a chat names. An error means
    /// the accounts could not be read, which is not a no.
    pub(super) fn knows_account(&self, harness: &str, id: &str) -> Result<bool, SupervisorError> {
        self.app_accounts
            .has(harness, id)
            .map_err(SupervisorError::Conflict)
    }

    /// The App's folder for a chat: its account's own, or none for the App's
    /// existing sign-in. An error is an account this machine does not have.
    pub(crate) fn chat_home(
        &self,
        session: &openremote_core::Session,
    ) -> Result<Option<PathBuf>, SupervisorError> {
        let Some(id) = session.app_account_id.as_deref() else {
            return Ok(None);
        };
        let home = self.app_accounts.home(&session.harness, id);
        home.map(Some)
            .ok_or_else(|| SupervisorError::Conflict(NO_SUCH_ACCOUNT.into()))
    }

    /// What an account a person picks is called. An error means the App has no
    /// such account here, or that it was deleted.
    pub(super) fn account_label(&self, harness: &str, id: &str) -> Result<String, SupervisorError> {
        let rows = self
            .accounts_of(harness)?
            .list()
            .map_err(SupervisorError::Conflict)?;
        rows.into_iter()
            .find(|row| row.id == id)
            .map(|row| row.label)
            .ok_or_else(|| SupervisorError::Conflict(NO_SUCH_ACCOUNT.into()))
    }

    /// The label of an account a chat can start on now, or why it can't.
    pub(super) fn ready_account(&self, harness: &str, id: &str) -> Result<String, SupervisorError> {
        let label = self.account_label(harness, id)?;
        self.accounts_of(harness)?
            .resolve(id)
            .map_err(SupervisorError::Conflict)?;
        Ok(label)
    }

    /// Whether a bot may be given this account. ChatGPT plans stay with the
    /// person at this machine, so another device is told there is none.
    pub(crate) fn may_choose_account(
        &self,
        harness: &str,
        id: &str,
        peer: bool,
    ) -> Result<(), SupervisorError> {
        if peer && self.is_plan_account(id) {
            return Err(SupervisorError::Conflict(NO_SUCH_ACCOUNT.into()));
        }
        self.account_label(harness, id).map(|_| ())
    }

    /// Why a bot or an automation could not run. When its account is what
    /// stopped it, the reason says so without the account's name, because
    /// other devices read these reasons too.
    pub(crate) fn unattended_failure(
        &self,
        harness: &str,
        account: Option<&str>,
        error: SupervisorError,
    ) -> SupervisorError {
        let Some((id, app)) = account.zip(self.account_app(harness)) else {
            return error;
        };
        let accounts = self.app_accounts.of(app);
        let name = accounts.app().name();
        let rows = accounts.list();
        if accounts.resolve(id).is_ok() {
            // The App could not say who is signed in, and that names it too.
            let said = error.to_string();
            let mut rows = rows.iter().flatten();
            let named =
                |row: &AppAccountView| row.id == id && said.contains(&format!("‘{}’", row.label));
            if !rows.any(named) {
                return error;
            }
            return SupervisorError::Conflict(format!(
                "Couldn't check whether the {name} account this runs on is signed in. Try again."
            ));
        }
        SupervisorError::Conflict(match rows {
            Ok(rows) if rows.iter().any(|row| row.id == id) => {
                format!("The {name} account this runs on is signed out. Reconnect it to continue.")
            }
            Ok(_) => format!("The {name} account this runs on was deleted. Choose another one."),
            Err(why) => why,
        })
    }

    /// The App's own program, for commands about one account. An ACP App of
    /// the person's own may have its ID, and knows nothing of these.
    fn account_program(&self, harness: &str) -> Option<Program> {
        self.backend(harness)
            .filter(|backend| !is_own_acp(backend))
            .as_ref()
            .map(Program::of)
    }

    /// Held while an account is signed out, so no sign-in starts under it.
    fn account_gate(&self, id: &str) -> Arc<AsyncMutex<()>> {
        let mut gates = lock_recovering(&self.account_gates);
        gates.entry(id.to_owned()).or_default().clone()
    }

    fn signing_in(&self, id: &str) -> bool {
        lock_recovering(&self.app_signins)
            .get(id)
            .is_some_and(|login| login.run.view().running)
    }

    /// Asks the App, before a chat starts on an added account, whether it is
    /// still signed in there. One that is not is disconnected, and every chat
    /// on it stops.
    pub(super) async fn confirm_account(
        &self,
        harness: &str,
        id: Option<&str>,
    ) -> Result<(), SupervisorError> {
        let Some((id, app)) = id.zip(self.account_app(harness)) else {
            return Ok(());
        };
        let accounts = self.app_accounts.of(app);
        self.not_signing_in(&accounts, id)?;
        let confirmed = self.ask_account(&accounts, id).await;
        if confirmed.is_err() && accounts.resolve(id).is_err() {
            self.stop_account_chats(id).await;
            let gate = self.account_gate(id);
            let _change = gate.lock().await;
            if !self.signing_in(id) {
                let _ = self.sign_out_account(&accounts, id).await;
            }
        }
        confirmed
    }

    /// Refuses while someone signs in to the account's own folder.
    fn not_signing_in(&self, accounts: &AppAccounts, id: &str) -> Result<(), SupervisorError> {
        if accounts.app().custody() == Custody::InPlace && self.signing_in(id) {
            return Err(SupervisorError::Conflict(
                "Finish the sign-in for this account first.".into(),
            ));
        }
        Ok(())
    }

    async fn ask_account(&self, accounts: &AppAccounts, id: &str) -> Result<(), SupervisorError> {
        let program = self.account_program(accounts.app().id());
        accounts
            .confirm(id, program.as_ref())
            .await
            .map_err(SupervisorError::Conflict)
    }

    /// Whether someone may be signing in to the chat's account right now, or
    /// did without RMA hearing who.
    pub(super) fn account_in_doubt(&self, session: &openremote_core::Session) -> bool {
        let id = session.app_account_id.as_deref();
        let Some((id, app)) = id.zip(self.account_app(&session.harness)) else {
            return false;
        };
        app.custody() == Custody::InPlace
            && (self.signing_in(id) || self.app_accounts.of(app).is_unsettled(id))
    }

    /// `confirm_account` for a chat that is up, under its own locks: when the
    /// account is lost, its chats stop once this one has let go.
    pub(super) async fn recheck_account(
        &self,
        session: &openremote_core::Session,
    ) -> Result<(), SupervisorError> {
        let id = session.app_account_id.as_deref();
        let Some((id, app)) = id.zip(self.account_app(&session.harness)) else {
            return Ok(());
        };
        let accounts = self.app_accounts.of(app);
        self.not_signing_in(&accounts, id)?;
        let confirmed = self.ask_account(&accounts, id).await;
        if confirmed.is_err() && accounts.resolve(id).is_err() {
            self.confirm_account_behind(session.harness.clone(), id.to_owned());
        }
        confirmed
    }

    /// The App says that the login a chat runs on is over. An added account is
    /// disconnected, which stops its chats and offers to reconnect it; the
    /// App's own sign-in is shown as signed out.
    pub(super) async fn chat_signed_out(
        &self,
        chat: &openremote_core::SessionId,
    ) -> Result<(), SupervisorError> {
        let session = self.session(chat)?;
        let Some(account) = session.app_account_id else {
            if session.harness == "codex" {
                self.own_codex_login_ended();
            } else {
                self.app_signed_out(&session.harness);
            }
            lock_recovering(&self.entry(chat).await?.process).signed_out = true;
            return Ok(());
        };
        // Not waited for: it stops this chat, whose events are read here.
        if let Some(supervisor) = self.this.upgrade() {
            tokio::spawn(async move {
                let _ = supervisor
                    .disconnect_app_account(&session.harness, &account, None)
                    .await;
            });
        }
        Ok(())
    }

    fn confirm_account_behind(&self, harness: String, id: String) {
        if let Some(supervisor) = self.this.upgrade() {
            tokio::spawn(async move {
                let _ = supervisor.confirm_account(&harness, Some(&id)).await;
            });
        }
    }

    /// Why a chat may not go on with the account it runs on, if it may not.
    pub(super) async fn account_lost(&self, session: &openremote_core::Session) -> Option<String> {
        let id = session.app_account_id.as_deref()?;
        let accounts = self.app_accounts.of(self.account_app(&session.harness)?);
        if accounts.resolve(id).is_ok() {
            return None;
        }
        // The App may be writing a renewed login right now.
        tokio::time::sleep(Duration::from_millis(250)).await;
        accounts.resolve(id).err()
    }

    /// Stops a chat whose App came up on an account that was disconnected or
    /// deleted meanwhile, or on a key that was replaced: `started` is how it
    /// was started. Called once the chat is in the list as running, so either
    /// this or the change itself finds it.
    pub(super) async fn leave_lost_account(
        &self,
        id: &openremote_core::SessionId,
        started: Option<&openremote_harness::AccountLaunch>,
    ) -> Result<(), SupervisorError> {
        let session = self.session(id)?;
        let lost = match self.account_lost(&session).await {
            // Its sign-in began when the App was on its way up.
            None if self.account_in_doubt(&session) => self
                .account_app(&session.harness)
                .map(|app| signed_in_again(app.name())),
            None => self.key_replaced(&session, started),
            lost => lost,
        };
        let Some(why) = lost else {
            return Ok(());
        };
        self.stop_for_account(id, &why).await;
        Err(SupervisorError::Conflict(why))
    }

    /// Why a chat that was started this way must not go on, when its account
    /// has another key by now.
    fn key_replaced(
        &self,
        session: &openremote_core::Session,
        started: Option<&openremote_harness::AccountLaunch>,
    ) -> Option<String> {
        let started = started.filter(|launch| launch.secret.is_some())?;
        let accounts = self.app_accounts.of(self.account_app(&session.harness)?);
        let now = accounts.launch(session.app_account_id.as_deref()?).ok()?;
        (!keys::same(started, &now)).then(|| old_key(accounts.app().name()))
    }

    /// Stops the chat and says why in it.
    async fn stop_for_account(&self, id: &openremote_core::SessionId, why: &str) {
        if self.stop_only(id).await.is_ok() {
            let _ = self.append_note(id, format!("This chat stopped. {why}"));
        }
    }

    /// Has the App sign out an account nobody uses any more, then erases what
    /// is left of its login.
    async fn sign_out_account(&self, accounts: &AppAccounts, id: &str) -> Result<(), String> {
        let program = self.account_program(accounts.app().id());
        accounts.sign_out(id, program.as_ref()).await
    }

    /// Finishes the sign-outs an earlier run could not, and finds out who is
    /// signed in where it was stopped in the middle of a sign-in.
    pub(crate) async fn finish_account_sign_outs(&self) {
        let plugins = self
            .registry
            .read()
            .expect("registry lock")
            .plugin_account_apps();
        let mut stores = self.app_accounts.saved();
        stores.extend(plugins.into_iter().map(|app| self.app_accounts.of(app)));
        for accounts in stores {
            for id in accounts.unsettled() {
                let _ = self.confirm_account(accounts.app().id(), Some(&id)).await;
            }
            for id in accounts.sign_outs_due() {
                let gate = self.account_gate(&id);
                let _change = gate.lock().await;
                if !self.signing_in(&id) {
                    let _ = self.sign_out_account(&accounts, &id).await;
                }
            }
        }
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
        self.kept_accounts(harness)?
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

    /// How Claude Code is started on the account at `home`, to ask it
    /// something outside a chat.
    pub(super) fn claude_account_launch(
        &self,
        home: &std::path::Path,
    ) -> Option<openremote_harness::AccountLaunch> {
        let accounts = self.accounts_of("claude").ok()?;
        accounts.app().sign_in_launch(home).ok()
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
        let accounts = self.codex_accounts();
        let refused = match crate::siwc::models(lease.token.expose_secret()).await {
            Err(crate::siwc::Error::Rejected(401)) if accounts.may_renew_refused(account) => {
                lease.token.clone()
            }
            answer => return Self::plan_rows(answer),
        };
        // The renewal takes the account's lock, which this lease holds.
        drop(lease);
        let lease = accounts
            .lease_after_refusal(account, &refused)
            .await
            .map_err(SupervisorError::Conflict)?
            .ok_or_else(|| SupervisorError::NotFound("No ChatGPT plan account.".into()))?;
        Self::plan_catalog(&lease).await
    }

    /// Whether the App lists the models of each account, not only those of
    /// its existing sign-in.
    pub(super) fn lists_account_models(&self, harness: &str) -> bool {
        self.accounts_of(harness)
            .is_ok_and(|accounts| accounts.app().reports_models())
    }

    /// The models one account can use. The App is asked on that account, and
    /// a plan is asked itself.
    pub(crate) async fn account_models(
        &self,
        harness: &str,
        id: &str,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        if harness == "codex" && self.is_plan_account(id) {
            return self.plan_models(id).await;
        }
        let accounts = self.accounts_of(harness)?;
        let app = accounts.app();
        let name = app.name();
        if !app.reports_models() {
            return Err(SupervisorError::Conflict(format!(
                "{name} lists its models for its own sign-in only."
            )));
        }
        let launch = accounts.launch(id).map_err(SupervisorError::Conflict)?;
        let program = self.account_program(harness);
        let asked = program
            .as_ref()
            .and_then(|program| app.models(&launch, program));
        let models = match asked {
            Some(asked) => asked.await.unwrap_or_default(),
            None => Vec::new(),
        };
        // What went wrong may name the person, so it is not passed on.
        if models.is_empty() {
            return Err(SupervisorError::Conflict(format!(
                "Couldn't read the models of this {name} account. Try again."
            )));
        }
        Ok(models)
    }

    pub(super) async fn plan_catalog(
        lease: &crate::app_accounts::PlanLease,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        Self::plan_rows(crate::siwc::models(lease.token.expose_secret()).await)
    }

    fn plan_rows(
        answer: Result<Vec<crate::siwc::Model>, crate::siwc::Error>,
    ) -> Result<Vec<openremote_harness::ModelDescriptor>, SupervisorError> {
        let models = answer.map_err(|error| SupervisorError::Conflict(error.to_string()))?;
        Ok(models
            .into_iter()
            .enumerate()
            .map(|(index, model)| openremote_harness::ModelDescriptor {
                model: model.slug,
                display_name: Some(model.display_name),
                resolved_model: None,
                reasoning_efforts: model.reasoning_efforts,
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
        let accounts = self.kept_accounts("codex")?;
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

    /// Refuses a name another account of the App has. Checked by every route
    /// that gives one a name; `id` is the account when there is one already.
    pub(crate) fn account_name_free(
        &self,
        harness: &str,
        id: Option<&str>,
        label: Option<&str>,
        peer: bool,
    ) -> Result<(), SupervisorError> {
        let Some(label) = label else {
            return Ok(());
        };
        self.kept_accounts(harness)?
            .name_free(label, id, peer)
            .map_err(SupervisorError::Conflict)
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

    pub(crate) fn rename_app_account(
        &self,
        harness: &str,
        id: &str,
        label: Option<&str>,
    ) -> Result<AppAccountView, SupervisorError> {
        self.accounts_of(harness)?
            .update(id, label, false)
            .map_err(SupervisorError::Conflict)
    }

    /// Disconnects an account: no chat starts on it from here on, the ones
    /// running stop, and its login is signed out and erased.
    pub(crate) async fn disconnect_app_account(
        self: &Arc<Self>,
        harness: &str,
        id: &str,
        label: Option<&str>,
    ) -> Result<AppAccountView, SupervisorError> {
        let accounts = self.kept_accounts(harness)?;
        let (supervisor, id) = (self.clone(), id.to_owned());
        let label = label.map(str::to_owned);
        outlive_the_caller(async move {
            let gate = supervisor.account_gate(&id);
            let _change = gate.lock().await;
            let mut view = {
                // Not while a login is being saved.
                let _mutation = lock_recovering(&supervisor.account_mutations);
                if supervisor.signing_in(&id) {
                    return Err(SupervisorError::Conflict(
                        "stop the active sign-in before disconnecting this account".into(),
                    ));
                }
                accounts
                    .update(&id, label.as_deref(), true)
                    .map_err(SupervisorError::Conflict)?
            };
            supervisor.stop_account_chats(&id).await;
            if supervisor.sign_out_account(&accounts, &id).await.is_err() {
                view.warning =
                    Some("Disconnected, but its saved sign-in could not be cleared completely.");
            }
            Ok(view)
        })
        .await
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
        self: &Arc<Self>,
        harness: &str,
        id: &str,
    ) -> Result<AppAccountView, SupervisorError> {
        let accounts = self.kept_accounts(harness)?;
        let (supervisor, id) = (self.clone(), id.to_owned());
        outlive_the_caller(async move { supervisor.delete_whole(&accounts, &id).await }).await
    }

    async fn delete_whole(
        &self,
        accounts: &AppAccounts,
        id: &str,
    ) -> Result<AppAccountView, SupervisorError> {
        let gate = self.account_gate(id);
        let _change = gate.lock().await;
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
        // A login command still at work could sign in again behind this.
        let settled = tokio::time::Instant::now() + SETTLE_LIMIT;
        while self.signing_in(id) && tokio::time::Instant::now() < settled {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let signed_out = self.sign_out_account(accounts, id).await;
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
            Ok(None) if signed_out.is_ok() => {}
            _ => {
                view.warning = Some(
                    "Deleted, but its saved sign-in could not be erased yet. RMA tries again the next time it starts.",
                );
            }
        }
        Ok(view)
    }

    /// The chats that are up on the account.
    fn chats_on(&self, id: &str) -> Vec<openremote_core::Session> {
        let mut chats = self.sessions();
        chats.retain(|session| {
            session.status.is_alive()
                && [&session.app_account_id, &session.endpoint_id]
                    .into_iter()
                    .any(|source| source.as_deref() == Some(id))
        });
        chats
    }

    /// Stops the chats on an account that has another login by now, or is
    /// about to.
    async fn stop_chats_on(&self, id: &str, why: &str) {
        for session in self.chats_on(id) {
            self.stop_for_account(&session.id, why).await;
        }
    }

    async fn stop_account_chats(&self, id: &str) {
        self.end_early_start().await;
        let why = |session: &openremote_core::Session| {
            session.app_account_id.as_deref().filter(|own| *own == id)?;
            let accounts = self.app_accounts.of(self.account_app(&session.harness)?);
            accounts.resolve(id).err()
        };
        for session in self.chats_on(id) {
            match why(&session) {
                Some(why) => self.stop_for_account(&session.id, &why).await,
                None => {
                    let _ = self.stop_only(&session.id).await;
                }
            }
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
        // A sign-out still under way would take the new login with it.
        let gate = self.account_gate(id);
        let _change = gate.try_lock().map_err(|_| {
            SupervisorError::Conflict(
                "This account is still being signed out. Try again in a moment.".into(),
            )
        })?;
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
                if matches!(login, Login::PiChatGpt) {
                    self.no_sign_in_on_port("pi", &signins)?;
                }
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
        if method == CodexSignInMethod::BrowserOauth {
            self.no_sign_in_on_port("codex", &signins)?;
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
            run.finish_managed(accounts.finish_sign_in(&id, &stage, result, None));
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
            move |outcome, answer| {
                let _mutation = lock_recovering(&supervisor.account_mutations);
                accounts.finish_sign_in(&id, &place, outcome, answer)
            }
        };
        let returns_here = accounts.app().returns_here();
        let pastes = match &login {
            Login::Command { pastes_code, .. } => *pastes_code || returns_here,
            Login::PiChatGpt | Login::Muse => true,
            Login::Codex | Login::Key(_) => false,
        };
        let run = match login {
            Login::PiChatGpt => {
                crate::signin::spawn_pi_account_login(place.clone(), move |result| {
                    finish(result, None)
                })
            }
            Login::Muse => match self.account_program(&app) {
                Some(Program::Cli(resolution)) => {
                    accounts.app().sign_in_launch(&place).map(|launch| {
                        crate::signin::spawn_muse_login(resolution, Some(launch), move |result| {
                            std::future::ready(finish(result, None))
                        })
                    })
                }
                _ => Err(format!("{name} is unavailable on this machine.")),
            },
            Login::Command {
                args,
                opens_own_page,
                pastes_code,
            } => self
                .account_program(&app)
                .ok_or_else(|| format!("{name} is unavailable on this machine."))
                .and_then(|program| {
                    let launch = accounts.app().sign_in_launch(&place)?;
                    let command = program.command(&launch, &args)?;
                    crate::signin::spawn_account_login(
                        &name,
                        command,
                        opens_own_page,
                        pastes_code,
                        returns_here,
                    )
                    .map(|started| (program, started))
                })
                .map(|(program, (run, child))| {
                    let watched = run.clone();
                    let (supervisor, accounts) = (self.clone(), accounts.clone());
                    let (id, place) = (id.to_owned(), place.clone());
                    tokio::spawn(async move {
                        let in_place = accounts.app().custody() == Custody::InPlace;
                        // The login they run on is about to change under them.
                        let stopping = async {
                            if in_place {
                                let why = signed_in_again(&name);
                                supervisor.stop_chats_on(&id, &why).await;
                            }
                        };
                        let login = login_outcome(&name, &watched, child);
                        let (outcome, ()) = tokio::join!(login, stopping);
                        // Given up before there ever was a login: whatever is
                        // there now goes, so nobody has to say whose it is.
                        let answer =
                            if in_place && (outcome.is_ok() || accounts.resolve(&id).is_ok()) {
                                accounts.ask(&place, Some(&program)).await
                            } else {
                                None
                            };
                        let result = finish(outcome, answer);
                        // A login in place can leave the account without one
                        // it may use. A chat must not go on with that.
                        if in_place && accounts.resolve(&id).is_err() {
                            supervisor.stop_account_chats(&id).await;
                            let _ = supervisor.sign_out_account(&accounts, &id).await;
                        }
                        watched.finish_account(&name, result);
                    });
                    run
                }),
            Login::Codex | Login::Key(_) => Err("This App signs in another way.".into()),
        };
        let run = run.map_err(|message| {
            let _ = accounts.finish_sign_in(id, &place, Err(message.clone()), None);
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

    /// Hands one line, such as a pasted code or the address a sign-in page
    /// ended on, to the App's login. An error says what to paste instead.
    pub(crate) async fn feed_app_account_sign_in(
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
        let run = {
            let signins = lock_recovering(&self.app_signins);
            let login = visible_login(&signins, harness, id, run_id, allow_browser)?;
            login.pastes.then(|| login.run.clone())
        };
        let Some(run) = run else {
            return Err(SupervisorError::Conflict(
                "This sign-in is not waiting for a code.".into(),
            ));
        };
        run.give(line, allow_browser)
            .await
            .map_err(SupervisorError::Conflict)
    }

    /// Saves the key an account runs on. When it takes the place of another
    /// one, the chats on that one stop, also in the middle of a reply: an App
    /// is given its key when it starts, and would go on with the old one for
    /// as long as it runs. Each goes on with the new key when it is continued.
    pub(crate) async fn save_app_account_key(
        self: &Arc<Self>,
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
        // A key is shown to nobody for an account that is not here.
        self.account_label(harness, id)?;
        let (supervisor, id) = (self.clone(), id.to_owned());
        outlive_the_caller(async move {
            let gate = supervisor.account_gate(&id);
            let _change = gate.lock().await;
            let owner = match accounts.app().key_owner(&key) {
                Some(asked) => asked.await.map_err(SupervisorError::Conflict)?,
                None => Identity::Unavailable,
            };
            let (view, replaced) = {
                let _mutation = lock_recovering(&supervisor.account_mutations);
                accounts
                    .save_key(&id, &key, owner)
                    .map_err(SupervisorError::Conflict)?
            };
            if replaced {
                let why = old_key(accounts.app().name());
                supervisor.stop_chats_on(&id, &why).await;
            }
            Ok(view)
        })
        .await
    }
}

fn signed_in_again(app: &str) -> String {
    format!(
        "Someone is signing in to its {app} account again. Continue the chat when that is done."
    )
}

fn old_key(app: &str) -> String {
    format!("The key of its {app} account was replaced. Continue the chat to use the new one.")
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
    use crate::supervisor::NewChat;
    use openremote_core::store::Store;
    use openremote_core::{EventPayload, SessionStatus};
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
    async fn an_app_without_accounts_is_refused_everywhere() {
        let (_dir, supervisor) = machine("no-accounts");
        for app in ["no-accounts", fixture::STAGED, "../codex"] {
            let answers = [
                refusal(supervisor.app_accounts(app)),
                refusal(supervisor.create_app_account(app, "Work")),
                refusal(supervisor.save_app_account_key(app, "x", "key", None).await),
                refusal(supervisor.account_launch(app, Some("x"), None)),
            ];
            for answer in answers {
                assert!(answer.contains(NO_ACCOUNTS_HERE), "{answer}");
            }
        }
    }

    #[tokio::test]
    async fn pi_and_codex_do_not_share_their_callback_port() {
        let (_dir, supervisor) = machine("pi");
        let login = |app: &str, method, running| {
            let run = SignInRun::chatgpt_plan(String::new());
            {
                let mut state = run.state.lock().unwrap();
                state.method = method;
                state.running = running;
            }
            AccountLogin {
                app: app.into(),
                id: "run".into(),
                request_id: "request".into(),
                pastes: false,
                run,
            }
        };
        let browser = Some(CodexSignInMethod::BrowserOauth);
        let device = Some(CodexSignInMethod::DeviceCode);
        for (app, held, free) in [
            ("pi", login("codex", browser, true), false),
            ("pi", login("codex", device, true), true),
            ("pi", login("codex", browser, false), true),
            ("codex", login("pi", None, true), false),
            ("codex", login("pi", None, false), true),
            ("codex", login("grok", None, true), true),
        ] {
            let mut signins = lock_recovering(&supervisor.app_signins);
            signins.clear();
            signins.insert("one".into(), held);
            drop(signins);
            assert_eq!(supervisor.callback_port_free(app).is_ok(), free, "{app}");
        }
        lock_recovering(&supervisor.app_signins).clear();
        let run = login("codex", browser, true).run;
        lock_recovering(&supervisor.signins).insert("codex".into(), run);
        assert!(refusal(supervisor.callback_port_free("pi")).contains("Codex sign-in"));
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
        assert!(refusal(late.await).contains("not waiting for a code"));
        for (app, line) in [(app, " "), (app, "a\nb"), ("codex", "code")] {
            let fed = supervisor.feed_app_account_sign_in(app, &id, &run, line, true);
            refusal(fed.await);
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
        refusal(supervisor.save_app_account_key(app, &id, "  ", None).await);
        let refused = supervisor.save_app_account_key(app, &id, "refused-key", None);
        assert!(refusal(refused.await).contains("didn't take this key"));
        let nowhere = supervisor.save_app_account_key(app, "x", "refused-key", None);
        assert!(refusal(nowhere.await).contains("not on this machine"));

        let saved = supervisor
            .save_app_account_key(app, &id, "made-up-key", Some("made-up-team"))
            .await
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
        assert!(refusal(key.await).contains("signs in without a key"));
    }

    /// A chat on the account, recorded as running with no App behind it.
    fn chat_on(supervisor: &Arc<Supervisor>, app: &str, id: &str) -> NewChat {
        let account = Some(id.to_owned());
        supervisor
            .record_chat_in(
                app, None, None, None, None, false, None, None, account, None, None, None,
            )
            .unwrap()
    }

    fn notes(supervisor: &Supervisor, chat: &openremote_core::SessionId) -> Vec<String> {
        let events = supervisor.with_store(|store| store.events_after(chat, None));
        let events = events.unwrap().into_iter();
        events
            .filter_map(|event| match event.payload {
                EventPayload::NoteAdded { text } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn disconnecting_an_account_stops_its_chats_and_says_why() {
        let app = fixture::KEY;
        let (_dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        supervisor
            .save_app_account_key(app, &id, "made-up-key", None)
            .await
            .unwrap();
        let chat = chat_on(&supervisor, app, &id);
        let gone = supervisor
            .disconnect_app_account(app, &id, None)
            .await
            .unwrap();
        assert_eq!((gone.status, gone.warning), ("disconnected", None));
        let session = supervisor.session(&chat.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);
        let said = notes(&supervisor, &chat.id);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("Reconnect the Fixture account"),
            "{said:?}"
        );
        let chat = chat.id;
        let resumed = supervisor.resume(&chat).await;
        assert!(resumed.is_err());
    }

    /// A key must not be stuck here because its App was uninstalled, or is
    /// too old by now.
    #[tokio::test]
    async fn accounts_of_an_app_that_is_gone_can_still_be_taken_away() {
        let app = fixture::KEY;
        for version in [None, Some("1.0.0")] {
            let (_dir, supervisor) = machine(app);
            let [work, home] =
                ["Work", "Home"].map(|name| supervisor.create_app_account(app, name).unwrap().id);
            for id in [&work, &home] {
                let saved = supervisor.save_app_account_key(app, id, "made-up-key", None);
                saved.await.unwrap();
            }
            match version {
                None => supervisor.evict_app(app),
                old => {
                    let old = HarnessRegistry::found(app, old).offered_for_test();
                    *supervisor.registry.write().unwrap() = old;
                }
            }
            assert_eq!(supervisor.app_accounts(app).unwrap().len(), 2);
            refusal(supervisor.create_app_account(app, "Other"));
            refusal(supervisor.account_launch(app, Some(&work), None));

            let gone = supervisor.disconnect_app_account(app, &work, None).await;
            let gone = gone.unwrap();
            assert_eq!((gone.status, gone.warning), ("disconnected", None));
            let gone = supervisor.delete_app_account(app, &home).await.unwrap();
            assert_eq!((gone.status, gone.warning), ("deleted", None));
            let left = supervisor.app_accounts(app).unwrap();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].status, "disconnected");
        }
        let (_dir, supervisor) = machine(app);
        supervisor.evict_app(app);
        assert_eq!(refusal(supervisor.app_accounts(app)), NO_ACCOUNTS_HERE);
    }

    #[tokio::test]
    async fn chats_do_not_go_on_with_a_key_that_was_replaced() {
        let app = fixture::KEY;
        let (_dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let save = async |text: &str| supervisor.save_app_account_key(app, &id, text, None).await;
        save("of-a-one").await.unwrap();
        let chat = chat_on(&supervisor, app, &id);
        let other = supervisor.create_app_account(app, "Home").unwrap().id;
        supervisor
            .save_app_account_key(app, &other, "of-a-one", None)
            .await
            .unwrap();
        let elsewhere = chat_on(&supervisor, app, &other);
        let status = |chat| supervisor.session(chat).unwrap().status;

        // The same key again, and one that is refused, change nothing.
        save("of-a-one").await.unwrap();
        assert!(refusal(save("of-b-one").await).contains("a different Fixture account"));
        assert!(status(&chat.id).is_alive());

        save("of-a-two").await.unwrap();
        assert_eq!(status(&chat.id), SessionStatus::Stopped);
        let said = notes(&supervisor, &chat.id);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("was replaced"), "{said:?}");
        assert!(!said[0].contains("of-a"), "{said:?}");
        assert!(status(&elsewhere.id).is_alive());
    }

    /// The key was replaced after the App was given the old one, and before
    /// its chat was running.
    #[tokio::test]
    async fn a_chat_that_comes_up_on_an_old_key_stops() {
        let app = fixture::KEY;
        let (_dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let save = async |text: &str| supervisor.save_app_account_key(app, &id, text, None).await;
        save("one").await.unwrap();
        let launch = || supervisor.account_launch(app, Some(&id), None).unwrap();
        let old = launch();
        save("two").await.unwrap();
        let chat = chat_on(&supervisor, app, &id);
        let come_up = async |started: Option<openremote_harness::AccountLaunch>| {
            supervisor
                .leave_lost_account(&chat.id, started.as_ref())
                .await
        };
        come_up(launch()).await.unwrap();
        assert!(supervisor.session(&chat.id).unwrap().status.is_alive());
        assert!(refusal(come_up(old).await).contains("was replaced"));
        let session = supervisor.session(&chat.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);
    }

    /// An App that came up after its account went: the chat was not running
    /// yet when the others were stopped.
    #[tokio::test]
    async fn a_chat_that_comes_up_on_a_lost_account_stops() {
        let app = fixture::KEY;
        let (_dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        supervisor
            .save_app_account_key(app, &id, "made-up-key", None)
            .await
            .unwrap();
        let chat = chat_on(&supervisor, app, &id);
        supervisor.leave_lost_account(&chat.id, None).await.unwrap();
        assert!(supervisor.session(&chat.id).unwrap().status.is_alive());
        let accounts = supervisor.accounts_of(app).unwrap();
        accounts.delete(&id).unwrap();
        let lost = refusal(supervisor.leave_lost_account(&chat.id, None).await);
        assert!(lost.contains("was deleted"), "{lost}");
        let session = supervisor.session(&chat.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);
        assert!(notes(&supervisor, &chat.id)[0].contains("was deleted"));
    }

    #[tokio::test]
    async fn an_app_that_must_be_asked_signs_in_and_out_with_its_own_command() {
        let app = fixture::ASKED;
        let (dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let place = home(dir.path(), app, &id);
        std::fs::create_dir_all(&place).unwrap();
        fixture::sign_in(&place, Some("a"));
        let run = start(&supervisor, app, &id, "first");
        let done = settled(&supervisor, app, &id, &run).await;
        assert_eq!(done["ok"], true, "{done}");
        supervisor.confirm_account(app, Some(&id)).await.unwrap();

        // Signed out behind RMA's back: found before a chat starts on it.
        std::fs::remove_file(place.join(fixture::LOGIN_FILE)).unwrap();
        let chat = chat_on(&supervisor, app, &id);
        let lost = refusal(supervisor.confirm_account(app, Some(&id)).await);
        assert!(lost.contains("Reconnect the Fixture account"), "{lost}");
        let session = supervisor.session(&chat.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);

        fixture::sign_in(&place, Some("a"));
        let run = start(&supervisor, app, &id, "second");
        assert_eq!(settled(&supervisor, app, &id, &run).await["ok"], true);
        let gone = supervisor.delete_app_account(app, &id).await.unwrap();
        assert_eq!(gone.warning, None);
        assert!(place.join(fixture::SIGNED_OUT_FILE).exists());
        assert!(!place.join(fixture::LOGIN_FILE).exists());
    }

    #[tokio::test]
    async fn a_sign_out_that_was_cut_short_is_finished_at_the_next_start() {
        let app = fixture::ASKED;
        let (dir, supervisor) = machine(app);
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let accounts = supervisor.accounts_of(app).unwrap();
        accounts
            .begin_sign_in(&id, &Uuid::new_v4().to_string())
            .unwrap();
        let place = home(dir.path(), app, &id);
        fixture::sign_in(&place, Some("a"));
        supervisor.finish_account_sign_outs().await;
        assert!(place.join(fixture::SIGNED_OUT_FILE).exists());
        assert!(!place.join(fixture::LOGIN_FILE).exists());
        assert!(accounts.sign_outs_due().is_empty());
    }

    /// Other devices read why an unattended run failed.
    #[tokio::test]
    async fn an_account_that_could_not_be_checked_is_not_named() {
        let app = fixture::ASKED;
        let (dir, supervisor) = machine(app);
        let (id, _) = signed_in(dir.path(), &supervisor, app).await;
        let failure = |why: String| {
            supervisor.unattended_failure(app, Some(&id), SupervisorError::Conflict(why))
        };
        let accounts = supervisor.accounts_of(app).unwrap();
        let unsure = accounts.confirm(&id, None).await.unwrap_err();
        assert!(unsure.contains("Work"), "{unsure}");
        let said = failure(unsure).to_string();
        assert!(said.contains("Couldn't check") && said.contains("Fixture"));
        assert!(!said.contains("Work"), "{said}");
        let other = failure("Work is out of disk space.".into()).to_string();
        assert!(other.contains("Work is out of disk space."), "{other}");
    }

    /// Signs a new account in, and answers its ID and its folder.
    async fn signed_in(dir: &Path, supervisor: &Arc<Supervisor>, app: &str) -> (String, PathBuf) {
        let id = supervisor.create_app_account(app, "Work").unwrap().id;
        let place = home(dir, app, &id);
        std::fs::create_dir_all(&place).unwrap();
        fixture::sign_in(&place, Some("a"));
        let run = start(supervisor, app, &id, "first");
        assert_eq!(settled(supervisor, app, &id, &run).await["ok"], true);
        (id, place)
    }

    #[tokio::test]
    async fn no_chat_goes_on_while_its_account_is_signed_in_again() {
        let app = fixture::ASKED;
        let (dir, supervisor) = machine(app);
        let (id, place) = signed_in(dir.path(), &supervisor, app).await;
        let chat = chat_on(&supervisor, app, &id);
        supervisor.leave_lost_account(&chat.id, None).await.unwrap();
        let run = start(&supervisor, app, &id, "second");
        assert_eq!(settled(&supervisor, app, &id, &run).await["ok"], true);
        let session = supervisor.session(&chat.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);
        let said = notes(&supervisor, &chat.id);
        assert!(said[0].contains("signing in to its"), "{said:?}");
        assert!(!supervisor.account_in_doubt(&session));

        // One that comes up just then stops too, and one that is up takes no
        // turn before the App has said who is signed in.
        let accounts = supervisor.accounts_of(app).unwrap();
        let begin = || accounts.begin_sign_in(&id, &Uuid::new_v4().to_string());
        begin().unwrap();
        let late = chat_on(&supervisor, app, &id);
        refusal(supervisor.leave_lost_account(&late.id, None).await);
        let session = supervisor.session(&late.id).unwrap();
        assert_eq!(session.status, SessionStatus::Stopped);
        assert!(supervisor.account_in_doubt(&session));
        supervisor.recheck_account(&session).await.unwrap();
        assert!(!supervisor.account_in_doubt(&session));

        begin().unwrap();
        fixture::sign_in(&place, Some("b"));
        let lost = refusal(supervisor.recheck_account(&session).await);
        assert!(lost.contains("Reconnect the Fixture account"), "{lost}");
        assert!(supervisor.account_launch(app, Some(&id), None).is_err());
    }

    #[tokio::test]
    async fn a_reconnect_that_was_cut_short_is_settled_at_the_next_start() {
        for app in [fixture::ASKED, fixture::IN_PLACE] {
            let (dir, supervisor) = machine(app);
            let (id, place) = signed_in(dir.path(), &supervisor, app).await;
            let accounts = supervisor.accounts_of(app).unwrap();
            for (who, status) in [("a", "ready"), ("b", "disconnected")] {
                accounts
                    .begin_sign_in(&id, &Uuid::new_v4().to_string())
                    .unwrap();
                fixture::sign_in(&place, Some(who));
                supervisor.finish_account_sign_outs().await;
                assert_eq!(accounts.list().unwrap()[0].status, status, "{app}");
                assert!(accounts.unsettled().is_empty());
            }
            assert!(!place.join(fixture::LOGIN_FILE).exists(), "{app}");
        }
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
