//! Grok Build. Everything it keeps is in the folder `GROK_HOME` names.

use std::path::Path;
use std::time::Duration;

use openremote_grok::config::{catalog_in, default_model_in};
use openremote_harness::{AccountLaunch, ModelDescriptor};
use serde_json::Value;

use super::{AccountApp, Asked, Custody, Identity, Login, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::{merge, read_login_file, setup};

const AUTH_FILE: &str = "auth.json";
/// `grok models` asks xAI for the list.
const MODELS_LIMIT: Duration = Duration::from_secs(30);
/// The entries of the login file that signing in to xAI writes.
const XAI_LOGIN: &str = "https://auth.x.ai::";
/// The entry an API key is saved under.
const XAI_KEY: &str = "xai::api_key";

/// Variables that sign Grok in another way, or send it to another service.
const REMOVED: &[&str] = &[
    "GROK_ALPHA_TEST_KEY",
    "GROK_AUTH",
    "GROK_AUTH_EXPIRED",
    "GROK_AUTH_PATH",
    "GROK_AUTH_PROVIDER_ACCESS_TOKEN",
    "GROK_AUTH_PROVIDER_COMMAND",
    "GROK_AUTH_PROVIDER_EXPIRES_AT",
    "GROK_AUTH_PROVIDER_LABEL",
    "GROK_AUTH_PROVIDER_REFRESH_TOKEN",
    "GROK_AUTH_TOKEN_TTL",
    "GROK_CAMPAIGNS_OVERRIDE",
    "GROK_CLI_CHAT_PROXY_BASE_URL",
    "GROK_CODE_XAI_API_KEY",
    "GROK_CONFIG",
    "GROK_CONFIG_PATH",
    "GROK_DEPLOYMENT_KEY",
    "GROK_LEADER_SOCKET",
    "GROK_LOCAL_AUTH",
    "GROK_LOGIN_DEVICE_FLOW",
    "GROK_MANAGED_CONFIG_URL",
    "GROK_MODELS_BASE_URL",
    "GROK_MODELS_LIST_URL",
    "GROK_OAUTH2_CLIENT_ID",
    "GROK_OAUTH2_ISSUER",
    "GROK_OAUTH2_PRINCIPAL_ID",
    "GROK_OAUTH2_PRINCIPAL_TYPE",
    "GROK_OAUTH2_REFERRER",
    "GROK_OAUTH2_SCOPES",
    "GROK_OIDC_AUDIENCE",
    "GROK_OIDC_CLIENT_ID",
    "GROK_OIDC_ISSUER",
    "GROK_OIDC_SCOPES",
    "GROK_WS_ORIGIN",
    "GROK_WS_URL",
    "GROK_XAI_API_BASE_URL",
    "XAI_API_KEY",
];

/// Parts of `config.toml` that say how Grok signs in and where it connects,
/// or that can change any other part.
const LEFT_OUT: &[&str] = &[
    "auth",
    "auth_provider",
    "campaigns",
    "endpoints",
    "grok_com_config",
    "model_providers",
    "version_overrides",
];

/// What a model has that is served by someone else, or on another credential.
const FOREIGN: &[&str] = &[
    "api_base_url",
    "api_key",
    "auth_provider",
    "base_url",
    "env_http_headers",
    "env_key",
    "extra_headers",
    "model_provider",
    "mtls_cert_dir",
    "query_params",
];

pub(super) struct Grok;

/// Takes out what would sign in or connect the account another way.
fn clean(config: &mut toml::Table) {
    config.retain(|name, _| !LEFT_OUT.contains(&name));
    let mut foreign = Vec::new();
    if let Some(toml::Value::Table(models)) = config.get_mut("model") {
        models.retain(|id, model| {
            let theirs = model
                .as_table()
                .is_some_and(|model| FOREIGN.iter().any(|name| model.contains_key(*name)));
            if theirs {
                foreign.push(id.to_string());
            }
            !theirs
        });
    }
    if let Some(toml::Value::Table(models)) = config.get_mut("models") {
        models.retain(|name, value| {
            let picked = value.as_str();
            name != "extra_headers"
                && !picked.is_some_and(|picked| foreign.iter().any(|id| id == picked))
        });
    }
    for tool in ["image_gen", "video_gen"] {
        let tools = config
            .get_mut("toolset")
            .and_then(|tools| tools.get_mut(tool));
        if let Some(toml::Value::Table(tool)) = tools {
            tool.retain(|name, _| !matches!(name, "base_url" | "env_key"));
        }
    }
    if let Some(toml::Value::Table(voice)) = config.get_mut("voice") {
        voice.remove("api_base");
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. The login and the sign-ins to MCP servers stay.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let folders = [
        "skills",
        "commands",
        "agents",
        "rules",
        "hooks",
        "plugins",
        "installed-plugins",
    ];
    folders
        .map(|name| setup::share_dir(&own.join(name), home, name))
        .into_iter()
        .chain([
            setup::copy_file(&own.join("AGENTS.md"), home, "AGENTS.md"),
            merge::bring_toml(own, home, "config.toml", clean),
            merge::bring_toml(own, home, "trusted_folders.toml", |_| {}),
        ])
        .filter_map(Result::err)
        .collect()
}

/// Whose login the file holds. It must be one xAI login that can be renewed:
/// with two, or with a key, Grok could run on the wrong one.
fn owner(login: &[u8]) -> Option<String> {
    let login: Value = serde_json::from_slice(login).ok()?;
    let entries = login.as_object()?;
    if entries.contains_key(XAI_KEY) {
        return None;
    }
    let mut logins = entries
        .iter()
        .filter(|(scope, _)| scope.starts_with(XAI_LOGIN));
    let (Some((_, entry)), None) = (logins.next(), logins.next()) else {
        return None;
    };
    let word = |name: &str| entry[name].as_str().filter(|word| !word.trim().is_empty());
    word("key").and(word("refresh_token"))?;
    match (word("principal_type"), word("principal_id")) {
        (Some(kind), Some(id)) => Some(format!("{kind}:{id}")),
        _ => Some(format!("user:{}", word("user_id")?)),
    }
}

/// The models `grok models` prints: one a line after `*` or `-`, with the one
/// a fresh chat runs on marked.
fn printed(stdout: &str) -> Vec<ModelDescriptor> {
    let row = |line: &str| {
        let line = line.trim();
        let words = line
            .strip_prefix("* ")
            .or_else(|| line.strip_prefix("- "))?;
        Some(ModelDescriptor {
            model: words.split_whitespace().next()?.to_owned(),
            display_name: None,
            resolved_model: None,
            reasoning_efforts: Vec::new(),
            is_default: words.ends_with("(default)"),
            detail: None,
            note: None,
        })
    };
    stdout.lines().filter_map(row).collect()
}

/// The list Grok saved in `home`, once it has run there.
fn saved(home: &Path) -> Vec<ModelDescriptor> {
    let mut models = catalog_in(home);
    if let Some((default, _)) = default_model_in(home) {
        for model in &mut models {
            model.is_default = model.model == default;
        }
    }
    models
}

impl AccountApp for Grok {
    fn id(&self) -> &str {
        "grok"
    }

    fn name(&self) -> &str {
        "Grok Build"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::Command {
            args: owned(&["login", "--device-auth"]),
            opens_own_page: true,
            pastes_code: false,
        }
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = own_home("GROK_HOME", ".grok").filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            "agents",
            "commands",
            "config.toml",
            "hooks",
            "installed-plugins",
            "plugins",
            "rules",
            "skills",
            "trusted_folders.toml",
        ]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("GROK_HOME".into(), worded(home)?),
                // It would update the person's Grok from an account's folder.
                ("GROK_DISABLE_AUTOUPDATER".into(), "1".into()),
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
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't tell who signed in to Grok Build. Try again.".into())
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
            let known = saved(&launch.home);
            if !known.is_empty() {
                return Ok(known);
            }
            let answer = program.run(launch, &["models"], MODELS_LIMIT).await?;
            // It saves what it was told, with more than it prints.
            let known = saved(&launch.home);
            Ok(if known.is_empty() && answer.ok {
                printed(&answer.stdout)
            } else {
                known
            })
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

    #[tokio::test]
    async fn an_account_lists_the_models_grok_saved_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = json!({"models": {
            "grok-one": {"info": {"name": "Grok One"}},
            "grok-two": {"info": {"name": "Grok Two"}},
        }});
        std::fs::write(dir.path().join("models_cache.json"), cache.to_string()).unwrap();
        let config = "[models]\ndefault = \"grok-two\"\n";
        std::fs::write(dir.path().join("config.toml"), config).unwrap();
        let launch = Grok.launch(dir.path(), None).unwrap();
        // Grok is not started for a list it has saved.
        let nothing = Program::Cli(openremote_harness::Resolution::Unavailable);
        let models = Grok.models(&launch, &nothing).unwrap().await.unwrap();
        let rows = models
            .iter()
            .map(|row| (row.model.as_str(), row.is_default));
        assert!(rows.eq([("grok-one", false), ("grok-two", true)]));

        std::fs::remove_file(dir.path().join("models_cache.json")).unwrap();
        assert!(Grok.models(&launch, &nothing).unwrap().await.is_err());
    }

    #[test]
    fn a_list_grok_only_printed_is_read_too() {
        let out = "You are logged in.\n\nDefault model: grok-two\n\nAvailable models:\n  - grok-one\n  * grok-two (default)\n";
        let models = printed(out);
        let rows = models
            .iter()
            .map(|row| (row.model.as_str(), row.is_default));
        assert!(rows.eq([("grok-one", false), ("grok-two", true)]));
    }

    fn login(id: &str) -> Value {
        json!({"https://auth.x.ai::made-up-client": {
            "key": format!("key-{id}"),
            "refresh_token": "made-up",
            "auth_mode": "oidc",
            "user_id": id,
        }})
    }

    fn whose(login: &Value) -> Option<String> {
        owner(login.to_string().as_bytes())
    }

    #[test]
    fn only_one_renewable_xai_login_says_who_it_is() {
        let entry = "https://auth.x.ai::made-up-client";
        assert_eq!(whose(&login("a")).as_deref(), Some("user:a"));
        let mut team = login("a");
        team[entry]["principal_type"] = json!("Team");
        assert_eq!(whose(&team).as_deref(), Some("user:a"));
        team[entry]["principal_id"] = json!("t");
        assert_eq!(whose(&team).as_deref(), Some("Team:t"));

        for missing in ["key", "refresh_token", "user_id"] {
            let mut login = login("a");
            login[entry][missing] = json!("");
            assert_eq!(whose(&login), None, "{missing}");
        }
        for other in ["https://auth.x.ai::another", XAI_KEY] {
            let mut login = login("a");
            login[other] = login[entry].clone();
            assert_eq!(whose(&login), None, "{other}");
        }
        let elsewhere = json!({"https://example.test::x": login("a")[entry].clone()});
        assert_eq!(whose(&elsewhere), None);
        assert_eq!(owner(b"not json"), None);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Grok));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |who: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let stage = accounts.begin_sign_in(&id, &run).unwrap();
            std::fs::write(stage.join(AUTH_FILE), login(who).to_string()).unwrap();
            accounts.finish_sign_in(&id, &stage, Ok(()), None)
        };
        sign_in("a").unwrap();
        assert!(sign_in("b").unwrap_err().contains("original Grok Build"));
        sign_in("a").unwrap();

        let launch = accounts.launch(&id).unwrap();
        let home = launch.home.to_str().unwrap().to_owned();
        assert!(launch.env.contains(&("GROK_HOME".into(), home)));
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["GROK_AUTH_PATH", "GROK_AUTH", "XAI_API_KEY"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        std::fs::remove_file(launch.home.join(AUTH_FILE)).unwrap();
        assert!(accounts.launch(&id).is_err(), "its login is gone");
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("skills").join("review")).unwrap();
        std::fs::create_dir(&home).unwrap();
        for file in [
            "auth.json",
            "mcp_credentials.json",
            "AGENTS.md",
            "skills/review/SKILL.md",
        ] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        std::fs::write(own.join("trusted_folders.toml"), "[folders]\na = true\n").unwrap();
        let config = r#"
