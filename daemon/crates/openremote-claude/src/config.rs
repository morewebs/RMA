//! Claude's own model resolution, read the way claude itself reads it -
//! claude's documented priority (its headless docs): the `--model` we pass
//! → `ANTHROPIC_MODEL` → the `model` key in `~/.claude/settings.json` →
//! `ANTHROPIC_DEFAULT_MODEL`. An added account has a settings file of its
//! own. The pick is the caller's rung; this reads the rest. The first
//! turn's `system/init` replaces whatever this says with the wire's truth.

use std::path::Path;

use serde_json::Value;

/// The configured model, claude's own priority order. `None` when every
/// rung is silent - claude's built-in default then governs, and the
/// catalog's `default` alias (the models handshake's recommended row) is
/// the pre-send fact that names it. `account` is the folder of the added
/// account the chat runs on (none: the existing sign-in).
pub fn configured_model(picked: Option<&str>, account: Option<&Path>) -> Option<String> {
    model_of(picked, settings(account).as_ref(), process_env(account))
}

/// The variables Claude Code is started with. An added account does not get
/// them all.
fn process_env(account: Option<&Path>) -> impl Fn(&str) -> Option<String> {
    let unset = account.map_or_else(Vec::new, |_| crate::account::unset_env());
    move |key| {
        if unset.contains(&key) {
            return None;
        }
        std::env::var_os(key).map(|value| value.to_string_lossy().into_owned())
    }
}

fn model_of(
    picked: Option<&str>,
    settings: Option<&Value>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let set = |key: &str| env(key).filter(|model| !model.is_empty());
    picked
        .map(String::from)
        .or_else(|| set("ANTHROPIC_MODEL"))
        .or_else(|| settings_model(settings?))
        .or_else(|| set("ANTHROPIC_DEFAULT_MODEL"))
}

/// Whether the user left Claude Code's own next-message suggestions on. It
/// has them on until its settings say otherwise.
pub fn suggests_prompts() -> bool {
    suggests(settings(None).as_ref())
}

fn suggests(settings: Option<&Value>) -> bool {
    settings.and_then(|s| s.get("promptSuggestionEnabled")?.as_bool()) != Some(false)
}

/// The first version whose tool search is known to be as documented now,
/// Google Cloud included (it was off there from 2.1.119 to 2.1.220).
const TOOL_SEARCH: &[u64] = &[2, 1, 221];
/// The first that also uses it behind a gateway without being told to.
const TOOL_SEARCH_BEHIND_A_GATEWAY: &[u64] = &[2, 1, 304];

/// Whether Claude Code loads tool definitions only when it needs them (its
/// "tool search"), for a chat RMA starts on `model` (none: what Claude Code
/// picks), `endpoint` (none: the one it picks) and `account` (the folder of an
/// added one), with the `version` RMA found installed. Follows
/// <https://code.claude.com/docs/en/mcp>, "Configure tool search". False
/// wherever that cannot be told from here: Claude Code may then send every
/// listed tool with every request.
pub fn loads_tools_on_demand(
    version: Option<&str>,
    model: Option<&str>,
    endpoint: Option<&str>,
    account: Option<&Path>,
) -> bool {
    let settings = settings(account);
    let env = process_env(account);
    on_demand(version, model, endpoint, settings.as_ref(), env)
}

