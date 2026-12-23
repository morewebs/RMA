//! What some Apps say beyond standard ACP.
//!
//! A [`Profile`] switches one App's extra behaviour on. The default profile is
//! standard ACP: it sends the same frames and reads them the same way as it
//! would without this module.

pub(crate) mod agy;
pub(crate) mod grok;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::question::{Response, decode, invalid};
use openremote_harness::{DriverError, DriverEvent, SpawnOptions};
use serde_json::{Value, json};

use crate::protocol::{
    METHOD_NOT_FOUND_CODE, SessionStreamState, encode_request_id, error_response_frame,
    format_rpc_error, initialize_params, permission_selected_result, prompt_response_events,
    result_response_frame, validate_permission_choice,
};

pub(crate) const INVALID_PARAMS_CODE: i64 = -32602;
const AUTH_REQUIRED_CODE: i64 = -32000;

/// How one App departs from standard ACP. The default departs in nothing.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub(crate) dialect: Dialect,
}

#[derive(Clone, Debug, Default)]
pub(crate) enum Dialect {
    #[default]
    Standard,
    Grok {
        home: Option<PathBuf>,
    },
    Agy {
        additional_dirs: Vec<PathBuf>,
    },
}

impl Profile {
    /// Grok Build (`grok agent stdio`). `home` is its data folder
    /// (`$GROK_HOME`, else `~/.grok`), read only to find the folder an older
    /// chat was saved under when Grok does not know it by the current one.
    pub fn grok(home: Option<PathBuf>) -> Self {
        Self {
            dialect: Dialect::Grok { home },
        }
    }

    /// Antigravity (`agy acp`). `additional_dirs` become extra workspace
    /// folders, which is how a chat gets hooks of its own.
    pub fn antigravity(additional_dirs: Vec<PathBuf>) -> Self {
        Self {
            dialect: Dialect::Agy { additional_dirs },
        }
    }

    pub(crate) fn is_standard(&self) -> bool {
        matches!(self.dialect, Dialect::Standard)
    }

    pub(crate) fn initialize_params(&self, version: &str) -> Value {
        let mut params = initialize_params(version);
        if matches!(self.dialect, Dialect::Agy { .. }) {
            params["clientCapabilities"]["elicitation"] = json!({ "form": {} });
        }
        params
    }

    pub(crate) fn session_cwd(&self, cwd: &Path) -> PathBuf {
        match self.dialect {
            // Grok files chats by the exact spelling of the folder, and
            // `C:\a/b` is another folder to it than `C:\a\b`.
            Dialect::Grok { .. } => cwd.components().collect(),
            _ => cwd.to_path_buf(),
        }
    }

    /// Finish the parameters of `session/new` or `session/load`.
    pub(crate) fn session_params(&self, mut params: Value, mode: Option<&str>) -> Value {
        match &self.dialect {
            Dialect::Standard => {}
            Dialect::Grok { .. } => {
                if let Some(meta) = grok::mode_meta(mode) {
                    params["_meta"] = meta;
                }
            }
            Dialect::Agy { additional_dirs } => {
                if !additional_dirs.is_empty() {
                    params["additionalDirectories"] = additional_dirs
                        .iter()
                        .map(|dir| dir.to_string_lossy())
                        .collect();
                }
            }
        }
        params
    }

    /// The result of `session/new` or `session/load` as the driver reads it.
    pub(crate) fn session_result(&self, mut result: Value) -> Value {
        if matches!(self.dialect, Dialect::Agy { .. }) {
            // The model list names a model and its effort in one word, and the
            // options split them, so an option never reads back the word that
            // was set. The list alone keeps the two in step.
            if let Some(fields) = result.as_object_mut() {
                fields.remove("configOptions");
            }
        }
        result
    }

    /// Say why the App refused a call.
    pub(crate) fn rpc_error(&self, label: &str, method: &str, error: &Value) -> String {
        if self.is_standard() {
            return format_rpc_error(method, error);
        }
        if needs_sign_in(error) {
            return signed_out(label);
        }
        format_rpc_error(
            method,
            &json!({ "code": error["code"], "message": error_detail(error) }),
        )
    }

    pub(crate) fn stream(&self, label: &str, opts: &SpawnOptions) -> Stream {
        match self.dialect {
            Dialect::Standard => Stream::Standard(SessionStreamState::default()),
            Dialect::Grok { .. } => Stream::Grok(Box::new(grok::GrokStream::new(
                label,
                opts.permission_mode.as_deref(),
            ))),
            Dialect::Agy { .. } => Stream::Agy(agy::AgyStream::new(label)),
        }
    }
}

