//! Grok's side of ACP, as grok 1.0.77 speaks it.
//!
//! Beyond the standard it names tools in `_meta`, reports subagents under
//! session ids of their own, asks questions through methods of its own, and
//! goes to work without a prompt when a background command or a subagent
//! finishes.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use openremote_core::model::{
    PERMISSION_ACCEPT_EDITS, PERMISSION_AUTO, PERMISSION_BYPASS, normalize_canonical_permission,
};
use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::question::invalid;
use openremote_harness::{DriverError, DriverEvent};
use serde_json::{Value, json};

use super::{Step, Turn, allow, approval, other_session, picked, prompt_outcome, question, str_at};
use crate::protocol::{SessionStreamState, coarse_stop_reason, encode_request_id};

pub(crate) const ASK_METHOD: &str = "_x.ai/ask_user_question";
pub(crate) const PLAN_METHOD: &str = "_x.ai/exit_plan_mode";

const TOOL_NAME: &str = "/_meta/x.ai~1tool/name";
const ASKED_BY: &str = "/params/toolCall/_meta/x.ai~1requestingSessionId";
/// `costUsdTicks` in one US dollar.
const TICKS_PER_USD: f64 = 1e10;
const MAX_TRACKED_SPAWNS: usize = 512;
const APPROVE_PLAN: &str = "approved";
const KEEP_PLANNING: &str = "cancelled";

/// Grok takes these two modes only as a chat opens. Plan has a call of its
/// own, and nothing in Grok accepts edits alone, so the driver does that.
pub(super) fn mode_meta(mode: Option<&str>) -> Option<Value> {
    match normalize_canonical_permission(mode?)? {
        PERMISSION_BYPASS => Some(json!({ "yoloMode": true })),
        PERMISSION_AUTO => Some(json!({ "autoMode": true })),
        _ => None,
    }
}

/// The folder Grok filed a chat under, from the name of the directory that
/// holds it: `<home>/sessions/<percent-encoded folder>/<session id>`.
pub(crate) fn saved_folder(home: &Path, session_id: &str) -> Option<PathBuf> {
    let mut parts = Path::new(session_id).components();
    if !matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return None;
    }
    std::fs::read_dir(home.join("sessions"))
        .ok()?
        .flatten()
        .filter(|entry| entry.path().join(session_id).is_dir())
        .find_map(|entry| percent_decode(entry.file_name().to_str()?))
        .map(PathBuf::from)
}

fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(decoded).ok()
}

/// A tool as the console and plugins name it. Every MCP tool goes through
/// Grok's `use_tool`.
fn tool(name: &str, raw_input: Option<&Value>) -> (String, Value) {
    let mut input = raw_input.cloned().unwrap_or_else(|| json!({}));
    if name == "use_tool" {
        if let Some(inner) = str_at(&input, "/tool_name") {
            let arguments = input.get("tool_input").cloned();
            return (
                format!("mcp__{inner}"),
                arguments.unwrap_or_else(|| json!({})),
            );
        }
    }
    if let Some(fields) = input.as_object_mut() {
        fields.remove("variant");
    }
    (name.to_string(), input)
}

/// A tool update in the standard shape. Titles change while a call runs, so
/// the tool's own name goes in their place. `None` for an update about a call
/// that is already over: a background command keeps reporting after its card
/// has closed.
fn plain_update(state: &SessionStreamState, update: &Value) -> Option<Value> {
    let known = str_at(update, "/toolCallId").is_some_and(|id| state.knows_tool(id));
    let named = str_at(update, TOOL_NAME);
    if named.is_none() && !known {
        return None;
    }
    let mut plain = update.clone();
    let fields = plain.as_object_mut()?;
    fields.remove("title");
    fields.remove("kind");
    if let Some(named) = named {
        let raw_input = update.get("rawInput").filter(|input| !input.is_null());
        let (name, input) = tool(named, raw_input);
        if !known || raw_input.is_some() {
            fields.insert("title".into(), json!(name));
            fields.insert("rawInput".into(), input);
        }
    }
    if let Some(text) = output_text(update) {
        fields.insert(
            "content".into(),
            json!([{ "type": "content", "content": { "type": "text", "text": text } }]),
        );
    }
    Some(plain)
}

/// What the model read, for the two kinds of tool that say it only here.
fn output_text(update: &Value) -> Option<String> {
    let raw = update.get("rawOutput")?;
    match str_at(raw, "/type")? {
        "Bash" => str_at(raw, "/output_for_prompt").map(String::from),
        "MCP" if update.get("content").is_none() => {
            let output = raw.pointer("/output/OkayOutput")?;
            Some(
                output
                    .as_str()
                    .map_or_else(|| output.to_string(), String::from),
            )
        }
        _ => None,
    }
}

