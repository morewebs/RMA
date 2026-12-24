//! Freehand on a model connection: its own launch flags, for a new session.
//! A saved session keeps the address it began with (`freehand/acp.py`), so a
//! chat that changes its source starts a fresh one.

use openremote_core::address::ApiRoot;
use openremote_core::{EndpointAuthKind, WireFormat};
use openremote_harness::connection::{KEY_ENV, LaunchParts};
use openremote_harness::{DriverError, EndpointBinding};

pub(super) fn apply(endpoint: &EndpointBinding, in_wsl: bool) -> Result<LaunchParts, DriverError> {
    let refuse = |why: String| Err(DriverError::Harness(why));
    if endpoint.harness != super::ID {
        return refuse("this model connection belongs to another App".to_string());
    }
    endpoint.chosen_model()?;
    let name = &endpoint.endpoint_name;
    // Freehand sends the key one way for each format.
    let (provider, sends) = match endpoint.wire {
        WireFormat::Messages => ("anthropic", EndpointAuthKind::ApiKey),
        WireFormat::Responses => ("openai-responses", EndpointAuthKind::Bearer),
        _ => ("openai-chat", EndpointAuthKind::Bearer),
    };
    if endpoint.auth_kind != EndpointAuthKind::None && endpoint.auth_kind != sends {
        return refuse(format!(
            "Freehand can't send its key the way '{name}' takes it"
        ));
    }
    let root = endpoint.root()?;
    if in_wsl && is_this_computer(&root) {
        return refuse(format!(
            "Freehand runs in WSL here and can't reach '{name}' on this computer"
        ));
    }
    let base = match endpoint.wire {
        // Its Anthropic client adds /v1/messages itself.
        WireFormat::Messages => root.without_v1(),
        _ => endpoint.versioned_base()?,
    };
    let mut env = vec![(KEY_ENV, endpoint.key()?)];
    if in_wsl {
        // Windows hands a variable to WSL only when it is listed here.
        let listed = std::env::var("WSLENV").unwrap_or_default();
        let listed = [listed.as_str(), KEY_ENV]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(":");
        env.push(("WSLENV", listed));
    }
    // Always named: Freehand looks up a key of its own only when none is.
    let args = [
        ["--provider", provider],
        ["--api-base", &base],
        ["--api-key-env", KEY_ENV],
    ];
    Ok(LaunchParts {
        env,
        args: args.concat().into_iter().map(String::from).collect(),
        ..LaunchParts::default()
    })
}

fn is_this_computer(root: &ApiRoot) -> bool {
    let host = root.host();
    let host = match host.strip_prefix('[') {
        Some(ipv6) => ipv6.split(']').next().unwrap_or(ipv6),
        None => host.split(':').next().unwrap_or(host),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use openremote_harness::connection::fixture_binding;

    use super::*;

    #[test]
    fn freehand_gets_its_flags_and_the_key_in_a_variable() {
        let parts = apply(&fixture_binding("freehand", WireFormat::Chat), false).unwrap();
        assert_eq!(
            parts.args,
            [
                "--provider",
                "openai-chat",
                "--api-base",
                "http://h:1/v1",
                "--api-key-env",
                "RMA_MODEL_KEY",
            ]
        );
        assert_eq!(parts.env, [("RMA_MODEL_KEY", "fake".to_string())]);
    }

    #[test]
    fn a_key_freehand_cannot_send_is_refused() {
        let mut binding = fixture_binding("freehand", WireFormat::Messages);
        assert!(apply(&binding, false).is_err());
        binding.auth_kind = EndpointAuthKind::ApiKey;
        let parts = apply(&binding, false).unwrap();
        assert_eq!(parts.args[1], "anthropic");
        assert_eq!(parts.args[3], "http://h:1");
        binding.wire = WireFormat::Chat;
        assert!(apply(&binding, false).is_err());
    }

    #[test]
    fn freehand_in_wsl_is_not_sent_to_an_address_it_cannot_reach() {
        let mut binding = fixture_binding("freehand", WireFormat::Chat);
        let parts = apply(&binding, true).unwrap();
        let (name, listed) = &parts.env[1];
        assert_eq!(*name, "WSLENV");
        assert!(listed.ends_with("RMA_MODEL_KEY"));
        for here in [
            "http://localhost:4000",
            "http://127.0.0.1:1",
            "http://[::1]:1",
        ] {
            binding.base_url = here.into();
            assert!(apply(&binding, true).is_err(), "{here}");
            assert!(apply(&binding, false).is_ok(), "{here}");
        }
    }
}
