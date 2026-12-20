//! Restricted Sign in with ChatGPT preview. This process owns an OAuth
//! bearer, so it cannot share the normal Codex runtime's tool surface.

use std::path::Path;

use openremote_core::EndpointSecret;
use openremote_harness::DriverError;
use serde_json::{Value, json};
use tokio::process::Command;

pub(crate) const PROVIDER: &str = "openai_chatgpt_plan";
const BASE_URL: &str = "https://api.openai.com/v1";
const TOKEN_ENV: &str = "ACCESS_TOKEN";

const DISABLED_FEATURES: &[&str] = &[
    "apps",
    "api_key_model_discovery",
    "browser_use",
    "code_mode",
    "code_mode_host",
    "computer_use",
    "external_agent_memory_import",
    "hooks",
    "image_generation",
    "memories",
    "multi_agent",
    "multi_agent_v2",
    "plugins",
    "remote_plugin",
    "shell_snapshot",
    "shell_tool",
    "skill_mcp_dependency_install",
    "tool_search",
    "unified_exec",
];

const RESTRICTIONS: &[(&str, &str)] = &[
    ("approval_policy", "\"never\""),
    ("sandbox_mode", "\"read-only\""),
    ("web_search", "\"disabled\""),
    ("allow_login_shell", "false"),
    ("shell_environment_policy.inherit", "\"none\""),
    ("shell_environment_policy.exclude", "[\"ACCESS_TOKEN\"]"),
    ("mcp_servers", "{}"),
    ("cli_auth_credentials_store", "\"file\""),
    ("analytics.enabled", "false"),
    ("otel.exporter", "\"none\""),
    ("otel.trace_exporter", "\"none\""),
];

