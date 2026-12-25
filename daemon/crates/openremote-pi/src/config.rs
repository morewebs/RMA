//! Pi Agent configuration, auth, and model-store paths (`~/.pi/agent` or
//! `$PI_CODING_AGENT_DIR`).

use std::path::{Path, PathBuf};

use openremote_harness::paths::home_dir;
use serde_json::Value;

const ENV_API_KEYS: &[&str] = &[
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "OPENROUTER_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "GROQ_API_KEY",
    "MISTRAL_API_KEY",
    "CEREBRAS_API_KEY",
    "COPILOT_GITHUB_TOKEN",
    "HF_TOKEN",
    "FIREWORKS_API_KEY",
    "TOGETHER_API_KEY",
    "BASETEN_API_KEY",
    "KIMI_API_KEY",
    "MINIMAX_API_KEY",
    "MOONSHOT_API_KEY",
    "AI_GATEWAY_API_KEY",
    "ZAI_API_KEY",
    "OPENCODE_API_KEY",
    "NVIDIA_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "AWS_BEARER_TOKEN_BEDROCK",
    "GOOGLE_CLOUD_API_KEY",
];

/// Pi's agent directory: `$PI_CODING_AGENT_DIR` when set (expanding a leading
/// `~`), else `<home_dir>/.pi/agent`.
pub fn agent_dir() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("PI_CODING_AGENT_DIR") {
        let text = raw.to_string_lossy();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            if let Some(rest) = trimmed
                .strip_prefix("~/")
                .or_else(|| trimmed.strip_prefix("~\\"))
            {
                return home_dir().map(|home| home.join(rest));
            }
            if trimmed == "~" {
                return home_dir();
            }
            return Some(PathBuf::from(trimmed));
        }
    }
    home_dir().map(|home| home.join(".pi").join("agent"))
}

pub fn settings_path() -> Option<PathBuf> {
    agent_dir().map(|dir| dir.join("settings.json"))
}

pub fn models_path() -> Option<PathBuf> {
    agent_dir().map(|dir| dir.join("models.json"))
}

pub fn auth_path() -> Option<PathBuf> {
    agent_dir().map(|dir| dir.join("auth.json"))
}

fn read_json_object(path: Option<PathBuf>) -> Option<serde_json::Map<String, Value>> {
    let path = path?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.as_object().cloned())
}

/// Configured default `(provider/model, defaultThinkingLevel)` from Pi's
/// `settings.json`, if set.
pub fn default_model() -> Option<(String, Option<String>)> {
    default_model_in(&agent_dir()?)
}

/// The same read of another agent directory.
pub(crate) fn default_model_in(dir: &Path) -> Option<(String, Option<String>)> {
    let settings = read_json_object(Some(dir.join("settings.json")))?;
    let raw_model = settings
        .get("defaultModel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let provider = settings
        .get("defaultProvider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let model = if raw_model.contains('/') {
        raw_model.to_string()
    } else if let Some(provider) = provider {
        format!("{provider}/{raw_model}")
    } else {
        raw_model.to_string()
    };
    let effort = settings
        .get("defaultThinkingLevel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Some((model, effort))
}

fn non_empty_str(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

fn auth_entry_has_secret(entry: &Value) -> bool {
    let Some(obj) = entry.as_object() else {
        return false;
    };
    match obj.get("type").and_then(Value::as_str) {
        Some("oauth") => non_empty_str(obj.get("access")) || non_empty_str(obj.get("refresh")),
        Some("api_key") => non_empty_str(obj.get("key")),
        _ => non_empty_str(obj.get("key")) || non_empty_str(obj.get("access")),
    }
}

/// Whether Pi has at least one configured provider credential in `auth.json`,
/// `models.json` (`providers.*.apiKey`), or the process environment.
pub fn auth_signed_in() -> Option<bool> {
    if let Some(auth) = read_json_object(auth_path()) {
        if auth.values().any(auth_entry_has_secret) {
            return Some(true);
        }
    }
    if let Some(models) = read_json_object(models_path()) {
        if let Some(providers) = models.get("providers").and_then(Value::as_object) {
            if providers.values().any(|p| non_empty_str(p.get("apiKey"))) {
                return Some(true);
            }
        }
    }
    Some(ENV_API_KEYS.iter().any(|name| {
        std::env::var(name)
            .ok()
            .is_some_and(|val| !val.trim().is_empty())
    }))
}

/// Whether Pi's `auth.json` has an active ChatGPT (`openai` OAuth) credential.
pub fn has_chatgpt_oauth() -> bool {
    let Some(auth) = read_json_object(auth_path()) else {
        return false;
    };
    auth.get("openai")
        .and_then(Value::as_object)
        .is_some_and(|obj| {
            obj.get("type").and_then(Value::as_str) == Some("oauth")
                && non_empty_str(obj.get("refresh"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recognizes_oauth_and_api_key_entries() {
        assert!(auth_entry_has_secret(&json!({
            "type": "oauth",
            "access": "tok",
            "refresh": "ref"
        })));
        assert!(auth_entry_has_secret(&json!({
            "type": "api_key",
            "key": "sk-test"
        })));
        assert!(!auth_entry_has_secret(&json!({
            "type": "oauth",
            "access": "",
            "refresh": ""
        })));
        assert!(!auth_entry_has_secret(&json!({
            "type": "api_key",
            "key": "   "
        })));
    }
}
