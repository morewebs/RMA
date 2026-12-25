//! GitHub Copilot, on a GitHub token for each account. The token goes before
//! every login Copilot keeps itself, and `COPILOT_HOME` names the folder it
//! keeps everything else in.

use std::path::Path;

use openremote_harness::AccountLaunch;
use serde_json::{Map, Value};

use super::{
    AccountApp, Asked, Custody, Identity, KeyForm, Login, own_home, owned, warn, web, worded,
};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{merge, setup};

const TOKEN: &str = "COPILOT_GITHUB_TOKEN";
/// Says whose a token is. Any GitHub token may ask it.
const OWNER_URL: &str = "https://api.github.com/user";
const MAX_OWNER_BYTES: usize = 256 * 1024;

/// Other tokens and services that Copilot takes from the machine.
const REMOVED: &[&str] = &[
    TOKEN,
    "COPILOT_API_URL",
    "COPILOT_GH_HOST",
    // It can name a model of a provider that is left out.
    "COPILOT_MODEL",
    "COPILOT_OFFLINE",
    "COPILOT_PROVIDERS_CONFIG",
    "COPILOT_PROVIDER_API_KEY",
    "COPILOT_PROVIDER_API_KEY_COMMAND",
    "COPILOT_PROVIDER_BASE_URL",
    "COPILOT_PROVIDER_BEARER_TOKEN",
    "COPILOT_PROVIDER_HEADERS",
    "COPILOT_PROVIDER_TYPE",
    "GH_HOST",
    "GH_TOKEN",
    "GITHUB_COPILOT_API_TOKEN",
    "GITHUB_TOKEN",
];

pub(super) struct Copilot;

/// A model with its provider before it is one of the person's own providers,
/// which stay behind.
fn clean(settings: &mut Map<String, Value>) {
    let elsewhere = settings
        .get("model")
        .and_then(Value::as_str)
        .is_some_and(|model| model.contains('/'));
    if elsewhere {
        settings.remove("model");
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. `config.json` holds logins and `providers.json` other services,
/// so both stay.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let folders = ["agents", "hooks", "instructions", "skills"]
        .map(|name| setup::share_dir(&own.join(name), home, name));
    let files = [
        "copilot-instructions.md",
        "lsp-config.json",
        "mcp-config.json",
    ]
    .map(|name| setup::copy_file(&own.join(name), home, name));
    folders
        .into_iter()
        .chain(files)
        .chain([
            merge::bring_json(own, home, "permissions-config.json", |_| {}),
            merge::bring_json(own, home, "settings.json", clean),
        ])
        .filter_map(Result::err)
        .collect()
}

/// Whose token it is, by what GitHub answered.
fn owner(status: u16, body: &[u8]) -> Result<Identity, String> {
    match status {
        200 => serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|user| user["id"].as_u64())
            .map(|id| Identity::Known(format!("user:{id}")))
            .ok_or_else(|| "Couldn't read what GitHub says about this token. Try again.".into()),
        401 => Err("GitHub didn't take this token. Check it and try again.".into()),
        _ => Err("GitHub couldn't check this token now. Try again later.".into()),
    }
}

impl AccountApp for Copilot {
    fn id(&self) -> &str {
        "copilot"
    }

    fn name(&self) -> &str {
        "GitHub Copilot"
    }

    fn custody(&self) -> Custody {
        Custody::Key
    }

