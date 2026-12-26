//! Select and bound the fields handed off by the synchronous chat publisher.
//! No file I/O, JSON parsing of tool results, or line diffing here.

use openremote_core::{DecisionId, DecisionKind, EventPayload, SessionStatus};
use serde_json::{Map, Value};

const MAX_TOOL_BYTES: usize = 256 * 1024;
const MAX_KEY_BYTES: usize = 256;
const MAX_OPTIONS: usize = 32;

pub struct Capture {
    pub(crate) at: i64,
    pub(crate) signal: Signal,
    weight: usize,
}

#[derive(PartialEq, Eq)]
pub(crate) enum Call {
    Id(String),
    Name(String),
}

impl Call {
    fn new(id: Option<&str>, name: &str) -> Option<Self> {
        match id.filter(|id| !id.is_empty()) {
            Some(id) => (id.len() <= MAX_KEY_BYTES).then(|| Self::Id(id.to_owned())),
            None => (name.len() <= MAX_KEY_BYTES).then(|| Self::Name(name.to_owned())),
        }
    }
}

pub(crate) enum Signal {
    Start(u64),
    Finish(u64),
    Stop,
    Tool {
        turn: u64,
        command: bool,
        call: Option<Call>,
        input: Option<Value>,
    },
    Result {
        turn: u64,
        call: Call,
        success: bool,
        completed_patch: Option<Value>,
    },
    Question(u64),
    Approval(u64, DecisionId, Vec<(String, String)>),
    Answer(DecisionId, String),
    Retire(DecisionId),
}

impl Capture {
    pub fn relevant(payload: &EventPayload) -> bool {
        matches!(
            payload,
            EventPayload::TurnStarted { .. }
                | EventPayload::TurnCompleted { .. }
                | EventPayload::ToolStarted { .. }
                | EventPayload::ToolResult { .. }
                | EventPayload::DecisionRequested { .. }
                | EventPayload::DecisionResponded { .. }
                | EventPayload::DecisionRetired { .. }
                | EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped | SessionStatus::Failed,
                    ..
                }
        )
    }

    pub fn new(at: i64, payload: &EventPayload) -> Option<Self> {
        // Account for the enum, bounded call key, and batch overhead as well as the payload.
        let mut weight = 512;
        let signal = match payload {
            EventPayload::TurnStarted { turn } => Signal::Start(*turn),
            EventPayload::TurnCompleted { turn, .. } => Signal::Finish(*turn),
            EventPayload::SessionStatusChanged {
                status: SessionStatus::Stopped | SessionStatus::Failed,
                ..
            } => Signal::Stop,
            EventPayload::ToolStarted {
                turn,
                name,
                input,
                call_id,
                ..
            } => {
                let ask = name.eq_ignore_ascii_case("AskUserQuestion");
                let shell = [
                    "bash",
                    "shell",
                    "commandexecution",
                    "run_shell_command",
                    "exec_command",
                    "powershell",
                    "terminal",
                    "run_command",
                ];
                let command = !ask
                    && (shell.iter().any(|tool| name.eq_ignore_ascii_case(tool))
                        || input
                            .get("command")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty()));
                let call = Call::new(call_id.as_deref(), name);
                // Explicit content/diff fields are what RMA's transcript recognizes as edits.
                // Do not inspect or copy other arguments, such as command or prompt text.
                let edit = if !ask && !command && call.is_some() {
                    edit_input(input, &mut weight)
                } else {
                    None
                };
                Signal::Tool {
                    turn: *turn,
                    command,
                    call,
                    input: edit,
                }
            }
            EventPayload::ToolResult {
                turn,
                name,
                output,
                is_error,
                call_id,
                ..
            } => {
                let completed_patch = if !is_error && name == "fileChange" {
                    match output {
                        Value::String(_) => clone_bounded(output, &mut weight),
                        Value::Object(_) => edit_input(output, &mut weight),
                        _ => None,
                    }
                } else {
                    None
                };
                Signal::Result {
                    turn: *turn,
                    call: Call::new(call_id.as_deref(), name)?,
                    success: !is_error,
                    completed_patch,
                }
            }
            EventPayload::DecisionRequested { decision } => match decision.kind {
                DecisionKind::Question => Signal::Question(decision.turn),
                DecisionKind::Approval => {
                    let choices = decision
                        .options
                        .iter()
                        .take(MAX_OPTIONS)
                        .filter(|opt| opt.id.len() <= MAX_KEY_BYTES && opt.label.len() <= 1024)
                        .map(|opt| {
                            weight += 64 + opt.id.len() + opt.label.len();
                            (opt.id.clone(), opt.label.clone())
                        })
                        .collect();
                    Signal::Approval(decision.turn, decision.id, choices)
                }
            },
            EventPayload::DecisionResponded {
                decision_id,
                choice,
                ..
            } => {
                if choice.len() > MAX_KEY_BYTES {
                    return None;
                }
                Signal::Answer(*decision_id, choice.clone())
            }
            EventPayload::DecisionRetired { decision_id, .. } => Signal::Retire(*decision_id),
            _ => return None,
        };
        Some(Self { at, signal, weight })
    }

    pub fn weight(&self) -> usize {
        self.weight
    }
}

fn edit_input(value: &Value, weight: &mut usize) -> Option<Value> {
    let fields = [
        "file_path",
        "path",
        "TargetFile",
        "content",
        "CodeContent",
        "old_string",
        "oldText",
        "new_string",
        "newText",
        "edits",
        "changes",
    ];
    let mut edit = Map::new();
    let mut budget = MAX_TOOL_BYTES;
    for field in fields {
        if let Some(value) = value.get(field) {
            measure(value, &mut budget, 0)?;
            edit.insert(field.into(), value.clone());
        }
    }
    *weight += MAX_TOOL_BYTES - budget;
    (!edit.is_empty()).then_some(Value::Object(edit))
}

fn clone_bounded(value: &Value, weight: &mut usize) -> Option<Value> {
    let mut budget = MAX_TOOL_BYTES;
    measure(value, &mut budget, 0)?;
    *weight += MAX_TOOL_BYTES - budget;
    Some(value.clone())
}

fn measure(value: &Value, budget: &mut usize, depth: usize) -> Option<()> {
    if depth == 6 {
        return None;
    }
    *budget = budget.checked_sub(96)?;
    match value {
        Value::String(s) => *budget = budget.checked_sub(s.len())?,
        Value::Array(items) => {
            for v in items {
                measure(v, budget, depth + 1)?;
            }
        }
        Value::Object(fields) => {
            for (key, v) in fields {
                *budget = budget.checked_sub(key.len())?;
                measure(v, budget, depth + 1)?;
            }
        }
        _ => {}
    }
    Some(())
}
