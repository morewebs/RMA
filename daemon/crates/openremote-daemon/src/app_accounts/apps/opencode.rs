//! OpenCode, signed in with ChatGPT. It keeps its login in a database with
//! its chats, so each account has a database of its own, and only OpenCode's
//! commands say who is signed in there. Its settings are in a folder of their
//! own (`~/.config/opencode`). They can name other providers, their keys and
//! other addresses, so each account has a settings folder without those.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use openremote_core::fsx::{create_private_dir, write_private};
use openremote_harness::{AccountLaunch, ModelDescriptor};
use openremote_opencode::account;
use serde_json::Value;

use super::provider_env::PROVIDER_ENV;
use super::{
    AccountApp, Asked, Custody, Identity, Login, Status, cli, own_home, owned, served_by, warn,
    worded,
};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::setup::{self, digest};
use crate::registry::version_at_least;

const DATABASE: &str = "opencode.db";
/// Where the account's commands look for OpenCode's data. A database being
/// made or updated takes in the logins and chats an older OpenCode left in
/// the data folder. There are none in this one.
const DATA: &str = "data";
/// The account's settings folder.
const CONFIG: &str = "config";
/// What OpenCode reads in a settings folder besides the settings.
const FOLDERS: [&str; 13] = [
    "agent", "agents", "command", "commands", "mode", "modes", "plugin", "plugins", "skill",
    "skills", "themes", "tool", "tools",
];
/// The provider the ChatGPT login is for.
const PROVIDER: &str = "openai";
/// A command starts a server of its own, which can take a while.
const LIMIT: Duration = Duration::from_secs(45);

pub(super) struct OpenCode;

/// The person's settings folder.
fn own() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|dir| !dir.is_empty());
    match set("XDG_CONFIG_HOME") {
        Some(config) if set("OPENCODE_CONFIG_DIR").is_none() => {
            Some(PathBuf::from(config).join("opencode"))
        }
        _ => own_home("OPENCODE_CONFIG_DIR", ".config/opencode"),
    }
}