    fn login(&self) -> Login {
        Login::Key(KeyForm {
            label: "GitHub token with the Copilot Requests permission".into(),
            help_url: Some("https://github.com/settings/personal-access-tokens/new".into()),
            extra: None,
        })
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = own_home("COPILOT_HOME", ".copilot").filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            "agents",
            "hooks",
            "instructions",
            "permissions-config.json",
            "settings.json",
            "skills",
        ]
    }

    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![("COPILOT_HOME".into(), worded(home)?)],
            secret: key.map(|key| (TOKEN.into(), key.key)),
            remove_env: owned(REMOVED),
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[]
    }

    /// GitHub says it when a token is saved ([`Self::key_owner`]).
    fn identity(&self, _home: &Path) -> Result<Identity, String> {
        Ok(Identity::Unavailable)
    }

    fn key_owner<'a>(&'a self, key: &'a AccountKey) -> Option<Asked<'a, Identity>> {
        Some(Box::pin(async move {
            // Copilot refuses this older kind only when a chat starts.
            if key.key.expose_secret().starts_with("ghp_") {
                return Err(
                    "Copilot doesn't take classic GitHub tokens. Make a fine-grained one.".into(),
                );
            }
            let (status, body) = web::get(OWNER_URL, Some(&key.key), MAX_OWNER_BYTES)
                .await
                .ok_or("Couldn't reach GitHub to check this token. Try again.")?;
            owner(status, &body)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn typed(text: &str) -> AccountKey {
        AccountKey::typed(text, None).unwrap()
    }

    #[test]
    fn a_token_belongs_to_the_person_github_names() {
        let body = json!({"id": 583, "login": "made-up"}).to_string();
        assert_eq!(
            owner(200, body.as_bytes()),
            Ok(Identity::Known("user:583".into()))
        );
        for (status, body) in [
            (200, "{}"),
            (200, "not json made-up"),
            (401, "made-up"),
            (403, "made-up"),
            (302, "made-up"),
            (500, "made-up"),
        ] {
            let refused = owner(status, body.as_bytes()).unwrap_err();
            assert!(!refused.contains("made-up"), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_classic_token_is_refused_without_asking_github() {
        let key = typed("ghp_made-up");
        let refused = Copilot.key_owner(&key).unwrap().await.unwrap_err();
        assert!(refused.contains("classic"), "{refused}");
        assert!(!refused.contains("made-up"));
    }

    #[test]
    fn a_chat_runs_on_the_accounts_token_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Copilot));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "there is no token");

        let person = |id: &str| Identity::Known(format!("user:{id}"));
        accounts
            .save_key(&id, &typed("made-up-token"), person("1"))
            .unwrap();
        let launch = accounts.launch(&id).unwrap();
        assert!(!format!("{launch:?}").contains("made-up-token"));
        assert!(launch.args.is_empty());
        assert_eq!(
            launch.env,
            [("COPILOT_HOME".to_owned(), worded(&launch.home).unwrap())]
        );
        for name in [
            TOKEN,
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "COPILOT_PROVIDER_API_KEY",
        ] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        let (name, token) = launch.secret.unwrap();
        assert_eq!(name, "COPILOT_GITHUB_TOKEN");
        assert_eq!(token.expose_secret(), "made-up-token");

        let refused = accounts
            .save_key(&id, &typed("another-token"), person("2"))
            .unwrap_err();
        assert!(refused.contains("a different GitHub Copilot account"));

        accounts.update(&id, None, true).unwrap();
        assert!(accounts.launch(&id).is_err(), "its token is gone");
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("skills").join("review")).unwrap();
        std::fs::create_dir(&home).unwrap();
        let brought = [
            "copilot-instructions.md",
            "mcp-config.json",
            "skills/review/SKILL.md",
        ];
        let left = ["config.json", "providers.json"];
        for file in brought.iter().chain(&left) {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        let settings = json!({"theme": "dark", "model": "mine/local"}).to_string();
        std::fs::write(own.join("settings.json"), settings).unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        for file in brought {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        for file in left {
            assert!(!home.join(file).exists(), "{file}");
        }
        let settings = std::fs::read(home.join("settings.json")).unwrap();
        let settings: Value = serde_json::from_slice(&settings).unwrap();
        assert_eq!(settings, json!({"theme": "dark"}));
        setup::assert_forgotten(&home, &Copilot, &[]);
    }
}
