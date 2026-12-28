//! Model connections: a server or a ChatGPT account this machine can use for
//! models, shared by every App the user turns it on for.
//!
//! A connection belongs to the machine, not to an App. Its key is never part
//! of the record: the store keeps it apart, sealed for this user, and hands
//! it out only to run or check the connection.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::EndpointAuthKind;

/// The word a caller sends to choose an App's own provider over the App's
/// default connection. Never stored: a stored chat with no connection id
/// already means the App's own.
pub const APP_SOURCE: &str = "app";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    Server,
    Chatgpt,
}

/// A request format a connection answered in.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WireFormat {
    /// Anthropic Messages.
    Messages,
    /// OpenAI Responses.
    Responses,
    /// OpenAI Chat Completions.
    Chat,
    Transcribe,
    Speech,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ModelType {
    #[default]
    Chat,
    SpeechToText,
    TextToSpeech,
}

/// One model of a connection. What is not known stays `None`, never guessed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct ConnectionModel {
    pub id: String,
    pub name: String,
    #[serde(default, rename = "type")]
    pub model_type: ModelType,
    /// Context size in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
    /// The thinking levels it lists, in its own words. Only a ChatGPT plan
    /// says them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    /// The model has answered a real request.
    #[serde(default)]
    pub tested: bool,
}

/// Whether a connection works in one App.
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AppState {
    Ready,
    /// Works, with RMA translating between formats.
    Translated,
    #[default]
    Untested,
    Failed,
    Unsupported,
}

/// One App's use of a connection. An App missing from the connection's list
/// is off.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub struct AppUse {
    #[serde(default)]
    pub enabled: bool,
    /// New chats of this App start on the connection when none is picked.
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub state: AppState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct LastCheck {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub at: i64,
}

/// One model source on this machine, as stored. The key is not here.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub kind: ConnectionKind,
    /// The server's address. None for ChatGPT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Where the server lists its models, when not at the usual place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_path: Option<String>,
    /// The model picked when a chat names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    pub auth_kind: EndpointAuthKind,
    /// Written by the store: whether a key is saved for this connection.
    #[serde(default)]
    pub has_key: bool,
    /// The App account that signs a ChatGPT connection in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub formats: Vec<WireFormat>,
    #[serde(default)]
    pub models: Vec<ConnectionModel>,
    #[serde(default)]
    pub apps: BTreeMap<String, AppUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<LastCheck>,
    /// The formats a model last used a tool in. An App whose own format is not
    /// among them goes through RMA. A check that never got as far as the tools
    /// leaves this as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_formats: Vec<WireFormat>,
    /// Another device entered the address, and nobody has tested it on this
    /// computer yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub address_from_peer: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

impl Connection {
    /// Whether this App may use the connection now.
    pub fn is_on_for(&self, app: &str) -> bool {
        self.enabled && self.apps.get(app).is_some_and(|used| used.enabled)
    }

    /// Whether new chats of this App start on the connection.
    pub fn is_default_for(&self, app: &str) -> bool {
        self.is_on_for(app) && self.apps.get(app).is_some_and(|used| used.is_default)
    }

    /// The model a chat starts on when it names none.
    pub fn first_chat_model(&self) -> Option<&str> {
        self.default_model.as_deref().or_else(|| {
            let mut models = self.models.iter();
            models
                .find(|model| model.model_type == ModelType::Chat)
                .map(|model| model.id.as_str())
        })
    }