fn cost_usd(usage: Option<&Value>) -> f64 {
    usage
        .and_then(|usage| usage.get("costUsdTicks"))
        .and_then(Value::as_f64)
        .map_or(0.0, |ticks| ticks / TICKS_PER_USD)
}

/// A subagent call whose own session has not been named yet.
struct Spawn {
    call_id: String,
    description: Option<String>,
}

struct Child {
    parent_call_id: String,
    state: SessionStreamState,
}

pub(crate) struct GrokStream {
    label: String,
    accept_edits: bool,
    state: SessionStreamState,
    /// Subagents by their session id. Their call ids may repeat the chat's.
    children: HashMap<String, Child>,
    spawns: Vec<Spawn>,
    /// Requests the user has not answered: (asking session, call) to its ref.
    asks: HashMap<(String, String), String>,
    /// The prompt id of a turn Grok started itself.
    wake: Option<String>,
    /// The last prompt id that ended. What still arrives for it is late.
    finished: Option<String>,
    /// The console shows a turn that no prompt of ours holds open.
    turn_open: bool,
    /// What closes that turn once nothing in it is unanswered.
    closing: Vec<DriverEvent>,
    /// What the console's current turn cost, which may span two of Grok's.
    spent_usd: f64,
    windows: HashMap<String, u64>,
    model: Option<String>,
    plan_mode: bool,
}

impl GrokStream {
    pub fn new(label: &str, mode: Option<&str>) -> Self {
        Self {
            label: label.to_string(),
            accept_edits: mode.and_then(normalize_canonical_permission)
                == Some(PERMISSION_ACCEPT_EDITS),
            state: SessionStreamState::default(),
            children: HashMap::new(),
            spawns: Vec::new(),
            asks: HashMap::new(),
            wake: None,
            finished: None,
            turn_open: false,
            closing: Vec::new(),
            spent_usd: 0.0,
            windows: HashMap::new(),
            model: None,
            plan_mode: false,
        }
    }

    pub fn turn_open(&self) -> bool {
        self.turn_open
    }

    pub fn plan_mode(&self) -> bool {
        self.plan_mode
    }

    /// `session/new` and `session/load` list the models with their windows.
    pub fn on_response(&mut self, frame: &Value) {
        let Some(models) = frame.pointer("/result/models") else {
            return;
        };
        if let Some(model) = str_at(models, "/currentModelId") {
            self.model = Some(model.to_string());
        }
        for model in models["availableModels"].as_array().into_iter().flatten() {
            if let (Some(id), Some(window)) = (
                str_at(model, "/modelId"),
                model
                    .pointer("/_meta/totalContextTokens")
                    .and_then(Value::as_u64),
            ) {
                self.windows.insert(id.to_string(), window);
            }
        }
    }

    pub fn on_prompt_response(
        &mut self,
        frame: &Value,
        session: Option<&str>,
        turn: Turn,
    ) -> Vec<DriverEvent> {
        let meta = frame.pointer("/result/_meta").unwrap_or(&Value::Null);
        if let Some(model) = str_at(meta, "/modelId") {
            self.model = Some(model.to_string());
        }
        if let Some(prompt) = str_at(meta, "/promptId") {
            // The turn's own `turn_completed` came first and carried its cost.
            if self.finished.as_deref() != Some(prompt) {
                self.spent_usd += cost_usd(meta.get("usage"));
                self.finished = Some(prompt.to_string());
            }
        }
        let mut closing = Vec::new();
        closing.extend(self.context(meta.get("inputTokens")));
        if let Some(tokens) = meta["reasoningTokens"].as_u64().filter(|&n| n > 0) {
            closing.push(DriverEvent::ThinkingTokens { tokens });
        }
        closing.extend(prompt_outcome(&self.label, frame));

        let mut events = Vec::new();
        // A background subagent's question outlives the prompt, and the turn
        // stays open for its answer.
        self.turn_open = true;
        self.finish(closing, session, turn, &mut events);
        events
    }

