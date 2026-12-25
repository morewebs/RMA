//! Claude Code on a model connection: its own environment variables, for this
//! process only.

use openremote_core::{ConnectionModel, EndpointAuthKind};
use openremote_harness::connection::LaunchParts;
use openremote_harness::{DriverError, EndpointBinding};

/// Every name Claude Code asks for a model by. Its subagents, its small-model
/// chores and its aliases would otherwise ask the server for Claude models.
pub(crate) const MODEL_NAMES: [&str; 7] = [
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "CLAUDE_CODE_SUBAGENT_MODEL",
];

/// Set in the user's shell, these would send the login or headers of another
/// provider to the server, or go to another provider altogether.
pub(crate) const NOT_INHERITED: [&str; 9] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_UNIX_SOCKET",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_MANTLE",
];

/// For a model whose server states no size. Claude Code would take such a
/// model for one of 1M tokens and never compact in time. Few models offered
/// for coding take less than this.
const UNKNOWN_CONTEXT: u64 = 128_000;

/// The size Claude Code compacts for. None leaves it to Claude Code, which
/// knows its own models.
fn context(model: &ConnectionModel) -> Option<u64> {
    let own = model.id.to_ascii_lowercase().contains("claude");
    model.context.or((!own).then_some(UNKNOWN_CONTEXT))
}

pub(crate) fn apply(endpoint: &EndpointBinding) -> Result<LaunchParts, DriverError> {
    if endpoint.harness != "claude" {
        return Err(DriverError::Harness(
            "this model connection belongs to another App".to_string(),
        ));
    }
    let key = endpoint.key()?;
    let mut parts = LaunchParts {
        // Claude Code adds /v1/messages itself.
        env: vec![("ANTHROPIC_BASE_URL", endpoint.root()?.without_v1())],
        env_remove: NOT_INHERITED.to_vec(),
        ..LaunchParts::default()
    };
    // With neither set, Claude Code sends the user's saved login, so a server
    // that takes no key gets the placeholder as a bearer.
    let (sent, unset) = match endpoint.auth_kind {
        EndpointAuthKind::ApiKey => ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"),
        EndpointAuthKind::Bearer | EndpointAuthKind::None => {
            ("ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY")
        }
    };
    parts.env.push((sent, key));
    parts.env_remove.push(unset);
    if let Some(model) = &endpoint.model {
        parts
            .env
            .extend(MODEL_NAMES.map(|name| (name, model.id.clone())));
        if let Some(context) = context(model) {
            parts
                .env
                .push(("CLAUDE_CODE_MAX_CONTEXT_TOKENS", context.to_string()));
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use openremote_core::EndpointAuthKind::{ApiKey, Bearer, None as NoKey};
    use openremote_core::WireFormat;
    use openremote_harness::connection::fixture_binding;

    use super::*;

    fn binding(base_url: &str, auth_kind: EndpointAuthKind) -> EndpointBinding {
        let mut binding = fixture_binding("claude", WireFormat::Messages);
        binding.base_url = base_url.into();
        binding.auth_kind = auth_kind;
        binding.model = None;
        binding
    }

    fn value<'a>(parts: &'a LaunchParts, name: &str) -> Option<&'a str> {
        let mut env = parts.env.iter();
        env.find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn a_keyless_endpoint_sends_a_placeholder_never_the_saved_login() {
        let mut keyless = binding("http://h:1", NoKey);
        keyless.secret = None;
        let parts = apply(&keyless).unwrap();
        assert_eq!(
            parts.env,
            vec![
                ("ANTHROPIC_BASE_URL", "http://h:1".to_string()),
                ("ANTHROPIC_AUTH_TOKEN", "rma-no-key".to_string()),
            ]
        );
        assert!(parts.env_remove.contains(&"ANTHROPIC_API_KEY"));
        for other in [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_ANTHROPIC_AWS",
            "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
            "CLAUDE_CODE_USE_MANTLE",
        ] {
            assert!(parts.env_remove.contains(&other), "{other}");
        }
        assert!(parts.args.is_empty());
    }

    #[test]
    fn an_address_ending_in_v1_loses_it() {
        for (typed, sent) in [
            ("http://h:1/v1", "http://h:1"),
            ("http://h:1/v1/", "http://h:1"),
            ("http://h:1/api/v1", "http://h:1/api"),
            ("http://h:1/api", "http://h:1/api"),
            ("http://h:1", "http://h:1"),
        ] {
            let parts = apply(&binding(typed, NoKey)).unwrap();
            assert_eq!(value(&parts, "ANTHROPIC_BASE_URL"), Some(sent), "{typed}");
        }
    }

    #[test]
    fn a_key_goes_out_the_way_the_endpoint_takes_it() {
        let bearer = apply(&binding("http://h:1", Bearer)).unwrap();
        assert_eq!(value(&bearer, "ANTHROPIC_AUTH_TOKEN"), Some("fake"));
        assert!(bearer.env_remove.contains(&"ANTHROPIC_API_KEY"));
        let api_key = apply(&binding("http://h:1", ApiKey)).unwrap();
        assert_eq!(value(&api_key, "ANTHROPIC_API_KEY"), Some("fake"));
        assert!(api_key.env_remove.contains(&"ANTHROPIC_AUTH_TOKEN"));
        // A missing or empty key refuses the start: an empty value would
        // bring the saved login back.
        let mut missing = binding("http://h:1", Bearer);
        missing.secret = None;
        assert!(apply(&missing).is_err());
        missing.secret = Some(openremote_core::EndpointSecret::new(String::new()));
        assert!(apply(&missing).is_err());
    }

    #[test]
    fn every_name_claude_code_knows_means_the_chosen_model() {
        let parts = apply(&fixture_binding("claude", WireFormat::Messages)).unwrap();
        for name in MODEL_NAMES {
            assert_eq!(value(&parts, name), Some("qwen/coder:7b"), "{name}");
        }
        assert_eq!(
            value(&parts, "CLAUDE_CODE_MAX_CONTEXT_TOKENS"),
            Some("32000")
        );
        // The user's own Claude names stay theirs on a server that has them.
        let own = apply(&binding("http://h:1", Bearer)).unwrap();
        assert!(value(&own, "ANTHROPIC_DEFAULT_OPUS_MODEL").is_none());
    }

    #[test]
    fn a_model_of_unknown_size_is_not_taken_for_a_million_tokens() {
        let size = |id: &str| {
            let mut binding = fixture_binding("claude", WireFormat::Messages);
            let model = binding.model.as_mut().unwrap();
            model.id = id.into();
            model.context = None;
            let parts = apply(&binding).unwrap();
            value(&parts, "CLAUDE_CODE_MAX_CONTEXT_TOKENS").map(str::to_string)
        };
        assert_eq!(size("qwen/coder:7b").as_deref(), Some("128000"));
        // Claude Code knows the size of a Claude model.
        assert_eq!(size("anthropic/claude-opus-5-6"), None);
    }

    #[test]
    fn another_apps_connection_is_refused() {
        assert!(apply(&fixture_binding("codex", WireFormat::Messages)).is_err());
    }
}
