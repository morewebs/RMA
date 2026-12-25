//! Made-up Apps, one for each way an account can be kept.

use std::path::Path;
use std::sync::Arc;

use openremote_harness::AccountLaunch;

use openremote_core::model::AccountKeyExtra;

use super::{AccountApp, Asked, Custody, Identity, KeyForm, Login, Status};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::read_login_file;

pub(crate) const STAGED: &str = "fixture-staged";
pub(crate) const IN_PLACE: &str = "fixture-in-place";
pub(crate) const KEY: &str = "fixture-key";
/// In place, and only its own command says who is signed in.
pub(crate) const ASKED: &str = "fixture-asked";

/// The login: `{"who": "..."}`, or `{"who": null}` when it names nobody.
pub(crate) const LOGIN_FILE: &str = "login.json";
/// While it is there, `ASKED` says once that nobody is signed in.
pub(crate) const BLINK_FILE: &str = "blink";
/// Left by `ASKED` when its command signed it out, with the login still there.
pub(crate) const SIGNED_OUT_FILE: &str = "signed-out";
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
        ASKED => (ASKED, Custody::InPlace),
        _ => return None,
    };
    Some(Arc::new(Fixture { id, custody }))
}

/// What the fixture's provider would write.
pub(crate) fn sign_in(home: &Path, who: Option<&str>) {
    let login = serde_json::json!({ "who": who });
    std::fs::write(home.join(LOGIN_FILE), login.to_string()).unwrap();
}

fn who(home: &Path) -> Option<Identity> {
    let bytes = read_login_file(home, LOGIN_FILE)?;
    let login: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let known = login["who"].as_str().map(|who| Identity::Known(who.into()));
    Some(known.unwrap_or(Identity::Unavailable))
}

impl Fixture {
    /// Any program says its version and leaves.
    async fn answers(&self, home: &Path, program: &Program) -> Result<(), String> {
        let launch = self.launch(home, None)?;
        let limit = std::time::Duration::from_secs(20);
        let answer = program.run(&launch, &["--version"], limit).await?;
        answer.ok.then_some(()).ok_or_else(|| "No answer.".into())
    }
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

    fn caution(&self) -> Option<&str> {
        (self.id == ASKED).then_some("This may sign you out elsewhere.")
    }

    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        (version == Some("1.0.0")).then(|| "Update Fixture to 2 or later.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        std::fs::write(home.join("prepared"), "").map_err(|error| error.to_string())
    }

    fn brought(&self) -> &[&str] {
        &["prepared"]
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
        if self.id == ASKED {
            return Ok(Identity::AskApp);
        }
        who(home).ok_or_else(|| "Nobody is signed in to Fixture.".into())
    }

    /// A key that starts with `of-<who>-` names its owner, and nobody takes
    /// one that starts with `refused-`.
    fn key_owner<'a>(&'a self, key: &'a AccountKey) -> Option<Asked<'a, Identity>> {
        let key = key.key.expose_secret();
        let answer = if key.starts_with("refused-") {
            Err("Fixture didn't take this key.".into())
        } else {
            let (who, _) = key.strip_prefix("of-")?.split_once('-')?;
            Ok(Identity::Known(who.into()))
        };
        Some(Box::pin(async move { answer }))
    }

    fn status<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, Status>> {
        (self.id == ASKED).then(|| {
            Box::pin(async move {
                self.answers(home, program).await?;
                if std::fs::remove_file(home.join(BLINK_FILE)).is_ok() {
                    return Ok(Status::SignedOut);
                }
                Ok(who(home).map_or(Status::SignedOut, Status::SignedIn))
            }) as Asked<'a, Status>
        })
    }

    fn sign_out<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, ()>> {
        (self.id == ASKED).then(|| {
            Box::pin(async move {
                self.answers(home, program).await?;
                if home.join(LOGIN_FILE).exists() {
                    std::fs::write(home.join(SIGNED_OUT_FILE), "").unwrap();
                }
                Ok(())
            }) as Asked<'a, ()>
        })
    }

    fn identity_checked(&self) -> bool {
        self.custody != Custody::Key
    }
}
