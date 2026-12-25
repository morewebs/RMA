//! Claude Code on an added account: what is taken away so that nothing but
//! the account's own login can answer. A project's settings can name a key or
//! another service too, so the same names are also set blank in the settings
//! RMA passes, which go before every settings file but an organization's.

use std::path::Path;

use openremote_harness::AccountLaunch;
use serde_json::{Map, Value, json};

use crate::connection::MODEL_NAMES;

/// Variables that sign Claude Code in another way, or send it to another
/// service. An empty value counts as unset.
const FOREIGN: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_AWS_API_KEY",
    "ANTHROPIC_AWS_BASE_URL",
    "ANTHROPIC_AWS_WORKSPACE_ID",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "ANTHROPIC_IDENTITY_TOKEN",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_ORGANIZATION_ID",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_SERVICE_ACCOUNT_ID",
    "ANTHROPIC_UNIX_SOCKET",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "ANTHROPIC_WORKSPACE_ID",
    "CLAUDE_CODE_ACCOUNT_UUID",
    "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
    "CLAUDE_CODE_GATEWAY_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_HFI_BEARER_TOKEN",
    "CLAUDE_CODE_HOST_CREDS_FILE",
    "CLAUDE_CODE_OAUTH_CLIENT_ID",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_ORGANIZATION_UUID",
    "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST",
    "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
    "CLAUDE_CODE_USER_EMAIL",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
];

/// Moves the login elsewhere. Never set blank: Claude Code 2.1.357 takes an
/// empty value for a folder and finds nobody signed in. A project's settings
/// cannot set it.
const LOGIN_FOLDER: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";

/// The variables that name the account's own folders.
const FOLDERS: [&str; 2] = ["CLAUDE_CONFIG_DIR", "ANTHROPIC_CONFIG_DIR"];

/// Programs in the settings that hand Claude Code a credential.
const HELPERS: [&str; 2] = ["apiKeyHelper", "customHeadersHelper"];

/// Settings that say how to sign in, and the plugins, which are installed in
/// the person's own folder.
const LEFT_OUT: &[&str] = &[
    "apiKeyHelper",
    "awsAuthRefresh",
    "awsCredentialExport",
    "customHeadersHelper",
    "enabledPlugins",
    "extraKnownMarketplaces",
    "forceLoginGatewayUrl",
    "forceLoginMethod",
    "forceLoginOrgUUID",
    "gcpAuthRefresh",
];

/// Whether these variables send Claude Code to a service of someone else,
/// which may have models of its own.
fn elsewhere(env: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| env(name).filter(|value| !value.trim().is_empty());
    set("ANTHROPIC_BASE_URL").is_some_and(|url| !url.starts_with("https://api.anthropic.com"))
        || FOREIGN
            .iter()
            .filter(|name| name.starts_with("CLAUDE_CODE_USE_"))
            .any(|name| set(name).is_some_and(|value| value != "0" && value != "false"))
}

/// The same for the variables this process was started with.
fn started_elsewhere() -> bool {
    elsewhere(|name| std::env::var(name).ok())
}

fn unset(elsewhere: bool) -> Vec<&'static str> {
    let mut names = FOREIGN.to_vec();
    names.push(LOGIN_FOLDER);
    if elsewhere {
        names.extend(MODEL_NAMES);
    }
    names
}

/// The variables an account's process does not get. Names of models go too
/// when they are for another service.
pub fn unset_env() -> Vec<&'static str> {
    unset(started_elsewhere())
}

/// What an account's process is passed as `--settings`, for RMA to add its
/// own to. The folders are in it because settings can move them as well.
pub fn settings(account: &AccountLaunch) -> Map<String, Value> {
    let mut env = FOREIGN
        .iter()
        .map(|name| (name.to_string(), json!("")))
        .collect::<Map<_, _>>();
    for (name, value) in &account.env {
        env.insert(name.clone(), json!(value));
    }
    let mut settings = HELPERS
        .iter()
        .map(|name| (name.to_string(), json!("")))
        .collect::<Map<_, _>>();
    settings.insert("env".into(), Value::Object(env));
    settings
}

/// Takes out of the person's settings what would sign in or connect an
/// account another way.
pub fn clean_settings(settings: &mut Map<String, Value>) {
    clean(settings, started_elsewhere());
}

