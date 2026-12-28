//! What a chat on a model connection adds to its App's process, in the words
//! the drivers share. Each driver's own `connection` module fills it in.

use openremote_core::EndpointAuthKind;
use openremote_core::address::ApiRoot;
use openremote_core::connections::{ConnectionModel, WireFormat};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::{DriverError, EndpointBinding};

/// The provider id a connection goes by inside an App. It stands apart from
/// the ids the App and the user's own config define.
pub const PROVIDER: &str = "rma";
/// Holds the key in the App's process. The name has KEY in it, which the Apps
/// that filter what their shell inherits look for.
pub const KEY_ENV: &str = "RMA_MODEL_KEY";
/// Sent to a server that takes no key. Without one, several Apps fall back to
/// a login of the user's and send that to the server instead.
pub const NO_KEY_PLACEHOLDER: &str = "rma-no-key";

/// The changes to an App's launch. `Debug` never shows a value that may hold
/// the key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LaunchParts {
    pub env: Vec<(&'static str, String)>,
    /// What must not be inherited from the user's shell.
    pub env_remove: Vec<&'static str>,
    /// Never holds the key: other programs can read a command line.
    pub args: Vec<String>,
    /// A config document for the App's own config variable. May hold the key.
    pub config: Option<Value>,
    /// The model in the App's own spelling, instead of the chat's.
    pub model: Option<String>,
}

impl LaunchParts {
    /// Sets the environment. The driver places `args` and `config` itself.
    pub fn set_env(&self, command: &mut Command) {
        for name in &self.env_remove {
            command.env_remove(name);
        }
        for (name, value) in &self.env {
            command.env(name, value);
        }
    }
}

impl std::fmt::Debug for LaunchParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(name, _)| *name).collect();
        f.debug_struct("LaunchParts")
            .field("env", &names)
            .field("env_remove", &self.env_remove)
            .field("args", &self.args)
            .field("config", &self.config.as_ref().map(|_| "[redacted]"))
            .field("model", &self.model)
            .finish()
    }
}

impl EndpointBinding {
    /// The credential to send. A server that needs none gets a placeholder; a
    /// missing key refuses the start.
    pub fn key(&self) -> Result<String, DriverError> {
        if self.auth_kind == EndpointAuthKind::None {
            return Ok(NO_KEY_PLACEHOLDER.to_string());
        }
        self.secret
            .as_ref()
            .filter(|secret| !secret.is_empty())
            .map(|secret| secret.expose_secret().to_string())
            .ok_or_else(|| {
                DriverError::Harness(format!("'{}' needs a key in Models", self.endpoint_name))
            })
    }

    pub fn root(&self) -> Result<ApiRoot, DriverError> {
        ApiRoot::saved(&self.base_url).map_err(|error| DriverError::Harness(error.to_string()))
    }

    /// The address for clients that add only the last part of a path, such as
    /// `/messages` or `/chat/completions`.
    pub fn versioned_base(&self) -> Result<String, DriverError> {
        let root = self.root()?;
        Ok(match self.wire {
            WireFormat::Messages => {
                let url = root.url("messages");
                url.strip_suffix("/messages").unwrap_or(&url).to_string()
            }
            _ => root.with_v1(),
        })
    }

    /// The model, for an App that must be told which one it runs.
    pub fn chosen_model(&self) -> Result<&ConnectionModel, DriverError> {
        self.model.as_ref().ok_or_else(|| {
            DriverError::Harness(format!("choose a model of '{}'", self.endpoint_name))
        })
    }
}

/// The provider and model for OpenCode, and for Kilo Code, which is built on
/// it. OpenCode 1 reads this shape and so does 2 (seen on 2.5.1, for all three
/// packages).
pub fn opencode_config(endpoint: &EndpointBinding) -> Result<LaunchParts, DriverError> {
    let chosen = endpoint.chosen_model()?;
    let key = endpoint.key()?;
    let package = match endpoint.wire {
        WireFormat::Messages => "@ai-sdk/anthropic",
        WireFormat::Responses => "@ai-sdk/openai",
        _ => "@ai-sdk/openai-compatible",
    };
    let mut options = json!({"baseURL": endpoint.versioned_base()?, "apiKey": key});
    // The packages send the key one way each. The other way goes in a header.
    match (endpoint.wire, endpoint.auth_kind) {
        (WireFormat::Messages, EndpointAuthKind::Bearer) => {
            options["headers"] = json!({"Authorization": format!("Bearer {key}")});
        }
        (WireFormat::Responses | WireFormat::Chat, EndpointAuthKind::ApiKey) => {
            options["headers"] = json!({"x-api-key": key});
        }
        _ => {}
    }
    let mut model = json!({"name": chosen.name, "tool_call": chosen.tools != Some(false)});
    if let Some(context) = chosen.context {
        model["limit"] = json!({"context": context, "output": reply_ceiling(context)});
    }
    if chosen.images == Some(false) {
        model["attachment"] = json!(false);
        model["modalities"] = json!({"input": ["text"], "output": ["text"]});
    }
    let name = format!("{PROVIDER}/{}", chosen.id);
    let mut provider = json!({"name": endpoint.endpoint_name, "npm": package, "options": options});
    provider["models"][&chosen.id] = model;
    Ok(LaunchParts {
        // The small model does chores such as titles: on another provider it
        // would send the chat's words there.
        config: Some(json!({
            "model": name,
            "small_model": name,
            "provider": {PROVIDER: provider},
        })),
        model: Some(name),
        ..LaunchParts::default()
    })
}