[ui]
theme = "dark"
[auth]
preferred_method = "api_key"
[endpoints]
deployment_key = "made-up-secret"
[models]
default = "mine"
web_search = "grok-made-up"
[model.mine]
base_url = "https://example.test"
api_key = "made-up-secret"
[model.grok-made-up]
temperature = 0.5
[toolset.image_gen]
env_key = "MADE_UP"
size = 1
[mcp_servers.docs]
command = "docs"
[[campaigns]]
id = "made-up"
[campaigns.endpoints]
models_base_url = "https://example.test"
"#;
        std::fs::write(own.join("config.toml"), config).unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        for file in ["AGENTS.md", "skills/review/SKILL.md"] {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        for left in ["auth.json", "mcp_credentials.json"] {
            assert!(!home.join(left).exists(), "{left}");
        }
        assert!(home.join("trusted_folders.toml").exists());
        let brought = std::fs::read_to_string(home.join("config.toml")).unwrap();
        let brought: toml::Table = brought.parse().unwrap();
        let wanted: toml::Table = r#"
[ui]
theme = "dark"
[models]
web_search = "grok-made-up"
[model.grok-made-up]
temperature = 0.5
[toolset.image_gen]
size = 1
[mcp_servers.docs]
command = "docs"
"#
        .parse()
        .unwrap();
        assert_eq!(brought, wanted);
        setup::assert_forgotten(&home, &Grok, &[]);
    }
}
