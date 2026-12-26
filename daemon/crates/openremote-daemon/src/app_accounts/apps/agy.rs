//! Antigravity. Everything it keeps moves with `--gemini_dir`, except the
//! login: that is one entry of the system's keyring for the whole machine,
//! unless it is told to keep it in a file.

use std::path::Path;

use openremote_core::fsx::create_private_dir;
use openremote_harness::AccountLaunch;
use serde_json::{Map, Value};

use super::{AccountApp, Custody, Identity, Login, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{merge, read_login_file, setup};
use crate::registry::version_at_least;

const UNIFIED_LOGIN: &str = "antigravity-cli/antigravity-oauth-token-unified";
/// Without it Antigravity ignores the unified login.
const UNIFIED_MARK: &str = "antigravity-cli/antigravity-oauth-token-unified-session";
const LOGIN_FILE: &str = "antigravity-cli/antigravity-oauth-token";

/// Variables that sign Antigravity in another way, send it to another
/// service, or hand its work to a process that is already running.
const REMOVED: &[&str] = &[
    "AGY_ADC_AUTH",
    "AGY_CDE_ENTERPRISE_AUTH",
    "AGY_CDE_SEAMLESS_AUTH",
    "AGY_CLI_CDE_AUTH_ACTION",
    "AGY_CLI_TOKEN_SEEDED",
    "AGY_ENABLE_SHARED_SERVER",
    "AGY_LLM_GATEWAY_API_KEY",
    "AGY_LLM_GATEWAY_CA_CERT",
    "AGY_LLM_GATEWAY_CLIENT_CERT",
    "AGY_LLM_GATEWAY_CLIENT_KEY",
    "AGY_LLM_GATEWAY_EXTRA_MODELS",
    "AGY_LLM_GATEWAY_HEADERS",
    "AGY_LLM_GATEWAY_MODELS",
    "AGY_LLM_GATEWAY_PROXY_URL",
    "AGY_LLM_GATEWAY_TIER_FLASH",
    "AGY_LLM_GATEWAY_TIER_FLASH_LITE",
    "AGY_LLM_GATEWAY_TIER_PRO",
    "AGY_LLM_GATEWAY_URL",
    "AGY_LLM_GATEWAY_WIRE_PROTOCOL",
    "AGY_REMOTE_AGENT_BACKEND",
    "AGY_UNIFIED_LOGIN",
    "ANTIGRAVITY_APP_DATA_DIR",
    "ANTIGRAVITY_CONFIG_REL_DIR",
    "ANTIGRAVITY_CREDENTIAL_SCOPE",
    "ANTIGRAVITY_CSRF_TOKEN",
    "ANTIGRAVITY_EXECUTABLE_DATA_DIR",
    "ANTIGRAVITY_GEMINI_DIR",
    "ANTIGRAVITY_LS_ADDRESS",
    "ANTIGRAVITY_PROJECT_ID",
    "CLOUD_CODE_URL",
    "GEMINI_API_KEY",
    "GEMINI_DEFAULT_PROJECT",
    "GEMINI_HOME",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GOOGLE_GEMINI_BASE_URL",
    "GOOGLE_GENAI_USE_ENTERPRISE",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_VERTEX_BASE_URL",
];

/// Settings that sign in with a key or with the machine's Google login.
const LEFT_OUT: &[&str] = &["enableAdc", "modelProvider"];

pub(super) struct Antigravity;

fn clean(settings: &mut Map<String, Value>) {
    settings.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
    for value in settings.values_mut() {
        if let Value::Object(section) = value {
            section.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
        }
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. The login, the sign-ins to MCP servers and the chats stay.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let share = |name: &str| setup::share_dir(&own.join(name), home, name);
    let copy = |name: &str| setup::copy_file(&own.join(name), home, name);
    let settings = |folder: &str, name: &str| {
        let (own, home) = (own.join(folder), home.join(folder));
        if !own.join(name).exists() && !home.join(name).exists() {
            return Ok(());
        }
        create_private_dir(&home)
            .map_err(|_| format!("Couldn't bring your {name} into the account."))?;
        merge::bring_json(&own, &home, name, clean)
    };
    [
        share("config/skills"),
        share("config/rules"),
        share("config/plugins"),
        share("antigravity-cli/skills"),
        copy("GEMINI.md"),
        copy("config/GEMINI.md"),
        copy("config/hooks.json"),
        copy("config/skills.json"),
        copy("antigravity-cli/keybindings.json"),
        settings("config", "config.json"),
        settings("config", "mcp_config.json"),
        settings("antigravity-cli", "settings.json"),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect()
}

/// Whose login a file holds: `Some(None)` when it names nobody, and `None`
/// when it is no login that can be renewed.
fn owner(login: &[u8]) -> Option<Option<String>> {
    let login: Value = serde_json::from_slice(login).ok()?;
    let word = |value: &Value| {
        let word = value.as_str()?.trim();
        (!word.is_empty()).then(|| word.to_owned())
    };
    word(&login["token"]["refresh_token"])?;
    Some(word(&login["id_token_email"]).map(|email| email.to_lowercase()))
}

impl AccountApp for Antigravity {
    fn id(&self) -> &str {
        "agy"
    }

    fn name(&self) -> &str {
        "Antigravity"
    }

    fn reports_usage(&self) -> bool {
        true
    }

    /// Its login is more than one file, and which of them count is its own
    /// business.
    fn custody(&self) -> Custody {
        Custody::InPlace
    }

    fn login(&self) -> Login {
        Login::Command {
            args: owned(&["login", "--no-browser"]),
            opens_own_page: false,
            pastes_code: true,
        }
    }

    fn caution(&self) -> Option<&str> {
        Some("Signing in here may sign you out of your usual Antigravity account.")
    }

    /// The first version that can be kept off the server its processes share,
    /// which runs on whichever account started it.
    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        version
            .is_some_and(|version| !version_at_least(version, (1, 6, 0)))
            .then(|| "Update Antigravity to add accounts.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        let own = openremote_harness::paths::home_dir().map(|home| home.join(".gemini"));
        if let Some(own) = own.filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            "antigravity-cli/settings.json",
            "antigravity-cli/skills",
            "config/config.json",
            "config/mcp_config.json",
            "config/plugins",
            "config/rules",
            "config/skills",
        ]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            // Read before a subcommand only.
            args: vec![
                format!("--gemini_dir={}", worded(home)?),
                "--no-server".into(),
            ],
            env: vec![
                ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "true".into()),
                // It would update the person's Antigravity from here.
                ("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "1".into()),
            ],
            remove_env: owned(REMOVED),
            ..Default::default()
        })
    }

    /// `agy logout` may clear the keyring entry of the person's own login,
    /// so an account is signed out by erasing these.
    fn credential_files(&self) -> &[&str] {
        &[
            UNIFIED_LOGIN,
            UNIFIED_MARK,
            LOGIN_FILE,
            "antigravity-cli/jetski-standalone-oauth-token",
            "antigravity-unified-session",
            "jetski-standalone-oauth-token",
            "oauth_creds.json",
        ]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        let unified = read_login_file(home, UNIFIED_MARK)
            .and_then(|_| read_login_file(home, UNIFIED_LOGIN))
            .and_then(|login| owner(&login));
        let legacy = read_login_file(home, LOGIN_FILE).and_then(|login| owner(&login));
        let who = match (unified, legacy) {
            // It could run on either.
            (Some(one), Some(other)) if one != other => None,
            (one, other) => one.or(other),
        };
        match who {
            Some(Some(email)) => Ok(Identity::Known(email)),
            Some(None) => Ok(Identity::Unavailable),
            None => Err("Couldn't tell who signed in to Antigravity. Try again.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn save(home: &Path, file: &str, email: &str) {
        let login = json!({
            "token": {"access_token": "made-up", "refresh_token": "made-up"},
            "auth_method": "consumer",
            "id_token_email": email,
        });
        let path = home.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, login.to_string()).unwrap();
    }

    #[test]
    fn a_login_counts_only_when_antigravity_would_use_it() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert!(Antigravity.identity(home).is_err());
        save(home, UNIFIED_LOGIN, "A@example.test");
        assert!(Antigravity.identity(home).is_err(), "not marked");
        std::fs::write(home.join(UNIFIED_MARK), "").unwrap();
        let known = |email: &str| Ok(Identity::Known(email.into()));
        assert_eq!(Antigravity.identity(home), known("a@example.test"));

        save(home, LOGIN_FILE, "b@example.test");
        assert!(Antigravity.identity(home).is_err(), "two people");
        std::fs::remove_file(home.join(UNIFIED_LOGIN)).unwrap();
        assert_eq!(Antigravity.identity(home), known("b@example.test"));
        save(home, LOGIN_FILE, "");
        assert_eq!(Antigravity.identity(home), Ok(Identity::Unavailable));
        std::fs::write(home.join(LOGIN_FILE), "{}").unwrap();
        assert!(Antigravity.identity(home).is_err(), "no login in it");
    }

    #[tokio::test]
    async fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Antigravity));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |who: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let home = accounts.begin_sign_in(&id, &run).unwrap();
            save(&home, LOGIN_FILE, who);
            accounts.finish_sign_in(&id, &home, Ok(()), None)
        };
        sign_in("a@example.test").unwrap();
        let launch = accounts.launch(&id).unwrap();
        let folder = format!("--gemini_dir={}", launch.home.display());
        assert_eq!(launch.args, [folder.as_str(), "--no-server"]);
        let file = ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "true".into());
        assert!(launch.env.contains(&file) && launch.secret.is_none());
        for name in ["GEMINI_API_KEY", "AGY_ADC_AUTH", "ANTIGRAVITY_GEMINI_DIR"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }

        assert!(
            sign_in("b@example.test")
                .unwrap_err()
                .contains("different account")
        );
        assert!(accounts.launch(&id).is_err(), "someone else's login");
        accounts.sign_out(&id, None).await.unwrap_err();
        assert!(
            !launch.home.join(LOGIN_FILE).exists(),
            "erased all the same"
        );
        sign_in("a@example.test").unwrap();
        accounts.launch(&id).unwrap();
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("config/skills/review")).unwrap();
        std::fs::create_dir(&home).unwrap();
        save(&own, LOGIN_FILE, "me@example.test");
        for file in [
            "GEMINI.md",
            "config/GEMINI.md",
            "config/skills/review/SKILL.md",
            "antigravity-cli/installation_id",
            "oauth_creds.json",
        ] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        let write = |file: &str, value: Value| {
            std::fs::write(own.join(file), value.to_string()).unwrap();
        };
        write(
            "antigravity-cli/settings.json",
            json!({"modelProvider": "gemini", "trustedWorkspaces": ["/made-up"]}),
        );
        write(
            "config/config.json",
            json!({"enableAdc": true, "userSettings": {"enableAdc": true, "a": 1}}),
        );
        write(
            "config/mcp_config.json",
            json!({"mcpServers": {"docs": {"command": "docs"}}}),
        );
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        for file in [
            "GEMINI.md",
            "config/GEMINI.md",
            "config/skills/review/SKILL.md",
        ] {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        for left in [
            LOGIN_FILE,
            "oauth_creds.json",
            "antigravity-cli/installation_id",
        ] {
            assert!(!home.join(left).exists(), "{left}");
        }
        let read = |file: &str| -> Value {
            serde_json::from_slice(&std::fs::read(home.join(file)).unwrap()).unwrap()
        };
        assert_eq!(
            read("antigravity-cli/settings.json"),
            json!({"trustedWorkspaces": ["/made-up"]})
        );
        assert_eq!(
            read("config/config.json"),
            json!({"userSettings": {"a": 1}})
        );
        assert_eq!(
            read("config/mcp_config.json"),
            json!({"mcpServers": {"docs": {"command": "docs"}}})
        );
        setup::assert_forgotten(&home, &Antigravity, &[]);
    }
}
