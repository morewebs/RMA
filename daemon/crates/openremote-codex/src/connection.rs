//! Codex on a model connection: a provider of its own, set for this process
//! with `-c`. The user's config.toml is read as always and never written.

use openremote_core::EndpointAuthKind;
use openremote_harness::connection::{KEY_ENV, LaunchParts, PROVIDER};
use openremote_harness::{DriverError, EndpointBinding};

pub(crate) fn apply(endpoint: &EndpointBinding) -> Result<LaunchParts, DriverError> {
    if endpoint.harness != "codex" {
        return Err(DriverError::Harness(
            "this model connection belongs to another App".to_string(),
        ));
    }
    let model = endpoint.chosen_model()?;
    // Codex names the variable, never the key. It is always named: a provider
    // without one can be sent the login Codex has saved.
    let mut provider = format!(
        "name={},base_url={},env_key={},wire_api=\"responses\",requires_openai_auth=false,supports_websockets=false",
        quoted(&endpoint.endpoint_name),
        quoted(&endpoint.versioned_base()?),
        quoted(KEY_ENV),
    );
    if endpoint.auth_kind == EndpointAuthKind::ApiKey {
        provider.push_str(&format!(
            ",env_http_headers={{\"x-api-key\"={}}}",
            quoted(KEY_ENV)
        ));
    }
    let mut settings = vec![
        format!("model_provider={}", quoted(PROVIDER)),
        format!("model_providers.{PROVIDER}={{{provider}}}"),
        // OpenAI runs these itself; no other server has them.
        "web_search=\"disabled\"".to_string(),
        "features.image_generation=false".to_string(),
    ];
    if let Some(context) = model.context {
        settings.push(format!("model_context_window={context}"));
    }
    Ok(LaunchParts {
        env: vec![(KEY_ENV, endpoint.key()?)],
        args: settings
            .into_iter()
            .flat_map(|setting| ["-c".to_string(), setting])
            .collect(),
        ..LaunchParts::default()
    })
}

/// A TOML string. JSON's escapes are all TOML's too, except that TOML also
/// wants DEL escaped.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text)
        .to_string()
        .replace('\u{7f}', "\\u007f")
}

/// Refuses a thread that would run on another provider than the chat's.
pub(crate) fn verify(started: &serde_json::Value) -> Result<(), DriverError> {
    match started["modelProvider"].as_str() {
        Some(PROVIDER) => Ok(()),
        _ => Err(DriverError::Harness(
            "Codex did not select this chat's model connection".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use openremote_core::WireFormat;
    use openremote_harness::connection::fixture_binding;

    use super::*;

    #[test]
    fn codex_gets_a_provider_of_its_own_and_no_key_on_its_command_line() {
        let mut binding = fixture_binding("codex", WireFormat::Responses);
        binding.endpoint_name = "My \"big\" server".into();
        let parts = apply(&binding).unwrap();
        assert_eq!(
            parts.args,
            [
                "-c",
                "model_provider=\"rma\"",
                "-c",
                "model_providers.rma={name=\"My \\\"big\\\" server\",base_url=\"http://h:1/v1\",env_key=\"RMA_MODEL_KEY\",wire_api=\"responses\",requires_openai_auth=false,supports_websockets=false}",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "features.image_generation=false",
                "-c",
                "model_context_window=32000",
            ]
        );
        assert_eq!(parts.env, [("RMA_MODEL_KEY", "fake".to_string())]);
        assert!(!parts.args.concat().contains("fake"));
    }

    #[test]
    fn a_server_without_a_key_never_gets_the_saved_login() {
        let mut binding = fixture_binding("codex", WireFormat::Responses);
        binding.auth_kind = EndpointAuthKind::None;
        binding.secret = None;
        let parts = apply(&binding).unwrap();
        assert_eq!(parts.env, [("RMA_MODEL_KEY", "rma-no-key".to_string())]);
        assert!(parts.args[3].contains("env_key=\"RMA_MODEL_KEY\""));
    }

    #[test]
    fn an_x_api_key_server_gets_the_header_too() {
        let mut binding = fixture_binding("codex", WireFormat::Responses);
        binding.auth_kind = EndpointAuthKind::ApiKey;
        let parts = apply(&binding).unwrap();
        assert!(parts.args[3].contains("env_http_headers={\"x-api-key\"=\"RMA_MODEL_KEY\"}"));
        assert!(!parts.args.concat().contains("fake"));
    }

    #[test]
    fn a_thread_on_another_provider_is_refused() {
        assert!(verify(&serde_json::json!({"modelProvider": "rma"})).is_ok());
        assert!(verify(&serde_json::json!({"modelProvider": "openai"})).is_err());
        assert!(verify(&serde_json::json!({})).is_err());
    }
}
