//! Codex. Its driver configures the launch itself
//! (`openremote_codex::configure_managed_account`), for a chat and for the
//! sign-in alike, so only the home travels.

use std::path::Path;

use openremote_harness::AccountLaunch;

use super::{AccountApp, Custody, Identity, Login};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::read_login_file;

const AUTH_FILE: &str = "auth.json";

pub(super) struct Codex;

impl AccountApp for Codex {
    fn id(&self) -> &str {
        "codex"
    }

    fn name(&self) -> &str {
        "Codex"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::Codex
    }

    fn proven(&self) -> bool {
        true
    }

    /// Codex is asked for its device sign-in instead (`app_checks.rs`).
    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, _home: &Path) -> Result<(), String> {
        Ok(())
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[AUTH_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .and_then(|bytes| openremote_codex::managed_identity_from_auth(&bytes))
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't verify the Codex identity. Try signing in again.".into())
    }

    fn reports_usage(&self) -> bool {
        true
    }
}
