//! Hermes, signed in to Nous Portal. Everything it keeps is in the folder
//! `HERMES_HOME` names. It can run on many services, so an account is held to
//! this one by its settings, which come before what Hermes finds by itself.

use std::path::{Path, PathBuf};

use openremote_core::fsx::write_private;
use openremote_harness::AccountLaunch;
use serde_json::Value;

use super::provider_env::PROVIDER_ENV;
use super::{AccountApp, Custody, Identity, Login, own_home, owned, warn, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{read_login_file, setup};

const AUTH_FILE: &str = "auth.json";
/// Hermes keeps its Nous login here too, for the profiles under one home.
const SHARED: &str = "shared";
const SHARED_AUTH_FILE: &str = "shared/nous_auth.json";
const CONFIG: &str = "config.yaml";
/// What RMA wrote for [`CONFIG`] last.
const WRITTEN: &str = ".rma-config.yaml";

/// The settings that hold an account to its own login.
const HELD: &str = "\
# RMA wrote this for one added account.
model:
  provider: nous
auth:
  adopt_external_logins: false
";

/// The person's settings that come along. The others choose models and
/// services, hold keys, or are for Hermes as a server.
const BROUGHT: &[&str] = &[
    "_config_version",
    "agent",
    "approvals",
    "attachments",
    "browser",
    "code_execution",
    "display",
    "hooks",
    "hooks_auto_accept",
    "lsp",
    "mcp_servers",
    "platform_toolsets",
    "privacy",
    "security",
    "skills",
    "terminal",
    "tool_budget",
    "tool_loop_guardrails",
    "toolsets",
    "worktree",
];

/// Beyond the providers' own variables: what signs Hermes in another way, or
/// sends its sign-in to another service.
const REMOVED: &[&str] = &[
    "ANTHROPIC_TOKEN",
    "ARCEEAI_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "DASHSCOPE_API_KEY",
    "DEEPINFRA_API_KEY",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GLM_API_KEY",
    "HERMES_CODEX_BASE_URL",
    "HERMES_CONFIG",
    "HERMES_ENV",
    "HERMES_PORTAL_BASE_URL",
    "HERMES_PROFILE",
    "HERMES_QWEN_BASE_URL",
    "HERMES_XAI_BASE_URL",
    "KILOCODE_API_KEY",
    "KIMI_CN_API_KEY",
    "NEBIUS_API_KEY",
    "NOUS_API_KEY",
    "NOUS_INFERENCE_BASE_URL",
    "NOUS_PORTAL_BASE_URL",
    "NOVITA_API_KEY",
    "OLLAMA_API_KEY",
    "OPENCODE_GO_API_KEY",
    "OPENCODE_ZEN_API_KEY",
    "OP_SERVICE_ACCOUNT_TOKEN",
    "RAMP_ROUTER_API_KEY",
    "TOKENHUB_API_KEY",
    "TOKENPLAN_API_KEY",
    "UPSTAGE_API_KEY",
];

pub(super) struct Hermes;

/// Whether a part of a YAML file points at something named elsewhere in it.
fn needs_another_part(part: &str) -> bool {
    [": *", "- *", "[*", ", *"].into_iter().any(|start| {
        part.split(start).skip(1).any(|rest| {
            let name = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
                .next()
                .unwrap_or_default();
            !part.contains(&format!("&{name}"))
        })
    })
}

/// The account's settings: the ones that hold it to its login, and what comes
/// along of the person's. A part of theirs starts with its name at the start
/// of a line and goes on until another line starts there, so it can be taken
/// out whole without reading what is in it.
fn settings(theirs: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut taking = false;
    for line in theirs.trim_start_matches('\u{feff}').lines() {
        let goes_on = line.trim().is_empty() || line.starts_with([' ', '\t', '#', '-']);
        if line.starts_with("---") || line.starts_with("...") {
            taking = false;
        } else if !goes_on {
            let name = line.split_once(':').map_or("", |(name, _)| name);
            taking = BROUGHT.contains(&name);
            if taking {
                parts.push(String::new());
            }
        }
        if let Some(part) = parts.last_mut().filter(|_| taking) {
            part.push_str(line);
            part.push('\n');
        }
    }
    parts.retain(|part| !needs_another_part(part));
    format!("{HELD}{}", parts.concat())
}

fn own() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").filter(|dir| cfg!(windows) && !dir.is_empty());
    match local {
        Some(local) if std::env::var_os("HERMES_HOME").is_none_or(|home| home.is_empty()) => {
            Some(PathBuf::from(local).join("hermes"))
        }
        _ => own_home("HERMES_HOME", ".hermes"),
    }
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. Its `.env` file has keys in it, and stays.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let write = || {
        let failed = |_: std::io::Error| format!("Couldn't bring your {CONFIG} into the account.");
        let theirs = match std::fs::read_to_string(own.join(CONFIG)) {
            Ok(theirs) => theirs,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed(error)),
        };
        write_private(&home.join(WRITTEN), settings(&theirs).as_bytes()).map_err(failed)
    };
    ["skills", "plugins", "hooks", "skins"]
        .map(|name| setup::share_dir(&own.join(name), home, name))
        .into_iter()
        .chain([
            setup::copy_file(&own.join("SOUL.md"), home, "SOUL.md"),
            write(),
        ])
        .filter_map(Result::err)
        .collect()
}

