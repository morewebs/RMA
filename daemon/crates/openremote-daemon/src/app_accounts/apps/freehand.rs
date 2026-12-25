//! Microsoft Freehand, signed in with ChatGPT. Everything it keeps is in the
//! folder `FREEHAND_HOME` names. On Windows it runs inside WSL, where the
//! account's folder on this system is reached as well.

use std::path::{Path, PathBuf};

use openremote_core::fsx::write_private;
use openremote_harness::AccountLaunch;
use serde_json::{Map, Value};

use super::provider_env::PROVIDER_ENV;
use super::{AccountApp, Asked, Custody, Identity, Login, Status, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::{merge, read_login_file, setup};
use crate::freehand::FreehandTarget;

const AUTH_FILE: &str = "auth.json";
const CONFIG: &str = "config.json";
/// The person's setup from inside WSL, kept in the account's folder.
const MIRROR: &str = ".rma-from-wsl";
/// In the mirror, the skills that all of the person's Apps read.
const SHARED_SKILLS: &str = "agents-skills";

/// Beyond the providers' own variables: what signs Freehand in another way,
/// or sends its sign-in to another service.
const REMOVED: &[&str] = &[
    "AIMLAPI_API_KEY",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "CLOUDSDK_CONFIG",
    "DASHSCOPE_API_KEY",
    "FREEHAND_AUTH_BASE",
    "FREEHAND_COPILOT_PYTHON",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "ZHIPU_API_KEY",
];

/// Settings that choose a service or a credential for it.
const LEFT_OUT: &[&str] = &[
    "active_connection",
    "api_base",
    "api_key_env",
    "auth",
    "connections",
    "gateway",
    "provider",
    "request_extra",
    "service_tier",
];

pub(super) struct Freehand;

/// Takes out what would connect the account another way.
fn clean(config: &mut Map<String, Value>) {
    let elsewhere = config.contains_key("gateway")
        || config.get("api_base").is_some_and(|base| !base.is_null())
        || config
            .get("provider")
            .is_some_and(|provider| provider != "openai-responses");
    config.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
    // It is a model of that other service.
    if elsewhere {
        config.remove("model");
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. A Freehand with a folder of its own does not read `shared`, the
/// skills of all Apps, so they come along too.
fn bring(own: &Path, shared: Option<&Path>, home: &Path) -> Vec<String> {
    let shared = shared.map(|from| setup::share_dir(from, home, "skills"));
    shared
        .into_iter()
        .chain([
            setup::share_dir(&own.join("skills"), home, "skills"),
            setup::copy_file(&own.join("AGENTS.md"), home, "AGENTS.md"),
            merge::bring_json(own, home, CONFIG, |config| {
                clean(config);
                // Without it Freehand would take a key it finds when the
                // sign-in is gone.
                config.insert("auth".into(), "chatgpt".into());
            }),
        ])
        .filter_map(Result::err)
        .collect()
}

/// Fetches the setup of a Freehand inside WSL, and brings it.
async fn bring_from_wsl(target: &FreehandTarget, home: &Path) -> Vec<String> {
    let mirror = home.join(MIRROR);
    if let Err(error) = crate::freehand::mirror_setup(target, &mirror).await {
        return vec![error];
    }
    // It stays in the account's folder, so what must not come along goes.
    let config = mirror.join(CONFIG);
    let kept = std::fs::read(&config)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Map<String, Value>>(&raw).ok())
        .and_then(|mut settings| {
            clean(&mut settings);
            serde_json::to_vec(&settings).ok()
        })
        .is_some_and(|settings| write_private(&config, &settings).is_ok());
    if !kept {
        let _ = std::fs::remove_file(&config);
    }
    bring(&mirror, Some(&mirror.join(SHARED_SKILLS)), home)
}

/// Whose login the file holds. It must be one ChatGPT login that can be
/// renewed: with two, or with a key, Freehand could run on the wrong one.
fn owner(login: &[u8]) -> Option<String> {
    let login: Value = serde_json::from_slice(login).ok()?;
    let keys = login["api_keys"].as_object();
    if keys.is_some_and(|keys| !keys.is_empty()) {
        return None;
    }
    let id = login["active"]
        .as_str()
        .filter(|id| !id.trim().is_empty())?;
    let accounts = login["accounts"].as_object()?;
    let account = accounts.get(id).filter(|_| accounts.len() == 1)?;
    let renewable = account["refresh_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty());
    (renewable && account["plan_usage"] == true).then(|| id.to_owned())
}

impl AccountApp for Freehand {
    fn id(&self) -> &str {
        crate::freehand::ID
    }

    fn name(&self) -> &str {
        crate::freehand::NAME
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    /// Codex and Pi wait for their sign-ins on the port Freehand would take,
    /// so it takes any free one.
    fn login(&self) -> Login {
        Login::Command {
            args: owned(&["login", "--no-browser", "--port", "0"]),
            opens_own_page: false,
            pastes_code: false,
        }
    }

    fn returns_here(&self) -> bool {
        true
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        let mirror = home.join(MIRROR);
        let shared = |home: PathBuf| home.join(".agents").join("skills");
        let (own, shared) = if mirror.is_dir() {
            let shared = mirror.join(SHARED_SKILLS);
            (Some(mirror), Some(shared))
        } else {
            let person = openremote_harness::paths::home_dir();
            (own_home("FREEHAND_HOME", ".freehand"), person.map(shared))
        };
        if let Some(own) = own.filter(|own| own != home) {
            warn(bring(&own, shared.as_deref(), home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[".rma-from-wsl", "config.json", "skills"]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let mut remove_env = owned(PROVIDER_ENV);
        remove_env.extend(owned(REMOVED));
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![("FREEHAND_HOME".into(), worded(home)?)],
            remove_env,
            ..Default::default()
        })
    }

    fn sign_in_launch(&self, home: &Path) -> Result<AccountLaunch, String> {
        let mut launch = self.launch(home, None)?;
        // Python keeps the link to itself until the end otherwise.
        launch.env.push(("PYTHONUNBUFFERED".into(), "1".into()));
        Ok(launch)
    }

    fn credential_files(&self) -> &[&str] {
        &[AUTH_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .and_then(|login| owner(&login))
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't tell who signed in to Freehand. Try again.".into())
    }

    /// The files say who it is. Before a chat starts is also when the setup
    /// of a Freehand inside WSL can be fetched, which only WSL can read.
    fn status<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, Status>> {
        let Program::Freehand(target) = program else {
            return None;
        };
        if !target.is_wsl() {
            let _ = std::fs::remove_dir_all(home.join(MIRROR));
            return None;
        }
        Some(Box::pin(async move {
            warn(bring_from_wsl(target, home).await);
            Ok(self
                .identity(home)
                .map_or(Status::SignedOut, Status::SignedIn))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn login(id: &str) -> Value {
        json!({"active": id, "accounts": {id: {
            "subject": id,
            "email": "someone@example.test",
            "access_token": "made-up",
            "refresh_token": "made-up",
            "plan_usage": true,
        }}})
    }

    fn whose(login: &Value) -> Option<String> {
        owner(login.to_string().as_bytes())
    }

    #[test]
    fn only_one_renewable_chatgpt_login_says_who_it_is() {
        assert_eq!(whose(&login("a")).as_deref(), Some("a"));
        let mut none_saved = login("a");
        none_saved["api_keys"] = json!({});
        assert_eq!(whose(&none_saved).as_deref(), Some("a"));

        let mut with_key = login("a");
        with_key["api_keys"] = json!({"OPENAI_API_KEY": "made-up"});
        let mut two = login("a");
        two["accounts"]["b"] = login("b")["accounts"]["b"].clone();
        let mut other = login("a");
        other["active"] = json!("b");
        let mut spent = login("a");
        spent["accounts"]["a"]["refresh_token"] = json!("");
        let mut no_plan = login("a");
        no_plan["accounts"]["a"]["plan_usage"] = json!(false);
        let nobody = json!({"active": null, "accounts": {}});
        for login in [with_key, two, other, spent, no_plan, nobody] {
            assert_eq!(whose(&login), None);
        }
        assert_eq!(owner(b"not json"), None);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Freehand));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |who: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let stage = accounts.begin_sign_in(&id, &run).unwrap();
            std::fs::write(stage.join(AUTH_FILE), login(who).to_string()).unwrap();
            accounts.finish_sign_in(&id, &stage, Ok(()), None)
        };
        sign_in("a").unwrap();
        assert!(sign_in("b").unwrap_err().contains("original Freehand"));
        sign_in("a").unwrap();

        let launch = accounts.launch(&id).unwrap();
        let home = launch.home.to_str().unwrap().to_owned();
        assert_eq!(launch.env, [("FREEHAND_HOME".to_owned(), home)]);
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GITHUB_TOKEN"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        std::fs::remove_file(launch.home.join(AUTH_FILE)).unwrap();
        assert!(accounts.launch(&id).is_err(), "its login is gone");
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let [own, shared, home] = ["own", "shared", "home"].map(|name| dir.path().join(name));
        for folder in [&own.join("skills").join("review"), &shared.join("test")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("SKILL.md"), "theirs").unwrap();
        }
        std::fs::create_dir(&home).unwrap();
        for file in ["auth.json", "AGENTS.md"] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        let config = json!({
            "provider": "anthropic",
            "model": "made-up-model",
            "api_base": "https://example.test",
            "api_key_env": "MADE_UP",
            "auth": "api_key",
            "gateway": {"url": "https://example.test"},
            "connections": {"mine": {}},
            "theme": "dark",
            "mcp_servers": {"docs": {"command": "docs"}},
        });
        std::fs::write(own.join(CONFIG), config.to_string()).unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, Some(&shared), &home), Vec::<String>::new());
        }
        for file in [
            "AGENTS.md",
            "skills/review/SKILL.md",
            "skills/test/SKILL.md",
        ] {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        assert!(!home.join("auth.json").exists());
        let brought = std::fs::read(home.join(CONFIG)).unwrap();
        let brought: Value = serde_json::from_slice(&brought).unwrap();
        let wanted = json!({
            "auth": "chatgpt",
            "theme": "dark",
            "mcp_servers": {"docs": {"command": "docs"}},
        });
        assert_eq!(brought, wanted);
        std::fs::create_dir_all(home.join(MIRROR).join(SHARED_SKILLS)).unwrap();
        setup::assert_forgotten(&home, &Freehand, &[]);
    }

    #[tokio::test]
    async fn a_freehand_inside_wsl_is_the_account_its_files_name() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let inside = Program::Freehand(FreehandTarget::Wsl {
            wsl: home.join("no-such-program"),
            binary: "/usr/bin/freehand".into(),
        });
        // Its setup can't be fetched here. The account runs without it.
        let ask = Freehand.status(home, &inside).unwrap();
        assert_eq!(ask.await, Ok(Status::SignedOut));
        std::fs::write(home.join(AUTH_FILE), login("a").to_string()).unwrap();
        let ask = Freehand.status(home, &inside).unwrap();
        assert_eq!(ask.await, Ok(Status::SignedIn(Identity::Known("a".into()))));

        std::fs::create_dir(home.join(MIRROR)).unwrap();
        let here = Program::Freehand(FreehandTarget::Unavailable);
        assert!(Freehand.status(home, &here).is_none(), "the files say it");
        assert!(!home.join(MIRROR).exists());
    }

    #[test]
    fn a_model_of_the_persons_own_openai_service_comes_along() {
        let mut config = Map::new();
        config.insert("model".into(), "made-up-model".into());
        config.insert("provider".into(), "openai-responses".into());
        clean(&mut config);
        assert_eq!(Value::Object(config), json!({"model": "made-up-model"}));
    }
}