    pub fn view(&self) -> ConnectionView {
        ConnectionView {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: self.kind,
            base_url: self.base_url.clone(),
            auth_kind: self.auth_kind,
            has_key: self.has_key,
            account_label: self.account_label.clone(),
            enabled: self.enabled,
            formats: self.formats.clone(),
            models: self.models.clone(),
            apps: self.apps.clone(),
            last_check: self.last_check.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// A connection as the console and other devices see it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct ConnectionView {
    pub id: String,
    pub name: String,
    pub kind: ConnectionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub auth_kind: EndpointAuthKind,
    pub has_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    pub enabled: bool,
    pub formats: Vec<WireFormat>,
    pub models: Vec<ConnectionModel>,
    pub apps: BTreeMap<String, AppUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<LastCheck>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One model of one connection.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct ModelChoice {
    pub connection_id: String,
    pub model: String,
}

/// The voice models one plugin uses instead of the machine's defaults.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub struct PluginModels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_to_text: Option<ModelChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_to_speech: Option<ModelChoice>,
}

/// The voice models this machine uses, and each plugin's own choices.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub struct ModelDefaults {
    #[serde(default)]
    pub speech_to_text: Option<ModelChoice>,
    #[serde(default)]
    pub text_to_speech: Option<ModelChoice>,
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginModels>,
}

/// A connection id names a file, so its shape is held to what every file
/// system takes.
pub fn validate_connection_id(id: &str) -> Result<(), String> {
    let plain = !id.is_empty()
        && id.len() <= 100
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !plain || id == APP_SOURCE {
        return Err("use letters, digits, dashes and underscores for a connection id".to_string());
    }
    Ok(())
}

pub fn validate_connection_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("give the connection a name".to_string());
    }
    if trimmed.chars().count() > 120 {
        return Err("keep the connection name to 120 characters".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("the connection name must not contain control characters".to_string());
    }
    Ok(())
}

/// A key as people paste it: with spaces or a newline around it, or copied
/// from a header with its `Bearer ` in front.
pub fn clean_key(raw: &str) -> String {
    let key = raw.trim();
    let key = match key.split_once(char::is_whitespace) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("bearer") => rest,
        _ => key,
    };
    key.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_key_is_cleaned() {
        for raw in [
            "sk-1",
            "  sk-1\r\n",
            "Bearer sk-1",
            "bearer   sk-1\n",
            "\tBEARER\tsk-1 ",
        ] {
            assert_eq!(clean_key(raw), "sk-1", "{raw:?}");
        }
        assert_eq!(clean_key("bearer-key"), "bearer-key");
        assert_eq!(clean_key(" \n"), "");
    }

    #[test]
    fn a_connection_id_is_safe_as_a_file_name() {
        assert!(validate_connection_id("3f2b0c0e-1111-4222-8333-444455556666").is_ok());
        for bad in ["", "app", "../x", "a/b", "a\\b", "a:b", "a.b", "a b"] {
            assert!(validate_connection_id(bad).is_err(), "{bad:?}");
        }
        assert!(validate_connection_id(&"a".repeat(101)).is_err());
    }

    #[test]
    fn the_view_has_the_contract_shape() {
        let connection = Connection {
            id: "c-1".into(),
            name: "My server".into(),
            kind: ConnectionKind::Server,
            base_url: Some("http://localhost:4000".into()),
            models_path: None,
            default_model: None,
            auth_kind: EndpointAuthKind::ApiKey,
            has_key: true,
            account_id: None,
            account_label: None,
            enabled: true,
            formats: vec![WireFormat::Messages, WireFormat::Transcribe],
            models: vec![ConnectionModel {
                id: "whisper-1".into(),
                name: "whisper-1".into(),
                model_type: ModelType::SpeechToText,
                context: None,
                tools: None,
                images: None,
                reasoning_efforts: Vec::new(),
                tested: false,
            }],
            apps: BTreeMap::from([("claude".into(), AppUse::default())]),
            last_check: None,
            tool_formats: Vec::new(),
            address_from_peer: false,
            created_at: 1,
            updated_at: 2,
        };
        assert_eq!(
            serde_json::to_value(connection.view()).unwrap(),
            serde_json::json!({
                "id": "c-1",
                "name": "My server",
                "kind": "server",
                "base_url": "http://localhost:4000",
                "auth_kind": "api_key",
                "has_key": true,
                "enabled": true,
                "formats": ["messages", "transcribe"],
                "models": [{
                    "id": "whisper-1",
                    "name": "whisper-1",
                    "type": "speech_to_text",
                    "tested": false,
                }],
                "apps": {
                    "claude": { "enabled": false, "is_default": false, "state": "untested" }
                },
                "created_at": 1,
                "updated_at": 2,
            })
        );
    }
}
