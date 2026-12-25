//! Codex. Its driver configures the launch itself
//! (`openremote_codex::configure_managed_account`), for a chat and for the
//! sign-in alike, so only the home travels.

use std::path::{Path, PathBuf};

use openremote_harness::AccountLaunch;

use super::{AccountApp, Custody, Identity, Login};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::{read_login_file, setup};

mod config;

const AUTH_FILE: &str = "auth.json";

pub(super) struct Codex;

/// The home of the person's own Codex.
fn own_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(openremote_harness::paths::home_dir()?.join(".codex")))
}

/// Brings the person's setup into the account, and answers what could not be
/// brought. The login (`auth.json`) and the sign-ins to MCP servers stay.
fn bring(own: &Path, home: &Path) -> Vec<String> {
    let files = ["AGENTS.md", "AGENTS.override.md"]
        .map(|name| setup::copy_file(&own.join(name), home, name));
    let folders =
        ["skills", "prompts", "rules"].map(|name| setup::share_dir(&own.join(name), home, name));
    files
        .into_iter()
        .chain(folders)
        .chain([config::bring(own, home)])
        .filter_map(Result::err)
        .collect()
}

impl AccountApp for Codex {
    fn id(&self) -> &str {
        "codex"
    }

    fn name(&self) -> &str {
        "Codex"
    }

    fn custody(&self) -> Custody {
        Custody::Staged
    }

    fn login(&self) -> Login {
        Login::Codex
    }

    /// Codex is asked for its device sign-in instead (`app_checks.rs`).
    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    /// An account ran without any of this before, so what can't be brought
    /// along never keeps it from running.
    fn prepare(&self, home: &Path) -> Result<(), String> {
        if let Some(own) = own_home().filter(|own| own != home) {
            for error in bring(&own, home) {
                eprintln!("warning: {error}");
            }
        }
        Ok(())
    }

    fn launch(&self, home: &Path, _key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[AUTH_FILE]
    }

    fn identity(&self, home: &Path) -> Result<Identity, String> {
        read_login_file(home, AUTH_FILE)
            .and_then(|bytes| openremote_codex::managed_identity_from_auth(&bytes))
            .map(Identity::Known)
            .ok_or_else(|| "Couldn't verify the Codex identity. Try signing in again.".into())
    }

    fn reports_usage(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_persons_setup_comes_along_and_their_login_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        for folder in ["skills/review", "skills/.system", "prompts", "rules"] {
            std::fs::create_dir_all(own.join(folder)).unwrap();
        }
        for file in [
            "auth.json",
            ".credentials.json",
            "history.jsonl",
            "AGENTS.md",
            "skills/review/SKILL.md",
            "prompts/plan.md",
            "rules/default.rules",
        ] {
            std::fs::write(own.join(file), "theirs").unwrap();
        }
        std::fs::write(own.join("config.toml"), "personality = \"friendly\"\n").unwrap();
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("auth.json"), "the account's").unwrap();
        for _ in 0..2 {
            assert_eq!(bring(&own, &home), Vec::<String>::new());
            for file in [
                "AGENTS.md",
                "skills/review/SKILL.md",
                "prompts/plan.md",
                "rules/default.rules",
            ] {
                assert_eq!(std::fs::read(home.join(file)).unwrap(), b"theirs", "{file}");
            }
            let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
            assert!(config.contains("friendly"));
            let login = std::fs::read(home.join("auth.json")).unwrap();
            assert_eq!(login, b"the account's");
            for left in [".credentials.json", "history.jsonl", "skills/.system"] {
                assert!(!home.join(left).exists(), "{left}");
            }
        }
        // Nothing to bring is nothing to say.
        let bare = dir.path().join("bare");
        std::fs::create_dir(&bare).unwrap();
        assert!(bring(&dir.path().join("nowhere"), &bare).is_empty());
        assert_eq!(std::fs::read_dir(&bare).unwrap().count(), 0);
    }
}
