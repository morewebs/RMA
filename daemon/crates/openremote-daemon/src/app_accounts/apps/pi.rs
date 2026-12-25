//! Pi Agent, signed in with ChatGPT. RMA does the exchange itself
//! (`signin.rs`), and Pi renews the login from then on.

use std::path::Path;

use openremote_harness::{AccountLaunch, ModelDescriptor};
use serde_json::{Map, Value};

use super::provider_env::PROVIDER_ENV;
use super::{AccountApp, Asked, Custody, Identity, Login, cli, owned, served_by, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::{merge, read_login_file, setup};
use crate::registry::version_at_least;
use crate::signin::PI_IDENTITY_FILE;

const AUTH_FILE: &str = "auth.json";
/// The provider the ChatGPT login is for.
const PROVIDER: &str = "openai";

/// What a provider or a model in `models.json` has that is served by someone
/// else, or on another credential.
const FOREIGN: &[&str] = &["apiKey", "authHeader", "baseUrl", "headers", "oauth"];
/// Where a provider in there has its models: a list, or an object by ID.
const MODELS: &[&str] = &[
    "models",
    "modelOverrides",
    "imageModelOverrides",
    "classifierModelOverrides",
];
/// Lists in `settings.json` that may name a path from the folder it is in.
const PATHS: &[&str] = &["extensions", "packages", "prompts", "skills", "themes"];

pub(super) struct Pi;

/// Leaves out a default model the account has no login for, and points at the
/// person's own files from wherever the settings are.
fn clean_settings(settings: &mut Map<String, Value>, own: &Path) {
    let provider = settings.get("defaultProvider");
    if provider.is_some_and(|provider| provider != PROVIDER) {
        settings.remove("defaultProvider");
        settings.remove("defaultModel");
    }
    let find = |path: &mut Value| {
        if let Some(relative) = path.as_str().filter(|path| path.starts_with('.')) {
            *path = own.join(relative).to_string_lossy().into_owned().into();
        }
    };
    for name in PATHS {
        let Some(Value::Array(items)) = settings.get_mut(*name) else {
            continue;
        };
        for item in items {
            match item {
                Value::Object(package) => {
                    if let Some(source) = package.get_mut("source") {
                        find(source);
                    }
                }
                item => find(item),
            }
        }
    }
}

fn clean_models(models: &mut Map<String, Value>) {
    if let Some(Value::Object(providers)) = models.get_mut("providers") {
        let ours = |entry: &Value| FOREIGN.iter().all(|name| entry.get(name).is_none());
        providers.retain(|_, provider| {
            let Some(provider) = provider.as_object_mut() else {
                return false;
            };
            // Pi refuses the whole file over a provider with nothing to say.
            for name in MODELS {
                let empty = match provider.get_mut(*name) {
                    Some(Value::Array(models)) => {
                        models.retain(ours);
                        models.is_empty()
                    }
                    Some(Value::Object(models)) => {
                        models.retain(|_, model| ours(model));
                        models.is_empty()
                    }
                    _ => false,
                };
                if empty {
                    provider.remove(*name);
                }
            }
            let mut said = MODELS.iter().chain(&["compat"]);
            FOREIGN.iter().all(|name| !provider.contains_key(*name))
                && said.any(|name| provider.contains_key(*name))
        });
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. The login and the sign-ins to MCP servers (`mcp-auth.json`) stay.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let folders = [
        "extensions",
        "skills",
        "prompts",
        "themes",
        // Installed packages, and the search tools Pi fetches.
        "npm",
        "git",
        "bin",
    ]
    .map(|name| setup::link_dir(&own.join(name), home, name));
    let texts = ["AGENTS.md", "CLAUDE.md", "SYSTEM.md", "APPEND_SYSTEM.md"]
        .map(|name| setup::copy_file(&own.join(name), home, name));
    let files = ["mcp.json", "trust.json", "keybindings.json"]
        .map(|name| merge::bring_json(own, home, name, |_| {}));
    folders
        .into_iter()
        .chain(texts)
        .chain(files)
        .chain([
            merge::bring_json(own, home, "settings.json", |settings| {
                clean_settings(settings, own);
            }),
            merge::bring_json(own, home, "models.json", clean_models),
        ])
        .filter_map(Result::err)
        .collect()
}

/// Whose login it is, when `whose` was saved with it. The client ID stays
/// the same however often Pi renews the login.
fn owner(login: &[u8], whose: &[u8]) -> Option<String> {
    let login: Value = serde_json::from_slice(login).ok()?;
    let whose: Value = serde_json::from_slice(whose).ok()?;
    // Pi could run on any other login in there.
    let providers = login.as_object().filter(|all| all.len() == 1)?;
    let login = providers.get(PROVIDER)?;
    let word = |from: &Value, name: &str| {
        let word = from[name].as_str()?;
        (!word.trim().is_empty()).then(|| word.to_owned())
    };
    word(login, "refresh")?;
    let same_client = word(login, "clientId")? == word(&whose, "clientId")?;
    (login["type"] == "oauth" && same_client).then_some(())?;
    Some(format!("{}|{}", word(&whose, "iss")?, word(&whose, "sub")?))
}

impl AccountApp for Pi {
    fn id(&self) -> &str {
        "pi"
    }

    fn name(&self) -> &str {
        "Pi Agent"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::PiChatGpt
    }

    /// The first version that signs in with ChatGPT.
    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        version
            .is_some_and(|version| !version_at_least(version, (0, 99, 0)))
            .then(|| "Update Pi Agent to add accounts.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = openremote_pi::config::agent_dir().filter(|own| own != home) {
            warn(bring(&own, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            "bin",
            "extensions",
            "git",
            "keybindings.json",
            "mcp.json",
            "models.json",
            "npm",
            "prompts",
            "settings.json",
            "skills",
            "themes",
            "trust.json",
        ]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let mut remove_env = owned(PROVIDER_ENV);
        remove_env.extend(owned(&[
            "PI_CODING_AGENT_SESSION_DIR",
            "PI_OAUTH_CALLBACK_HOST",
        ]));
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![("PI_CODING_AGENT_DIR".into(), worded(home)?)],
            remove_env,
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[AUTH_FILE, PI_IDENTITY_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .zip(read_login_file(home, PI_IDENTITY_FILE))
            .and_then(|(login, whose)| owner(&login, &whose))
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't tell who signed in to Pi Agent. Try again.".into())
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
            let models = openremote_pi::models_on(cli(program)?, Some(launch))
                .await
                .map_err(|error| error.to_string())?;
            Ok(served_by(PROVIDER, models))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn login(client: &str) -> Value {
        json!({"openai": {
            "type": "oauth", "access": "a", "refresh": "r", "clientId": client
        }})
    }

    fn whose(sub: &str, client: &str) -> Value {
        json!({"iss": "https://issuer.test", "sub": sub, "clientId": client})
    }

    fn found(login: &Value, whose: &Value) -> Option<String> {
        owner(login.to_string().as_bytes(), whose.to_string().as_bytes())
    }

    #[test]
    fn a_login_belongs_to_who_was_checked_with_it() {
        let person = whose("a", "client");
        let known = Some("https://issuer.test|a".to_string());
        assert_eq!(found(&login("client"), &person), known);
        assert_eq!(found(&login("another"), &person), None);
        let mut two = login("client");
        two["anthropic"] = json!({"type": "api_key", "key": "made-up"});
        assert_eq!(found(&two, &person), None, "another login beside it");
        for (field, value) in [("refresh", json!("")), ("type", json!("api_key"))] {
            let mut broken = login("client");
            broken["openai"][field] = value;
            assert_eq!(found(&broken, &person), None, "{field}");
        }
        assert_eq!(found(&login("client"), &whose(" ", "client")), None);
        assert_eq!(found(&json!({}), &person), None);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Pi));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |sub: &str, client: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let stage = accounts.begin_sign_in(&id, &run).unwrap();
            for (name, file) in [
                (AUTH_FILE, login(client)),
                (PI_IDENTITY_FILE, whose(sub, client)),
            ] {
                std::fs::write(stage.join(name), file.to_string()).unwrap();
            }
            accounts.finish_sign_in(&id, &stage, Ok(()), None)
        };
        sign_in("a", "one").unwrap();
        let refused = sign_in("b", "two").unwrap_err();
        assert!(refused.contains("original Pi Agent account"), "{refused}");
        // Every sign-in registers a client of its own.
        sign_in("a", "three").unwrap();

        let launch = accounts.launch(&id).unwrap();
        let home = launch.home.to_str().unwrap().to_owned();
        assert_eq!(launch.env, [("PI_CODING_AGENT_DIR".to_string(), home)]);
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "AWS_PROFILE"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        std::fs::remove_file(launch.home.join(PI_IDENTITY_FILE)).unwrap();
        assert!(accounts.launch(&id).is_err(), "nobody can say whose it is");
    }

    /// Pi sends the account's token to a model's own address, and a model's
    /// own headers go over the ones of the login.
    #[test]
    fn a_model_with_its_own_address_or_headers_stays_behind() {
        let key = json!({"Authorization": "Bearer made-up"});
        let mut models = json!({"providers": {
            "openai": {
                "models": [
                    {"id": "kept"},
                    {"id": "sent-away", "baseUrl": "https://example.test"},
                    {"id": "on-a-key", "headers": key},
                ],
                "modelOverrides": {
                    "kept": {"name": "Kept"},
                    "on-a-key": {"headers": key},
                },
                "imageModelOverrides": {"on-a-key": {"headers": key}},
            },
            "nothing-left": {"modelOverrides": {"on-a-key": {"headers": key}}},
        }});
        clean_models(models.as_object_mut().unwrap());
        let wanted = json!({"providers": {"openai": {
            "models": [{"id": "kept"}],
            "modelOverrides": {"kept": {"name": "Kept"}},
        }}});
        assert_eq!(models, wanted);
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_logins_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("skills")).unwrap();
        std::fs::create_dir(&home).unwrap();
        for file in ["auth.json", "mcp-auth.json", "AGENTS.md", "skills/one.md"] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        let write = |name: &str, value: Value| {
            std::fs::write(own.join(name), value.to_string()).unwrap();
        };
        write(
            "mcp.json",
            json!({"mcpServers": {"docs": {"command": "docs"}}}),
        );
        write("trust.json", json!({"/work": true}));
        write(
            "settings.json",
            json!({
                "theme": "dark",
                "defaultProvider": "anthropic",
                "defaultModel": "made-up",
                "packages": ["npm:one", "./two", {"source": "../three"}],
            }),
        );
        write(
            "models.json",
            json!({"providers": {
                "mine": {"baseUrl": "https://example.test", "apiKey": "made-up-secret"},
                "openai": {"modelOverrides": {"one": {"name": "One"}}},
            }}),
        );
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        let read = |name: &str| std::fs::read_to_string(home.join(name)).unwrap();
        let json_of = |name: &str| serde_json::from_str::<Value>(&read(name)).unwrap();
        assert_eq!(read("AGENTS.md"), "theirs");
        assert_eq!(read("skills/one.md"), "theirs");
        assert_eq!(json_of("mcp.json")["mcpServers"]["docs"]["command"], "docs");
        assert_eq!(json_of("trust.json")["/work"], true);
        let settings = json_of("settings.json");
        assert_eq!(settings["theme"], "dark");
        assert!(settings.get("defaultProvider").is_none());
        assert!(settings.get("defaultModel").is_none());
        assert_eq!(settings["packages"][0], "npm:one");
        for path in [&settings["packages"][1], &settings["packages"][2]["source"]] {
            assert!(Path::new(path.as_str().unwrap()).is_absolute(), "{path}");
        }
        let models = json_of("models.json");
        assert_eq!(
            models["providers"].as_object().unwrap().len(),
            1,
            "{models}"
        );
        for left in ["auth.json", "mcp-auth.json"] {
            assert!(!home.join(left).exists(), "{left}");
        }
        setup::assert_forgotten(&home, &Pi, &[]);
    }
}