/// Whether the file holds a Nous login that can be renewed, and not the guest
/// one that Hermes can make for itself.
fn signed_in(login: &[u8]) -> bool {
    let Ok(login) = serde_json::from_slice::<Value>(login) else {
        return false;
    };
    let nous = &login["providers"]["nous"];
    let renewable = nous["refresh_token"]
        .as_str()
        .is_some_and(|token| !token.trim().is_empty());
    renewable && nous["auth_method"] != "anonymous"
}

impl AccountApp for Hermes {
    fn id(&self) -> &str {
        "hermes"
    }

    fn name(&self) -> &str {
        "Hermes"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::Command {
            args: owned(&["auth", "add", "nous", "--type", "oauth", "--no-browser"]),
            opens_own_page: false,
            pastes_code: false,
        }
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    fn prepare(&self, home: &Path) -> Result<(), String> {
        let failed = "Couldn't prepare the Hermes account.";
        if let Some(own) = own().filter(|own| own != home) {
            warn(bring(&own, home));
        }
        if !home.join(WRITTEN).is_file() {
            write_private(&home.join(WRITTEN), HELD.as_bytes()).map_err(|_| failed)?;
        }
        // Hermes writes to the account's settings too, and what it wrote
        // stays.
        setup::copy_file(&home.join(WRITTEN), home, CONFIG).map_err(|_| failed.into())
    }

    fn brought(&self) -> &[&str] {
        &[
            ".rma-config.yaml",
            "config.yaml",
            "hooks",
            "plugins",
            "skills",
            "skins",
        ]
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let mut remove_env = owned(PROVIDER_ENV);
        remove_env.extend(owned(REMOVED));
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env: vec![
                ("HERMES_HOME".into(), worded(home)?),
                ("HERMES_SHARED_AUTH_DIR".into(), worded(&home.join(SHARED))?),
                ("HERMES_INFERENCE_PROVIDER".into(), "nous".into()),
            ],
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
        &[AUTH_FILE, SHARED_AUTH_FILE]
    }

    /// Hermes keeps nothing that says for certain whose login it is.
    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .filter(|login| signed_in(login))
            .map(|_| Identity::Unavailable)
            .ok_or_else(|| "Hermes isn't signed in to Nous Portal. Try again.".into())
    }

