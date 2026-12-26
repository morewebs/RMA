//! Claude Code. It signs in and out by itself, in the folder
//! `CLAUDE_CONFIG_DIR` names, and RMA never opens its login: who is signed in
//! comes from `claude auth status`, and which account that is from
//! `.claude.json`, which has no token in it. On macOS the login is in the
//! Keychain, under a name made from the exact path of the folder.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use openremote_claude::account;
use openremote_core::fsx::write_private;
use openremote_harness::AccountLaunch;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{AccountApp, Asked, Custody, Identity, Login, Status, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;
use crate::app_accounts::{merge, setup};
use crate::plugin_runtime::scope::is_link;
use crate::registry::version_at_least;

/// Claude Code's own notes: who is signed in, MCP servers, trusted folders.
const STATE: &str = ".claude.json";
/// The login outside macOS. Only ever erased, after Claude Code signed out.
const LOGIN_FILE: &str = ".credentials.json";
/// The path the account signed in with, letter for letter.
const PATH_FILE: &str = ".rma-config-dir";
const INSTRUCTIONS: &str = "CLAUDE.md";
/// It grows with every project.
const MAX_STATE: u64 = 64 * 1024 * 1024;
/// Claude Code may be renewing the login, and ending it then could lose it.
const LIMIT: Duration = Duration::from_secs(25);
/// Claude Code takes a lock older than this for one left behind.
const LOCK_AGE: Duration = Duration::from_secs(10);

/// Marks a project's entry while the file is merged.
const PROJECT: &str = "project:";
/// What comes along of a project: whether its folder is trusted, and its MCP
/// servers.
const PROJECT_SETUP: [&str; 5] = [
    "disabledMcpjsonServers",
    "enabledMcpjsonServers",
    "hasClaudeMdExternalIncludesApproved",
    "hasTrustDialogAccepted",
    "mcpServers",
];

pub(super) struct Claude;

#[derive(Deserialize)]
struct State {
    #[serde(rename = "oauthAccount")]
    account: Option<Person>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    account_uuid: Option<String>,
    organization_uuid: Option<String>,
}

/// One person can be in several organizations, each with a plan of its own.
fn who(state: State) -> Option<String> {
    let person = state.account?;
    let word = |word: Option<String>| word.filter(|word| !word.trim().is_empty());
    let (account, organization) = (word(person.account_uuid)?, word(person.organization_uuid)?);
    Some(format!("{account}:{organization}"))
}

/// `None` when there is no such file, or it can't be read.
fn read_state(home: &Path) -> Option<State> {
    let path = home.join(STATE);
    for _ in 0..3 {
        let found = fs::symlink_metadata(&path).ok()?;
        if !found.is_file() || found.len() > MAX_STATE {
            return None;
        }
        let read = fs::read(&path).ok();
        if let Some(state) = read.and_then(|raw| serde_json::from_slice(&raw).ok()) {
            return Some(state);
        }
        // Claude Code may be writing it.
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

/// The lock Claude Code takes to write its notes, so neither loses what the
/// other wrote.
struct StateLock(PathBuf);

impl StateLock {
    fn take(home: &Path) -> Result<Self, String> {
        let path = home.join(format!("{STATE}.lock"));
        for _ in 0..12 {
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
            let age = fs::metadata(&path)
                .and_then(|lock| lock.modified())
                .ok()
                .and_then(|at| SystemTime::now().duration_since(at).ok());
            if age.is_some_and(|age| age > LOCK_AGE) {
                let _ = fs::remove_dir(&path);
            } else {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        Err("Claude Code is using its settings, so yours come along later.".into())
    }
}

impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

fn same_folder(one: &Path, other: &Path) -> bool {
    one == other
        || one
            .canonicalize()
            .is_ok_and(|one| other.canonicalize().is_ok_and(|other| one == other))
}

/// The path Claude Code is given for the folder: the one it signed in with,
/// while that still leads here. Another spelling is another Keychain entry.
fn config_dir(home: &Path) -> Result<String, String> {
    let file = home.join(PATH_FILE);
    if let Ok(saved) = fs::read_to_string(&file) {
        if Path::new(&saved).is_absolute() && same_folder(Path::new(&saved), home) {
            return Ok(saved);
        }
    }
    let failed = "Couldn't prepare the Claude Code account.";
    let path = worded(&std::path::absolute(home).map_err(|_| failed)?)?;
    if home.is_dir() {
        write_private(&file, path.as_bytes()).map_err(|_| failed)?;
    }
    Ok(path)
}

/// Puts what has to be merged one by one at the top of the file. An empty
/// entry of a project is one Claude Code fills in for every project, and says
/// the same as none.
fn spread(mut state: Value) -> Value {
    let Some(file) = state.as_object_mut() else {
        return state;
    };
    match file.remove("projects") {
        Some(Value::Object(projects)) => {
            for (path, mut project) in projects {
                if let Some(project) = project.as_object_mut() {
                    project.retain(|name, value| {
                        let empty = match value {
                            Value::Null | Value::Bool(false) => true,
                            Value::Array(list) => list.is_empty(),
                            Value::Object(entries) => entries.is_empty(),
                            _ => false,
                        };
                        !(empty && PROJECT_SETUP.contains(&name.as_str()))
                    });
                }
                file.insert(format!("{PROJECT}{path}"), project);
            }
        }
        Some(other) => {
            file.insert("projects".into(), other);
        }
        None => {}
    }
    state
}

fn gather(mut state: Value) -> Value {
    let Some(file) = state.as_object_mut() else {
        return state;
    };
    let mut projects = Map::new();
    for (name, value) in std::mem::take(file) {
        match name.strip_prefix(PROJECT) {
            Some(path) => projects.insert(path.to_owned(), value),
            None => file.insert(name, value),
        };
    }
    if !projects.is_empty() {
        file.insert("projects".into(), Value::Object(projects));
    }
    state
}

/// Only what is named here comes along, so whose login it is never does.
fn keep_setup(file: &mut Map<String, Value>) {
    file.retain(|name, value| {
        if !name.starts_with(PROJECT) {
            return name == "mcpServers";
        }
        value.as_object_mut().is_some_and(|project| {
            project.retain(|name, _| PROJECT_SETUP.contains(&name.as_str()));
            !project.is_empty()
        })
    });
}

fn bring_state(own: &Path, home: &Path) -> Result<(), String> {
    let _lock = StateLock::take(home)?;
    merge::bring_json_as(own, home, STATE, spread, keep_setup, gather)
}

/// The line that has Claude Code read the person's instructions too. `user`
/// is their home folder.
fn import_line(own: &Path, user: Option<&Path>) -> Option<String> {
    if user.is_some_and(|user| own == user.join(".claude")) {
        return Some(format!("@~/.claude/{INSTRUCTIONS}"));
    }
    let path = std::path::absolute(own.join(INSTRUCTIONS)).ok()?;
    // A backslash is for a space in the path, on Windows too.
    let path = path.to_str()?.replace('\\', "/").replace(' ', "\\ ");
    Some(format!("@{path}"))
}

fn import_instructions(own: &Path, home: &Path) -> Result<(), String> {
    let to = home.join(INSTRUCTIONS);
    if is_link(&to) || !own.join(INSTRUCTIONS).is_file() {
        return Ok(());
    }
    let failed = || format!("Couldn't bring your {INSTRUCTIONS} into the account.");
    let user = openremote_harness::paths::home_dir();
    let line = import_line(own, user.as_deref()).ok_or_else(failed)?;
    let here = match fs::read_to_string(&to) {
        Ok(here) => here,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(_) => return Err(failed()),
    };
    if here.lines().any(|here| here.trim() == line) {
        return Ok(());
    }
    let text = if here.is_empty() {
        format!("{line}\n")
    } else {
        format!("{line}\n\n{here}")
    };
    write_private(&to, text.as_bytes()).map_err(|_| failed())
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. `state` is the folder of their `.claude.json`.
fn bring(own: &Path, state: &Path, home: &Path) -> Vec<String> {
    let folders = ["rules", "skills", "commands", "agents", "output-styles"];
    folders
        .map(|name| setup::link_dir(&own.join(name), home, name))
        .into_iter()
        .chain([
            import_instructions(own, home),
            merge::bring_json(own, home, "settings.json", account::clean_settings),
            bring_state(state, home),
        ])
        .filter_map(Result::err)
        .collect()
}

/// What `claude auth status` answers.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    SignedIn,
    SignedOut,
    /// With a key, or at another service: an organization's settings go
    /// before the account.
    AnotherWay,
}

/// `None` when it can't be read, or is about another folder.
fn said(answer: &str, home: &Path) -> Option<Said> {
    // A notice can come before it.
    let answer: Value = serde_json::from_str(answer.get(answer.find('{')?..)?.trim()).ok()?;
    if let Some(folder) = answer["configDirectory"].as_str() {
        if !same_folder(Path::new(folder), home) {
            return None;
        }
    }
    if !answer["loggedIn"].as_bool()? {
        return Some(Said::SignedOut);
    }
    let own = answer["authMethod"] == "claude.ai" && answer["apiProvider"] == "firstParty";
    Some(if own {
        Said::SignedIn
    } else {
        Said::AnotherWay
    })
}

impl Claude {
    async fn ask(&self, home: &Path, program: &Program) -> Result<Said, String> {
        let launch = self.sign_in_launch(home)?;
        // Signed out, it answers and still ends with an error.
        let answer = program.run(&launch, &["auth", "status"], LIMIT).await?;
        said(&answer.stdout, home).ok_or_else(|| "Claude Code didn't say who is signed in.".into())
    }
}

/// So that the next sign-in has to say whose it is.
fn forget_person(home: &Path) -> Result<(), String> {
    let path = home.join(STATE);
    if !path.exists() {
        return Ok(());
    }
    let failed = "Couldn't clear who was signed in to Claude Code.";
    let _lock = StateLock::take(home).map_err(|_| failed)?;
    let raw = fs::read(&path).map_err(|_| failed)?;
    let mut state: Value = serde_json::from_slice(&raw).map_err(|_| failed)?;
    let person = state
        .as_object_mut()
        .and_then(|state| state.remove("oauthAccount"));
    if person.is_none() {
        return Ok(());
    }
    let state = serde_json::to_vec_pretty(&state).map_err(|_| failed)?;
    write_private(&path, &state).map_err(|_| failed.into())
}

impl AccountApp for Claude {
    fn id(&self) -> &str {
        "claude"
    }

    fn name(&self) -> &str {
        "Claude Code"
    }

    fn custody(&self) -> Custody {
        Custody::InPlace
    }

    fn login(&self) -> Login {
        Login::Command {
            args: owned(&["auth", "login"]),
            opens_own_page: false,
            pastes_code: true,
        }
    }

    /// The first version that keeps the logins of two folders apart on macOS.
    fn unsupported(&self, version: Option<&str>) -> Option<String> {
        version
            .is_some_and(|version| !version_at_least(version, (2, 1, 326)))
            .then(|| "Update Claude Code to add accounts.".into())
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        let own = own_home("CLAUDE_CONFIG_DIR", ".claude");
        // Beside `.claude`, and inside a folder the variable names.
        let state = own_home("CLAUDE_CONFIG_DIR", "");
        if let Some((own, state)) = own.zip(state).filter(|(own, _)| !same_folder(own, home)) {
            warn(bring(&own, &state, home));
        }
        Ok(())
    }

    fn brought(&self) -> &[&str] {
        &[
            ".claude.json",
            "agents",
            "commands",
            "output-styles",
            "rules",
            "settings.json",
            "skills",
        ]
    }

    /// The driver adds the settings that go with it, to the ones a chat has.
    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let folder = config_dir(home)?;
        let profiles = worded(&Path::new(&folder).join("anthropic"))?;
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("CLAUDE_CONFIG_DIR".into(), folder),
                ("ANTHROPIC_CONFIG_DIR".into(), profiles),
            ],
            remove_env: owned(&account::unset_env()),
            ..Default::default()
        })
    }

    fn sign_in_launch(&self, home: &Path) -> Result<AccountLaunch, String> {
        let mut launch = self.launch(home, None)?;
        let settings = Value::Object(account::settings(&launch));
        launch.args = vec!["--settings".into(), settings.to_string()];
        Ok(launch)
    }

    fn credential_files(&self) -> &[&str] {
        &[LOGIN_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_state(home)
            .and_then(who)
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't tell who signed in to Claude Code. Try again.".into())
    }

    fn status<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, Status>> {
        Some(Box::pin(async move {
            match self.ask(home, program).await? {
                Said::SignedIn => self.identity(home).map(Status::SignedIn),
                Said::SignedOut => Ok(Status::SignedOut),
                Said::AnotherWay => Err("Claude Code is signed in another way here.".into()),
            }
        }))
    }

    /// Claude Code says them itself, so its login stays closed.
    fn reports_usage(&self) -> bool {
        true
    }

    fn sign_out<'a>(&'a self, home: &'a Path, program: &'a Program) -> Option<Asked<'a, ()>> {
        Some(Box::pin(async move {
            let launch = self.sign_in_launch(home)?;
            let left = program.run(&launch, &["auth", "logout"], LIMIT).await?;
            match self.ask(home, program).await? {
                Said::SignedOut => {}
                // Its answer is about the other way then.
                Said::AnotherWay if left.ok => {}
                _ => return Err("Claude Code is still signed in.".into()),
            }
            forget_person(home)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::{AppAccounts, histories};
    use serde_json::json;
    use std::sync::Arc;

    fn person(account: &str, organization: &str) -> Value {
        json!({"oauthAccount": {
            "accountUuid": account,
            "organizationUuid": organization,
            "emailAddress": "made-up@example.test",
        }})
    }

    fn write(folder: &Path, name: &str, value: &Value) {
        fs::write(folder.join(name), value.to_string()).unwrap();
    }

    fn read(folder: &Path, name: &str) -> Value {
        serde_json::from_slice(&fs::read(folder.join(name)).unwrap()).unwrap()
    }

    #[test]
    fn the_account_and_the_organization_say_who_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let found = || Claude.identity(dir.path()).ok();
        assert_eq!(found(), None);
        write(dir.path(), STATE, &person("a", "o"));
        assert_eq!(found(), Some(Identity::Known("a:o".into())));
        for nobody in [person("a", " "), person("", "o"), json!({"projects": {}})] {
            write(dir.path(), STATE, &nobody);
            assert_eq!(found(), None, "{nobody}");
        }
        fs::write(dir.path().join(STATE), "half a fi").unwrap();
        assert_eq!(found(), None);
    }

    #[test]
    fn only_the_accounts_own_login_counts_as_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let answer = |signed_in: bool, method: &str, service: &str| {
            json!({
                "loggedIn": signed_in, "authMethod": method, "apiProvider": service,
                "configDirectory": dir.path(),
            })
        };
        let heard = |answer: &Value| said(&answer.to_string(), dir.path());
        let own = answer(true, "claude.ai", "firstParty");
        assert_eq!(heard(&own), Some(Said::SignedIn));
        assert_eq!(
            said(&format!("A notice\n{own:#}\n"), dir.path()),
            Some(Said::SignedIn)
        );
        let out = answer(false, "none", "firstParty");
        assert_eq!(heard(&out), Some(Said::SignedOut));
        for (method, service) in [
            ("api_key", "firstParty"),
            ("api_key_helper", "firstParty"),
            ("oauth_token", "firstParty"),
            ("third_party", "bedrock"),
        ] {
            let other = answer(true, method, service);
            assert_eq!(heard(&other), Some(Said::AnotherWay), "{method}");
        }
        let mut elsewhere = own;
        elsewhere["configDirectory"] = json!("/somewhere/else");
        assert_eq!(heard(&elsewhere), None);
        assert_eq!(said("no answer", dir.path()), None);
        assert_eq!(said("{}", dir.path()), None);
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Claude));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let sign_in = |who: &Value| {
            let run = uuid::Uuid::new_v4().to_string();
            let home = accounts.begin_sign_in(&id, &run).unwrap();
            write(&home, STATE, who);
            let answer = Claude.identity(&home).map(Status::SignedIn);
            accounts.finish_sign_in(&id, &home, Ok(()), Some(answer))
        };
        sign_in(&person("a", "o")).unwrap();
        let home = accounts.resolve(&id).unwrap();
        // A folder in its place: whatever opened it would fail.
        fs::create_dir(home.join(LOGIN_FILE)).unwrap();

        let launch = accounts.launch(&id).unwrap();
        let folder = std::path::absolute(&home).unwrap();
        let folder = folder.to_str().unwrap().to_owned();
        assert_eq!(launch.env[0], ("CLAUDE_CONFIG_DIR".into(), folder));
        assert_eq!(launch.env[1].0, "ANTHROPIC_CONFIG_DIR");
        assert!(Path::new(&launch.env[1].1).starts_with(&home));
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        let chats = histories(dir.path());
        assert!(chats.contains(&("claude".into(), home.clone(), id.clone(), "Work".into())));

        // The same person in another organization is another account.
        let refused = sign_in(&person("a", "other")).unwrap_err();
        assert!(refused.contains("signed in to a different account"));
        assert!(accounts.launch(&id).is_err());
        assert_eq!(accounts.sign_outs_due(), [id]);
    }

    #[test]
    fn its_commands_have_every_other_way_in_blank() {
        let dir = tempfile::tempdir().unwrap();
        let launch = Claude.sign_in_launch(dir.path()).unwrap();
        assert_eq!(launch.args[0], "--settings");
        let settings: Value = serde_json::from_str(&launch.args[1]).unwrap();
        assert_eq!(settings["apiKeyHelper"], "");
        assert_eq!(settings["env"]["ANTHROPIC_API_KEY"], "");
        assert_eq!(settings["env"]["CLAUDE_CONFIG_DIR"], launch.env[0].1);
    }

    #[test]
    fn the_path_it_signed_in_with_is_kept_while_it_leads_there() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir(&home).unwrap();
        let first = config_dir(&home).unwrap();
        assert_eq!(fs::read_to_string(home.join(PATH_FILE)).unwrap(), first);

        let spelled = dir.path().join("home").join("..").join("home");
        let spelled = spelled.to_str().unwrap();
        fs::write(home.join(PATH_FILE), spelled).unwrap();
        assert_eq!(config_dir(&home).unwrap(), spelled);

        // Copied with RMA's data, the account must not use the first folder.
        let other = dir.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join(PATH_FILE), &first).unwrap();
        assert_ne!(config_dir(&other).unwrap(), first);
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let [own, state, home] = ["own", "state", "home"].map(|name| dir.path().join(name));
        for folder in [&own.join("skills").join("review"), &state, &home] {
            fs::create_dir_all(folder).unwrap();
        }
        for file in [LOGIN_FILE, INSTRUCTIONS, "skills/review/SKILL.md"] {
            fs::write(own.join(file), "theirs").unwrap();
        }
        let settings = json!({
            "apiKeyHelper": "print-key",
            "env": {"ANTHROPIC_API_KEY": "made-up", "EDITOR": "vi"},
        });
        write(&own, "settings.json", &settings);
        let mut notes = person("theirs", "theirs");
        notes["mcpServers"] = json!({"docs": {"command": "docs"}});
        notes["projects"] = json!({
            "/work": {
                "hasTrustDialogAccepted": true,
                "lastCost": 3,
                "mcpServers": {"db": {"command": "db"}},
            },
            "/unknown": {"hasTrustDialogAccepted": false, "mcpServers": {}},
        });
        write(&state, STATE, &notes);
        // What Claude Code wrote in the account by itself.
        let mut mine = person("mine", "mine");
        mine["projects"] = json!({
            "/work": {"hasTrustDialogAccepted": false, "mcpServers": {}, "lastCost": 1},
        });
        write(&home, STATE, &mine);
        fs::write(home.join(INSTRUCTIONS), "Mine.\n").unwrap();

        for _ in 0..2 {
            assert_eq!(bring(&own, &state, &home), Vec::<String>::new());
        }
        assert!(!home.join(LOGIN_FILE).exists());
        assert!(!home.join(format!("{STATE}.lock")).exists());
        let skill = home.join("skills").join("review").join("SKILL.md");
        assert_eq!(fs::read(skill).unwrap(), b"theirs");
        assert_eq!(
            read(&home, "settings.json"),
            json!({"env": {"EDITOR": "vi"}})
        );
        let line = import_line(&own, None).unwrap();
        let instructions = fs::read_to_string(home.join(INSTRUCTIONS)).unwrap();
        assert_eq!(instructions, format!("{line}\n\nMine.\n"));

        let mut wanted = mine;
        wanted["mcpServers"] = notes["mcpServers"].clone();
        wanted["projects"]["/work"] = json!({
            "hasTrustDialogAccepted": true,
            "lastCost": 1,
            "mcpServers": {"db": {"command": "db"}},
        });
        assert_eq!(read(&home, STATE), wanted);

        // A folder the person no longer trusts is not trusted here either.
        notes["projects"] = json!({});
        write(&state, STATE, &notes);
        assert_eq!(bring(&own, &state, &home), Vec::<String>::new());
        wanted["projects"]["/work"] = json!({"lastCost": 1});
        assert_eq!(read(&home, STATE), wanted);
        setup::assert_forgotten(&home, &Claude, &[INSTRUCTIONS]);
    }

    #[test]
    fn the_usual_instructions_are_imported_by_their_usual_name() {
        let user = Path::new("/home/one");
        let usual = import_line(&user.join(".claude"), Some(user));
        assert_eq!(usual.as_deref(), Some("@~/.claude/CLAUDE.md"));
        let other = import_line(&user.join("my setup"), Some(user)).unwrap();
        assert!(other.ends_with("/home/one/my\\ setup/CLAUDE.md"), "{other}");
    }

    #[test]
    fn signing_out_forgets_the_person_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        forget_person(dir.path()).unwrap();
        let mut notes = person("a", "o");
        notes["mcpServers"] = json!({"docs": {}});
        write(dir.path(), STATE, &notes);
        forget_person(dir.path()).unwrap();
        assert_eq!(read(dir.path(), STATE), json!({"mcpServers": {"docs": {}}}));
    }
}
