//! Claude's own model resolution, read the way claude itself reads it -
//! claude's documented priority (its headless docs): the `--model` we pass
//! → `ANTHROPIC_MODEL` → the `model` key in `~/.claude/settings.json` →
//! `ANTHROPIC_DEFAULT_MODEL`. The pick is the caller's rung; this reads
//! the rest. The first turn's `system/init` replaces whatever this says
//! with the wire's truth.

use std::path::PathBuf;

/// The configured model, claude's own priority order. `None` when every
/// rung is silent - claude's built-in default then governs, and the
/// catalog's `default` alias (the models handshake's recommended row) is
/// the pre-send fact that names it.
pub fn configured_model(picked: Option<&str>) -> Option<String> {
    if let Some(model) = picked {
        return Some(model.to_string());
    }
    if let Some(model) = std::env::var_os("ANTHROPIC_MODEL") {
        if !model.is_empty() {
            return Some(model.to_string_lossy().into_owned());
        }
    }
    if let Some(model) = settings_model() {
        return Some(model);
    }
    if let Some(model) = std::env::var_os("ANTHROPIC_DEFAULT_MODEL") {
        if !model.is_empty() {
            return Some(model.to_string_lossy().into_owned());
        }
    }
    None
}

/// Whether Claude Code loads tool definitions only when it needs them, for a
/// chat RMA starts on `endpoint` (none: the one Claude Code picks itself).
/// That is its default on Anthropic's own API alone: elsewhere every listed
/// tool goes into every request, unless the user turned tool search on.
pub fn loads_tools_on_demand(endpoint: Option<&str>) -> bool {
    let settings = settings();
    on_demand(endpoint, |key| {
        // Claude Code sets its settings' `env` over what it is started with.
        settings
            .as_ref()
            .and_then(|s| s.get("env")?.get(key)?.as_str().map(String::from))
            .or_else(|| std::env::var(key).ok())
    })
}

fn on_demand(endpoint: Option<&str>, env: impl Fn(&str) -> Option<String>) -> bool {
    let env = |key: &str| {
        env(key)
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
    };
    let off = |value: &str| matches!(value, "0" | "false" | "no" | "off");
    if let Some(search) = env("ENABLE_TOOL_SEARCH") {
        return !off(&search);
    }
    let elsewhere = [
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
    ];
    if elsewhere
        .iter()
        .any(|key| env(key).is_some_and(|value| !off(&value)))
    {
        return false;
    }
    endpoint
        .map(str::to_ascii_lowercase)
        .or_else(|| env("ANTHROPIC_BASE_URL"))
        .is_none_or(|url| {
            let host = url.strip_prefix("https://").unwrap_or_default();
            host.split(['/', ':']).next() == Some("api.anthropic.com")
        })
}

/// `~/.claude/settings.json`, when there is one that reads.
fn settings() -> Option<serde_json::Value> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let text =
        std::fs::read_to_string(PathBuf::from(home).join(".claude").join("settings.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The top-level `model` key in `~/.claude/settings.json`.
fn settings_model() -> Option<String> {
    settings()?
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pick_wins_over_every_rung_below() {
        // The caller's own pick is the first rung - config never overrides it.
        assert_eq!(configured_model(Some("opus")), Some("opus".to_string()));
    }

    #[test]
    fn tools_load_on_demand_only_where_claude_code_defers_them() {
        let with = |endpoint: Option<&str>, set: &[(&str, &str)]| {
            on_demand(endpoint, |key| {
                set.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value.to_string())
            })
        };
        assert!(with(None, &[]));
        assert!(with(Some("https://api.anthropic.com/"), &[]));
        assert!(!with(Some("https://models.example.com"), &[]));
        assert!(!with(Some("https://api.anthropic.com.example.com"), &[]));
        assert!(!with(
            None,
            &[("ANTHROPIC_BASE_URL", "http://127.0.0.1:4000")]
        ));
        assert!(with(None, &[("ANTHROPIC_BASE_URL", "")]));
        assert!(!with(None, &[("CLAUDE_CODE_USE_BEDROCK", "1")]));
        assert!(!with(None, &[("CLAUDE_CODE_USE_VERTEX", "true")]));
        assert!(with(None, &[("CLAUDE_CODE_USE_VERTEX", "0")]));
        // The user's own word on tool search goes before both.
        assert!(!with(None, &[("ENABLE_TOOL_SEARCH", "false")]));
        let on = [("ENABLE_TOOL_SEARCH", "true")];
        assert!(with(Some("https://models.example.com"), &on));
    }

    #[test]
    fn settings_json_model_is_read_when_no_pick() {
        // Machine-dependent; the pin is that a present key resolves and an
        // absent one doesn't error.
        let model = settings_model();
        if let Some(m) = model {
            assert!(!m.is_empty());
        }
    }
}
