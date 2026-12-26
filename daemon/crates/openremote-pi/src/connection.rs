//! Pi on a model connection: an extension of RMA's own that registers the
//! provider for this process. The user's models.json is never written.

use std::path::Path;

use openremote_core::{EndpointAuthKind, WireFormat};
use openremote_harness::connection::{LaunchParts, PROVIDER, reply_ceiling};
use openremote_harness::{DriverError, EndpointBinding};
use serde_json::{Value, json};

const EXTENSION: &str = include_str!("models-extension.js");
/// Carries the provider to the extension, off the command line.
pub(crate) const SETUP_ENV: &str = "OPENREMOTE_PI_MODELS";
/// Pi needs a number. This is the one it uses itself for a model whose
/// context size its config leaves out.
const PI_CONTEXT: u64 = 128_000;

/// `dir` is RMA's folder for Pi, where the extension is written.
pub(crate) fn apply(
    endpoint: &EndpointBinding,
    dir: Option<&Path>,
) -> Result<LaunchParts, DriverError> {
    if endpoint.harness != "pi" {
        return Err(DriverError::Harness(
            "this model connection belongs to another App".to_string(),
        ));
    }
    let dir = dir.ok_or_else(|| {
        DriverError::Spawn("Pi Agent needs a data folder to use a model connection".to_string())
    })?;
    let setup = json!({"id": PROVIDER, "provider": provider(endpoint)?});
    let model = format!("{PROVIDER}/{}", endpoint.chosen_model()?.id);
    let path = dir.join("rma-models.js");
    crate::mcp::write_extension(dir, &path, EXTENSION).map_err(|e| {
        DriverError::Spawn(format!(
            "pi's model extension could not be written at {}: {e}",
            path.display()
        ))
    })?;
    Ok(LaunchParts {
        env: vec![(SETUP_ENV, setup.to_string())],
        args: vec!["-e".to_string(), path.to_string_lossy().into_owned()],
        model: Some(model),
        ..LaunchParts::default()
    })
}

fn provider(endpoint: &EndpointBinding) -> Result<Value, DriverError> {
    let chosen = endpoint.chosen_model()?;
    let key = literal(&endpoint.key()?);
    let (api, base_url) = match endpoint.wire {
        // Pi's Anthropic client adds /v1/messages itself.
        WireFormat::Messages => ("anthropic-messages", endpoint.root()?.without_v1()),
        WireFormat::Responses => ("openai-responses", endpoint.versioned_base()?),
        _ => ("openai-completions", endpoint.versioned_base()?),
    };
    let context = chosen.context.unwrap_or(PI_CONTEXT);
    let input: &[&str] = if chosen.images == Some(true) {
        &["text", "image"]
    } else {
        &["text"]
    };
    let mut model = json!({
        "id": chosen.id,
        "name": chosen.name,
        "reasoning": false,
        "input": input,
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        "contextWindow": context,
        "maxTokens": reply_ceiling(context),
    });
    if api == "openai-completions" {
        // Fields of OpenAI's own that other servers refuse.
        model["compat"] = json!({
            "supportsStore": false,
            "supportsDeveloperRole": false,
            "supportsReasoningEffort": false,
        });
    }
    let mut provider = json!({
        "name": endpoint.endpoint_name,
        "baseUrl": base_url,
        "apiKey": key,
        "api": api,
        "models": [model],
    });
    match (endpoint.wire, endpoint.auth_kind) {
        (WireFormat::Messages, EndpointAuthKind::Bearer) => provider["authHeader"] = json!(true),
        (WireFormat::Responses | WireFormat::Chat, EndpointAuthKind::ApiKey) => {
            provider["headers"] = json!({"x-api-key": key});
        }
        _ => {}
    }
    Ok(provider)
}

/// Pi reads `$NAME` in a key as a variable and a leading `!` as a command to
/// run. This is its way of writing both as themselves.
fn literal(key: &str) -> String {
    let key = key.replace('$', "$$");
    match key.strip_prefix('!') {
        Some(rest) => format!("$!{rest}"),
        None => key,
    }
}

#[cfg(test)]
mod tests {
    use openremote_harness::connection::fixture_binding;

    use super::*;

    #[test]
    fn pi_gets_a_provider_with_the_chosen_model() {
        let binding = fixture_binding("pi", WireFormat::Chat);
        assert_eq!(
            provider(&binding).unwrap(),
            json!({
                "name": "Office",
                "baseUrl": "http://h:1/v1",
                "apiKey": "fake",
                "api": "openai-completions",
                "models": [{
                    "id": "qwen/coder:7b",
                    "name": "Qwen Coder",
                    "reasoning": false,
                    "input": ["text"],
                    "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                    "contextWindow": 32000,
                    "maxTokens": 8000,
                    "compat": {
                        "supportsStore": false,
                        "supportsDeveloperRole": false,
                        "supportsReasoningEffort": false,
                    },
                }],
            })
        );
    }

    #[test]
    fn the_extension_is_loaded_and_the_key_stays_off_the_command_line() {
        let dir = std::env::temp_dir().join(format!("rma-pi-models-{}", std::process::id()));
        let binding = fixture_binding("pi", WireFormat::Chat);
        let parts = apply(&binding, Some(&dir)).unwrap();
        let path = dir.join("rma-models.js");
        assert_eq!(parts.args, ["-e", &*path.to_string_lossy()]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), EXTENSION);
        assert_eq!(parts.model.as_deref(), Some("rma/qwen/coder:7b"));
        assert_eq!(parts.env[0].0, SETUP_ENV);
        assert!(!parts.args.concat().contains("fake"));
        assert!(apply(&binding, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_format_uses_pis_own_client_and_the_servers_header() {
        let mut binding = fixture_binding("pi", WireFormat::Messages);
        let messages = provider(&binding).unwrap();
        assert_eq!(messages["api"], "anthropic-messages");
        assert_eq!(messages["baseUrl"], "http://h:1");
        assert_eq!(messages["authHeader"], true);
        binding.wire = WireFormat::Responses;
        binding.auth_kind = EndpointAuthKind::ApiKey;
        let responses = provider(&binding).unwrap();
        assert_eq!(responses["api"], "openai-responses");
        assert_eq!(responses["headers"]["x-api-key"], "fake");
    }

    #[test]
    fn a_key_is_never_read_as_a_variable_or_a_command() {
        assert_eq!(literal("sk-1"), "sk-1");
        assert_eq!(literal("a$HOME"), "a$$HOME");
        assert_eq!(literal("!whoami"), "$!whoami");
    }
}