    pub fn on_notification(
        &mut self,
        method: &str,
        params: &Value,
        session: Option<&str>,
        turn: Turn,
    ) -> Vec<DriverEvent> {
        let mut events = Vec::new();
        if !matches!(
            method,
            "session/update" | "_x.ai/session/update" | "_x.ai/session_notification"
        ) {
            return events;
        }
        let Some(update) = params.get("update") else {
            return events;
        };
        let kind = str_at(update, "/sessionUpdate").unwrap_or_default();
        let foreign = other_session(params, session);
        if kind == "current_mode_update" && !foreign {
            self.plan_mode = update["currentModeId"] == "plan";
            return events;
        }
        if params.pointer("/_meta/isReplay") == Some(&Value::Bool(true)) {
            return events;
        }
        match kind {
            "interaction_resolved" => {
                if let (Some(asker), Some(call)) = (
                    str_at(params, "/sessionId"),
                    str_at(update, "/tool_call_id"),
                ) {
                    let ask = self.asks.remove(&(asker.to_string(), call.to_string()));
                    if let Some(harness_ref) = ask {
                        events.push(DriverEvent::DecisionClosed { harness_ref });
                        self.settle(turn, &mut events);
                    }
                }
            }
            "subagent_spawned" => self.on_spawned(update),
            "subagent_finished" => {
                if let Some(child) = str_at(update, "/child_session_id") {
                    self.children.remove(child);
                    self.close_asks(child, &mut events);
                    self.settle(turn, &mut events);
                }
            }
            "tool_call" | "tool_call_update" if foreign => {
                let child = str_at(params, "/sessionId").unwrap_or_default();
                return self.on_child_tool(child, update);
            }
            _ if foreign => {}
            "tool_call" | "tool_call_update" => {
                if self.in_turn(params, turn, &mut events) {
                    self.note_spawn(update);
                    if let Some(plain) = plain_update(&self.state, update) {
                        events.extend(
                            self.state
                                .on_session_update(&json!({ "update": plain }), None),
                        );
                    }
                }
            }
            "agent_message_chunk" | "agent_thought_chunk" => {
                if self.in_turn(params, turn, &mut events) {
                    events.extend(self.state.on_session_update(params, None));
                }
            }
            "turn_completed" => self.on_turn_completed(update, session, turn, &mut events),
            "model_changed" => self.model = str_at(update, "/model_id").map(String::from),
            "auto_compact_completed" => events.push(DriverEvent::Compacted),
            _ => events.extend(self.state.on_session_update(params, None)),
        }
        events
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
        let params = frame.get("params").unwrap_or(&Value::Null);
        // A subagent's permission requests come under the chat's own session
        // and name the subagent beside it.
        let named = str_at(params, "/sessionId").unwrap_or_default();
        if other_session(params, session) && !self.children.contains_key(named) {
            return Step::wrong_session(id);
        }
        let asked = match method {
            "session/request_permission" => {
                if self.runs_unasked(params, allowed_tools) {
                    if let Some(step) = allow(id, params) {
                        return step;
                    }
                }
                permission(id, frame)
            }
            ASK_METHOD => {
                let questions = params["questions"].as_array().cloned();
                question(id, frame, questions.unwrap_or_default())
            }
            PLAN_METHOD => plan_approval(id, frame),
            _ => return Step::unsupported(id, method),
        };
        let Some(approval) = asked else {
            return Step::wrong_session(id);
        };
        let mut step = Step::default();
        let asker = str_at(frame, ASKED_BY).unwrap_or(named).to_string();
        let call = str_at(params, "/toolCall/toolCallId").or(str_at(params, "/toolCallId"));
        self.asks.insert(
            (asker, call.unwrap_or_default().to_string()),
            approval.harness_ref.clone(),
        );
        if !turn.prompting {
            self.open_turn(&mut step.events);
        }
        step.events
            .push(DriverEvent::ApprovalRequested { approval });
        step
    }

    fn runs_unasked(&self, params: &Value, allowed_tools: &[String]) -> bool {
        let call = &params["toolCall"];
        if self.accept_edits && call["kind"] == "edit" {
            return true;
        }
        // Never by title: the model has a say in that.
        call.pointer("/rawInput/variant").and_then(Value::as_str) == Some("UseTool")
            && str_at(call, "/rawInput/tool_name").is_some_and(|name| {
                allowed_tools
                    .iter()
                    .any(|tool| tool.strip_prefix("mcp__") == Some(name))
            })
    }

    /// Whether an update belongs to a turn the console shows. Work for a
    /// prompt we never sent opens one.
    fn in_turn(&mut self, params: &Value, turn: Turn, events: &mut Vec<DriverEvent>) -> bool {
        if turn.prompting {
            return true;
        }
        match str_at(params, "/_meta/promptId") {
            Some(prompt) if self.finished.as_deref() == Some(prompt) => false,
            Some(prompt) => {
                self.wake = Some(prompt.to_string());
                self.open_turn(events);
                true
            }
            None => self.wake.is_some(),
        }
    }