/// Where the driver's own prompts stand as a frame arrives.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Turn {
    /// A `session/prompt` of ours has no response yet.
    pub prompting: bool,
    /// A prompt waits for the turn the App opened itself to close.
    pub held: bool,
}

/// What one frame from the App comes to.
#[derive(Debug, Default)]
pub(crate) struct Step {
    pub events: Vec<DriverEvent>,
    /// The response frame to send back at once.
    pub reply: Option<Value>,
}

impl Step {
    fn event(event: DriverEvent) -> Self {
        Self {
            events: vec![event],
            reply: None,
        }
    }

    fn reply(reply: Value) -> Self {
        Self {
            events: Vec::new(),
            reply: Some(reply),
        }
    }

    fn unsupported(id: &Value, method: &str) -> Self {
        Self::reply(error_response_frame(
            id.clone(),
            METHOD_NOT_FOUND_CODE,
            &format!("unsupported ACP client method '{method}'"),
        ))
    }

    fn wrong_session(id: &Value) -> Self {
        Self::reply(error_response_frame(
            id.clone(),
            INVALID_PARAMS_CODE,
            "permission request does not match the active ACP session",
        ))
    }
}

/// The reader's side of a profile: frames in, driver events out.
pub(crate) enum Stream {
    Standard(SessionStreamState),
    Grok(Box<grok::GrokStream>),
    Agy(agy::AgyStream),
}

impl Stream {
    /// The response to a prompt. The reader sends the reply text first.
    pub fn on_prompt_response(
        &mut self,
        frame: &Value,
        session: Option<&str>,
        turn: Turn,
    ) -> Vec<DriverEvent> {
        match self {
            Self::Standard(state) => {
                state.on_turn_finished();
                prompt_response_events(frame)
            }
            Self::Grok(grok) => grok.on_prompt_response(frame, session, turn),
            Self::Agy(agy) => agy.on_prompt_response(frame),
        }
    }

    /// The response to any other call of ours.
    pub fn on_response(&mut self, frame: &Value) {
        if let Self::Grok(grok) = self {
            grok.on_response(frame);
        }
    }

    pub fn on_notification(
        &mut self,
        method: &str,
        params: &Value,
        session: Option<&str>,
        turn: Turn,
    ) -> Vec<DriverEvent> {
        match self {
            Self::Standard(state) => {
                if method != "session/update" || (!turn.prompting && is_transcript(params)) {
                    return Vec::new();
                }
                state.on_session_update(params, session)
            }
            Self::Grok(grok) => grok.on_notification(method, params, session, turn),
            Self::Agy(agy) => agy.on_notification(method, params, session, turn),
        }
    }

    pub fn on_request(
        &mut self,
        id: &Value,
        method: &str,
        frame: &Value,
        session: Option<&str>,
        turn: Turn,
        allowed_tools: &[String],
    ) -> Step {
        match self {
            Self::Standard(state) => {
                if method != "session/request_permission" {
                    return Step::unsupported(id, method);
                }
                state
                    .on_permission_request(id, frame, session)
                    .map_or_else(|| Step::wrong_session(id), Step::event)
            }
            Self::Grok(grok) => grok.on_request(id, method, frame, session, turn, allowed_tools),
            Self::Agy(agy) => agy.on_request(id, method, frame, session, allowed_tools),
        }
    }

    /// Whether the App is in a turn that no prompt of ours holds open.
    pub fn turn_open(&self) -> bool {
        matches!(self, Self::Grok(grok) if grok.turn_open())
    }

    /// Whether the App last said it only plans.
    pub fn plan_mode(&self) -> bool {
        matches!(self, Self::Grok(grok) if grok.plan_mode())
    }
}

/// Whether an update is part of the conversation. `session/load` replays old
/// reasoning and tool calls as well as text, so outside a turn only the
/// metadata counts.
fn is_transcript(params: &Value) -> bool {
    matches!(
        params
            .pointer("/update/sessionUpdate")
            .and_then(Value::as_str),
        Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update")
    )
}

fn str_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// Whether a frame names a session other than the chat's own.
fn other_session(params: &Value, session: Option<&str>) -> bool {
    matches!((str_at(params, "/sessionId"), session), (Some(named), Some(own)) if named != own)
}

fn needs_sign_in(error: &Value) -> bool {
    error["code"] == AUTH_REQUIRED_CODE
}