/// How long a reply an App may ask for, when only the context size is known.
pub fn reply_ceiling(context: u64) -> u64 {
    (context / 4).clamp(1, 16_384)
}

/// A binding for the drivers' tests: a Chat Completions server with a key.
#[doc(hidden)]
pub fn fixture_binding(harness: &str, wire: WireFormat) -> EndpointBinding {
    EndpointBinding {
        endpoint_id: "c-1".into(),
        harness: harness.into(),
        endpoint_name: "Office".into(),
        base_url: "http://h:1".into(),
        auth_kind: EndpointAuthKind::Bearer,
        secret: Some(openremote_core::EndpointSecret::new("fake".into())),
        wire,
        model: Some(ConnectionModel {
            id: "qwen/coder:7b".into(),
            name: "Qwen Coder".into(),
            model_type: openremote_core::connections::ModelType::Chat,
            context: Some(32_000),
            tools: Some(true),
            images: Some(false),
            reasoning_efforts: Vec::new(),
            tested: true,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_gets_one_provider_with_the_chosen_model() {
        let parts = opencode_config(&fixture_binding("opencode", WireFormat::Chat)).unwrap();
        assert_eq!(
            parts.config.unwrap(),
            json!({
                "model": "rma/qwen/coder:7b",
                "small_model": "rma/qwen/coder:7b",
                "provider": {"rma": {
                    "name": "Office",
                    "npm": "@ai-sdk/openai-compatible",
                    "options": {"baseURL": "http://h:1/v1", "apiKey": "fake"},
                    "models": {"qwen/coder:7b": {
                        "name": "Qwen Coder",
                        "tool_call": true,
                        "limit": {"context": 32000, "output": 8000},
                        "attachment": false,
                        "modalities": {"input": ["text"], "output": ["text"]},
                    }},
                }},
            })
        );
        assert_eq!(parts.model.as_deref(), Some("rma/qwen/coder:7b"));
        assert!(parts.args.is_empty());
    }

    #[test]
    fn opencode_sends_the_key_the_way_the_server_takes_it() {
        let options = |wire, auth| {
            let mut binding = fixture_binding("opencode", wire);
            binding.auth_kind = auth;
            let config = opencode_config(&binding).unwrap().config.unwrap();
            config["provider"]["rma"]["options"].clone()
        };
        use EndpointAuthKind::{ApiKey, Bearer, None};
        assert_eq!(
            options(WireFormat::Messages, Bearer)["headers"],
            json!({"Authorization": "Bearer fake"})
        );
        assert_eq!(
            options(WireFormat::Messages, ApiKey)["headers"],
            Value::Null
        );
        assert_eq!(
            options(WireFormat::Responses, ApiKey)["headers"],
            json!({"x-api-key": "fake"})
        );
        assert_eq!(options(WireFormat::Chat, None)["apiKey"], "rma-no-key");
    }

    #[test]
    fn what_is_not_known_about_a_model_is_left_out() {
        let mut binding = fixture_binding("kilo", WireFormat::Chat);
        let model = binding.model.as_mut().unwrap();
        (model.context, model.images, model.tools) = (None, None, None);
        let config = opencode_config(&binding).unwrap().config.unwrap();
        assert_eq!(
            config["provider"]["rma"]["models"]["qwen/coder:7b"],
            json!({"name": "Qwen Coder", "tool_call": true})
        );
    }

    #[test]
    fn a_missing_key_refuses_and_nothing_prints_one() {
        let mut binding = fixture_binding("kilo", WireFormat::Chat);
        let parts = opencode_config(&binding).unwrap();
        assert!(!format!("{parts:?} {binding:?}").contains("fake"));
        binding.secret = None;
        assert!(binding.key().is_err());
        binding.model = None;
        assert!(binding.chosen_model().is_err());
    }
}