fn clean(settings: &mut Map<String, Value>, started_elsewhere: bool) {
    let elsewhere = started_elsewhere
        || settings.get("env").is_some_and(|env| {
            elsewhere(|name| env.get(name).and_then(Value::as_str).map(str::to_owned))
        });
    settings.retain(|name, _| {
        let out = LEFT_OUT.contains(&name.as_str()) || (elsewhere && name.as_str() == "model");
        !out
    });
    if let Some(Value::Object(env)) = settings.get_mut("env") {
        let unset = unset(elsewhere);
        // Windows does not tell variables apart by case.
        env.retain(|name, _| {
            let mut out = unset.iter().chain(&FOLDERS);
            !out.any(|other| name.eq_ignore_ascii_case(other))
        });
    }
}

/// The account's own settings, as far as a chat on it follows them.
pub(crate) fn own_settings(home: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(home.join("settings.json")).ok()?;
    let mut settings: Value = serde_json::from_str(&text).ok()?;
    clean_settings(settings.as_object_mut()?);
    Some(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_signs_in_another_way_is_left() {
        let unset = unset(false);
        for name in crate::connection::NOT_INHERITED {
            assert!(unset.contains(&name), "{name}");
        }
        assert!(unset.contains(&LOGIN_FOLDER));
        assert!(!unset.contains(&"ANTHROPIC_MODEL"));
        assert!(super::unset(true).contains(&"ANTHROPIC_MODEL"));
    }

    #[test]
    fn settings_blank_every_other_way_in_and_keep_the_folders() {
        let account = AccountLaunch {
            env: vec![("CLAUDE_CONFIG_DIR".into(), "/accounts/one".into())],
            ..Default::default()
        };
        let settings = settings(&account);
        assert_eq!(settings["apiKeyHelper"], "");
        let env = settings["env"].as_object().unwrap();
        for name in FOREIGN {
            assert_eq!(env[*name], "", "{name}");
        }
        assert_eq!(env["CLAUDE_CONFIG_DIR"], "/accounts/one");
        assert!(!env.contains_key(LOGIN_FOLDER), "blank, it signs out");
    }

    #[test]
    fn the_persons_settings_come_without_a_way_to_sign_in() {
        let cleaned = |mut settings: Value, started_elsewhere| {
            clean(settings.as_object_mut().unwrap(), started_elsewhere);
            settings
        };
        let own = json!({
            "model": "opus",
            "apiKeyHelper": "print-key",
            "forceLoginMethod": "console",
            "enabledPlugins": {"a@b": true},
            "permissions": {"allow": ["Read"]},
            "env": {
                "ANTHROPIC_API_KEY": "made-up",
                "claude_config_dir": "/elsewhere",
                "ANTHROPIC_MODEL": "opus",
                "EDITOR": "vi"
            }
        });
        let kept = json!({
            "model": "opus",
            "permissions": {"allow": ["Read"]},
            "env": {"ANTHROPIC_MODEL": "opus", "EDITOR": "vi"}
        });
        assert_eq!(cleaned(own.clone(), false), kept);
        // The names of another service's models mean nothing to the account.
        let without_models = json!({
            "permissions": {"allow": ["Read"]},
            "env": {"EDITOR": "vi"}
        });
        assert_eq!(cleaned(own.clone(), true), without_models);
        let mut bedrock = own;
        bedrock["env"]["CLAUDE_CODE_USE_BEDROCK"] = json!("1");
        assert_eq!(cleaned(bedrock, false), without_models);
    }

    #[test]
    fn only_another_service_counts_as_elsewhere() {
        let sent = |name: &'static str, value: &'static str| {
            elsewhere(|asked| (asked == name).then(|| value.to_owned()))
        };
        assert!(sent("ANTHROPIC_BASE_URL", "https://models.example.com"));
        assert!(!sent("ANTHROPIC_BASE_URL", "https://api.anthropic.com/"));
        assert!(!sent("ANTHROPIC_BASE_URL", ""));
        assert!(sent("CLAUDE_CODE_USE_VERTEX", "1"));
        assert!(!sent("CLAUDE_CODE_USE_VERTEX", "0"));
        assert!(!sent("ANTHROPIC_API_KEY", "made-up"));
    }
}