/// Brings the person's setup into the account, and writes its settings, which
/// are RMA's to write. An account never runs without them: they are what holds
/// it to its login, and what the person forbids has to stay forbidden.
fn bring(own: Option<&Path>, home: &Path) -> Result<(), String> {
    let config = home.join(CONFIG);
    create_private_dir(&config).map_err(|_| "Couldn't prepare the OpenCode account.")?;
    if let Some(own) = own {
        let folders = FOLDERS.map(|name| setup::link_dir(&own.join(name), &config, name));
        let rules = setup::copy_file(&own.join("AGENTS.md"), &config, "AGENTS.md");
        let failed = folders.into_iter().chain([rules]).filter_map(Result::err);
        warn(failed.collect());
    }
    for (first, name) in [true, false].into_iter().zip(account::FILES) {
        let to = config.join(name);
        let theirs = own.map(|own| own.join(name));
        let text = match theirs.as_ref().map(fs::read) {
            Some(Ok(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
            Some(Err(error)) if error.kind() != ErrorKind::NotFound => {
                return Err(format!("Couldn't read your OpenCode {name}: {error}"));
            }
            _ if first => String::new(),
            _ => {
                if to.symlink_metadata().is_ok() {
                    fs::remove_file(&to)
                        .map_err(|error| format!("Couldn't take out the old {name}: {error}"))?;
                }
                continue;
            }
        };
        let folder = own.unwrap_or(&config);
        let settings = account::settings(&text, folder).ok_or_else(|| {
            format!("RMA can't read your OpenCode {name}. Fix the file to use this account.")
        })?;
        // A chat that runs reads them again when they change.
        if fs::read(&to).is_ok_and(|now| now == settings.as_bytes()) {
            continue;
        }
        write_private(&to, settings.as_bytes())
            .map_err(|error| format!("Couldn't write the account's {name}: {error}"))?;
    }
    Ok(())
}

/// Who `auth export` says is signed in. It has every login with its tokens,
/// so none of it may reach a log or an error.
fn signed_in(logins: &[Value]) -> Status {
    let mut logins = logins
        .iter()
        .filter(|login| login["integrationID"] == PROVIDER);
    // The one in use is marked, and is the last one when none is.
    let used = logins
        .clone()
        .find(|login| login["active"] == true)
        .or_else(|| logins.next_back());
    let Some(used) = used else {
        return Status::SignedOut;
    };
    let word = |name: &str| {
        let word = used["value"]["metadata"][name].as_str()?.trim();
        (!word.is_empty()).then_some(word)
    };
    let identity = word("email")
        .map(|email| format!("email:{}", digest(email.to_lowercase().as_bytes())))
        .or_else(|| word("orgID").map(|id| format!("org:{id}")));
    // Versions that keep no address name nobody.
    Status::SignedIn(identity.map_or(Identity::Unavailable, Identity::Known))
}

impl OpenCode {
    async fn logins(&self, home: &Path, program: &Program) -> Result<Vec<Value>, String> {
        let launch = self.sign_in_launch(home)?;
        let export = ["auth", "export", "--standalone"];
        let answer = program.run(&launch, &export, LIMIT).await?;
        if !answer.ok {
            return Err("OpenCode didn't say who is signed in.".into());
        }
        serde_json::from_str(&answer.stdout)
            .map_err(|_| "OpenCode's answer could not be read.".to_string())
    }

    async fn sign_out_all(&self, home: &Path, program: &Program) -> Result<(), String> {
        let launch = self.sign_in_launch(home)?;
        for login in self.logins(home, program).await? {
            let (Some(provider), Some(id)) =
                (login["integrationID"].as_str(), login["id"].as_str())
            else {
                continue;
            };
            let logout = ["auth", "logout", provider, id, "--standalone"];
            // Whether it worked is asked below.
            let _ = program.run(&launch, &logout, LIMIT).await?;
        }
        if self.logins(home, program).await?.is_empty() {
            Ok(())
        } else {
            Err("OpenCode is still signed in.".into())
        }
    }
}

impl AccountApp for OpenCode {
    fn id(&self) -> &str {
        "opencode"
    }

    fn name(&self) -> &str {
        "OpenCode"
    }

    fn custody(&self) -> Custody {
        Custody::InPlace
    }

    fn login(&self) -> Login {
        Login::Command {
            args: owned(&[
                "auth",
                "login",
                PROVIDER,
                "--method",
                "chatgpt-token-sharing",
                // Last: older versions take it from the command itself. Without
                // it the login would go to the person's own OpenCode.
                "--standalone",
            ]),
            opens_own_page: false,
            pastes_code: false,
        }
    }

    fn returns_here(&self) -> bool {
        true
    }

    /// The first version that signs in with ChatGPT and can say who did.
    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        version
            .is_some_and(|version| !version_at_least(version, (2, 0, 20)))
            .then(|| "Update OpenCode to add accounts.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        let own = own().filter(|own| *own != home.join(CONFIG));
        bring(own.as_deref(), home)
    }

    fn brought(&self) -> &[&str] {
        &[
            "config/AGENTS.md",
            "config/agent",
            "config/agents",
            "config/command",
            "config/commands",
            "config/mode",
            "config/modes",
            "config/opencode.json",
            "config/opencode.jsonc",
            "config/plugin",
            "config/plugins",
            "config/skill",
            "config/skills",
            "config/themes",
            "config/tool",
            "config/tools",
        ]
    }

    /// A chat runs `opencode serve`, which is a server of its own and does
    /// not know `--standalone`.
    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let mut remove_env = owned(PROVIDER_ENV);
        remove_env.extend(owned(&[
            "OPENCODE_AUTH_CONTENT",
            // A settings file of the person's, read after the account's.
            "OPENCODE_CONFIG",
            // It goes before the password RMA gives the chat's server.
            "OPENCODE_PASSWORD",
        ]));
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("OPENCODE_DB".into(), worded(&home.join(DATABASE))?),
                ("OPENCODE_CONFIG_DIR".into(), worded(&home.join(CONFIG))?),
            ],
            remove_env,
            ..Default::default()
        })
    }

    fn sign_in_launch(&self, home: &Path) -> Result<AccountLaunch, String> {
        let data = home.join(DATA);
        create_private_dir(&data).map_err(|_| "Couldn't prepare the OpenCode account.")?;
        let mut launch = self.launch(home, None)?;
        launch.env.push(("XDG_DATA_HOME".into(), worded(&data)?));
        Ok(launch)
    }

    /// The database has the account's chats too, so OpenCode takes the login
    /// out of it (`sign_out`).
    fn credential_files(&self) -> &[&str] {
        &[]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        if home.join(DATABASE).is_file() {
            Ok(Identity::AskApp)
        } else {
            Err("Nobody is signed in to OpenCode.".into())
        }
    }

    fn status<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, Status>> {
        Some(Box::pin(async move {
            if self.identity(home).is_err() {
                return Ok(Status::SignedOut);
            }
            self.logins(home, program)
                .await
                .map(|logins| signed_in(&logins))
        }))
    }

    fn sign_out<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, ()>> {
        Some(Box::pin(async move {
            if self.identity(home).is_err() {
                return Ok(());
            }
            self.sign_out_all(home, program).await
        }))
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
            let launch = self.sign_in_launch(&launch.home)?;
            let models = openremote_opencode::models_on(cli(program)?, Some(&launch))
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

    fn login(provider: &str, email: &str, active: bool) -> Value {
        json!({
            "id": "cred", "integrationID": provider, "label": "made up", "active": active,
            "value": {"type": "oauth", "access": "a", "refresh": "r", "metadata": {"email": email}},
        })
    }

    #[test]
    fn the_login_in_use_says_who_it_is() {
        let person = |email| signed_in(&[login(PROVIDER, email, true)]);
        assert_eq!(person("One@Example.test"), person(" one@example.test"));
        assert_ne!(person("one@example.test"), person("two@example.test"));
        let Status::SignedIn(Identity::Known(id)) = person("one@example.test") else {
            panic!("nobody was found");
        };
        assert!(!id.contains("example.test"), "the address is not kept");

        let one = person("one@example.test");
        let two = login(PROVIDER, "two@example.test", false);
        let used = login(PROVIDER, "one@example.test", true);
        assert_eq!(signed_in(&[used, two.clone()]), one);
        let before = login(PROVIDER, "one@example.test", false);
        assert_eq!(signed_in(&[before, two]), person("two@example.test"));

        assert_eq!(person(""), Status::SignedIn(Identity::Unavailable));
        assert_eq!(signed_in(&[]), Status::SignedOut);
        let other = login("anthropic", "one@example.test", true);
        assert_eq!(signed_in(&[other]), Status::SignedOut);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(OpenCode));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |email: &str| {
            let run = uuid::Uuid::new_v4().to_string();
            let home = accounts.begin_sign_in(&id, &run).unwrap();
            std::fs::write(home.join(DATABASE), "made up").unwrap();
            let found = signed_in(&[login(PROVIDER, email, true)]);
            accounts.finish_sign_in(&id, &home, Ok(()), Some(Ok(found)))
        };
        sign_in("one@example.test").unwrap();
        let launch = accounts.launch(&id).unwrap();
        let database = launch.home.join(DATABASE);
        let config = launch.home.join(CONFIG);
        let named = [("OPENCODE_DB", &database), ("OPENCODE_CONFIG_DIR", &config)]
            .map(|(name, path)| (name.to_string(), worded(path).unwrap()));
        assert_eq!(launch.env, named, "only the account's own settings");
        assert!(config.join("opencode.json").is_file());
        assert!(launch.args.is_empty() && launch.secret.is_none());
        for name in [
            "OPENAI_API_KEY",
            "OPENCODE_API_KEY",
            "OPENCODE_PASSWORD",
            "OPENCODE_CONFIG",
        ] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        // The driver sets this one before the account's are applied.
        let password = "OPENCODE_SERVER_PASSWORD";
        assert!(!launch.remove_env.iter().any(|gone| gone == password));

        let refused = sign_in("two@example.test").unwrap_err();
        assert!(refused.contains("different account"), "{refused}");
        assert!(accounts.launch(&id).is_err());
        assert!(database.is_file(), "its chats stay");
        sign_in("one@example.test").unwrap();
        assert!(accounts.launch(&id).is_ok());
    }

    #[test]
    fn the_persons_setup_comes_along_without_their_providers() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        fs::create_dir_all(own.join("skills/one")).unwrap();
        fs::write(own.join("AGENTS.md"), "be brief").unwrap();
        let written = |name: &str| -> Value {
            serde_json::from_slice(&fs::read(home.join(CONFIG).join(name)).unwrap()).unwrap()
        };
        bring(Some(&own), &home).unwrap();
        assert_eq!(
            written("opencode.json"),
            json!({"enabled_providers": ["openai"]}),
            "it holds without settings of theirs"
        );
        assert!(!home.join(CONFIG).join("opencode.jsonc").exists());

        let theirs = r#"{
            // Theirs.
            "enabled_providers": ["anthropic"],
            "provider": {"anthropic": {"options": {"apiKey": "made-up"}}},
            "model": "anthropic/m", "permission": {"bash": "deny"},
        }"#;
        for name in account::FILES {
            fs::write(own.join(name), theirs).unwrap();
        }
        bring(Some(&own), &home).unwrap();
        for name in account::FILES {
            let kept = json!({"enabled_providers": ["openai"], "permission": {"bash": "deny"}});
            assert_eq!(written(name), kept, "{name}");
            assert_eq!(fs::read_to_string(own.join(name)).unwrap(), theirs);
        }
        let config = home.join(CONFIG);
        assert!(config.join("skills/one").is_dir());
        assert!(config.join("AGENTS.md").is_file());

        fs::remove_file(own.join("opencode.jsonc")).unwrap();
        bring(Some(&own), &home).unwrap();
        assert!(!config.join("opencode.jsonc").exists());
        // What they forbid is in there, so it is not left out quietly.
        fs::write(own.join("opencode.json"), "{ not JSON").unwrap();
        let refused = bring(Some(&own), &home).unwrap_err();
        assert!(refused.contains("opencode.json"), "{refused}");
        setup::assert_forgotten(&home, &OpenCode, &[]);
    }

    /// OpenCode imports `opencode/auth.json` of the data folder into a new
    /// database.
    #[test]
    fn an_older_login_is_not_taken_into_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let launch = OpenCode.sign_in_launch(dir.path()).unwrap();
        let data = launch.env.iter().find(|(name, _)| name == "XDG_DATA_HOME");
        let data = Path::new(&data.unwrap().1);
        assert!(data.starts_with(dir.path()));
        assert_eq!(std::fs::read_dir(data).unwrap().count(), 0);
        let Login::Command { args, .. } = OpenCode.login() else {
            panic!("OpenCode signs in with its own command");
        };
        assert!(args.iter().any(|arg| arg == "--standalone"));
    }
}