    fn open_turn(&mut self, events: &mut Vec<DriverEvent>) {
        if !self.turn_open {
            self.turn_open = true;
            events.push(DriverEvent::TurnOpened);
        }
    }

    fn on_turn_completed(
        &mut self,
        update: &Value,
        session: Option<&str>,
        turn: Turn,
        events: &mut Vec<DriverEvent>,
    ) {
        let Some(prompt) = str_at(update, "/prompt_id") else {
            return;
        };
        let ours = self.wake.as_deref() == Some(prompt);
        if !turn.prompting && !ours {
            return;
        }
        let usage = update.get("usage");
        self.spent_usd += cost_usd(usage);
        self.finished = Some(prompt.to_string());
        if turn.prompting {
            // The prompt's response closes this turn, also when Grok fitted
            // work of its own in before the prompt.
            return;
        }
        self.wake = None;
        let stop_reason = str_at(update, "/stop_reason").unwrap_or("unknown");
        let (coarse, is_error) = coarse_stop_reason(stop_reason);
        let mut closing = Vec::new();
        // The total of several calls says nothing about the context's size.
        if usage.is_some_and(|usage| usage["modelCalls"] == 1) {
            closing.extend(self.context(usage.and_then(|usage| usage.get("inputTokens"))));
        }
        closing.push(DriverEvent::TurnCompleted {
            subtype: stop_reason.to_string(),
            coarse,
            is_error,
            error_message: str_at(update, "/agent_result")
                .filter(|_| is_error)
                .map(String::from),
        });
        self.finish(closing, session, turn, events);
    }

    /// One of Grok's turns ended with `closing`.
    fn finish(
        &mut self,
        closing: Vec<DriverEvent>,
        session: Option<&str>,
        turn: Turn,
        events: &mut Vec<DriverEvent>,
    ) {
        self.state.on_turn_finished();
        self.close_asks(session.unwrap_or_default(), events);
        self.closing.retain(|event| !completes(event));
        self.closing.extend(closing);
        self.settle(turn, events);
    }

    /// Close the console's turn when Grok is not in one and nothing waits for
    /// an answer. A held prompt carries on in the same turn instead.
    fn settle(&mut self, turn: Turn, events: &mut Vec<DriverEvent>) {
        if !self.turn_open || self.wake.is_some() || !self.asks.is_empty() {
            return;
        }
        self.turn_open = false;
        let mut closing = std::mem::take(&mut self.closing);
        if turn.held {
            closing.retain(|event| !completes(event));
            events.extend(closing);
            return;
        }
        let end = closing
            .iter()
            .position(completes)
            .map(|at| closing.remove(at))
            .unwrap_or_else(|| DriverEvent::TurnCompleted {
                subtype: "end_turn".to_string(),
                coarse: TurnOutcome::Completed,
                is_error: false,
                error_message: None,
            });
        events.extend(closing);
        let cost_usd = std::mem::take(&mut self.spent_usd);
        if cost_usd > 0.0 {
            events.push(DriverEvent::TurnCost { cost_usd });
        }
        events.push(end);
    }

    fn close_asks(&mut self, asker: &str, events: &mut Vec<DriverEvent>) {
        self.asks.retain(|(session, _), harness_ref| {
            let keep = session != asker;
            if !keep {
                events.push(DriverEvent::DecisionClosed {
                    harness_ref: harness_ref.clone(),
                });
            }
            keep
        });
    }

    fn context(&self, input_tokens: Option<&Value>) -> Option<DriverEvent> {
        let used = input_tokens?.as_u64().filter(|&n| n > 0)?;
        let window = self
            .model
            .as_ref()
            .and_then(|model| self.windows.get(model).copied());
        Some(DriverEvent::ContextUsed { used, window })
    }

    // ---- subagents ----

    fn note_spawn(&mut self, update: &Value) {
        let Some(call_id) = str_at(update, "/toolCallId") else {
            return;
        };
        if update["status"] == "failed" {
            self.spawns.retain(|spawn| spawn.call_id != call_id);
        } else if update["sessionUpdate"] == "tool_call"
            && str_at(update, TOOL_NAME) == Some("spawn_subagent")
            && self.spawns.len() < MAX_TRACKED_SPAWNS
        {
            self.spawns.push(Spawn {
                call_id: call_id.to_string(),
                description: str_at(update, "/rawInput/description").map(String::from),
            });
        }
    }