pub(crate) fn configure(
    command: &mut Command,
    home: &Path,
    token: &EndpointSecret,
) -> Result<(), DriverError> {
    let token = token.expose_secret();
    if token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
        || !home.is_absolute()
        || !home.is_dir()
    {
        return Err(DriverError::Spawn(
            "Codex ChatGPT plan requires a valid token and a private account directory".into(),
        ));
    }
    // Never run the plan binding inside a regular or CLI-managed profile.
    // NotFound is the only acceptable result, including for symlinks.
    if ["auth.json", "config.toml"].iter().any(|name| {
        !std::fs::symlink_metadata(home.join(name))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }) {
        return Err(DriverError::Spawn(
            "Codex ChatGPT plan requires a separate, unconfigured Codex home".into(),
        ));
    }

    // No daemon session env, API-key fallbacks, broker settings, proxy
    // overrides, or arbitrary executable search paths. HOME and cwd keep
    // this process outside the user's normal Codex profile and workspace.
    command.env_clear().current_dir(home);
    for key in ["SYSTEMROOT", "WINDIR"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .env("PATH", home.join(".no-program-search"))
        .env("RUST_LOG", "off")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CODEX_HOME", home)
        .env("CODEX_SQLITE_HOME", home)
        .env("TMPDIR", home)
        .env("TEMP", home)
        .env("TMP", home)
        .env(TOKEN_ENV, token);

    command.args(["-c", &format!("model_provider={PROVIDER:?}")]);
    // The provider configuration is data, never an argv credential. Pin
    // every auth and transport option from OpenAI's app-server guide.
    command.args([
        "-c",
        &format!(
            "model_providers.{PROVIDER}={{name=\"ChatGPT plan\",base_url={BASE_URL:?},env_key={TOKEN_ENV:?},wire_api=\"responses\",requires_openai_auth=false,supports_websockets=false}}"
        ),
    ]);
    for (key, value) in RESTRICTIONS {
        command.args(["-c", &format!("{key}={value}")]);
    }
    for feature in DISABLED_FEATURES {
        command.args(["-c", &format!("features.{feature}=false")]);
    }
    Ok(())
}

/// Verify effective config before a thread can load tools or run inference.
/// Older or managed installations that cannot enforce it fail closed.
pub(crate) fn verify_config(result: &Value) -> Result<(), DriverError> {
    let config = &result["config"];
    let provider = &config["model_providers"][PROVIDER];
    let safe_provider = provider.as_object().is_some_and(|fields| {
        fields.iter().all(|(key, value)| {
            value.is_null()
                || match key.as_str() {
                    "name" => value == "ChatGPT plan",
                    "base_url" => value == BASE_URL,
                    "env_key" => value == TOKEN_ENV,
                    "wire_api" => value == "responses",
                    "requires_openai_auth"
                    | "supports_websockets"
                    | "supports_standalone_web_search" => value == false,
                    _ => false,
                }
        })
    }) && provider["base_url"] == BASE_URL
        && provider["env_key"] == TOKEN_ENV
        && provider["wire_api"] == "responses"
        && provider["requires_openai_auth"] == false
        && provider["supports_websockets"] == false;
    let empty_mcp = config["mcp_servers"]
        .as_object()
        .is_some_and(|map| map.is_empty());
    if config["model_provider"] != PROVIDER
        || !safe_provider
        || !empty_mcp
        || config["approval_policy"] != "never"
        || config["sandbox_mode"] != "read-only"
        || config["web_search"] != "disabled"
        || DISABLED_FEATURES
            .iter()
            .any(|feature| config["features"][*feature] != false)
    {
        return Err(DriverError::Harness(
            "This Codex installation cannot isolate the ChatGPT plan provider".into(),
        ));
    }
    Ok(())
}

pub(crate) fn initialize_params(version: &str) -> Value {
    json!({
        "clientInfo": {"name": "RMA", "title": "RMA", "version": version},
        "capabilities": {"experimentalApi": true}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe_config() -> Value {
        let mut config = json!({
            "config": {
                "model_provider": PROVIDER,
                "model_providers": {(PROVIDER): {
                    "name": "ChatGPT plan",
                    "base_url": BASE_URL,
                    "env_key": TOKEN_ENV,
                    "wire_api": "responses",
                    "requires_openai_auth": false,
                    "supports_websockets": false,
                    "gateway_oauth": null
                }},
                "approval_policy": "never",
                "sandbox_mode": "read-only",
                "web_search": "disabled",
                "mcp_servers": {}
            }
        });
        for name in DISABLED_FEATURES {
            config["config"]["features"][*name] = json!(false);
        }
        config
    }

    #[test]
    fn requires_the_pinned_provider_and_effective_tool_restrictions() {
        let safe = safe_config();
        assert!(verify_config(&safe).is_ok());
        for (path, bad) in [
            ("/config/model_provider".into(), json!("openai")),
            (
                format!("/config/model_providers/{PROVIDER}/base_url"),
                json!("https://untrusted.example"),
            ),
            (
                format!("/config/model_providers/{PROVIDER}/gateway_oauth"),
                json!({"enabled": true}),
            ),
            ("/config/features/shell_tool".into(), json!(true)),
            ("/config/features/hooks".into(), Value::Null),
            (
                "/config/mcp_servers".into(),
                json!({"untrusted": {"command": "launcher"}}),
            ),
        ] {
            let mut downgraded = safe.clone();
            *downgraded.pointer_mut(&path).unwrap() = bad;
            assert!(verify_config(&downgraded).is_err());
        }
    }

    #[test]
    fn launches_with_only_the_private_plan_context() {
        let home = std::env::temp_dir().join(format!("rma-plan-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&home).unwrap();
        let mut cmd = Command::new("codex");
        cmd.env("OPENAI_API_KEY", "ambient-key");
        let token = EndpointSecret::new("fake-secret-for-test".into());
        configure(&mut cmd, &home, &token).unwrap();
        assert_eq!(cmd.as_std().get_current_dir(), Some(home.as_path()));
        assert!(
            !cmd.as_std()
                .get_args()
                .any(|arg| arg == token.expose_secret())
        );
        assert!(!format!("{token:?}").contains(token.expose_secret()));
        let env = cmd
            .as_std()
            .get_envs()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert!(!env.contains_key(std::ffi::OsStr::new("OPENAI_API_KEY")));
        assert_eq!(
            env[std::ffi::OsStr::new(TOKEN_ENV)],
            Some(std::ffi::OsStr::new(token.expose_secret()))
        );
        std::fs::write(home.join("auth.json"), b"{}").unwrap();
        assert!(configure(&mut cmd, &home, &token).is_err());
        std::fs::remove_file(home.join("auth.json")).unwrap();
        std::fs::remove_dir(home).unwrap();
    }

    #[test]
    fn identifies_the_registered_client() {
        let params = initialize_params("1.2.3");
        assert_eq!(
            params["clientInfo"],
            json!({"name":"RMA","title":"RMA","version":"1.2.3"})
        );
    }
}
