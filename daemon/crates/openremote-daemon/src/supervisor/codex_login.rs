//! Whether the login Codex saved still works. `codex login status` only says
//! that one is saved, so a login that was revoked goes on looking fine until
//! a chat fails on it. RMA asks the provider instead, and has Codex renew the
//! login only once the provider turned it down.

use std::path::PathBuf;

use openremote_core::SessionStatus;

use super::usage::{Account, LoginSaid, login_said};
use super::{Supervisor, backend_resolution};

impl Supervisor {
    /// Look behind the user whether Codex's own login still works.
    pub(super) fn check_codex_login(&self) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        if self.is_fixture("codex") || self.backend("codex").is_none() {
            return;
        }
        let Some(home) = Account::own_codex().home else {
            return;
        };
        let Some(login) = openremote_codex::login_mark(&home) else {
            return;
        };
        tokio::spawn(async move {
            match login_said("codex", &home).await {
                LoginSaid::Refused => this.renew_codex_login(None, home, false).await,
                // A login can still be taken when it can no longer be renewed,
                // and chats fail on that one, so Codex has to renew it too.
                LoginSaid::Accepted if this.codex_login_is_marked(&login) => {
                    this.renew_codex_login(None, home, true).await;
                }
                LoginSaid::Accepted | LoginSaid::Unclear => {}
            }
        });
    }

    /// The provider turned down the login in `home`: see behind the user
    /// whether Codex can still renew it.
    pub(super) fn codex_login_refused(&self, account: Option<String>, home: PathBuf) {
        if let Some(this) = self.this.upgrade() {
            tokio::spawn(async move { this.renew_codex_login(account, home, false).await });
        }
    }

    /// A chat on Codex's own sign-in found it over. Someone may have signed in
    /// again meanwhile, so the login that is there now is looked at too.
    pub(super) fn own_codex_login_ended(&self) {
        let login = Account::own_codex()
            .home
            .filter(|_| !self.is_fixture("codex"))
            .and_then(|home| openremote_codex::login_mark(&home));
        let Some(login) = login else {
            self.app_signed_out("codex");
            return;
        };
        self.codex_login_over(login);
        self.check_codex_login();
    }

    fn codex_login_over(&self, login: String) {
        self.registry
            .write()
            .expect("registry lock")
            .refuse_login("codex", login);
        self.save_checks();
        self.bump_workspace_rev();
    }

    fn codex_login_is_marked(&self, login: &str) -> bool {
        self.registry
            .read()
            .expect("registry lock")
            .checks()
            .is_refused("codex", login)
    }

    fn codex_login_works(&self, login: &str) {
        let changed = self
            .registry
            .write()
            .expect("registry lock")
            .accept_login("codex", login);
        if changed {
            self.save_checks();
            self.bump_workspace_rev();
        }
    }

    /// `accepted`: the provider takes the login as it is. Without that, a
    /// Codex that does not call the login over has not said that it works.
    async fn renew_codex_login(&self, account: Option<String>, home: PathBuf, accepted: bool) {
        let Some(login) = openremote_codex::login_mark(&home) else {
            return;
        };
        let _one = self.codex_renewal.lock().await;
        let same = || openremote_codex::login_mark(&home).as_ref() == Some(&login);
        // Renewed or signed in again meanwhile, or a chat is at work on it: it
        // renews the login itself, and says so when it cannot.
        if !same() || self.codex_at_work_on(account.as_deref()) {
            return;
        }
        let backend = self.backend("codex");
        let Some(program) = backend.as_ref().and_then(backend_resolution) else {
            return;
        };
        let account_home = account.is_some().then_some(home.as_path());
        let over = openremote_codex::sign_in_is_over(program, account_home).await;
        if matches!(over, Ok(false)) && accepted && account.is_none() {
            // The renewal may have changed the file; the mark is the old one's.
            self.codex_login_works(&login);
        }
        if !matches!(over, Ok(true)) || !same() {
            return;
        }
        match account {
            None => self.codex_login_over(login),
            Some(id) => {
                if let Some(this) = self.this.upgrade() {
                    let _ = this.disconnect_app_account("codex", &id, None).await;
                }
            }
        }
    }

    fn codex_at_work_on(&self, account: Option<&str>) -> bool {
        self.with_store(|store| {
            store.sessions().into_iter().any(|session| {
                session.harness == "codex"
                    && session.app_account_id.as_deref() == account
                    && matches!(
                        session.status,
                        SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
                    )
            })
        })
    }
}
