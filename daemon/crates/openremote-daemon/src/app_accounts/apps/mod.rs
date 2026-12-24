//! What each App needs to run on several accounts. The store, the sign-in
//! runner and the console are the same for all of them.

use std::path::Path;
use std::sync::Arc;

pub(crate) use openremote_core::model::AccountKeyForm as KeyForm;
use openremote_core::model::{AccountSignIn, HarnessAccounts};
use openremote_harness::AccountLaunch;

use super::keys::AccountKey;

mod codex;
#[cfg(test)]
pub(crate) mod fixture;

/// Turns on Apps whose accounts are built but not proven yet: App IDs
/// separated by commas, or `all`.
const PREVIEW_ENV: &str = "OPENREMOTE_ACCOUNT_PREVIEW";

/// Where an account's login is made and kept.
// Codex uses one of each. The other Apps' adapters use the rest.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Custody {
    /// The App signs in to a temporary folder, and the checked login is saved.
    Staged,
    /// The App signs in to the account's own folder, and nothing is moved.
    InPlace,
    /// RMA keeps a key and hands it to the App.
    Key,
}

/// Who an account's login belongs to.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    Known(String),
    /// Signed in, and the App names nobody.
    Unavailable,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(crate) enum Login {
    /// Codex's own methods (`CodexSignInMethod`).
    Codex,
    /// The App's login command, relayed.
    Command {
        args: Vec<String>,
        /// The App opens its page itself, so none is caught.
        opens_own_page: bool,
        /// Its prompt takes a pasted code.
        pastes_code: bool,
    },
    /// RMA's own ChatGPT exchange for Pi.
    PiChatGpt,
    Key(KeyForm),
}

pub(crate) trait AccountApp: Send + Sync {
    /// Also the folder name of the App's accounts.
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn custody(&self) -> Custody;
    fn login(&self) -> Login;
    /// Passed a test with two real accounts. False keeps it off unless previewed.
    fn proven(&self) -> bool;
    /// Why this installed version cannot have accounts, if it cannot. `None`
    /// is a version nobody has asked for yet.
    fn unsupported(&self, version: Option<&str>) -> Option<String>;
    /// Links or copies the person's setup in. Never credentials. Safe to
    /// repeat before each launch.
    fn prepare(&self, home: &Path) -> Result<(), String>;
    /// How the App starts on `home`. A sign-in asks with its own folder and
    /// no key.
    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String>;
    /// Files the login is made of, relative to the home. They are what a
    /// staged sign-in saves, and what disconnecting erases.
    fn credential_files(&self) -> &[&str];
    /// Who is signed in at `home`. An error means nobody is.
    fn identity(&self, home: &Path) -> Result<Identity, String>;
    /// Whether a reconnect can be checked to be the same account.
    fn identity_checked(&self) -> bool {
        true
    }
    /// Whether every added account has its own model list.
    fn reports_models(&self) -> bool {
        false
    }
    /// Whether added accounts report their limits.
    fn reports_usage(&self) -> bool {
        false
    }
}

/// The Apps with an adapter.
const APPS: &[&str] = &["codex"];

/// Only an ID known here ever becomes a folder name.
pub(crate) fn adapter(app_id: &str) -> Option<Arc<dyn AccountApp>> {
    match app_id {
        "codex" => Some(Arc::new(codex::Codex)),
        #[cfg(test)]
        other => fixture::adapter(other),
        #[cfg(not(test))]
        _ => None,
    }
}

/// Every App whose accounts this machine offers.
pub(crate) fn offered() -> impl Iterator<Item = Arc<dyn AccountApp>> {
    APPS.iter()
        .filter_map(|id| adapter(id))
        .filter(|app| is_offered(app.as_ref()))
}

/// Whether this machine offers the App's accounts at all.
pub(crate) fn is_offered(app: &dyn AccountApp) -> bool {
    app.proven() || std::env::var(PREVIEW_ENV).is_ok_and(|previewed| names(&previewed, app.id()))
}

fn names(previewed: &str, app_id: &str) -> bool {
    previewed
        .split(',')
        .map(str::trim)
        .any(|name| name == "all" || name == app_id)
}

/// What the console is told about an App's accounts. `reason` says why this
/// version cannot have them.
pub(crate) fn describe(
    app: &dyn AccountApp,
    supported: bool,
    reason: Option<String>,
) -> HarnessAccounts {
    let (sign_in, key) = match app.login() {
        Login::Codex => (AccountSignIn::Codex, None),
        Login::Command {
            opens_own_page: true,
            ..
        } => (AccountSignIn::OwnPage, None),
        Login::Command {
            pastes_code: true, ..
        } => (AccountSignIn::Paste, None),
        Login::Command { .. } | Login::PiChatGpt => (AccountSignIn::Page, None),
        Login::Key(form) => (AccountSignIn::Key, Some(form)),
    };
    HarnessAccounts {
        supported,
        preview: !app.proven(),
        reason,
        sign_in,
        key,
        identity_checked: app.identity_checked(),
        models: app.reports_models(),
        usage: app.reports_usage(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_previewed_by_name_or_with_all_the_others() {
        assert!(names("grok, pi", "pi"));
        assert!(names("all", "pi"));
        assert!(!names("", "pi"));
        assert!(!names("pilot,grok", "pi"));
    }

    #[test]
    fn only_a_known_app_has_accounts() {
        assert!(adapter("codex").is_some_and(|app| app.proven()));
        for unknown in ["", "..", "codex/../claude", "CODEX", "my-acp-app"] {
            assert!(adapter(unknown).is_none(), "{unknown}");
        }
    }
}
