use serde_json::{Value, json};

pub const PLAN_LIMIT_MESSAGE: &str = "You've reached your ChatGPT plan limit.";

const LONGEST_MESSAGE: usize = 600;

/// A request or reply that cannot be translated. The message is written for the
/// user and never holds prompt text or a key.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct WireError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl WireError {
    pub(super) fn invalid(message: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "invalid_request_error".into(),
            message: message.into(),
        }
    }

    pub(super) fn upstream(message: impl Into<String>) -> Self {
        Self {
            status: 502,
            code: "upstream_error".into(),
            message: message.into(),
        }
    }

    /// A tool only the App's own provider can run. Claude Code reads the quoted
    /// `Input tag` and tries again without a tool it can do without.
    pub(super) fn tool(name: &str, kind: &str) -> Self {
        Self::invalid(format!(
            "The tool \"{name}\" is not available from this model source. Input tag '{kind}' is not supported."
        ))
    }

    /// The same error, ready for either format's error body.
    pub fn as_upstream(&self) -> UpstreamError {
        UpstreamError {
            status: self.status,
            code: self.code.clone(),
            message: self.message.clone(),
        }
    }
}

/// What a model server said was wrong, whichever way it said it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpstreamError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl UpstreamError {
    /// Reads a refused request's body.
    pub fn parse(status: u16, body: &[u8]) -> Self {
        let value = serde_json::from_slice(body).unwrap_or(Value::Null);
        Self::read(Some(status), &value)
    }

    /// Reads an error that arrived inside a stream, where the HTTP status
    /// already said 200.
    pub(super) fn event(value: &Value) -> Self {
        Self::read(None, value)
    }

    pub(super) fn cut_off() -> Self {
        WireError::upstream("The model server stopped before its reply was complete.").as_upstream()
    }

    pub(super) fn unreadable() -> Self {
        WireError::upstream("The model server sent a reply RMA could not read.").as_upstream()
    }

    pub(super) fn bad_call() -> Self {
        WireError::upstream("The model called a tool with incomplete arguments.").as_upstream()
    }

    fn read(status: Option<u16>, value: &Value) -> Self {
        // OpenAI and Anthropic nest an object, Ollama a string, the ChatGPT plan
        // route sends `detail`, and vLLM puts the fields at the top.
        let nested = match &value["response"]["error"] {
            Value::Null => &value["error"],
            nested => nested,
        };
        let error = if nested.is_object() { nested } else { value };
        let message = [&error["message"], nested, &value["detail"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or_default();
        let named = error["code"]
            .as_str()
            .or_else(|| error["type"].as_str())
            .filter(|code| !matches!(*code, "error" | "response.failed"));
        let code = if too_long(named.unwrap_or_default(), message) {
            Some("context_length_exceeded")
        } else {
            named
        };
        let status = status
            .or_else(|| {
                let code = error["code"].as_u64()?;
                u16::try_from(code).ok().filter(|c| (400..600).contains(c))
            })
            .unwrap_or_else(|| status_of(code.unwrap_or_default()));
        let code = code.unwrap_or(kind_of(status));
        let message = if code == "subscription_sharing_usage_limit_exceeded" {
            PLAN_LIMIT_MESSAGE.to_owned()
        } else if status == 401 {
            // Some servers repeat part of the key here.
            "The model server refused the key.".to_owned()
        } else if message.trim().is_empty() {
            format!("The model server answered with an error ({status}).")
        } else {
            tidy(message)
        };
        Self {
            status,
            code: code.to_owned(),
            message,
        }
    }

    pub fn is_plan_limit(&self) -> bool {
        self.code == "subscription_sharing_usage_limit_exceeded"
    }

    /// An Anthropic error body, which is also the data of an `error` event.
    pub fn messages(&self) -> Value {
        let message = if self.code == "context_length_exceeded" {
            // Claude Code compacts the conversation when it reads these words.
            format!("prompt is too long: {}", self.message)
        } else {
            self.message.clone()
        };
        json!({"type":"error","error":{"type":kind_of(self.status),"message":message}})
    }

    /// An OpenAI error body.
    pub fn responses(&self) -> Value {
        json!({"error":{"type":kind_of(self.status),"code":self.code,"message":self.message,"param":null}})
    }
}

fn kind_of(status: u16) -> &'static str {
    match status {
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        503 | 529 => "overloaded_error",
        400..=499 => "invalid_request_error",
        _ => "api_error",
    }
}

pub(super) fn status_of(code: &str) -> u16 {
    match code {
        "subscription_sharing_usage_limit_exceeded"
        | "rate_limit_exceeded"
        | "rate_limit_error"
        | "insufficient_quota" => 429,
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => 503,
        "subscription_sharing_user_not_eligible"
        | "subscription_sharing_route_not_supported"
        | "permission_error" => 403,
        "authentication_error" | "invalid_api_key" | "subscription_sharing_invalid_user" => 401,
        "not_found_error" | "model_not_found" => 404,
        "request_too_large" => 413,
        "context_length_exceeded"
        | "invalid_request_error"
        | "invalid_prompt"
        | "BadRequestError"
        | "subscription_sharing_unsupported_capability" => 400,
        "server_is_overloaded" | "overloaded" | "overloaded_error" => 529,
        _ => 502,
    }
}

fn too_long(code: &str, message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    matches!(
        code,
        "context_length_exceeded" | "exceed_context_size_error"
    ) || [
        "maximum context length",
        "exceeds the available context size",
        "exceeds the context window",
        "exceeds the context length",
        "greater than the context length",
        "prompt is too long",
    ]
    .iter()
    .any(|words| message.contains(words))
}

/// One line, of a bounded length, without anything that looks like a key.
fn tidy(message: &str) -> String {
    let mut out = String::new();
    let mut after_bearer = false;
    for word in message.split_whitespace() {
        if out.len() > LONGEST_MESSAGE {
            out.push_str(" ...");
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        if word.contains("sk-") || after_bearer {
            out.push_str("[hidden]");
        } else {
            out.extend(word.chars().take(LONGEST_MESSAGE));
        }
        after_bearer = word
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .eq_ignore_ascii_case("bearer");
    }
    out
}