    fn identity_checked(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use serde_json::json;
    use std::sync::Arc;

    fn login() -> Value {
        json!({"active_provider": "nous", "providers": {"nous": {
            "access_token": "made-up",
            "refresh_token": "made-up",
        }}})
    }

    #[test]
    fn only_a_nous_login_of_a_person_counts() {
        let is_one = |login: &Value| signed_in(login.to_string().as_bytes());
        assert!(is_one(&login()));
        let mut guest = login();
        guest["providers"]["nous"]["auth_method"] = json!("anonymous");
        let mut spent = login();
        spent["providers"]["nous"]["refresh_token"] = json!(" ");
        let other = json!({"providers": {"openai-codex": {"refresh_token": "made-up"}}});
        for login in [guest, spent, other, json!([])] {
            assert!(!is_one(&login), "{login}");
        }
        assert!(!signed_in(b"not json"));
    }

    #[test]
    fn a_chat_runs_on_the_account_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Hermes));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "signed out");

        let run = uuid::Uuid::new_v4().to_string();
        let stage = accounts.begin_sign_in(&id, &run).unwrap();
        std::fs::write(stage.join(AUTH_FILE), login().to_string()).unwrap();
        std::fs::create_dir(stage.join(SHARED)).unwrap();
        std::fs::write(stage.join(SHARED_AUTH_FILE), "{}").unwrap();
        accounts.finish_sign_in(&id, &stage, Ok(()), None).unwrap();

        let launch = accounts.launch(&id).unwrap();
        let home = launch.home.clone();
        let named = |name: &str| launch.env.iter().find(|(set, _)| set == name).cloned();
        assert_eq!(named("HERMES_HOME").unwrap().1, home.to_str().unwrap());
        assert_eq!(named("HERMES_INFERENCE_PROVIDER").unwrap().1, "nous");
        assert!(launch.secret.is_none() && launch.args.is_empty());
        for name in ["OPENROUTER_API_KEY", "NOUS_API_KEY", "GITHUB_TOKEN"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        // Hermes takes a folder under `profiles` for a part of its parent.
        let under_profiles = home.ancestors().any(|dir| dir.ends_with("profiles"));
        assert!(!under_profiles);
        let config = std::fs::read_to_string(home.join(CONFIG)).unwrap();
        assert!(config.starts_with(HELD), "{config}");

        accounts.update(&id, None, true).unwrap();
        for file in [AUTH_FILE, SHARED_AUTH_FILE] {
            assert!(!home.join(file).exists(), "{file}");
        }
        assert!(accounts.launch(&id).is_err(), "its login is gone");
    }

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        std::fs::create_dir_all(own.join("skills").join("review")).unwrap();
        std::fs::create_dir(&home).unwrap();
        let config = "display:\n  skin: dark\nmodel:\n  provider: anthropic\n";
        for (file, text) in [
            (AUTH_FILE, "theirs"),
            (".env", "theirs"),
            ("SOUL.md", "theirs"),
            ("skills/review/SKILL.md", "theirs"),
            (CONFIG, config),
        ] {
            std::fs::write(own.join(file), text).unwrap();
        }
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
        }
        for file in ["SOUL.md", "skills/review/SKILL.md"] {
            assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
        }
        for left in [AUTH_FILE, ".env"] {
            assert!(!home.join(left).exists(), "{left}");
        }
        let written = std::fs::read_to_string(home.join(WRITTEN)).unwrap();
        assert_eq!(written, format!("{HELD}display:\n  skin: dark\n"));
        setup::assert_forgotten(&home, &Hermes, &[]);
    }

    #[test]
    fn only_settings_that_choose_no_service_come_along() {
        let theirs = r#"
# My settings
_config_version: 61
model:
  default: "made-up"
  api_key: made-up-secret
mcp_servers:
  docs:
    command: docs

    args: [a]
"auth":
  adopt_external_logins: true
toolsets:
- web
- files
fallback_providers:
- provider: openrouter
agent:
  <<: *shared
terminal: &here
  cwd: .
  again: *here
providers: {mine: {api_key: made-up-secret}}
---
display:
  skin: dark
"#;
        let brought = "\
_config_version: 61
mcp_servers:
  docs:
    command: docs

    args: [a]
toolsets:
- web
- files
terminal: &here
  cwd: .
  again: *here
display:
  skin: dark
";
        assert_eq!(settings(theirs), format!("{HELD}{brought}"));
        assert_eq!(settings(""), HELD);
    }
}
