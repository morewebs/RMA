//! Kilo Code on a model connection: its inline config variable, for this
//! process only. Other ACP Apps have no such way in that RMA knows of.

use openremote_harness::connection::{LaunchParts, opencode_config};
use openremote_harness::{DriverError, EndpointBinding};

/// Kilo Code merges this document over the user's own config.
const CONFIG_ENV: &str = "KILO_CONFIG_CONTENT";

pub(crate) fn apply(app: &str, endpoint: &EndpointBinding) -> Result<LaunchParts, DriverError> {
    if app != "kilo" || endpoint.harness != app {
        return Err(DriverError::Harness(
            "this App can't use model connections".to_string(),
        ));
    }
    let mut parts = opencode_config(endpoint)?;
    if let Some(config) = parts.config.take() {
        parts.env.push((CONFIG_ENV, config.to_string()));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use openremote_core::WireFormat;
    use openremote_harness::connection::fixture_binding;

    use super::*;

    #[test]
    fn kilo_reads_the_provider_from_its_environment() {
        let binding = fixture_binding("kilo", WireFormat::Chat);
        let parts = apply("kilo", &binding).unwrap();
        assert!(parts.args.is_empty() && parts.config.is_none());
        assert_eq!(parts.model.as_deref(), Some("rma/qwen/coder:7b"));
        let [(name, config)] = parts.env.as_slice() else {
            panic!("one variable");
        };
        assert_eq!(*name, "KILO_CONFIG_CONTENT");
        let config: serde_json::Value = serde_json::from_str(config).unwrap();
        let provider = &config["provider"]["rma"];
        assert_eq!(provider["npm"], "@ai-sdk/openai-compatible");
        assert_eq!(provider["options"]["baseURL"], "http://h:1/v1");
    }

    #[test]
    fn no_other_acp_app_takes_one() {
        let binding = fixture_binding("kilo", WireFormat::Chat);
        assert!(apply("my-agent", &binding).is_err());
    }
}