    /// Grok names a subagent's session but not the call that made it, and for
    /// a background one only after that call has returned.
    fn on_spawned(&mut self, update: &Value) {
        let Some(child) = str_at(update, "/child_session_id") else {
            return;
        };
        if self.spawns.is_empty() || self.children.contains_key(child) {
            return;
        }
        let description = str_at(update, "/description");
        let at = self
            .spawns
            .iter()
            .position(|spawn| description.is_some() && spawn.description.as_deref() == description)
            .unwrap_or(0);
        let spawn = self.spawns.remove(at);
        self.children.insert(
            child.to_string(),
            Child {
                parent_call_id: spawn.call_id,
                state: SessionStreamState::default(),
            },
        );
    }

    /// A subagent's tools go on the card of the call that made it. Its words
    /// never join the chat's own reply.
    fn on_child_tool(&mut self, child: &str, update: &Value) -> Vec<DriverEvent> {
        if !self.children.contains_key(child) {
            return Vec::new();
        }
        self.note_spawn(update);
        let Some(child) = self.children.get_mut(child) else {
            return Vec::new();
        };
        let Some(plain) = plain_update(&child.state, update) else {
            return Vec::new();
        };
        let mut events = child
            .state
            .on_session_update(&json!({ "update": plain }), None);
        for event in &mut events {
            if let DriverEvent::ToolStarted { parent_call_id, .. }
            | DriverEvent::ToolResult { parent_call_id, .. } = event
            {
                *parent_call_id = Some(child.parent_call_id.clone());
            }
        }
        events
    }
}

fn completes(event: &DriverEvent) -> bool {
    matches!(event, DriverEvent::TurnCompleted { .. })
}

fn permission(id: &Value, frame: &Value) -> Option<ApprovalRequest> {
    let call = frame.pointer("/params/toolCall")?;
    let name = str_at(call, TOOL_NAME)
        .or_else(|| str_at(call, "/kind"))
        .unwrap_or("tool");
    let (name, input) = tool(name, call.get("rawInput"));
    let mut approval = approval(id, frame, name, input)?;
    for option in &mut approval.spec.options {
        // Grok writes this one to disk, for every later chat in the folder.
        if option.id == "always-allow" {
            option.label = format!("{} in this folder", option.label);
        }
    }
    Some(approval)
}

fn plan_approval(id: &Value, frame: &Value) -> Option<ApprovalRequest> {
    let mut request = frame.clone();
    request["tool_name"] = json!("ExitPlanMode");
    request["input"] = str_at(frame, "/params/planContent")
        .map_or_else(|| json!({}), |plan| json!({ "plan": plan }));
    if let Some(call) = str_at(frame, "/params/toolCallId") {
        request["tool_use_id"] = json!(call);
    }
    let option = |id: &str, label: &str| DecisionOption {
        id: id.to_string(),
        label: label.to_string(),
    };
    Some(ApprovalRequest {
        harness_ref: encode_request_id(id)?,
        request,
        spec: DecisionSpec {
            kind: DecisionKind::Approval,
            options: vec![
                option(APPROVE_PLAN, "Approve the plan"),
                option(KEEP_PLANNING, "Keep planning"),
            ],
            tool_name: Some("ExitPlanMode".to_string()),
            summary: None,
            interrupts_turn: Vec::new(),
        },
    })
}

pub(super) fn plan_result(choice: &str) -> Result<Value, DriverError> {
    match choice {
        APPROVE_PLAN | KEEP_PLANNING => Ok(json!({ "outcome": choice })),
        _ => Err(DriverError::Harness(format!(
            "choice '{choice}' is not an answer to a plan"
        ))),
    }
}

pub(super) fn question_result(choice: &str, request: &Value) -> Result<Value, DriverError> {
    let questions = request
        .pointer("/params/questions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let Some(picked) = picked(choice, questions.len())? else {
        return Ok(json!({ "outcome": "cancelled" }));
    };
    let answers = questions
        .iter()
        .zip(picked)
        .map(|(question, labels)| {
            let text = str_at(question, "/question").ok_or_else(invalid)?;
            Ok((text.to_string(), json!(labels)))
        })
        .collect::<Result<serde_json::Map<_, _>, DriverError>>()?;
    Ok(json!({ "outcome": "accepted", "answers": answers }))
}

/// Grok ends the turn when the user turns down a call of the chat itself. A
/// subagent carries on without the call.
pub(crate) fn ends_turn(kind: Option<&str>, request: &Value) -> bool {
    kind.is_some_and(|kind| kind.starts_with("reject"))
        && str_at(request, ASKED_BY)
            .is_some_and(|asker| Some(asker) == str_at(request, "/params/sessionId"))
}