fn on_demand(
    version: Option<&str>,
    model: Option<&str>,
    endpoint: Option<&str>,
    settings: Option<&Value>,
    process_env: impl Fn(&str) -> Option<String>,
) -> bool {
    // Claude Code sets its settings' `env` over what it is started with.
    let env = |key: &str| {
        settings
            .and_then(|s| s.get("env")?.get(key)?.as_str().map(String::from))
            .or_else(|| process_env(key))
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
    };
    let is_on = |key: &str| {
        env(key).is_some_and(|value| !matches!(value.as_str(), "0" | "false" | "no" | "off"))
    };
    let since = |first: &[u64]| version.is_some_and(|v| at_least(v, first));
    if !since(TOOL_SEARCH)
        // Goes before `ENABLE_TOOL_SEARCH`. An organization can lift it, which
        // is not seen here.
        || is_on("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS")
        // A deployment hosted on Azure refuses tool search, and nothing here
        // says which ones are.
        || is_on("CLAUDE_CODE_USE_FOUNDRY")
        || settings
            .and_then(|s| s.pointer("/permissions/deny")?.as_array())
            .is_some_and(|denied| denied.iter().any(|tool| tool == "ToolSearch"))
    {
        return false;
    }
    let search = env("ENABLE_TOOL_SEARCH");
    match search.as_deref() {
        None => {}
        // `auto` still sends every tool while they fill only a small part of
        // the context.
        Some(value) if value.starts_with("auto") => return false,
        Some(_) if !is_on("ENABLE_TOOL_SEARCH") => return false,
        Some(_) => {}
    }
    // Bedrock and Anthropic's own services on AWS and Google Cloud follow the
    // default. None of these uses `ANTHROPIC_BASE_URL`.
    let vertex = is_on("CLAUDE_CODE_USE_VERTEX");
    let cloud = vertex
        || [
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_MANTLE",
            "CLAUDE_CODE_USE_ANTHROPIC_AWS",
            "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
        ]
        .into_iter()
        .any(is_on);
    let gateway = !cloud
        && endpoint
            .map(str::to_ascii_lowercase)
            .or_else(|| env("ANTHROPIC_BASE_URL"))
            .is_some_and(|url| {
                let host = url.strip_prefix("https://").unwrap_or_default();
                host.split(['/', ':']).next() != Some("api.anthropic.com")
            });
    if gateway && search.is_none() && !since(TOOL_SEARCH_BEHIND_A_GATEWAY) {
        return false;
    }
    // Older models get every tool, whatever the settings say.
    let oldest: &[u64] = if vertex { &[4, 5] } else { &[4] };
    let recent = |model: &str| {
        model
            .split_once("claude")
            .is_some_and(|(_, generation)| at_least(generation, oldest))
    };
    let model = model_of(model, settings, env).map(|m| m.trim().to_ascii_lowercase());
    let model = model.as_deref().unwrap_or("default");
    // An alias is a recent model unless the user pinned it to another.
    let pins: &[&str] = match model.strip_suffix("[1m]").unwrap_or(model) {
        "default" | "opusplan" => &[
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
        ],
        "opus" | "best" => &["ANTHROPIC_DEFAULT_OPUS_MODEL"],
        "sonnet" => &["ANTHROPIC_DEFAULT_SONNET_MODEL"],
        "haiku" => &["ANTHROPIC_DEFAULT_HAIKU_MODEL"],
        "fable" => &["ANTHROPIC_DEFAULT_FABLE_MODEL"],
        name => return recent(name),
    };
    pins.iter()
        .all(|pin| env(pin).is_none_or(|model| recent(&model)))
}

/// Whether the numbers in a version or a model's name (`-sonnet-4-5-20250929`)
/// come to `first` or later. Its date is not one of them.
fn at_least(text: &str, first: &[u64]) -> bool {
    let numbers: Vec<u64> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| part.len() < 8)
        .filter_map(|part| part.parse().ok())
        .collect();
    numbers.as_slice() >= first
}

