//! An App a plugin adds. Its manifest names the driver's own commands for
//! accounts, and the driver brings the person's setup into the folder itself.

use std::path::Path;
use std::time::Duration;

use openremote_harness::AccountLaunch;
use serde::Deserialize;

use super::{AccountApp, Asked, Custody, Identity, Login, Status, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::plugins::{HarnessSpec, PluginAccounts, PluginSignIn};

/// Asked before every chat start, and a driver may have to start its App.
const STATUS_LIMIT: Duration = Duration::from_secs(20);
/// A little less than the store waits, so that a driver that hangs is ended.
const LOGOUT_LIMIT: Duration = Duration::from_secs(50);

pub(super) struct PluginApp {
    id: String,
    name: String,
    accounts: PluginAccounts,
}

/// The one line a status prints. A field that is missing is no answer.
#[derive(Deserialize)]
struct Said {
    signed_in: bool,
    #[serde(default)]
    identity: Option<String>,
}

impl PluginApp {
    /// `None` when the manifest declares no accounts.
    pub fn new(spec: &HarnessSpec) -> Option<Self> {
        Some(Self {
            id: spec.id.clone(),
            name: spec.name.clone(),
            accounts: spec.traits.accounts.clone()?,
        })
    }

    fn heard(&self, stdout: &str) -> Result<Status, String> {
        let line = stdout.lines().map(str::trim).find(|line| !line.is_empty());
        let said: Said = line
            .and_then(|line| serde_json::from_str(line).ok())
            .ok_or_else(|| format!("{} didn't say whether it is signed in.", self.name))?;
        if !said.signed_in {
            return Ok(Status::SignedOut);
        }
        let who = said.identity.as_deref().map(str::trim);
        match who.filter(|who| !who.is_empty()) {
            Some(who) if self.accounts.identity => {
                Ok(Status::SignedIn(Identity::Known(who.to_owned())))
            }
            None if self.accounts.identity => {
                Err(format!("{} didn't say which account it is.", self.name))
            }
            _ => Ok(Status::SignedIn(Identity::Unavailable)),
        }
    }
}

fn words(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

impl AccountApp for PluginApp {
    fn id(&self) -> &str {
        &self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn custody(&self) -> Custody {
        Custody::InPlace
    }

    fn login(&self) -> Login {
        Login::Command {
            args: self.accounts.login.clone(),
            opens_own_page: false,
            pastes_code: self.accounts.sign_in == PluginSignIn::Paste,
        }
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, _home: &Path) -> Result<(), String> {
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![(self.accounts.home_env.clone(), worded(home)?)],
            remove_env: self.accounts.remove_env.clone(),
            ..Default::default()
        })
    }

    /// Only the plugin knows them. Its `logout` erases the login.
    fn credential_files(&self) -> &[&str] {
        &[]
    }

    fn identity(&self, _home: &Path) -> Result<Identity, String> {
        Ok(Identity::AskApp)
    }

    fn status<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, Status>> {
        Some(Box::pin(async move {
            let launch = self.launch(home, None)?;
            let answer = program
                .run(&launch, &words(&self.accounts.status), STATUS_LIMIT)
                .await?;
            if !answer.ok {
                return Err(format!("{} couldn't check its sign-in.", self.name));
            }
            self.heard(&answer.stdout)
        }))
    }

    fn sign_out<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, ()>> {
        Some(Box::pin(async move {
            let launch = self.launch(home, None)?;
            let answer = program
                .run(&launch, &words(&self.accounts.logout), LOGOUT_LIMIT)
                .await?;
            answer
                .ok
                .then_some(())
                .ok_or_else(|| format!("{} couldn't sign out.", self.name))
        }))
    }

    fn identity_checked(&self) -> bool {
        self.accounts.identity
    }

    fn may_change(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::Stores;
    use crate::app_accounts::apps::of_plugin;
    use crate::plugins::HarnessTraits;

    fn spec(identity: bool) -> HarnessSpec {
        let words = |word: &str| vec![word.to_owned()];
        HarnessSpec {
            id: "toy".into(),
            name: "Toy".into(),
            plugin: "toy@local".into(),
            dir: Default::default(),
            driver: Default::default(),
            args: Vec::new(),
            models: None,
            default_model: None,
            models_captured_at: None,
            settings_live: false,
            traits: HarnessTraits {
                accounts: Some(PluginAccounts {
                    home_env: "TOY_HOME".into(),
                    remove_env: words("TOY_KEY"),
                    login: words("login"),
                    status: words("status"),
                    logout: words("logout"),
                    sign_in: PluginSignIn::Paste,
                    identity,
                }),
                ..HarnessTraits::default()
            },
            enabled: true,
            icon: None,
            problem: None,
        }
    }

    #[test]
    fn a_manifest_decides_how_the_app_starts_and_signs_in() {
        let app = PluginApp::new(&spec(true)).unwrap();
        assert!(app.identity_checked() && app.custody() == Custody::InPlace);
        let Login::Command {
            args, pastes_code, ..
        } = app.login()
        else {
            panic!("a plugin signs in with a command");
        };
        assert!(args == ["login"] && pastes_code);
        let launch = app.launch(Path::new("home"), None).unwrap();
        assert_eq!(launch.env, [("TOY_HOME".to_owned(), "home".to_owned())]);
        assert_eq!(launch.remove_env, ["TOY_KEY"]);
        assert!(launch.secret.is_none() && launch.args.is_empty());

        let mut without = spec(true);
        without.traits.accounts = None;
        assert!(of_plugin(&without).is_none());
    }

    #[test]
    fn a_status_is_believed_only_when_it_is_whole() {
        let app = PluginApp::new(&spec(true)).unwrap();
        let known = |who: &str| Ok(Status::SignedIn(Identity::Known(who.into())));
        let named = "\n {\"signed_in\":true,\"identity\":\" someone \"} \n";
        assert_eq!(app.heard(named), known("someone"));
        for out in [
            r#"{"signed_in":false}"#,
            r#"{"signed_in":false,"identity":null}"#,
        ] {
            assert_eq!(app.heard(out), Ok(Status::SignedOut), "{out}");
        }
        for unclear in [
            "",
            "signed in",
            "{}",
            r#"{"signed_in":"yes"}"#,
            r#"{"signed_in":true}"#,
            r#"{"signed_in":true,"identity":" "}"#,
        ] {
            assert!(app.heard(unclear).is_err(), "{unclear}");
        }

        // It said that it can't tell, and so does RMA.
        let app = PluginApp::new(&spec(false)).unwrap();
        assert!(!app.identity_checked());
        let unnamed = Ok(Status::SignedIn(Identity::Unavailable));
        assert_eq!(app.heard(r#"{"signed_in":true}"#), unnamed);
        assert_eq!(app.heard(named), unnamed);
    }

    #[test]
    fn an_updated_plugin_keeps_its_accounts_and_so_does_a_removed_one() {
        let data = tempfile::tempdir().unwrap();
        let stores = Stores::open(data.path());
        let before = stores.of(of_plugin(&spec(true)).unwrap());
        let id = before.create("Work").unwrap().id;
        let after = stores.of(of_plugin(&spec(false)).unwrap());
        assert!(!after.app().identity_checked(), "the new manifest counts");
        assert_eq!(after.list().unwrap()[0].id, id);

        // Nothing here knows the App any more, and the chat still does.
        assert!(stores.has("toy", &id).unwrap());
        assert!(!stores.has("other", &id).unwrap());
        assert!(!stores.has("../toy", &id).unwrap());
        let saved = data.path().join("app-accounts/toy/registry.json");
        std::fs::write(saved, "damaged").unwrap();
        assert!(stores.has("toy", &id).is_err());
    }
}
