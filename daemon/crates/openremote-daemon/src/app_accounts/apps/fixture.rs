//! Made-up Apps, one for each way an account can be kept.

use std::path::Path;
use std::sync::Arc;

use openremote_harness::AccountLaunch;

use openremote_core::model::AccountKeyExtra;

use super::{AccountApp, Custody, Identity, KeyForm, Login};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::read_login_file;

pub(crate) const STAGED: &str = "fixture-staged";
pub(crate) const IN_PLACE: &str = "fixture-in-place";
pub(crate) const KEY: &str = "fixture-key";
pub(crate) const UNPROVEN: &str = "fixture-unproven";

/// The login: `{"who": "..."}`, or `{"who": null}` when it names nobody.
pub(crate) const LOGIN_FILE: &str = "login.json";
/// A second file of the same login, that it does not always have.
pub(crate) const EXTRA_FILE: &str = "nested/refresh.json";

struct Fixture {
    id: &'static str,
    custody: Custody,
}

pub(super) fn adapter(id: &str) -> Option<Arc<dyn AccountApp>> {
    let (id, custody) = match id {
        STAGED => (STAGED, Custody::Staged),
        IN_PLACE => (IN_PLACE, Custody::InPlace),
        KEY => (KEY, Custody::Key),
        UNPROVEN => (UNPROVEN, Custody::Staged),
        _ => return None,
    };
    Some(Arc::new(Fixture { id, custody }))
}

/// What the fixture's provider would write.
pub(crate) fn sign_in(home: &Path, who: Option<&str>) {
    let login = serde_json::json!({ "who": who });
    std::fs::write(home.join(LOGIN_FILE), login.to_string()).unwrap();
}

impl AccountApp for Fixture {
    fn id(&self) -> &str {
        self.id
    }

    fn name(&self) -> &str {
        "Fixture"
    }

    fn custody(&self) -> Custody {
        self.custody
    }

    fn login(&self) -> Login {
        match self.custody {
            Custody::Key => Login::Key(KeyForm {
                label: "Fixture key".into(),
                help_url: None,
                extra: Some(AccountKeyExtra {
                    label: "Team".into(),
                    required: false,
                }),
            }),
            // Any program answers this and leaves.
            _ => Login::Command {
                args: vec!["--version".into()],
                opens_own_page: false,
                pastes_code: true,
            },
        }
    }

    fn proven(&self) -> bool {
        self.id != UNPROVEN
    }

    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        (version == Some("1.0.0")).then(|| "Update Fixture to 2 or later.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        std::fs::write(home.join("prepared"), "").map_err(|error| error.to_string())
    }

    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let mut env = vec![("FIXTURE_HOME".into(), home.to_string_lossy().into_owned())];
        env.extend(
            key.as_ref()
                .and_then(|key| key.extra.clone())
                .map(|team| ("FIXTURE_TEAM".into(), team)),
        );
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env,
            secret: key.map(|key| ("FIXTURE_KEY".into(), key.key)),
            remove_env: vec!["FIXTURE_KEY".into()],
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        match self.custody {
            Custody::Key => &[],
            _ => &[LOGIN_FILE, EXTRA_FILE],
        }
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        if self.custody == Custody::Key {
            return Ok(Identity::Unavailable);
        }
        let login = read_login_file(home, LOGIN_FILE)
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .ok_or("Nobody is signed in to Fixture.")?;
        Ok(login["who"]
            .as_str()
            .map_or(Identity::Unavailable, |who| Identity::Known(who.into())))
    }

    fn identity_checked(&self) -> bool {
        self.custody != Custody::Key
    }
}
