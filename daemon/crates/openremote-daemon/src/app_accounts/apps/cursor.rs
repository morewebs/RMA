//! Cursor's command line agent, on an API key for each account. It is told
//! to keep its login in memory, so the one saved on the machine is neither
//! read nor written, and only the key is left.

use std::path::{Path, PathBuf};

use openremote_harness::AccountLaunch;

use super::{AccountApp, Custody, Identity, KeyForm, Login, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{merge, setup};

const KEY: &str = "CURSOR_API_KEY";
const CONFIG: &str = "cli-config.json";

/// Other logins and services that Cursor takes from the machine. It takes a
/// Grok Build login too, and one could go before the key.
const REMOVED: &[&str] = &[
    KEY,
    "CURSOR_AGENT_CLI_AUTHLESS_MODE",
    "CURSOR_AGENT_CLI_LOCAL_MODE",
    "CURSOR_API_BASE_URL",
    "CURSOR_API_ENDPOINT",
    "CURSOR_API_KEY_FILE",
    "CURSOR_AUTH_TOKEN",
    "CURSOR_AUTH_TOKEN_FILE",
    "CURSOR_CREDENTIAL_HANDOFF_FD",
    "CURSOR_ENABLE_AUTHLESS",
    "CURSOR_ENABLE_BEDROCK",
    "CURSOR_ENABLE_LOCAL_BEDROCK",
    "CURSOR_LLM_GATEWAY_API_KEY_HELPER",
    "CURSOR_LOCAL_AGENT_API_KEY",
    "CURSOR_LOCAL_AGENT_API_KEY_HELPER",
    "CURSOR_LOCAL_AGENT_BASE_URL",
    "CURSOR_LOCAL_AGENT_HEADERS",
    "CURSOR_PRIVATE_INFERENCE_CONFIG",
    "CURSOR_REFRESH_TOKEN",
    "CURSOR_SERVICE_ACCOUNT_KEY",
    "CURSOR_TOKEN_COMMAND",
    "CURSOR_WEBSITE_URL",
    "GROK_BUILD_API_KEY",
    "GROK_BUILD_API_KEY_FILE",
    "GROK_BUILD_AUTH_TOKEN",
    "GROK_BUILD_AUTH_TOKEN_FILE",
    "GROK_BUILD_SERVICE_ACCOUNT_KEY",
];

/// What is about the person's own login in their settings, or would sign in
/// another way.
const LEFT_OUT: &[&str] = &[
    "authInfo",
    "autoReviewAvailabilityCache",
    "awsAuthRefresh",
    "bedrock",
    "conversationClassificationScoredConversations",
    "privacyCache",
    "serverConfigCache",
    "tokenCommand",
];

pub(super) struct Cursor;

fn own() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|dir| !dir.is_empty());
    match set("XDG_CONFIG_HOME") {
        Some(config) if set("CURSOR_CONFIG_DIR").is_none() => {
            Some(PathBuf::from(config).join("cursor"))
        }
        _ => own_home("CURSOR_CONFIG_DIR", ".cursor"),
    }
}

/// Brings the person's settings into the account, and answers what could not
/// be brought. Skills, rules and MCP servers are read where they are.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    [
        merge::bring_json(own, home, CONFIG, |settings| {
            settings.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
        }),
        setup::copy_file(&own.join("permissions.json"), home, "permissions.json"),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect()
}

impl AccountApp for Cursor {
    fn id(&self) -> &str {
        "cursor-agent"
    }

    fn name(&self) -> &str {
        "Cursor Agent"
    }

    fn custody(&self) -> Custody {
        Custody::Key
    }

    fn login(&self) -> Login {
        Login::Key(KeyForm {
            label: "Cursor API key".into(),
            help_url: Some("https://cursor.com/dashboard/integrations".into()),
            extra: None,
        })
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = own().filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &["cli-config.json"]
    }

    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("CURSOR_CONFIG_DIR".into(), worded(home)?),
                ("AGENT_CLI_CREDENTIAL_STORE".into(), "memory".into()),
            ],
            secret: key.map(|key| (KEY.into(), key.key)),
            remove_env: owned(REMOVED),
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[]
    }

    /// Nothing says whose key it is without signing in with it.
    fn identity(&self, _home: &Path) -> Result<Identity, String> {
        Ok(Identity::Unavailable)
    }

    fn identity_checked(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::{Value, json};
    use std::sync::Arc;

    #[test]
    fn a_chat_runs_on_the_accounts_key_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Cursor));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "there is no key");

        let key = AccountKey::typed("made-up-key", None).unwrap();
        assert!(Cursor.key_owner(&key).is_none());
        accounts.save_key(&id, &key, Identity::Unavailable).unwrap();
        let launch = accounts.launch(&id).unwrap();
        assert!(!format!("{launch:?}").contains("made-up-key"));
        assert!(launch.args.is_empty());
        assert_eq!(
            launch.env,
            [
                (
                    "CURSOR_CONFIG_DIR".to_owned(),
                    worded(&launch.home).unwrap()
                ),
                ("AGENT_CLI_CREDENTIAL_STORE".to_owned(), "memory".to_owned()),
            ]
        );
        for name in [KEY, "CURSOR_AUTH_TOKEN", "GROK_BUILD_API_KEY"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        let (name, key) = launch.secret.unwrap();
        assert_eq!(name, "CURSOR_API_KEY");
        assert_eq!(key.expose_secret(), "made-up-key");

        accounts.update(&id, None, true).unwrap();
        assert!(accounts.launch(&id).is_err(), "its key is gone");
    }

    #[test]
    fn the_persons_settings_come_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir(&own).unwrap();
        std::fs::create_dir(&home).unwrap();
        let settings = json!({
            "version": 1,
            "permissions": {"allow": ["Shell(ls)"], "deny": []},
            "authInfo": {"email": "made-up"},
            "tokenCommand": "made-up",
        });
        std::fs::write(own.join(CONFIG), settings.to_string()).unwrap();
        std::fs::write(own.join("permissions.json"), "// theirs\n{}").unwrap();
        std::fs::write(own.join("auth.json"), "theirs").unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        let brought: Value =
            serde_json::from_slice(&std::fs::read(home.join(CONFIG)).unwrap()).unwrap();
        let expected = json!({
            "version": 1,
            "permissions": {"allow": ["Shell(ls)"], "deny": []},
        });
        assert_eq!(brought, expected);
        assert!(home.join("permissions.json").is_file());
        assert!(!home.join("auth.json").exists());
        setup::assert_forgotten(&home, &Cursor, &[]);
    }
}
