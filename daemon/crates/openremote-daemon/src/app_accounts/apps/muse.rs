//! Muse Code. Its settings and its login are in the folder `muse` of the
//! user's configuration folder, which `XDG_CONFIG_HOME` moves. Its chats stay
//! in the shared data folder, so a chat can go on with another account.

use std::path::Path;

use openremote_core::fsx::create_private_dir;
use openremote_harness::{AccountLaunch, ModelDescriptor};
use serde_json::{Map, Value};

use super::{AccountApp, Asked, Custody, Identity, Login, cli, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::{merge, read_login_file, setup};

const AUTH_FILE: &str = "muse/auth.json";

/// Variables that sign Muse in another way.
const REMOVED: &[&str] = &["META_API_KEY", "MUSE_AUTH_PATH"];

/// Settings that say how Muse signs in, or which service it talks to.
const LEFT_OUT: &[&str] = &[
    "auth",
    "base_url",
    "bearer_command",
    "bearer_refresh_secs",
    "endpoint_transport",
    "model_catalog",
    "provider",
    "providers",
];

pub(super) struct Muse;

fn clean(settings: &mut Map<String, Value>) {
    settings.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. The login stays.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let share = |name: &str| setup::share_dir(&own.join(name), home, name);
    let settings = || {
        let (own, home) = (own.join("muse"), home.join("muse"));
        let name = "settings.json";
        if !own.join(name).exists() && !home.join(name).exists() {
            return Ok(());
        }
        create_private_dir(&home)
            .map_err(|_| format!("Couldn't bring your {name} into the account."))?;
        merge::bring_json(&own, &home, name, clean)
    };
    [
        share("muse/skills"),
        share("muse/agents"),
        share("muse/rules"),
        setup::copy_file(&own.join("muse/AGENTS.md"), home, "muse/AGENTS.md"),
        settings(),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect()
}

/// Whose login the file holds. A login with a key names nobody.
fn owner(login: &[u8]) -> Option<Identity> {
    let login: Value = serde_json::from_slice(login).ok()?;
    let meta = &login["providers"]["meta"];
    let word = |name: &str| {
        let word = meta[name].as_str()?.trim();
        (!word.is_empty()).then(|| word.to_owned())
    };
    if word("api_key").is_some() {
        return Some(Identity::Unavailable);
    }
    word("access_token").or_else(|| word("refresh_token"))?;
    Some(match word("user_email") {
        Some(email) => Identity::Known(email.to_lowercase()),
        None => Identity::Unavailable,
    })
}

impl AccountApp for Muse {
    fn id(&self) -> &str {
        "muse"
    }

    fn name(&self) -> &str {
        "Muse Code"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::Muse
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = own_home("XDG_CONFIG_HOME", ".config").filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            "muse/agents",
            "muse/rules",
            "muse/settings.json",
            "muse/skills",
        ]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("XDG_CONFIG_HOME".into(), worded(home)?),
                // The system's keychain has one login for all of them.
                ("TBH_CREDENTIAL_BACKEND".into(), "file".into()),
            ],
            remove_env: owned(REMOVED),
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[AUTH_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .and_then(|login| owner(&login))
            .ok_or_else(|| "Couldn't tell who signed in to Muse Code. Try again.".into())
    }

    fn reports_models(&self) -> bool {
        true
    }

    fn models<'a>(
        &'a self,
        launch: &'a AccountLaunch,
        program: &'a Program,
    ) -> Option<Asked<'a, Vec<ModelDescriptor>>> {
        Some(Box::pin(async move {
            openremote_muse::models_on(cli(program)?, Some(launch))
                .await
                .map_err(|error| error.to_string())
        }))
    }

    fn reports_usage(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn browser(email: &str) -> Value {
        json!({"providers": {"meta": {
            "mechanism": "oauth", "access_token": "made-up", "refresh_token": "made-up",
            "user_email": email,
        }}})
    }

    fn whose(login: &Value) -> Option<Identity> {
        owner(login.to_string().as_bytes())
    }

    #[test]
    fn a_browser_login_says_who_it_is_and_a_key_does_not() {
        let known = Identity::Known("someone@example.test".into());
        assert_eq!(whose(&browser(" Someone@Example.test ")), Some(known));
        assert_eq!(whose(&browser("")), Some(Identity::Unavailable));
        let key = json!({"providers": {"meta": {"mechanism": "api_key", "api_key": "made-up"}}});
        assert_eq!(whose(&key), Some(Identity::Unavailable));
        for nothing in [json!({}), json!({"providers": {"meta": {}}}), json!([])] {
            assert_eq!(whose(&nothing), None, "{nothing}");
        }
        assert_eq!(owner(b"not json"), None);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Muse));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |who: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let stage = accounts.begin_sign_in(&id, &run).unwrap();
            std::fs::create_dir_all(stage.join("muse")).unwrap();
            std::fs::write(stage.join(AUTH_FILE), browser(who).to_string()).unwrap();
            accounts.finish_sign_in(&id, &stage, Ok(()), None)
        };
        sign_in("a@example.test").unwrap();
        assert!(
            sign_in("b@example.test")
                .unwrap_err()
                .contains("original Muse Code")
        );

        let launch = accounts.launch(&id).unwrap();
        let home = launch.home.to_str().unwrap().to_owned();
        assert!(launch.env.contains(&("XDG_CONFIG_HOME".into(), home)));
        let file = ("TBH_CREDENTIAL_BACKEND".into(), "file".into());
        assert!(launch.env.contains(&file));
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["META_API_KEY", "MUSE_AUTH_PATH"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        std::fs::remove_file(launch.home.join(AUTH_FILE)).unwrap();
        assert!(accounts.launch(&id).is_err(), "its login is gone");
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("muse/skills/review")).unwrap();
        std::fs::create_dir_all(own.join("git")).unwrap();
        std::fs::create_dir(&home).unwrap();
        for file in [
            "git/config",
            "muse/AGENTS.md",
            "muse/auth.json",
            "muse/skills/review/SKILL.md",
            "muse/trust.json",
        ] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        let settings = json!({
            "auth": "bearer",
            "base_url": "https://example.test",
            "bearer_command": "made-up",
            "contributor_mode_enabled": false,
            "hooks": {"PreToolUse": []},
            "model_catalog": "made-up.json",
            "provider": "elsewhere",
        });
        std::fs::write(own.join("muse/settings.json"), settings.to_string()).unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        for file in ["muse/AGENTS.md", "muse/skills/review/SKILL.md"] {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        for left in ["muse/auth.json", "muse/trust.json", "git"] {
            assert!(!home.join(left).exists(), "{left}");
        }
        let brought = std::fs::read(home.join("muse/settings.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&brought).unwrap(),
            json!({"contributor_mode_enabled": false, "hooks": {"PreToolUse": []}})
        );
        setup::assert_forgotten(&home, &Muse, &[]);
    }
}
