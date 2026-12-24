//! OpenCode on a model connection: one more provider in the config document
//! its driver passes in the environment.

use openremote_harness::connection::{LaunchParts, opencode_config};
use openremote_harness::{DriverError, EndpointBinding};

pub(crate) fn apply(endpoint: &EndpointBinding) -> Result<LaunchParts, DriverError> {
    if endpoint.harness != "opencode" {
        return Err(DriverError::Harness(
            "this model connection belongs to another App".to_string(),
        ));
    }
    opencode_config(endpoint)
}

#[cfg(test)]
mod tests {
    use openremote_core::WireFormat;
    use openremote_harness::connection::fixture_binding;

    use super::*;

    #[test]
    fn only_opencodes_own_connections_apply() {
        let parts = apply(&fixture_binding("opencode", WireFormat::Chat)).unwrap();
        assert!(parts.config.is_some() && parts.args.is_empty() && parts.env.is_empty());
        assert!(apply(&fixture_binding("kilo", WireFormat::Chat)).is_err());
    }
}