fn signed_out(label: &str) -> String {
    format!("{label} is not signed in on this computer. Sign in to it, then try again.")
}

/// The App's own reason, which these Apps put beside a generic message.
fn error_detail(error: &Value) -> &str {
    str_at(error, "/data/message")
        .or_else(|| str_at(error, "/data"))
        .or_else(|| str_at(error, "/message"))
        .unwrap_or("no message")
}

/// Close a turn on the response to its prompt, failures in the App's words.
fn prompt_outcome(label: &str, frame: &Value) -> Vec<DriverEvent> {
    let Some(error) = frame.get("error") else {
        return prompt_response_events(frame);
    };
    vec![DriverEvent::TurnCompleted {
        subtype: "error".to_string(),
        coarse: TurnOutcome::Failed,
        is_error: true,
        error_message: Some(if needs_sign_in(error) {
            signed_out(label)
        } else {
            error_detail(error).to_string()
        }),
    }]
}

/// The option that allows this one call and nothing after it.
fn allow_once(params: &Value) -> Option<&str> {
    params
        .get("options")?
        .as_array()?
        .iter()
        .find(|option| option["kind"] == "allow_once")
        .and_then(|option| str_at(option, "/optionId"))
}

/// Allow one call without a question, if the App offers that.
fn allow(id: &Value, params: &Value) -> Option<Step> {
    let option = allow_once(params)?;
    Some(Step::reply(result_response_frame(
        id.clone(),
        permission_selected_result(option),
    )))
}

/// A permission request as an approval that names the tool and its input the
/// way the tool's card does.
fn approval(id: &Value, frame: &Value, name: String, input: Value) -> Option<ApprovalRequest> {
    let DriverEvent::ApprovalRequested { mut approval } =
        SessionStreamState::default().on_permission_request(id, frame, None)?
    else {
        return None;
    };
    approval.spec.tool_name = Some(name);
    approval.request["input"] = input;
    if let Some(call) = str_at(frame, "/params/toolCall/toolCallId") {
        approval.request["tool_use_id"] = json!(call);
    }
    Some(approval)
}

/// A request for answers, stored in the shape the console already draws with
/// several choices, words of one's own and a way to skip. `questions` are
/// `{question, options: [{label, description}], multiSelect}`.
fn question(id: &Value, frame: &Value, questions: Vec<Value>) -> Option<ApprovalRequest> {
    let harness_ref = encode_request_id(id)?;
    let first = questions.first()?;
    let options = first["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| str_at(option, "/label"))
        .map(|label| DecisionOption {
            id: label.to_string(),
            label: label.to_string(),
        })
        .collect();
    let summary = str_at(first, "/question").map(String::from);
    let mut request = frame.clone();
    request["tool_name"] = json!("AskUserQuestion");
    request["input"] = json!({ "questions": questions });
    request["openremote_question_v1"] = json!(true);
    if let Some(call) = str_at(frame, "/params/toolCallId") {
        request["tool_use_id"] = json!(call);
    }
    Some(ApprovalRequest {
        harness_ref,
        request,
        spec: DecisionSpec {
            kind: DecisionKind::Question,
            options,
            tool_name: Some("AskUserQuestion".to_string()),
            summary,
            interrupts_turn: Vec::new(),
        },
    })
}

/// The answers to `count` questions, or `None` when the user skipped them.
fn picked(choice: &str, count: usize) -> Result<Option<Vec<Vec<String>>>, DriverError> {
    let answers = match decode(choice)? {
        Some(Response::Skip { .. }) => return Ok(None),
        Some(Response::Answers { answers }) => answers,
        Some(Response::Text { text }) => vec![vec![text]],
        // An older console sends one option's bare label.
        None if choice.trim().is_empty() => return Err(invalid()),
        None => vec![vec![choice.to_string()]],
    };
    if answers.len() != count {
        return Err(invalid());
    }
    Ok(Some(answers))
}

/// The JSON-RPC result that carries the user's answer to a stored request.
pub(crate) fn answer_result(choice: &str, request: &Value) -> Result<Value, DriverError> {
    match request.get("method").and_then(Value::as_str) {
        Some(grok::ASK_METHOD) => grok::question_result(choice, request),
        Some(grok::PLAN_METHOD) => grok::plan_result(choice),
        Some(agy::ELICIT_METHOD) => agy::elicitation_result(choice, request),
        _ => {
            validate_permission_choice(choice, request)?;
            Ok(permission_selected_result(choice))
        }
    }
}