/// The `settings.json` of an added account, or of the existing sign-in, when
/// there is one that reads.
fn settings(account: Option<&Path>) -> Option<Value> {
    if let Some(home) = account {
        return crate::account::own_settings(home);
    }
    let file = crate::conversations::config_dir()?.join("settings.json");
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// The settings' top-level `model` key.
fn settings_model(settings: &Value) -> Option<String> {
    settings
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn suggestions_are_on_until_claudes_settings_turn_them_off() {
        assert!(suggests(None));
        assert!(suggests(Some(&json!({"model": "opus"}))));
        assert!(!suggests(Some(&json!({"promptSuggestionEnabled": false}))));
    }

    #[test]
    fn the_pick_wins_over_every_rung_below() {
        // The caller's own pick is the first rung - config never overrides it.
        let picked = configured_model(Some("opus"), None);
        assert_eq!(picked, Some("opus".to_string()));
    }

    #[test]
    fn an_accounts_chat_reads_the_accounts_settings() {
        let home = std::env::temp_dir().join(format!("or-claude-account-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let written = json!({
            "model": "claude-made-up-5",
            "env": {"ANTHROPIC_API_KEY": "made-up", "EDITOR": "vi"}
        });
        std::fs::write(home.join("settings.json"), written.to_string()).unwrap();
        let read = settings(Some(&home));
        std::fs::remove_dir_all(&home).unwrap();
        let model = model_of(None, read.as_ref(), |_| None);
        assert_eq!(model.as_deref(), Some("claude-made-up-5"));
        // What the account's process is not given does not count here either.
        assert_eq!(read.unwrap()["env"], json!({"EDITOR": "vi"}));
        assert_eq!(settings(Some(&home)), None);
        assert_eq!(process_env(Some(&home))("ANTHROPIC_API_KEY"), None);
    }

    const NOW: Option<&str> = Some("2.1.305");

    /// With these in the settings' `env`.
    fn defers(
        version: Option<&str>,
        model: Option<&str>,
        endpoint: Option<&str>,
        set: &[(&str, &str)],
    ) -> bool {
        let env: serde_json::Map<String, Value> = set
            .iter()
            .map(|(key, value)| (key.to_string(), json!(value)))
            .collect();
        on_demand(version, model, endpoint, Some(&json!({"env": env})), |_| {
            None
        })
    }

    #[test]
    fn tools_load_on_demand_from_the_version_that_does_so() {
        let gateway = Some("https://models.example.com");
        for (version, own, behind) in [
            (None, false, false),
            (Some("2.1.220"), false, false),
            (Some("2.1.221"), true, false),
            (Some("2.1.303"), true, false),
            (Some("2.1.304"), true, true),
            (Some("2.2.0"), true, true),
        ] {
            assert_eq!(defers(version, None, None, &[]), own, "{version:?}");
            assert_eq!(defers(version, None, gateway, &[]), behind, "{version:?}");
        }
        let old = Some("2.1.303");
        assert!(defers(old, None, Some("https://api.anthropic.com/"), &[]));
        assert!(!defers(
            old,
            None,
            Some("https://api.anthropic.com.example.com"),
            &[]
        ));
        let local = ("ANTHROPIC_BASE_URL", "http://127.0.0.1:4000");
        assert!(!defers(old, None, None, &[local]));
        assert!(defers(NOW, None, None, &[local]));
        assert!(defers(old, None, None, &[("ANTHROPIC_BASE_URL", "")]));
        // Told to, an older one does it behind a gateway too.
        assert!(defers(
            old,
            None,
            gateway,
            &[("ENABLE_TOOL_SEARCH", "true")]
        ));
    }

    #[test]
    fn tools_load_on_demand_only_for_models_that_can() {
        let vertex = [("CLAUDE_CODE_USE_VERTEX", "1")];
        for (model, own, on_vertex) in [
            ("claude-3-5-haiku-20241022", false, false),
            ("claude-3-opus-20240229", false, false),
            ("claude-sonnet-4-20250514", true, false),
            ("claude-opus-4-1@20250805", true, false),
            ("claude-sonnet-4-5@20250929", true, true),
            ("us.anthropic.claude-haiku-4-5-20251001-v1:0", true, true),
            ("claude-opus-4-6[1m]", true, true),
            ("claude-sonnet-5", true, true),
            ("Sonnet[1m]", true, true),
            // A gateway's own name says nothing about the model.
            ("my-model-9", false, false),
        ] {
            assert_eq!(defers(NOW, Some(model), None, &[]), own, "{model}");
            assert_eq!(
                defers(NOW, Some(model), None, &vertex),
                on_vertex,
                "{model}"
            );
        }
        let pinned = ("ANTHROPIC_DEFAULT_SONNET_MODEL", "claude-sonnet-4@20250514");
        let set = [vertex[0], pinned];
        assert!(!defers(NOW, Some("sonnet"), None, &set));
        assert!(!defers(NOW, None, None, &set));
        assert!(defers(NOW, Some("opus"), None, &set));
        let model = ("ANTHROPIC_MODEL", "claude-3-7-sonnet-20250219");
        assert!(!defers(NOW, None, None, &[model]));
    }

    #[test]
    fn tools_load_on_demand_unless_the_provider_or_the_user_says_otherwise() {
        let with = |set: &[(&str, &str)]| defers(NOW, None, None, set);
        for provider in [
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_MANTLE",
            "CLAUDE_CODE_USE_VERTEX",
        ] {
            assert!(with(&[(provider, "1")]), "{provider}");
        }
        assert!(!with(&[("CLAUDE_CODE_USE_FOUNDRY", "1")]));
        assert!(with(&[("CLAUDE_CODE_USE_FOUNDRY", "0")]));
        assert!(!with(&[("ENABLE_TOOL_SEARCH", "false")]));
        assert!(!with(&[("ENABLE_TOOL_SEARCH", "auto:5")]));
        let no_betas = ("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", "1");
        assert!(!with(&[no_betas]));
        assert!(!with(&[no_betas, ("ENABLE_TOOL_SEARCH", "true")]));
        assert!(with(&[("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", "0")]));
        let denied = json!({"permissions": {"deny": ["ToolSearch"]}});
        assert!(!on_demand(NOW, None, None, Some(&denied), |_| None));
        // From the process, where the settings say nothing.
        assert!(!on_demand(NOW, None, None, None, |key| {
            (key == no_betas.0).then(|| no_betas.1.to_string())
        }));
    }

    #[test]
    fn the_settings_model_sits_between_the_two_variables() {
        let settings = json!({"model": "sonnet"});
        let empty = json!({"model": ""});
        let set = |key: &'static str| move |asked: &str| (asked == key).then(|| "opus".to_string());
        let model = |env: &dyn Fn(&str) -> Option<String>, settings| model_of(None, settings, env);
        let first = set("ANTHROPIC_MODEL");
        assert_eq!(model(&first, Some(&settings)).as_deref(), Some("opus"));
        let last = set("ANTHROPIC_DEFAULT_MODEL");
        assert_eq!(model(&last, Some(&settings)).as_deref(), Some("sonnet"));
        assert_eq!(model(&last, Some(&empty)).as_deref(), Some("opus"));
        assert_eq!(model(&|_| None, None), None);
    }
}
